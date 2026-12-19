//! A window owns the listening socket. Each browser connection gets an
//! independent stdio channel, so no SSH config forwards or masters are shared.
use crate::{Profile, ssh};
use anyhow::Result;
use std::{
    io,
    net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
    num::NonZeroU16,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ports {
    pub local: NonZeroU16,
    pub remote: NonZeroU16,
}
impl Ports {
    pub fn parse(input: &str) -> Option<Self> {
        let (local, remote) = input.trim().split_once(':')?;
        let port = |s: &str| {
            s.bytes()
                .all(|b| b.is_ascii_digit())
                .then(|| s.parse().ok())
                .flatten()
        };
        Some(Self {
            local: port(local)?,
            remote: port(remote)?,
        })
    }
}

pub struct Forward {
    pub profile: Profile,
    pub ports: Ports,
    failed: Arc<AtomicBool>,
    stop: mpsc::Sender<()>,
    worker: Option<thread::JoinHandle<()>>,
}

struct Channel {
    process: Child,
    socket: TcpStream,
    #[cfg(windows)]
    input: thread::JoinHandle<()>,
    #[cfg(windows)]
    output: thread::JoinHandle<()>,
}

impl Channel {
    fn start(socket: TcpStream, args: &[String]) -> io::Result<Self> {
        let read = socket.try_clone()?;
        let write = socket.try_clone()?;
        let mut command = Command::new(ssh::executable());
        command.args(args).stderr(if cfg!(test) {
            Stdio::inherit()
        } else {
            Stdio::null()
        });
        #[cfg(unix)]
        {
            // Give OpenSSH the full-duplex socket directly. A browser may
            // send a tiny request and wait indefinitely without closing stdin.
            use std::os::fd::OwnedFd;
            let process = command
                .stdin(OwnedFd::from(read))
                .stdout(OwnedFd::from(write))
                .spawn()?;
            Ok(Self { process, socket })
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let mut process = command
                .creation_flags(0x08000000)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?;
            let mut stdin = process.stdin.take().unwrap();
            let mut stdout = process.stdout.take().unwrap();
            let input = thread::spawn(move || {
                let _ = io::copy(&mut &read, &mut stdin);
            });
            let output = thread::spawn(move || {
                let _ = io::copy(&mut stdout, &mut &write);
                let _ = write.shutdown(Shutdown::Both);
            });
            Ok(Self {
                process,
                socket,
                input,
                output,
            })
        }
    }
    fn finish(mut self, abort: bool) {
        if abort {
            let _ = self.socket.shutdown(Shutdown::Both);
            let _ = self.process.kill();
        }
        let _ = self.process.wait();
        #[cfg(windows)]
        {
            let _ = self.output.join();
            let _ = self.input.join();
        }
    }
}

impl Forward {
    pub fn start(profile: Profile, ports: Ports) -> Result<Self> {
        Self::launch(profile, ports, vec![])
    }
    fn launch(profile: Profile, ports: Ports, mut args: Vec<String>) -> Result<Self> {
        args.extend(ssh::transport_options(&profile)?);
        args.extend([
            "-T".into(),
            "-oBatchMode=yes".into(),
            "-oControlPath=none".into(),
            "-oForkAfterAuthentication=no".into(),
            "-W".into(),
            format!("127.0.0.1:{}", ports.remote),
            "--".into(),
            profile.field("host").into(),
        ]);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, ports.local.get()))?;
        listener.set_nonblocking(true)?;
        let (stop, rx) = mpsc::channel();
        let failed = Arc::new(AtomicBool::new(false));
        let failure = failed.clone();
        let worker = thread::Builder::new()
            .name("ssh-forward".into())
            .spawn(move || {
                let mut channels: Vec<Channel> = Vec::new();
                while let Err(mpsc::RecvTimeoutError::Timeout) =
                    rx.recv_timeout(Duration::from_millis(20))
                {
                    for i in (0..channels.len()).rev() {
                        match channels[i].process.try_wait() {
                            Ok(None) => continue,
                            #[cfg(windows)]
                            Ok(Some(_)) if !channels[i].output.is_finished() => continue,
                            Ok(Some(status)) => {
                                if !status.success() {
                                    failure.store(true, Ordering::Release);
                                }
                                channels.swap_remove(i).finish(false);
                            }
                            Err(_) => {
                                failure.store(true, Ordering::Release);
                                channels.swap_remove(i).finish(true);
                            }
                        }
                    }
                    if channels.len() >= 16 {
                        continue;
                    }
                    match listener.accept() {
                        Ok((socket, _)) => match Channel::start(socket, &args) {
                            Ok(channel) => channels.push(channel),
                            Err(_) => failure.store(true, Ordering::Release),
                        },
                        Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                        Err(_) => {
                            failure.store(true, Ordering::Release);
                            break;
                        }
                    }
                }
                drop(listener);
                for c in channels {
                    c.finish(true);
                }
            })?;
        Ok(Self {
            profile,
            ports,
            failed,
            stop,
            worker: Some(worker),
        })
    }
    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }
}

impl Drop for Forward {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(task) = self.worker.take() {
            let _ = task.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ports_only() {
        assert!(Ports::parse("8080:3000").is_some());
        for invalid in [
            "0:1",
            "1:0",
            "1:65536",
            "-1:22",
            "0.0.0.0:80:80",
            "1:host:1",
            "1:22 -g",
        ] {
            assert!(Ports::parse(invalid).is_none());
        }
    }
    #[test]
    #[ignore = "run scripts/test-ssh.py"]
    fn forwarding_fixture() -> Result<()> {
        use std::io::{Read, Write};
        let config = std::env::var("DOTDIR_TEST_SSH_CONFIG")?;
        let echo = std::env::var("DOTDIR_TEST_ECHO")?;
        let args = vec!["-F".into(), config.clone()];
        let mut profile: Profile =
            serde_json::from_str(r#"{"protocol":"sftp","host":"fixture","name":"test"}"#)?;
        let occupied = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let address = occupied.local_addr()?;
        let ports = Ports::parse(&format!("{}:{echo}", address.port())).unwrap();
        assert!(Forward::launch(profile.clone(), ports, args.clone()).is_err());
        drop(occupied);
        let connect = || -> io::Result<TcpStream> {
            let socket = TcpStream::connect(address)?;
            socket.set_read_timeout(Some(Duration::from_secs(5)))?;
            Ok(socket)
        };
        let wait = |condition: &dyn Fn() -> bool| {
            for _ in 0..250 {
                if condition() {
                    return;
                }
                thread::sleep(Duration::from_millis(20));
            }
            panic!("forwarding condition timed out")
        };
        // Server deliberately withholds authentication until cancellation.
        profile.fields.insert("user".into(), "slow".into());
        let pending = Forward::launch(profile.clone(), ports, args.clone())?;
        let _client = connect()?;
        wait(&|| {
            std::path::Path::new(&config)
                .with_file_name("authenticating")
                .exists()
        });
        drop(pending);
        assert!(connect().is_err());
        profile.fields.remove("user");
        let refused = Forward::launch(
            profile.clone(),
            Ports {
                remote: 1.try_into().unwrap(),
                ..ports
            },
            args.clone(),
        )?;
        let _refused_client = connect()?;
        wait(&|| refused.failed());
        drop(refused);
        for _ in 0..2 {
            let tunnel = Forward::launch(profile.clone(), ports, args.clone())?;
            let mut client = connect()?;
            client.write_all(b"ping")?;
            let mut data = [0; 4];
            client
                .read_exact(&mut data)
                .expect("receive echo without closing the client write half");
            assert_eq!(&data, b"pong");
            assert!(!tunnel.failed());
            drop(tunnel);
            assert!(connect().is_err());
            assert!(matches!(client.read(&mut data), Ok(0) | Err(_)));
        }
        Ok(())
    }
}
