//! Standard LSP transport lifecycle.
//!
//! The caller supplies the process and a [`Setup`] that translates LSP values
//! into its own event type. The session owns the child process, stdin/stdout
//! threads and stderr capture, and reports EOF or malformed frames as a
//! disconnect event. Launch policy, workspace identity and event handling stay
//! with the caller.

use crate::{notification_without_params, read_message, write_message};
use anyhow::{Context as _, Result, anyhow};
use serde_json::Value;
use std::{
    io::{self, BufRead, BufReader, BufWriter, Write},
    path::Path,
    process::{Child, ChildStderr, Command, ExitStatus, Stdio},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

type MessageFn<T> = Box<dyn Fn(Value) -> T + Send>;
type DisconnectFn<T> = Arc<dyn Fn(String) -> T + Send + Sync>;
type OutgoingHook = Box<dyn FnMut(&mut Value) + Send>;
type IncomingHook<T> = Box<dyn FnMut(&mut Value) -> std::result::Result<Option<T>, String> + Send>;
type StderrHook = Box<dyn FnOnce(ChildStderr) + Send>;

/// Reader/writer hooks for one session.
///
/// `message` is used only when no `incoming` hook is installed. An `incoming`
/// hook sees every value and decides whether it becomes an event or is
/// consumed by a custom protocol.
pub struct Setup<T> {
    events: mpsc::Sender<T>,
    message: MessageFn<T>,
    disconnected: DisconnectFn<T>,
    outgoing: Option<OutgoingHook>,
    incoming: Option<IncomingHook<T>>,
    stderr: Option<StderrHook>,
}

impl<T> Setup<T> {
    pub fn new(
        events: mpsc::Sender<T>,
        message: impl Fn(Value) -> T + Send + 'static,
        disconnected: impl Fn(String) -> T + Send + Sync + 'static,
    ) -> Self {
        Self {
            events,
            message: Box::new(message),
            disconnected: Arc::new(disconnected),
            outgoing: None,
            incoming: None,
            stderr: None,
        }
    }

    /// Rewrite every outgoing message before it is framed.
    pub fn outgoing(mut self, hook: impl FnMut(&mut Value) + Send + 'static) -> Self {
        self.outgoing = Some(Box::new(hook));
        self
    }

    /// Observe every incoming message. Returning `None` consumes it.
    pub fn incoming(
        mut self,
        hook: impl FnMut(&mut Value) -> Result<Option<T>, String> + Send + 'static,
    ) -> Self {
        self.incoming = Some(Box::new(hook));
        self
    }

    /// Capture the child's stderr. Without a hook it is drained and discarded.
    pub fn stderr(mut self, hook: impl FnOnce(ChildStderr) + Send + 'static) -> Self {
        self.stderr = Some(Box::new(hook));
        self
    }
}

pub struct Session {
    child: Child,
    outgoing: mpsc::Sender<Value>,
}

impl Session {
    /// Spawn the process and start its reader/writer threads.
    ///
    /// `root` is the working directory for local servers; detached and virtual
    /// workspaces pass `None`. `outgoing` and `queue` are the two halves of the
    /// domain's write queue, so the caller can build endpoints from the sender
    /// before or after the session starts.
    pub fn start<T: Send + 'static>(
        mut command: Command,
        root: Option<&Path>,
        outgoing: mpsc::Sender<Value>,
        queue: mpsc::Receiver<Value>,
        setup: Setup<T>,
    ) -> Result<Self> {
        let program = command.get_program().to_os_string();
        if let Some(root) = root {
            command.current_dir(root);
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("Could not start {}", Path::new(&program).display()))?;
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        let stderr = child.stderr.take().expect("piped stderr");
        let Setup {
            events,
            message,
            disconnected,
            outgoing: outgoing_hook,
            incoming,
            stderr: stderr_hook,
        } = setup;

        match stderr_hook {
            Some(hook) => hook(stderr),
            None => {
                thread::spawn(move || {
                    let mut stderr = stderr;
                    let _ = io::copy(&mut stderr, &mut io::sink());
                });
            }
        }
        let _ = spawn_writer(
            BufWriter::new(stdin),
            queue,
            outgoing_hook,
            events.clone(),
            disconnected.clone(),
        );
        let _ = spawn_reader(
            BufReader::new(stdout),
            events,
            message,
            disconnected,
            incoming,
        );
        Ok(Self { child, outgoing })
    }

    /// Queue a message for the writer thread.
    pub fn send(&self, message: Value) -> Result<()> {
        self.outgoing
            .send(message)
            .map_err(|_| anyhow!("Language server disconnected"))
    }

    pub fn sender(&self) -> mpsc::Sender<Value> {
        self.outgoing.clone()
    }

    /// Wait for the child to exit, up to `timeout`.
    pub fn wait_timeout(&mut self, timeout: Duration) -> Result<Option<ExitStatus>> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.child.try_wait()? {
                return Ok(Some(status));
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Send the LSP `exit` notification and give the child time to stop.
    pub fn exit(&mut self) -> Result<()> {
        let sent = self.send(notification_without_params("exit"));
        self.wait_timeout(Duration::from_millis(200))?;
        sent
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn spawn_writer<W: Write + Send + 'static, T: Send + 'static>(
    mut writer: W,
    queue: mpsc::Receiver<Value>,
    mut hook: Option<OutgoingHook>,
    events: mpsc::Sender<T>,
    disconnected: DisconnectFn<T>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        for mut message in queue {
            if let Some(hook) = &mut hook {
                hook(&mut message);
            }
            if let Err(error) = write_message(&mut writer, &message) {
                let _ = events.send(disconnected(error.to_string()));
                break;
            }
        }
    })
}

fn spawn_reader<R: BufRead + Send + 'static, T: Send + 'static>(
    mut reader: R,
    events: mpsc::Sender<T>,
    message: MessageFn<T>,
    disconnected: DisconnectFn<T>,
    mut incoming: Option<IncomingHook<T>>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        loop {
            let mut value = match read_message(&mut reader) {
                Ok(value) => value,
                Err(error) => {
                    let _ = events.send(disconnected(error.to_string()));
                    break;
                }
            };
            let event = match &mut incoming {
                Some(hook) => match hook(&mut value) {
                    Ok(event) => event,
                    Err(error) => {
                        let _ = events.send(disconnected(error));
                        break;
                    }
                },
                None => Some((message)(value)),
            };
            if let Some(event) = event
                && events.send(event).is_err()
            {
                break;
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{
        io::Cursor,
        sync::{Arc, Mutex},
    };

    #[derive(Debug, PartialEq)]
    enum Event {
        Message(Value),
        Disconnected(String),
    }

    fn disconnected() -> Arc<dyn Fn(String) -> Event + Send + Sync> {
        Arc::new(Event::Disconnected)
    }

    #[test]
    fn reader_delivers_messages_and_reports_eof() {
        let mut bytes = Vec::new();
        write_message(&mut bytes, &json!({"a": 1})).unwrap();
        write_message(&mut bytes, &json!({"b": 2})).unwrap();
        let (events, received) = mpsc::channel();
        spawn_reader(
            Cursor::new(bytes),
            events,
            Box::new(Event::Message),
            disconnected(),
            None,
        )
        .join()
        .unwrap();
        assert_eq!(received.recv().unwrap(), Event::Message(json!({"a": 1})));
        assert_eq!(received.recv().unwrap(), Event::Message(json!({"b": 2})));
        let Event::Disconnected(error) = received.recv().unwrap() else {
            panic!("expected disconnect");
        };
        assert!(error.contains("closed its output"), "{error}");
    }

    #[test]
    fn reader_reports_malformed_frames_and_hook_errors() {
        let (events, received) = mpsc::channel();
        spawn_reader(
            Cursor::new(b"Content-Length: nope\r\n\r\n".to_vec()),
            events,
            Box::new(Event::Message),
            disconnected(),
            None,
        )
        .join()
        .unwrap();
        let Event::Disconnected(error) = received.recv().unwrap() else {
            panic!("expected disconnect");
        };
        assert!(error.contains("invalid digit"), "{error}");

        let mut bytes = Vec::new();
        write_message(&mut bytes, &json!({"custom": true})).unwrap();
        let (events, received) = mpsc::channel();
        spawn_reader(
            Cursor::new(bytes),
            events,
            Box::new(Event::Message),
            disconnected(),
            Some(Box::new(|_| Err("bad custom frame".into()))),
        )
        .join()
        .unwrap();
        assert_eq!(
            received.recv().unwrap(),
            Event::Disconnected("bad custom frame".into())
        );
    }

    #[test]
    fn incoming_hook_can_consume_messages() {
        let mut bytes = Vec::new();
        write_message(&mut bytes, &json!({"kind": "internal"})).unwrap();
        write_message(&mut bytes, &json!({"kind": "public"})).unwrap();
        let (events, received) = mpsc::channel();
        spawn_reader(
            Cursor::new(bytes),
            events,
            Box::new(Event::Message),
            disconnected(),
            Some(Box::new(|value| {
                Ok((value["kind"] == "public").then(|| Event::Message(value.take())))
            })),
        )
        .join()
        .unwrap();
        assert_eq!(
            received.recv().unwrap(),
            Event::Message(json!({"kind": "public"}))
        );
        assert!(matches!(
            received.recv().unwrap(),
            Event::Disconnected(error) if error.contains("closed its output")
        ));
    }

    struct Shared(Arc<Mutex<Vec<u8>>>);

    impl Write for Shared {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[cfg(unix)]
    #[test]
    fn session_spawns_a_child_and_reports_eof() {
        let mut command = Command::new("sh");
        command
            .arg("-c")
            .arg(r#"printf 'Content-Length: 11\r\n\r\n{"ok":true}'"#);
        let (outgoing, queue) = mpsc::channel();
        let (events, received) = mpsc::channel();
        let setup = Setup::new(events, Event::Message, Event::Disconnected);
        let mut session = Session::start(command, None, outgoing, queue, setup).unwrap();
        assert_eq!(
            received.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Message(json!({"ok": true}))
        );
        assert!(matches!(
            received.recv_timeout(Duration::from_secs(5)).unwrap(),
            Event::Disconnected(error) if error.contains("closed its output")
        ));
        assert!(
            session
                .wait_timeout(Duration::from_secs(5))
                .unwrap()
                .is_some()
        );
    }

    #[test]
    fn writer_applies_hooks_and_frames_messages() {
        let written = Arc::new(Mutex::new(Vec::new()));
        let (queue, messages) = mpsc::channel();
        let (events, received) = mpsc::channel();
        let writer = spawn_writer(
            Shared(written.clone()),
            messages,
            Some(Box::new(|message| message["hooked"] = json!(true))),
            events,
            disconnected(),
        );
        queue.send(json!({"a": 1})).unwrap();
        queue.send(json!({"b": 2})).unwrap();
        drop(queue);
        writer.join().unwrap();
        assert!(
            received.try_recv().is_err(),
            "clean queue has no disconnect"
        );

        let mut cursor = Cursor::new(written.lock().unwrap().clone());
        assert_eq!(
            read_message(&mut cursor).unwrap(),
            json!({"a": 1, "hooked": true})
        );
        assert_eq!(
            read_message(&mut cursor).unwrap(),
            json!({"b": 2, "hooked": true})
        );
    }
}
