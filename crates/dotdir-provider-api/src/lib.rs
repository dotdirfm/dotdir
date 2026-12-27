//! Bounded request/reply framing for local native providers.
use anyhow::{Result, ensure};
use std::io::{Read, Write};
pub mod panel;
const LIMIT: usize = 64 * 1024 * 1024;
pub fn send(mut out: impl Write, value: &impl serde::Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(value)?;
    ensure!(bytes.len() <= LIMIT, "Provider message too large");
    out.write_all(&(bytes.len() as u32).to_le_bytes())?;
    out.write_all(&bytes)?;
    out.flush()?;
    Ok(())
}
pub fn recv<T: serde::de::DeserializeOwned>(mut input: impl Read) -> Result<T> {
    let mut len = [0; 4];
    input.read_exact(&mut len)?;
    let n = u32::from_le_bytes(len) as usize;
    ensure!(n <= LIMIT, "Provider message too large");
    let mut bytes = vec![0; n];
    input.read_exact(&mut bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}
// Zero cannot be a JSON frame length. Reserve it for a nested service call
// while a provider is processing one ordinary request on the same pipes.
type Service =
    Box<dyn Fn(Option<&str>, serde_json::Value) -> Result<serde_json::Value> + Send + Sync>;
pub struct Worker(std::process::Child, Option<Service>);

/// Call the desktop from a synchronous provider handler. Pass the same
/// buffered streams that read the request and write its eventual reply.
pub fn callback(
    mut input: impl Read,
    mut output: impl Write,
    workspace: Option<&str>,
    request: serde_json::Value,
) -> Result<serde_json::Value> {
    output.write_all(&0u32.to_le_bytes())?;
    send(
        output,
        &serde_json::json!({"workspace":workspace,"request":request}),
    )?;
    let result: std::result::Result<serde_json::Value, String> = recv(&mut input)?;
    result.map_err(anyhow::Error::msg)
}
fn response<T: serde::de::DeserializeOwned>(
    mut input: impl Read,
    mut output: impl Write,
    service: Option<&Service>,
    cancelled: impl Fn() -> bool,
) -> Result<T> {
    loop {
        let mut len = [0; 4];
        input.read_exact(&mut len)?;
        if len != [0; 4] {
            return recv(len.chain(input));
        }
        let call: serde_json::Value = recv(&mut input)?;
        ensure!(!cancelled(), "Provider request cancelled");
        let result = service
            .ok_or_else(|| anyhow::anyhow!("Provider storage unavailable"))
            .and_then(|f| f(call["workspace"].as_str(), call["request"].clone()))
            .map_err(|e| e.to_string());
        send(&mut output, &result)?;
    }
}
impl Worker {
    pub fn start(binary: &std::path::Path, role: &str) -> Result<Self> {
        Self::start_with_env(binary, role, &[])
    }
    pub fn start_with_env(
        binary: &std::path::Path,
        role: &str,
        env: &[(&str, std::ffi::OsString)],
    ) -> Result<Self> {
        use std::process::{Command, Stdio};
        ensure!(binary.is_absolute(), "Expected verified provider path");
        let mut cmd = Command::new(binary);
        cmd.envs(env.iter().map(|(k, v)| (*k, v)));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        Ok(Self(
            cmd.env("DOTDIR_SERVICE", role)
                .env("DOTDIR_LOCALE", dotdir_i18n::locale())
                .arg("--dotdir-v1")
                .current_dir(binary.parent().unwrap())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?,
            None,
        ))
    }
    pub fn with_callback(
        mut self,
        service: impl Fn(Option<&str>, serde_json::Value) -> Result<serde_json::Value>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        self.1 = Some(Box::new(service));
        self
    }
    pub fn send(&mut self, v: &impl serde::Serialize) -> Result<()> {
        send(self.0.stdin.as_mut().unwrap(), v)
    }
    pub fn recv<T: serde::de::DeserializeOwned>(&mut self) -> Result<T> {
        response(
            self.0.stdout.as_mut().unwrap(),
            self.0.stdin.as_mut().unwrap(),
            self.1.as_ref(),
            || false,
        )
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
impl Worker {
    pub fn output(&mut self) -> std::process::ChildStdout {
        self.0.stdout.take().expect("single reader")
    }
}

#[test]
fn nested_storage_call_preserves_outer_response() -> Result<()> {
    use serde_json::{Value, json};
    let mut reply = Vec::new();
    send(&mut reply, &Ok::<_, String>(42))?;
    let mut wire = Vec::new();
    assert_eq!(
        callback(
            reply.as_slice(),
            &mut wire,
            Some("/project"),
            json!({"action":"keys"})
        )?,
        42
    );
    send(&mut wire, &"done")?;
    let service: Service = Box::new(|workspace, request| {
        assert_eq!(workspace, Some("/project"));
        assert_eq!(request["action"], "keys");
        Ok(Value::from(42))
    });
    let mut actual = Vec::new();
    assert_eq!(
        response::<String>(wire.as_slice(), &mut actual, Some(&service), || false)?,
        "done"
    );
    assert_eq!(actual, reply);
    Ok(())
}

/// A cancellation belongs to one generation. A replacement gets a fresh token.
#[derive(Clone, Default)]
pub struct Cancellation(std::sync::Arc<std::sync::atomic::AtomicBool>);
impl Cancellation {
    pub fn cancel(&self) {
        self.0.store(true, std::sync::atomic::Ordering::Release);
    }
    pub fn cancelled(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Acquire)
    }
}

impl Worker {
    /// Retire the entire transport after any failed exchange. A partial response
    /// makes the next frame ambiguous. The caller must never retry mutations.
    pub fn request<T: serde::de::DeserializeOwned + Send + 'static>(
        &mut self,
        value: &impl serde::Serialize,
        limit: std::time::Duration,
        cancel: &Cancellation,
    ) -> Result<T> {
        use std::{
            sync::mpsc,
            time::{Duration, Instant},
        };
        let started = Instant::now();
        ensure!(!cancel.cancelled(), "Provider request cancelled");
        let mut frame = Vec::new();
        send(&mut frame, value)?;
        let mut input = self
            .0
            .stdout
            .take()
            .ok_or_else(|| anyhow::anyhow!("Provider transport retired"))?;
        let mut output = self
            .0
            .stdin
            .take()
            .ok_or_else(|| anyhow::anyhow!("Missing provider input"))?;
        let service = self.1.take();
        // Keep ownership of Child here so a blocked write or an inherited pipe
        // cannot prevent cancellation or reaping the provider.
        let (tx, rx) = mpsc::sync_channel(1);
        let token = cancel.clone();
        let retired = Cancellation::default();
        let stop = retired.clone();
        let result = (|| {
            std::thread::Builder::new()
                .name("provider-io".into())
                .spawn(move || {
                    let result = (|| {
                        ensure!(
                            !token.cancelled() && !stop.cancelled(),
                            "Provider request cancelled"
                        );
                        output.write_all(&frame)?;
                        output.flush()?;
                        response::<T>(&mut input, &mut output, service.as_ref(), || {
                            token.cancelled() || stop.cancelled()
                        })
                    })();
                    let _ = tx.send((input, output, service, result));
                })?;
            loop {
                ensure!(!cancel.cancelled(), "Provider request cancelled");
                let left = limit
                    .checked_sub(started.elapsed())
                    .ok_or_else(|| anyhow::anyhow!("Provider timed out after {limit:?}"))?;
                match rx.recv_timeout(left.min(Duration::from_millis(50))) {
                    Ok((input, output, service, result)) => {
                        let reply = result?;
                        ensure!(!cancel.cancelled(), "Provider request cancelled");
                        self.0.stdin = Some(output);
                        self.0.stdout = Some(input);
                        self.1 = service;
                        return Ok(reply);
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => {
                        anyhow::bail!("Provider reader stopped")
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
        })();
        if result.is_err() {
            retired.cancel();
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
        result
    }
}

#[cfg(all(test, unix))]
mod lifecycle {
    use super::*;
    use std::{
        process::{Command, Stdio},
        time::Duration,
    };
    fn fixture(script: &str) -> Worker {
        Worker(
            Command::new("/bin/sh")
                .args(["-c", script])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap(),
            None,
        )
    }
    #[test]
    fn timeout_or_truncated_response_retires_and_reaps() {
        for script in [
            "exec sleep 10",
            r"printf '\004\000\000\000a'; exec sleep 10",
            r"printf '\002'; exit 1",
        ] {
            let mut worker = fixture(script);
            let start = std::time::Instant::now();
            let err = worker
                .request::<String>(&1, Duration::from_millis(150), &Default::default())
                .unwrap_err();
            assert!(start.elapsed() < Duration::from_secs(3), "{err}");
            assert!(worker.0.try_wait().unwrap().is_some());
            assert!(
                worker
                    .request::<String>(&2, Duration::from_secs(3), &Default::default())
                    .is_err()
            );
        }
    }
    #[test]
    fn cancellation_interrupts_a_stalled_request_and_fresh_worker_can_be_reused() -> Result<()> {
        let token = Cancellation::default();
        let other = token.clone();
        let mut stalled = fixture("exec sleep 15");
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(70));
            other.cancel();
        });
        assert!(
            stalled
                .request::<String>(&1, Duration::from_secs(4), &token)
                .unwrap_err()
                .to_string()
                .contains("cancelled")
        );
        assert!(stalled.0.try_wait()?.is_some());
        let mut worker = fixture("exec cat");
        for value in [4, 5] {
            assert_eq!(
                worker.request::<u32>(&value, Duration::from_secs(2), &Default::default())?,
                value
            );
        }
        Ok(())
    }
}

pub mod guest;
use serde_json::{Value, json};

/// A command invocation owns its streams. Keep stdout exclusively for replies.
pub struct Guest<I, O> {
    input: I,
    output: O,
}
impl<I: Read, O: Write> Guest<I, O> {
    pub fn new(input: I, output: O) -> Self {
        Self { input, output }
    }
    pub fn serve(
        mut self,
        run: impl FnOnce(&mut Self, &str, Value, Value) -> Result<Value>,
    ) -> Result<()> {
        #[derive(serde::Deserialize)]
        struct Invocation {
            protocol: u32,
            command: String,
            context: Value,
            event: Value,
        }
        let request: Invocation = recv(&mut self.input)?;
        ensure!(request.protocol == Self::VERSION, "Unsupported protocol");
        let result = run(&mut self, &request.command, request.context, request.event)
            .map_err(|e| e.to_string());
        send(self.output, &result)
    }
    fn call(&mut self, request: Value) -> Result<Value> {
        callback(&mut self.input, &mut self.output, None, request)
    }
    /// Forward one untrusted command event. The worker supplies the envelope.
    /// The desktop still validates the payload, caller, policy, trust and grants.
    pub fn command_service(&mut self, event: Value) -> Result<Value> {
        ensure!(
            event["action"]
                .as_str()
                .is_some_and(|action| Self::COMMAND_ACTIONS.contains(&action)),
            "Unsupported command service"
        );
        self.call(json!({"protocol":Self::VERSION,"event":event}))
    }

    pub fn cancelled(&mut self, id: u64) -> Result<bool> {
        Ok(serde_json::from_value(self.call(json!({"cancelled":id}))?)?)
    }
    pub fn storage(&mut self, request: Value) -> Result<Value> {
        self.call(json!({"storage":request}))
    }
}
pub mod component;
