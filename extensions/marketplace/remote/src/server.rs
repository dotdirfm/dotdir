use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use dotdir_provider_api::{recv, send};
use std::{
    io::{self, Read, Seek, SeekFrom},
    sync::mpsc,
};
use wire::*;
type Input = mpsc::Receiver<(Request, CancelToken)>;
fn reply(r: Reply) -> Result<()> {
    send(io::stdout(), &r)
}
// Keep cancellation responsive during network waits. A chunk belongs to the
// current upload and must not replace its cancellation token.
pub fn serve() -> Result<()> {
    ensure!(
        std::env::args().nth(1).as_deref() == Some("--dotdir-v1"),
        "Expected provider protocol v1"
    );
    let (tx, mut rx) = mpsc::sync_channel(2);
    std::thread::spawn(move || {
        let mut token = CancelToken::new();
        let mut input = io::stdin().lock();
        while let Ok(req) = recv(&mut input) {
            match req {
                Request::Cancel => {
                    token.cancel();
                    continue;
                }
                // A remote reader retains the token supplied when it was opened.
                Request::Chunk(_) | Request::Read(_) | Request::Seek(_) => (),
                _ => token = CancelToken::new(),
            }
            if tx.send((req, token.clone())).is_err() {
                break;
            }
        }
        token.cancel();
    });
    let mut state = State::default();
    while let Ok((req, c)) = rx.recv() {
        let response = state
            .handle(req, &c, &mut rx)
            .unwrap_or_else(|e| Reply::Error(format!("{e:#}")));
        reply(response)?;
    }
    Ok(())
}
#[derive(Default)]
struct State {
    connection: Option<Connection>,
    file: Option<RemoteFile>,
    target: Option<Arc<dyn EditTarget>>,
    revision: u64,
}
impl State {
    fn handle(&mut self, req: Request, c: &CancelToken, input: &mut Input) -> Result<Reply> {
        if let Request::Connect(profile, secret) = req {
            ensure!(self.connection.is_none(), "Already connected");
            let secret = zeroize::Zeroizing::new(secret);
            let conn = profile.connect_backend(&secret, c)?;
            let mode = conn.upload_publication();
            self.connection = Some(conn);
            return Ok(Reply::Connected(mode));
        }
        let backend = &self.connection.as_ref().context("Connect first")?.0;
        Ok(match req {
            Request::List(p) => Reply::Entries(backend.entries(&p, c)?),
            Request::Version(p) => Reply::Version(backend.upload_version(&p, c)?),
            Request::Mkdir(p) => {
                backend.create_dir(&p, c)?;
                Reply::Done
            }
            Request::Remove(p, v) => {
                backend.remove(&p, &v, c)?;
                Reply::Done
            }
            Request::Transfer(a, b, v, prev, moving) => Reply::Transferred(backend.transfer(
                &a,
                &b,
                NativeTransfer {
                    source: &v,
                    previous: prev.as_ref(),
                    moving,
                },
                c,
            )?),
            Request::Open(p, v, edit) => {
                ensure!(self.file.is_none(), "File already open");
                let (file, target) = if edit {
                    backend.open_document(&p, c)?
                } else if let Some(v) = v {
                    (backend.open_snapshot(&p, &v, c)?, None)
                } else {
                    (backend.open(&p, c)?, None)
                };
                let result = Reply::Opened(file.size, target.is_some());
                self.file = Some(file);
                self.target = target;
                result
            }
            Request::Read(n) => {
                ensure!(n <= BLOCK, "Oversized read");
                let mut b = vec![0; n];
                let mut filled = 0;
                while filled < n {
                    match self
                        .file
                        .as_mut()
                        .context("No file")?
                        .reader
                        .read(&mut b[filled..])
                    {
                        Ok(0) => break,
                        Ok(count) => filled += count,
                        Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(error) => return Err(error.into()),
                    }
                }
                Reply::Bytes(STANDARD.encode(&b[..filled]))
            }
            Request::Seek(pos) => Reply::Position(
                self.file
                    .as_mut()
                    .context("No file")?
                    .reader
                    .seek(pos.into())?,
            ),
            Request::Save(rev, size) => {
                ensure!(rev == self.revision, "Stale remote edit");
                let target = self.target.as_ref().context("Read-only file")?;
                let mut bytes = Vec::new();
                Pull {
                    input,
                    pos: 0,
                    size,
                }
                .read_to_end(&mut bytes)?;
                ensure!(bytes.len() as u64 == size, "Incomplete save");
                self.target = Some(target.save(bytes, c)?);
                self.revision += 1;
                Reply::Done
            }
            Request::Upload(p, size, prev) => {
                backend.upload(
                    &p,
                    Upload {
                        reader: &mut Pull {
                            input,
                            pos: 0,
                            size,
                        },
                        size,
                        previous: prev.as_ref(),
                        progress: &mut |n| {
                            if reply(Reply::Progress(n)).is_err() {
                                c.cancel()
                            }
                        },
                    },
                    c,
                )?;
                Reply::Done
            }
            _ => bail!("Unexpected remote request"),
        })
    }
}
struct Pull<'a> {
    input: &'a mut Input,
    pos: u64,
    size: u64,
}
impl Read for Pull<'_> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let n = self
            .size
            .saturating_sub(self.pos)
            .min(b.len().min(BLOCK) as u64) as usize;
        if n == 0 {
            return Ok(0);
        }
        reply(Reply::Pull(self.pos, n)).map_err(io::Error::other)?;
        let (Request::Chunk(bytes), _) = self.input.recv().map_err(io::Error::other)? else {
            return Err(io::Error::other("Expected upload bytes"));
        };
        let bytes = STANDARD
            .decode(bytes.map_err(io::Error::other)?)
            .map_err(io::Error::other)?;
        if bytes.is_empty() || bytes.len() > n {
            return Err(io::Error::other("Invalid upload chunk"));
        }
        b[..bytes.len()].copy_from_slice(&bytes);
        self.pos += bytes.len() as u64;
        Ok(bytes.len())
    }
}
impl Seek for Pull<'_> {
    fn seek(&mut self, p: SeekFrom) -> io::Result<u64> {
        self.pos = match p {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.pos.checked_add_signed(n),
            SeekFrom::End(n) => self.size.checked_add_signed(n),
        }
        .ok_or_else(|| io::Error::other("Invalid upload offset"))?;
        Ok(self.pos)
    }
}
