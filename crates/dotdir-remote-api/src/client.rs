//! Metadata requests share a connection. Each open file owns a separate session
//! so an upload can read from the same mount while its destination is waiting.
use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use dotdir_provider_api::{Worker, recv};
use std::{
    io::{self, SeekFrom},
    path::{Path, PathBuf},
    sync::{Mutex, mpsc},
    time::Duration,
};
use wire::*;

struct Session {
    worker: Worker,
    replies: mpsc::Receiver<Reply>,
    healthy: bool,
    bridge: Option<askpass::Bridge>,
}
impl Session {
    fn start(provider: &Client, c: &CancelToken) -> Result<(Self, UploadPublication)> {
        let bridge = provider
            .auth
            .as_ref()
            .map(askpass::Bridge::start)
            .transpose()?;
        let env = bridge
            .as_ref()
            .map(|b| b.environment())
            .transpose()?
            .unwrap_or_default();
        let mut worker = Worker::start_with_env(&provider.program, "filesystem", &env)?;
        let mut out = worker.output();
        let (tx, replies) = mpsc::sync_channel(2);
        std::thread::Builder::new()
            .name("remote replies".into())
            .spawn(move || {
                while let Ok(reply) = recv(&mut out) {
                    if tx.send(reply).is_err() {
                        break;
                    }
                }
            })?;
        let mut s = Self {
            worker,
            replies,
            healthy: true,
            bridge,
        };
        let Reply::Connected(mode) = s.call(
            Request::Connect(provider.profile.clone(), provider.secret.to_string()),
            c,
            None,
        )?
        else {
            bail!("Invalid remote handshake")
        };
        if let Some(bridge) = &s.bridge {
            bridge.connected()?;
        }
        Ok((s, mode))
    }
    fn call(
        &mut self,
        req: Request,
        c: &CancelToken,
        mut upload: Option<Upload<'_>>,
    ) -> Result<Reply> {
        ensure!(
            self.healthy,
            "Remote provider disconnected. Reconnect to retry"
        );
        ensure!(!c.is_cancelled(), "Remote operation cancelled");
        self.healthy = false;
        self.worker.send(&req)?;
        let mut cancelled = false;
        loop {
            if c.is_cancelled() && !cancelled {
                self.worker.send(&Request::Cancel)?;
                cancelled = true;
            }
            match self.replies.recv_timeout(Duration::from_millis(50)) {
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => bail!("Remote provider disconnected"),
                Ok(Reply::Progress(n)) => {
                    let u = upload.as_mut().context("Unexpected progress")?;
                    ensure!(n <= u.size, "Invalid upload progress");
                    (u.progress)(n)
                }
                Ok(Reply::Pull(pos, n)) => {
                    let u = upload.as_mut().context("Unexpected upload request")?;
                    ensure!(
                        n <= BLOCK && pos <= u.size && n as u64 <= u.size - pos,
                        "Invalid upload range"
                    );
                    let bytes = (|| -> io::Result<String> {
                        if cancelled {
                            return Err(io::Error::other("Upload cancelled"));
                        }
                        u.reader.seek(SeekFrom::Start(pos))?;
                        let mut buf = vec![0; n];
                        let count = u.reader.read(&mut buf)?;
                        Ok(STANDARD.encode(&buf[..count]))
                    })();
                    self.worker
                        .send(&Request::Chunk(bytes.map_err(|e| e.to_string())))?;
                }
                Ok(Reply::Error(e)) => {
                    self.healthy = true;
                    bail!("{e}")
                }
                Ok(reply) => {
                    self.healthy = true;
                    return Ok(reply);
                }
            }
        }
    }
}
struct Client {
    auth: Option<Arc<askpass::Auth>>,
    program: PathBuf,
    profile: Profile,
    secret: Zeroizing<String>,
    session: Mutex<Option<Session>>,
    mode: UploadPublication,
}
pub(super) fn connect(
    program: &Path,
    p: &Profile,
    secret: &str,
    c: &CancelToken,
    auth: Option<Arc<askpass::Auth>>,
) -> Result<Connection> {
    let mut client = Client {
        auth,
        program: program.into(),
        profile: p.clone(),
        secret: Zeroizing::new(secret.into()),
        session: Mutex::new(None),
        mode: UploadPublication::VersionCheckThenRename,
    };
    let (session, mode) = Session::start(&client, c)?;
    client.mode = mode;
    client.session = Mutex::new(Some(session));
    Ok(Connection(Arc::new(client)))
}
fn lock<T>(m: &Mutex<T>) -> Result<std::sync::MutexGuard<'_, T>> {
    m.lock()
        .map_err(|_| anyhow::anyhow!("Remote session unavailable"))
}
impl Client {
    fn call(&self, r: Request, c: &CancelToken, u: Option<Upload<'_>>) -> Result<Reply> {
        let mut slot = lock(&self.session)?;
        if slot.as_ref().is_none_or(|s| !s.healthy) {
            *slot = Some(Session::start(self, c)?.0)
        }
        slot.as_mut().unwrap().call(r, c, u)
    }
    fn file(
        &self,
        p: &str,
        v: Option<ObjectVersion>,
        edit: bool,
        c: &CancelToken,
    ) -> Result<(RemoteFile, Option<Arc<dyn EditTarget>>)> {
        let (mut session, _) = Session::start(self, c)?;
        let Reply::Opened(size, writable) =
            session.call(Request::Open(p.into(), v, edit), c, None)?
        else {
            bail!("Expected remote file")
        };
        let session = Arc::new(Mutex::new(session));
        let target = writable.then(|| Arc::new(Target(session.clone(), 0)) as Arc<dyn EditTarget>);
        Ok((
            RemoteFile {
                size,
                reader: Box::new(Reader(session, c.clone())),
            },
            target,
        ))
    }
}
fn done(r: Reply) -> Result<()> {
    ensure!(matches!(r, Reply::Done), "Expected remote confirmation");
    Ok(())
}
impl Backend for Client {
    fn metadata_connected(&self) -> bool {
        match self.session.try_lock() {
            Ok(session) => session.as_ref().is_some_and(|s| s.healthy),
            Err(std::sync::TryLockError::WouldBlock) => true,
            Err(_) => false,
        }
    }
    fn upload_publication(&self) -> UploadPublication {
        self.mode
    }
    fn entries(&self, p: &str, c: &CancelToken) -> Result<Vec<Entry>> {
        match self.call(Request::List(p.into()), c, None)? {
            Reply::Entries(v) => Ok(v),
            _ => bail!("Expected listing"),
        }
    }
    fn open(&self, p: &str, c: &CancelToken) -> Result<RemoteFile> {
        Ok(self.file(p, None, false, c)?.0)
    }
    fn open_snapshot(&self, p: &str, v: &ObjectVersion, c: &CancelToken) -> Result<RemoteFile> {
        Ok(self.file(p, Some(v.clone()), false, c)?.0)
    }
    fn open_document(
        &self,
        p: &str,
        c: &CancelToken,
    ) -> Result<(RemoteFile, Option<Arc<dyn EditTarget>>)> {
        self.file(p, None, true, c)
    }
    fn upload_version(&self, p: &str, c: &CancelToken) -> Result<Option<ObjectVersion>> {
        match self.call(Request::Version(p.into()), c, None)? {
            Reply::Version(v) => Ok(v),
            _ => bail!("Expected object version"),
        }
    }
    fn upload(&self, p: &str, u: Upload<'_>, c: &CancelToken) -> Result<()> {
        done(self.call(
            Request::Upload(p.into(), u.size, u.previous.cloned()),
            c,
            Some(u),
        )?)
    }
    fn create_dir(&self, p: &str, c: &CancelToken) -> Result<()> {
        done(self.call(Request::Mkdir(p.into()), c, None)?)
    }
    fn remove(&self, p: &str, v: &ObjectVersion, c: &CancelToken) -> Result<()> {
        done(self.call(Request::Remove(p.into(), v.clone()), c, None)?)
    }
    fn transfer(&self, a: &str, b: &str, t: NativeTransfer<'_>, c: &CancelToken) -> Result<bool> {
        match self.call(
            Request::Transfer(
                a.into(),
                b.into(),
                t.source.clone(),
                t.previous.cloned(),
                t.moving,
            ),
            c,
            None,
        )? {
            Reply::Transferred(v) => Ok(v),
            _ => bail!("Expected transfer result"),
        }
    }
}
struct Reader(Arc<Mutex<Session>>, CancelToken);
impl Read for Reader {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let result = (|| -> Result<usize> {
            let Reply::Bytes(data) =
                lock(&self.0)?.call(Request::Read(b.len().min(BLOCK)), &self.1, None)?
            else {
                bail!("Expected remote bytes")
            };
            let bytes = STANDARD.decode(data)?;
            ensure!(bytes.len() <= b.len(), "Invalid remote read");
            b[..bytes.len()].copy_from_slice(&bytes);
            Ok(bytes.len())
        })();
        result.map_err(io::Error::other)
    }
}
impl Seek for Reader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        match lock(&self.0)
            .and_then(|mut s| s.call(Request::Seek(pos.into()), &self.1, None))
            .map_err(io::Error::other)?
        {
            Reply::Position(p) => Ok(p),
            _ => Err(io::Error::other("Expected remote offset")),
        }
    }
}
struct Target(Arc<Mutex<Session>>, u64);
impl EditTarget for Target {
    fn save(&self, bytes: Vec<u8>, c: &CancelToken) -> Result<Arc<dyn EditTarget>> {
        let size = bytes.len() as u64;
        done(lock(&self.0)?.call(
            Request::Save(self.1, size),
            c,
            Some(Upload {
                reader: &mut io::Cursor::new(bytes),
                size,
                previous: None,
                progress: &mut |_| {},
            }),
        )?)?;
        Ok(Arc::new(Self(self.0.clone(), self.1 + 1)))
    }
}
