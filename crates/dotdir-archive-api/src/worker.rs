//! Read-only archive protocol. The provider sees a bounded byte stream, never
//! the user's path. Contiguous members stay seekable even in nested images.
use super::*;
use anyhow::Context;
use std::process::{Child, Command, Stdio};

const BLOCK: usize = 128 * 1024;
const VERSION: u32 = 1;
#[derive(serde::Serialize, serde::Deserialize)]
enum Message {
    Open {
        version: u32,
        id: String,
        len: u64,
        protected: bool,
    },
    Range(u64, usize),
    Item(Entry, Option<u64>),
    Extract(String),
    Data,
    Done,
    Error(String),
}
fn put(mut w: impl Write, b: &[u8]) -> io::Result<()> {
    w.write_all(
        &u32::try_from(b.len())
            .map_err(io::Error::other)?
            .to_le_bytes(),
    )?;
    w.write_all(b)?;
    w.flush()
}
fn get(mut r: impl Read, max: usize) -> io::Result<Vec<u8>> {
    let mut len = [0; 4];
    r.read_exact(&mut len)?;
    let n = u32::from_le_bytes(len) as usize;
    if n > max {
        return Err(io::Error::other("Oversized archive frame"));
    }
    let mut bytes = vec![0; n];
    r.read_exact(&mut bytes)?;
    Ok(bytes)
}
fn send(w: impl Write, m: &Message) -> io::Result<()> {
    put(w, &serde_json::to_vec(m)?)
}
fn recv(r: impl Read) -> io::Result<Message> {
    Ok(serde_json::from_slice(&get(r, 1024 * 1024)?)?)
}

struct Source {
    pos: u64,
    len: u64,
}
impl Seek for Source {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let p = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.pos.checked_add_signed(n),
            SeekFrom::End(n) => self.len.checked_add_signed(n),
        };
        self.pos = p.ok_or_else(|| io::Error::other("Invalid archive offset"))?;
        Ok(self.pos)
    }
}
impl Read for Source {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let n = self
            .len
            .saturating_sub(self.pos)
            .min(BLOCK.min(out.len()) as u64) as usize;
        if n == 0 {
            return Ok(0);
        }
        send(io::stdout(), &Message::Range(self.pos, n))?;
        let b = get(io::stdin(), n)?;
        out[..b.len()].copy_from_slice(&b);
        self.pos += b.len() as u64;
        Ok(b.len())
    }
}
struct NoKeys;
impl PasswordAccess for NoKeys {
    fn unlock(&self, _: &Path, _: &mut dyn FnMut(&[u8]) -> Result<bool>) -> Result<Password> {
        bail!("Encrypted members require password support")
    }
}
pub fn serve(format: &dyn ArchiveFormat) -> Result<()> {
    let result = run(format);
    if let Err(e) = &result {
        let _ = send(io::stdout(), &Message::Error(format!("{e:#}")));
    }
    result
}
fn run(format: &dyn ArchiveFormat) -> Result<()> {
    let Message::Open {
        version,
        id,
        len,
        protected,
    } = recv(io::stdin())?
    else {
        bail!("Expected archive handshake")
    };
    ensure!(
        version == VERSION && id == format.info().id,
        "Archive provider mismatch"
    );
    let mut src =
        VirtualFile::streaming(BufReader::with_capacity(BLOCK, Source { pos: 0, len }), len);
    if protected {
        src = src.mark_protected()
    }
    let reader = format.open(src.clone(), &NoKeys)?;
    reader.visit_entries(&mut |entry|{
 let offset=if entry.directory||entry.symlink{None}else if let Some(f)=reader.seekable_member(Path::new(&entry.path))?{
 ensure!(matches!((&src.backing,&f.backing),(FileBacking::Stream(a),FileBacking::Stream(b)) if Arc::ptr_eq(a,b)) && f.len()==entry.size,"Invalid archive extent");
 Some(f.start)
 }else{None};
 Ok(send(io::stdout(),&Message::Item(entry,offset))?)
 })?;
    send(io::stdout(), &Message::Done)?;
    while let Message::Extract(path) = recv(io::stdin())? {
        reader.with_member(Path::new(&path), &NoKeys, &mut |r| {
            let mut buf = vec![0; BLOCK];
            loop {
                let n = r.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                send(io::stdout(), &Message::Data)?;
                put(io::stdout(), &buf[..n])?
            }
            Ok(())
        })?;
        send(io::stdout(), &Message::Done)?;
    }
    Ok(())
}

#[derive(Debug)]
struct Session {
    child: Child,
    source: VirtualFile,
    _temp: tempfile::TempDir,
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Session {
    fn request(&mut self, msg: Message) -> Result<()> {
        Ok(send(self.child.stdin.as_mut().unwrap(), &msg)?)
    }
    fn next(&mut self, access: &dyn PasswordAccess) -> Result<Message> {
        loop {
            access.check_cancelled()?;
            match recv(self.child.stdout.as_mut().unwrap())
                .context("Archive provider disconnected")?
            {
                Message::Range(pos, n) => {
                    ensure!(
                        n <= BLOCK
                            && pos <= self.source.len()
                            && n as u64 <= self.source.len() - pos,
                        "Invalid archive range"
                    );
                    self.source.seek(SeekFrom::Start(pos))?;
                    let mut bytes = vec![0; n];
                    self.source.read_exact(&mut bytes)?;
                    put(self.child.stdin.as_mut().unwrap(), &bytes)?;
                }
                Message::Error(e) => bail!("{e}"),
                m => return Ok(m),
            }
        }
    }
}
struct Index {
    entries: Vec<Entry>,
    files: BTreeMap<PathBuf, (u64, Option<u64>)>,
    source: VirtualFile,
    session: Mutex<Option<Session>>,
}
impl Debug for Index {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ArchiveIndex")
            .field("entries", &self.entries.len())
            .finish()
    }
}
pub fn open(
    program: &Path,
    id: &str,
    source: VirtualFile,
    access: &dyn PasswordAccess,
) -> Result<Box<dyn ArchiveReader>> {
    access.check_cancelled()?;
    ensure!(program.is_absolute(), "Expected absolute provider path");
    let temp = tempfile::tempdir()?;
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let child = cmd
        .current_dir(temp.path())
        .env("TMPDIR", temp.path())
        .env("TMP", temp.path())
        .env("TEMP", temp.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .with_context(|| format!("Starting {}", program.display()))?;
    let mut session = Session {
        child,
        source: source.clone(),
        _temp: temp,
    };
    session.request(Message::Open {
        version: VERSION,
        id: id.into(),
        len: source.len(),
        protected: source.is_protected(),
    })?;
    let mut entries = vec![];
    let mut files = BTreeMap::new();
    let mut needs_worker = false;
    loop {
        match session.next(access)? {
            Message::Item(e, offset) => {
                if !e.directory && !e.symlink {
                    if let Some(start) = offset {
                        source.clone().slice(start, e.size)?;
                    } else {
                        needs_worker = true;
                    }
                    ensure!(
                        files
                            .insert(PathBuf::from(&e.path), (e.size, offset))
                            .is_none(),
                        "Duplicate archive member"
                    );
                }
                entries.push(e)
            }
            Message::Done => break,
            _ => bail!("Unexpected archive index response"),
        }
    }
    Ok(Box::new(Index {
        entries,
        files,
        source,
        session: Mutex::new(needs_worker.then_some(session)),
    }))
}

struct Member<'a> {
    session: &'a mut Session,
    access: &'a dyn PasswordAccess,
    buf: io::Cursor<Vec<u8>>,
    remaining: u64,
    done: bool,
}
impl Read for Member<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() || self.done {
            return Ok(0);
        }
        let n = self.buf.read(out)?;
        if n > 0 {
            return Ok(n);
        }
        match self.session.next(self.access).map_err(io::Error::other)? {
            Message::Done if self.remaining == 0 => {
                self.done = true;
                Ok(0)
            }
            Message::Data => {
                let b = get(self.session.child.stdout.as_mut().unwrap(), BLOCK)?;
                if b.is_empty() || b.len() as u64 > self.remaining {
                    return Err(io::Error::other("Invalid archive member length"));
                }
                self.remaining -= b.len() as u64;
                self.buf = io::Cursor::new(b);
                self.buf.read(out)
            }
            _ => Err(io::Error::other("Incomplete archive member")),
        }
    }
}
impl ArchiveReader for Index {
    fn visit_entries(&self, visit: &mut dyn FnMut(Entry) -> Result<()>) -> Result<()> {
        self.entries.iter().cloned().try_for_each(visit)
    }
    fn seekable_member(&self, path: &Path) -> Result<Option<VirtualFile>> {
        let &(size, offset) = self.files.get(path).context("Missing archive member")?;
        offset
            .map(|start| self.source.clone().slice(start, size))
            .transpose()
    }
    fn with_member(
        &self,
        path: &Path,
        access: &dyn PasswordAccess,
        read: &mut dyn FnMut(&mut dyn Read) -> Result<()>,
    ) -> Result<()> {
        access.check_cancelled()?;
        if let Some(f) = self.seekable_member(path)? {
            return read(&mut f.checked(access));
        }
        // Only reuse a channel after consuming the final frame, including for previews
        // that deliberately read just the first few bytes.
        let mut slot = self
            .session
            .lock()
            .map_err(|_| anyhow::anyhow!("Archive worker unavailable"))?;
        let mut session = slot
            .take()
            .context("Reopen this archive after the provider stopped")?;
        session.request(Message::Extract(member_name(path)?.into_owned()))?;
        let mut stream = Member {
            session: &mut session,
            access,
            buf: io::Cursor::new(vec![]),
            remaining: self.files[path].0,
            done: false,
        };
        read(&mut stream)?;
        io::copy(&mut stream, &mut io::sink())?;
        *slot = Some(session);
        Ok(())
    }
}
