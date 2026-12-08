//! Bounded request/reply framing for local native providers.
use anyhow::{Result, ensure};
use std::io::{Read, Write};
pub mod processes;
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
pub fn storage(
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
) -> Result<T> {
    loop {
        let mut len = [0; 4];
        input.read_exact(&mut len)?;
        if len != [0; 4] {
            return recv(len.chain(input));
        }
        let call: serde_json::Value = recv(&mut input)?;
        let result = service
            .ok_or_else(|| anyhow::anyhow!("Provider storage unavailable"))
            .and_then(|f| f(call["workspace"].as_str(), call["request"].clone()))
            .map_err(|e| e.to_string());
        send(&mut output, &result)?;
    }
}
impl Worker {
    pub fn start(binary: &std::path::Path) -> Result<Self> {
        use std::process::{Command, Stdio};
        ensure!(binary.is_absolute(), "Expected verified provider path");
        let mut cmd = Command::new(binary);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        Ok(Self(
            cmd.arg("--dotdir-v1")
                .current_dir(binary.parent().unwrap())
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?,
            None,
        ))
    }
    pub fn with_storage(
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
        storage(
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
        response::<String>(wire.as_slice(), &mut actual, Some(&service))?,
        "done"
    );
    assert_eq!(actual, reply);
    Ok(())
}
