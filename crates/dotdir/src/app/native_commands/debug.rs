//! One approved stdio adapter per invocation. The process transport owns and
//! reaps the child. Session controls use the same endpoint as other guests.
use super::*;
use crate::native_package::component::{Adapter, tools};
use dotdir_extension_api::services::{
    debug::{Frame, Snapshot, Status},
    frame,
};
use dotdir_lsp_client::{Session, Setup};
use std::path::{Path, PathBuf};

pub(super) struct Launch {
    root: PathBuf,
    exe: PathBuf,
    args: Vec<String>,
    adapter: String,
    request: String,
    config: Value,
}

impl Launch {
    pub fn validate(a: &Adapter, root: &str, input: &Value, reply: Reply) -> Result<Self> {
        let Reply::Debug {
            command,
            args,
            request,
            configuration: config,
        } = reply
        else {
            anyhow::bail!("Expected a debug plan")
        };
        ensure!(
            command == a.binary
                && args == a.args
                && config.is_object()
                && config.to_string().len() <= 4096
                && (input["request"] == request || input["request"] == "locator"),
            "Unexpected debug launch plan"
        );
        let root = Path::new(root).canonicalize()?;
        ensure!(root.is_dir(), "Missing debug workspace");
        match request.as_str() {
            "launch" => {
                let program = config["program"]
                    .as_str()
                    .context("Missing debug program")?;
                ensure!(
                    !program.is_empty()
                        && (input["request"] == "locator" || input["program"] == program)
                        && !program.chars().any(char::is_control),
                    "Invalid debug program"
                );
            }
            "attach" => ensure!(
                config["processId"]
                    .as_u64()
                    .is_some_and(|p| p > 0 && p <= u32::MAX as u64)
                    && input["processId"] == config["processId"],
                "Invalid attach target"
            ),
            _ => anyhow::bail!("Invalid debug request"),
        }
        let exe = tools::discover(
            &a.binary,
            &std::env::var_os("PATH").unwrap_or_default(),
            &root,
        )
        .with_context(|| crate::tr!("debug-adapter-missing", binary = a.binary.clone()))?
        .canonicalize()?;
        Ok(Self {
            root,
            exe,
            args,
            adapter: a.id.clone(),
            request,
            config,
        })
    }

    pub fn start(
        &self,
        owner: &str,
        mut service: impl FnMut(Value) -> Result<Value>,
        current: impl Fn() -> bool,
    ) -> Result<()> {
        // Never put raw environment variables or arguments into the picker.
        let target = match self.request.as_str() {
            "launch" => crate::tr!(
                "debug-confirm-launch",
                program = self.config["program"]
                    .as_str()
                    .context("Missing program")?
                    .to_owned()
            ),
            "attach" => crate::tr!(
                "debug-confirm-attach",
                pid = self.config["processId"].to_string()
            ),
            _ => anyhow::bail!("Invalid debug request"),
        };
        if service(json!({"__debugConsent":target, "adapterPath":self.exe}))? != "allow" {
            return Ok(());
        }
        ensure!(current(), "Debug session retired");
        let mut snapshot = Snapshot {
            id: format!("{}:{}", owner, self.adapter),
            label: self.adapter.clone(),
            status: Status::Starting,
            frames: vec![],
            output: String::new(),
        };
        let mut publish =
            |s: &Snapshot| service(frame(json!({"action":"debugSession","session":s})));
        let result = (|| {
            if publish(&snapshot)? == "disconnect" {
                return Ok(());
            }
            ensure!(
                current()
                    && self.exe.canonicalize()? == self.exe
                    && !self.exe.starts_with(&self.root),
                "Debug launch revoked"
            );
            let mut cmd = crate::native_package::worker_command(&self.exe);
            cmd.args(&self.args);
            let (tx, rx) = mpsc::channel();
            let (send, queue) = mpsc::channel();
            let mut session =
                Session::start(cmd, Some(&self.root), send, queue, Setup::new(tx, Ok, Err))?;
            let result = self.run(&session, rx, &mut snapshot, &mut publish, current);
            let _ = session.send(json!({
                "seq": i32::MAX, "type": "request", "command": "disconnect",
                "arguments": {"terminateDebuggee": self.request == "launch"}
            }));
            let _ = session.wait_timeout(Duration::from_millis(450));
            result
        })();
        snapshot.status = Status::Ended;
        snapshot.frames.clear();
        let _ = publish(&snapshot);
        result
    }

    fn run(
        &self,
        session: &Session,
        rx: mpsc::Receiver<Result<Value, String>>,
        state: &mut Snapshot,
        mut publish: impl FnMut(&Snapshot) -> Result<Value>,
        current: impl Fn() -> bool,
    ) -> Result<()> {
        let seq = std::cell::Cell::new(0_u64);
        let send = |command: &str, arguments: Value| {
            seq.set(seq.get() + 1);
            session.send(
                json!({"seq":seq.get(),"type":"request","command":command,"arguments":arguments}),
            )?;
            Ok::<_, anyhow::Error>(seq.get())
        };
        let initialize = send(
            "initialize",
            json!({"adapterID":self.adapter,"clientID":"dotdir","linesStartAt1":true,"columnsStartAt1":true,"pathFormat":"path","supportsRunInTerminalRequest":false}),
        )?;
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut launch = None;
        let mut thread: Option<i64> = None;
        let mut stack = None;
        let mut configure = false;
        let mut ready = false;
        let mut tick = Instant::now();
        loop {
            ensure!(current(), "Debug session retired");
            ensure!(
                ready || Instant::now() < deadline,
                "Debug initialization timed out"
            );
            if Instant::now() >= tick {
                let action = publish(state)?;
                if let Some(action) = action.as_str() {
                    match action {
                        "disconnect" => return Ok(()),
                        "continue" | "stepIn" | "stepOut" | "next"
                            if state.status == Status::Stopped =>
                        {
                            send(
                                action,
                                json!({"threadId":thread.context("Missing thread")?}),
                            )?;
                            stack = None;
                            state.status = Status::Running;
                            state.frames.clear();
                        }
                        _ => {}
                    }
                }
                tick = Instant::now() + Duration::from_millis(150);
            }
            let msg = match rx.recv_timeout(Duration::from_millis(75)) {
                Ok(message) => message.map_err(anyhow::Error::msg)?,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => anyhow::bail!("Debug adapter disconnected"),
            };
            let body = &msg["body"];
            match msg["type"].as_str() {
                Some("response") => {
                    ensure!(msg["success"] == true, "Debug adapter: {}", msg["message"]);
                    let Some(id) = msg["request_seq"].as_u64() else {
                        continue;
                    };
                    if id == initialize && launch.is_none() {
                        configure = body["supportsConfigurationDoneRequest"] == true;
                        launch = Some(send(&self.request, self.config.clone())?);
                    } else if Some(id) == launch {
                        ready = true;
                        if state.status == Status::Starting {
                            state.status = Status::Running;
                        }
                    } else if Some(id) == stack && state.status == Status::Stopped {
                        stack = None;
                        state.frames = body["stackFrames"]
                            .as_array()
                            .context("Missing stack frames")?
                            .iter()
                            .take(128)
                            .map(|v| {
                                Ok(Frame {
                                    id: v["id"].as_i64().context("Missing frame id")?,
                                    name: v["name"].as_str().context("Missing frame name")?.into(),
                                    path: v["source"]["path"].as_str().map(String::from),
                                    line: v["line"].as_u64().and_then(|n| n.try_into().ok()),
                                    values: vec![],
                                    variables: vec![],
                                })
                            })
                            .collect::<Result<_>>()?;
                    }
                }
                Some("event") => match msg["event"].as_str() {
                    Some("initialized") if configure => {
                        configure = false;
                        send("configurationDone", json!({}))?;
                    }
                    Some("stopped") => {
                        ready = true;
                        state.status = Status::Stopped;
                        state.frames.clear();
                        thread = body["threadId"].as_i64();
                        stack = thread
                            .map(|id| send("stackTrace", json!({"threadId":id,"levels":128})))
                            .transpose()?;
                    }
                    Some("continued") => {
                        stack = None;
                        state.frames.clear();
                        state.status = Status::Running;
                    }
                    Some("output") => {
                        if let Some(text) = body["output"].as_str() {
                            let end = text
                                .len()
                                .min(65536usize.saturating_sub(state.output.len()));
                            state
                                .output
                                .push_str(&text[..text.floor_char_boundary(end)]);
                        }
                    }
                    Some("exited" | "terminated") => return Ok(()),
                    _ => {}
                },
                Some("request") => {
                    seq.set(seq.get() + 1);
                    session.send(json!({
                        "seq": seq.get(), "type": "response", "request_seq": msg["seq"],
                        "command": msg["command"], "success": false,
                        "message": "Unsupported reverse request"
                    }))?;
                }
                _ => anyhow::bail!("Invalid debug adapter message"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn launch(root: &Path) -> Launch {
        Launch {
            root: root.to_owned(),
            exe: root.join("never-start"),
            args: vec![],
            adapter: "probe".into(),
            request: "launch".into(),
            config: json!({"program":"test"}),
        }
    }

    #[test]
    fn dismissal_and_revocation_never_launch() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let item = launch(dir.path());
        for answer in [Value::Null, json!("cancel")] {
            item.start(
                "probe",
                |v| {
                    assert!(v["__debugConsent"].is_string());
                    Ok(answer.clone())
                },
                || true,
            )?;
        }
        let error = item
            .start("probe", |_| Ok(json!("allow")), || false)
            .unwrap_err();
        assert!(error.to_string().contains("retired"));
        Ok(())
    }

    #[test]
    fn reject_swapped_binary_arguments_and_targets() {
        let a = Adapter {
            command: "start".into(),
            id: "probe".into(),
            binary: "probe".into(),
            args: vec![],
            locators: vec![],
            setting: "probe.launch".into(),
        };
        for (command, args, program) in [
            ("other", vec![], "app"),
            ("probe", vec!["extra".into()], "app"),
            ("probe", vec![], "other"),
        ] {
            let reply = Reply::Debug {
                command: command.into(),
                args,
                request: "launch".into(),
                configuration: json!({"program":program}),
            };
            let error =
                Launch::validate(&a, ".", &json!({"request":"launch","program":"app"}), reply)
                    .err()
                    .unwrap();
            assert!(
                error.to_string().contains("launch plan")
                    || error.to_string().contains("debug program")
            );
        }
    }

    #[test]
    fn failure_after_approval_removes_session() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let item = launch(dir.path());
        let mut states = vec![];
        assert!(
            item.start(
                "probe",
                |v| {
                    if v.get("__debugConsent").is_some() {
                        return Ok(json!("allow"));
                    }
                    states.push(v["event"]["session"]["status"].clone());
                    Ok(Value::Null)
                },
                || true
            )
            .is_err()
        );
        assert_eq!(states, [json!("starting"), json!("ended")]);
        Ok(())
    }

    #[test]
    #[ignore = "requires netcoredbg on PATH and DOTDIR_TEST_DEBUG_PROGRAM pointing at a debug .NET DLL"]
    fn real_dap_session() -> Result<()> {
        let program = std::env::var("DOTDIR_TEST_DEBUG_PROGRAM")?;
        let root = Path::new(&program).parent().unwrap().canonicalize()?;
        let mut item = launch(&root);
        item.adapter = "netcoredbg".into();
        item.exe = tools::discover("netcoredbg", &std::env::var_os("PATH").unwrap(), &root)
            .context("netcoredbg not found")?
            .canonicalize()?;
        item.args = vec!["--interpreter=vscode".into()];
        item.config = json!({"request":"launch","program":program,"stopAtEntry":true,"args":[],"justMyCode":true,"env":{},"cwd":root});
        let mut stopped = false;
        let mut ended = false;
        let start = Instant::now();
        item.start(
            "test",
            |v| {
                if v.get("__debugConsent").is_some() {
                    return Ok(json!("allow"));
                }
                let session = &v["event"]["session"];
                if session["status"] == "ended" {
                    ended = true;
                }
                if session["frames"][0]["name"].is_string() {
                    eprintln!("Stopped in {}", session["frames"][0]);
                    stopped = true;
                    return Ok(json!("continue"));
                }
                Ok(Value::Null)
            },
            || start.elapsed() < Duration::from_secs(30),
        )?;
        assert!(stopped && ended);
        Ok(())
    }
}
