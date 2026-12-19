//! The desktop executable doubles as OpenSSH's askpass helper. Only SFTP
//! workers inherit a per-worker rendezvous. Credentials never travel in
//! arguments, environment variables, profile data or worker protocol logs.
use super::*;
use anyhow::ensure;
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    io::Write,
    net::{Ipv4Addr, TcpListener, TcpStream},
    sync::{Mutex, mpsc},
    time::Duration,
};

pub type Handler = Arc<dyn Fn(Prompt) + Send + Sync>;
pub struct Prompt {
    pub destination: String,
    pub message: String,
    pub confirm: bool,
    pub password: bool,
    pub retry: bool,
    pub cancel: CancelToken,
    pub reply: mpsc::Sender<(Zeroizing<Vec<u8>>, bool)>,
}
const BRIDGE: &str = "DOTDIR_SSH_ASKPASS";
const LIMIT: usize = 8192;
const WAIT: Duration = Duration::from_secs(180);

pub fn helper() -> Result<()> {
    let address = std::env::var(BRIDGE)?;
    let (port, nonce) = address.split_once(':').context("Missing SSH endpoint")?;
    let message = std::env::args_os().nth(1).context("Missing prompt")?;
    let message = message.to_string_lossy();
    ensure!(
        message.len() <= LIMIT && nonce.len() == 36,
        "Invalid SSH prompt"
    );
    let mut pipe = TcpStream::connect((Ipv4Addr::LOCALHOST, port.parse::<u16>()?))?;
    pipe.set_read_timeout(Some(WAIT))?;
    pipe.write_all(nonce.as_bytes())?;
    pipe.write_all(&[match std::env::var("SSH_ASKPASS_PROMPT").as_deref() {
        Ok("confirm") => 1,
        Ok("none") => 2,
        _ => 0,
    }])?;
    pipe.write_all(&(message.len() as u16).to_be_bytes())?;
    pipe.write_all(message.as_bytes())?;
    let mut answer = Zeroizing::new(Vec::new());
    pipe.take((LIMIT + 2) as u64).read_to_end(&mut answer)?;
    ensure!(
        answer.len() <= LIMIT + 1 && answer.last() == Some(&b'\n'),
        "Cancelled"
    );
    std::io::stdout().lock().write_all(&answer)?;
    Ok(())
}

fn account(p: &Profile) -> String {
    format!(
        "{:x}",
        Sha256::digest(
            serde_json::to_vec(&[p.name.as_str(), p.field("host"), p.user(), p.field("port")])
                .unwrap()
        )
    )
}
fn entry(namespace: &str, p: &Profile) -> Result<keyring::Entry> {
    Ok(keyring::Entry::new(
        &format!("dev.dotdir.ssh.{namespace}"),
        &account(p),
    )?)
}
pub fn forget(namespace: &str, p: &Profile) -> Result<()> {
    match entry(namespace, p)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

pub(super) struct Auth {
    profile: Profile,
    namespace: String,
    handler: Handler,
    #[cfg(unix)]
    control: Option<tempfile::TempDir>,
    cached: Mutex<Option<Zeroizing<Vec<u8>>>>,
}
pub fn connect(
    program: &std::path::Path,
    p: &Profile,
    namespace: &str,
    c: &CancelToken,
    handler: Handler,
) -> Result<Connection> {
    p.validate()?;
    ssh::arguments(p, None)?;
    let auth = Auth {
        profile: p.clone(),
        namespace: namespace.into(),
        handler,
        // Keep the path short for sockaddr_un. Never share sockets across
        // profiles, windows or a subsequent login to the same destination.
        #[cfg(unix)]
        control: {
            use std::os::unix::fs::PermissionsExt;
            tempfile::Builder::new()
                .prefix("dotdir-ssh-")
                .permissions(std::fs::Permissions::from_mode(0o700))
                .tempdir_in("/tmp")
                .ok()
        },
        cached: Mutex::default(),
    };
    client::connect(program, p, "", c, Some(Arc::new(auth)))
}

// Match only OpenSSH's own password prompt for the configured destination.
// Never autofill arbitrary keyboard-interactive challenges, jump hosts, key
// passphrases, or a different account resolved via an SSH config alias.
fn password_prompt(p: &Profile, message: &str) -> bool {
    let Some(user_host) = message.trim_end().strip_suffix("'s password:") else {
        return false;
    };
    let Some((user, host)) = user_host.split_once('@') else {
        return false;
    };
    !user.is_empty() && user == p.user() && host == p.field("host")
}

// Some system clients (including Apple OpenSSH) omit SSH_ASKPASS_PROMPT
// on first contact. Only classify the full OpenSSH fingerprint question.
fn verify_host(message: &str) -> bool {
    message.starts_with("The authenticity of host '")
        && message.contains("key fingerprint is")
        && message
            .trim_end()
            .ends_with("Are you sure you want to continue connecting (yes/no/[fingerprint])?")
}

struct Attempt {
    auth: Arc<Auth>,
    pending: Mutex<Option<(Zeroizing<Vec<u8>>, bool)>>,
    cancelled: CancelToken,
}
impl Attempt {
    fn serve(&self, mut pipe: TcpStream, nonce: &str) -> Result<()> {
        pipe.set_read_timeout(Some(Duration::from_secs(2)))?;
        pipe.set_write_timeout(Some(Duration::from_secs(2)))?;
        let mut token = [0; 36];
        pipe.read_exact(&mut token)?;
        ensure!(
            token == nonce.as_bytes() && !self.cancelled.is_cancelled(),
            "Invalid SSH helper"
        );
        let mut header = [0; 3];
        pipe.read_exact(&mut header)?;
        let len = u16::from_be_bytes([header[1], header[2]]) as usize;
        ensure!(
            (1..=LIMIT).contains(&len) && header[0] <= 1,
            "Unsupported SSH prompt"
        );
        let mut bytes = vec![0; len];
        pipe.read_exact(&mut bytes)?;
        let message = String::from_utf8_lossy(&bytes);
        let confirm = verify_host(&message);
        ensure!(header[0] == 0 || confirm, "Unsupported SSH confirmation");
        let p = &self.auth.profile;
        let password = !confirm && password_prompt(p, &message);
        let mut reply = None;
        let retry = password && self.pending.lock().unwrap().take().is_some();
        if password {
            let mut cached = self.auth.cached.lock().unwrap();
            if retry {
                *cached = None;
            } else {
                reply = cached.clone().or_else(|| {
                    let value = entry(&self.auth.namespace, p).ok()?.get_password().ok()?;
                    Some(Zeroizing::new(value.into_bytes()))
                });
            }
        }
        let mut remember = false;
        let answer = if let Some(value) = reply {
            value
        } else {
            let (tx, rx) = mpsc::channel();
            let mut destination = p.field("host").to_string();
            if !p.user().is_empty() {
                destination = format!("{}@{destination}", p.user());
            }
            if !p.field("port").is_empty() {
                destination.push_str(&format!(":{}", p.field("port")));
            }
            let message = message
                .chars()
                .filter(|c| {
                    *c == '\n'
                        || !c.is_control()
                            && !matches!(*c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
                })
                .collect::<String>();
            (self.auth.handler)(Prompt {
                destination,
                message,
                confirm,
                password,
                retry,
                cancel: self.cancelled.clone(),
                reply: tx,
            });
            loop {
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok((value, save)) => {
                        remember = save;
                        break value;
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) if !self.cancelled.is_cancelled() => {
                        continue;
                    }
                    _ => {
                        self.cancelled.cancel();
                        bail!("SSH prompt cancelled")
                    }
                }
            }
        };
        ensure!(
            !self.cancelled.is_cancelled()
                && answer.len() <= LIMIT
                && !answer.iter().any(|b| matches!(b, 0 | 10 | 13)),
            "Invalid SSH response"
        );
        if confirm {
            pipe.write_all(b"yes\n")?;
        } else {
            pipe.write_all(&answer)?;
            pipe.write_all(b"\n")?;
            if password {
                *self.pending.lock().unwrap() = Some((answer, remember));
            }
        }
        Ok(())
    }
}

pub(super) struct Bridge {
    port: u16,
    nonce: String,
    attempt: Arc<Attempt>,
}
impl Bridge {
    pub fn start(auth: &Arc<Auth>) -> Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let nonce = Profile::new_credential_id();
        let attempt = Arc::new(Attempt {
            auth: auth.clone(),
            pending: Mutex::default(),
            cancelled: CancelToken::new(),
        });
        let bridge = Self {
            port,
            nonce: nonce.clone(),
            attempt: attempt.clone(),
        };
        std::thread::Builder::new()
            .name("SSH authentication".into())
            .spawn(move || {
                while let Ok((pipe, _)) = listener.accept() {
                    if attempt.cancelled.is_cancelled() {
                        break;
                    }
                    let _ = attempt.serve(pipe, &nonce);
                    if attempt.cancelled.is_cancelled() {
                        break;
                    }
                }
            })?;
        Ok(bridge)
    }
    pub fn environment(&self) -> Result<Vec<(&'static str, OsString)>> {
        let env = vec![
            ("SSH_ASKPASS", std::env::current_exe()?.into_os_string()),
            ("SSH_ASKPASS_REQUIRE", "force".into()),
            (BRIDGE, format!("{}:{}", self.port, self.nonce).into()),
        ];
        #[cfg(unix)]
        let env = {
            let mut env = env;
            if let Some(control) = &self.attempt.auth.control {
                env.push((
                    "DOTDIR_SFTP_CONTROL",
                    control.path().join("session").into_os_string(),
                ));
            }
            env
        };
        Ok(env)
    }
    pub fn connected(&self) -> Result<()> {
        if let Some((value, remember)) = self.attempt.pending.lock().unwrap().take() {
            let auth = &self.attempt.auth;
            if remember {
                entry(&auth.namespace, &auth.profile)?
                    .set_password(std::str::from_utf8(&value)?)?;
            }
            *auth.cached.lock().unwrap() = Some(value);
        }
        Ok(())
    }
}
impl Drop for Bridge {
    fn drop(&mut self) {
        self.attempt.cancelled.cancel();
        let _ = TcpStream::connect_timeout(
            &(Ipv4Addr::LOCALHOST, self.port).into(),
            Duration::from_millis(100),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Profile {
        serde_json::from_str(
            r#"{"protocol":"sftp","host":"lab","user":"alice","name":"demo","port":"2222"}"#,
        )
        .unwrap()
    }
    fn bridge(handler: Handler) -> Bridge {
        Bridge::start(&Arc::new(Auth {
            profile: sample(),
            namespace: "test".into(),
            handler,
            #[cfg(unix)]
            control: None,
            cached: Mutex::new(Some(Zeroizing::new(b"previous".to_vec()))),
        }))
        .unwrap()
    }
    fn ask(bridge: &Bridge, token: &str, question: &str) -> Vec<u8> {
        let mut pipe = TcpStream::connect((Ipv4Addr::LOCALHOST, bridge.port)).unwrap();
        pipe.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut frame = token.as_bytes().to_vec();
        frame.push(0);
        frame.extend_from_slice(&(question.len() as u16).to_be_bytes());
        frame.extend_from_slice(question.as_bytes());
        pipe.write_all(&frame).unwrap();
        let mut bytes = vec![];
        let _ = pipe.read_to_end(&mut bytes);
        bytes
    }
    #[test]
    fn host_questions_are_not_passwords() {
        let fingerprint = "The authenticity of host 'lab' can't be established.\nED25519 key fingerprint is: SHA256:sample\nAre you sure you want to continue connecting (yes/no/[fingerprint])? ";
        let b = bridge(Arc::new(|q| {
            assert!(q.confirm && !q.password);
            q.reply.send((vec![].into(), false)).unwrap();
        }));
        assert_eq!(ask(&b, &b.nonce, fingerprint), b"yes\n");
        assert!(!verify_host(
            "Are you sure you want to continue connecting (yes/no/[fingerprint])?"
        ));
        assert!(!verify_host("Verification code:"));
    }
    #[test]
    fn password_cache_is_scoped_and_retries_require_input() {
        let b = bridge(Arc::new(|q| {
            assert!(q.password && !q.confirm);
            q.reply.send((b"corrected".to_vec().into(), false)).unwrap();
        }));
        let question = "alice@lab's password: ";
        assert!(ask(&b, &Profile::new_credential_id(), question).is_empty());
        assert_eq!(ask(&b, &b.nonce, question), b"previous\n");
        assert_eq!(ask(&b, &b.nonce, question), b"corrected\n");
        assert!(b.attempt.auth.cached.lock().unwrap().is_none());
        b.connected().unwrap();
        assert_eq!(
            b.attempt
                .auth
                .cached
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .as_slice(),
            b"corrected"
        );
        let mut other = sample();
        other.fields.insert("port".into(), "22".into());
        assert_ne!(account(&sample()), account(&other));
    }
    #[test]
    fn arbitrary_prompts_never_receive_cached_passwords() {
        let b = bridge(Arc::new(|q| {
            assert!(!q.password && !q.confirm);
            q.reply.send((b"one-time".to_vec().into(), true)).unwrap();
        }));
        for question in [
            "(alice@lab) Verification code: ",
            "Enter passphrase for key '/tmp/key': ",
            "alice@jump's password: ",
            "bob@lab's password: ",
            "(alice@lab) alice@lab's password: ",
        ] {
            assert_eq!(ask(&b, &b.nonce, question), b"one-time\n");
        }
        assert!(b.attempt.pending.lock().unwrap().is_none());
    }
    #[test]
    fn dismiss_refuses_further_prompts() {
        let b = bridge(Arc::new(|_| {}));
        assert!(ask(&b, &b.nonce, "Verification code: ").is_empty());
        assert!(b.attempt.cancelled.is_cancelled());
    }
}
