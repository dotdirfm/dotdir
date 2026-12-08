//! Streaming archive protocol. The provider sees a bounded byte stream, never
//! the user's path. Contiguous members stay seekable even in nested images.
use super::*;
use anyhow::Context;
use std::io::BufRead;
use std::process::{Child, Command, Stdio};

mod write;
pub use write::create;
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
    Resume(String, u64, bool),
    Rewrite,
    Create(String, BTreeMap<String, Option<String>>),
    Remove(PathBuf),
    ItemInput(write::Item),
    Input(usize),
    Read(usize),
    EndInput,
    Write,
    Seek(write::Position),
    Unlock(PathBuf),
    Accepted(bool),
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
pub fn serve(format: &dyn ArchiveFormat) -> Result<()> {
    let result = run(format);
    if let Err(e) = &result {
        let _ = send(io::stdout(), &Message::Error(format!("{e:#}")));
    }
    result
}
fn run(format: &dyn ArchiveFormat) -> Result<()> {
    let (version, id, len, protected, index) = match recv(io::stdin())? {
        Message::Create(id, opts) => return write::build(format, id, opts),
        Message::Resume(id, len, protected) => (VERSION, id, len, protected, false),
        Message::Open {
            version,
            id,
            len,
            protected,
        } => (version, id, len, protected, true),
        _ => bail!("Expected archive handshake"),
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
    let reader = format.open(src.clone(), &write::Keys)?;
    if index {
        reader.visit_entries(&mut |entry| {
            let offset=if entry.directory || entry.symlink {
                None
            } else if let Some(file)=reader.seekable_member(Path::new(&entry.path))? {
                ensure!(matches!((&src.backing,&file.backing),(FileBacking::Stream(a),FileBacking::Stream(b)) if Arc::ptr_eq(a,b)) && file.len()==entry.size,"Invalid archive extent");
                Some(file.start)
            } else {None};
            Ok(send(io::stdout(),&Message::Item(entry,offset))?)
        })?;
    }
    send(io::stdout(), &Message::Done)?;
    loop {
        // An idle worker may outlive the last cached mount at application exit.
        if io::stdin().lock().fill_buf()?.is_empty() {
            return Ok(());
        }
        let path = match recv(io::stdin())? {
            Message::Extract(path) => path,
            Message::Rewrite => return write::modify(reader.as_ref()),
            _ => bail!("Expected member request"),
        };
        reader.with_member(Path::new(&path), &write::Keys, &mut |r| {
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
            match self.next_range(access)? {
                Message::Unlock(path) => {
                    access.unlock(&path, &mut |candidate| {
                        ensure!(candidate.len() <= BLOCK, "Password too long");
                        put(self.child.stdin.as_mut().unwrap(), candidate)?;
                        match self.next_range(access)? {
                            Message::Accepted(ok) => Ok(ok),
                            _ => bail!("Invalid password response"),
                        }
                    })?;
                }
                m => return Ok(m),
            }
        }
    }
    fn next_range(&mut self, access: &dyn PasswordAccess) -> Result<Message> {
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
    program: PathBuf,
    id: String,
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
fn start(program: &Path, source: VirtualFile) -> Result<Session> {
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
    Ok(Session {
        child,
        source,
        _temp: temp,
    })
}
impl Index {
    fn resume(&self, access: &dyn PasswordAccess) -> Result<Session> {
        let mut s = start(&self.program, self.source.clone())?;
        s.request(Message::Resume(
            self.id.clone(),
            self.source.len(),
            self.source.is_protected(),
        ))?;
        ensure!(
            matches!(s.next(access)?, Message::Done),
            "Invalid archive resume"
        );
        Ok(s)
    }
}
pub fn open(
    program: &Path,
    id: &str,
    source: VirtualFile,
    access: &dyn PasswordAccess,
) -> Result<Box<dyn ArchiveReader>> {
    access.check_cancelled()?;
    let mut session = start(program, source.clone())?;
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
        program: program.into(),
        id: id.into(),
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
        self.fill().map_err(io::Error::other)?;
        self.buf.read(out)
    }
}
impl Member<'_> {
    fn fill(&mut self) -> Result<()> {
        match self.session.next(self.access)? {
            Message::Done if self.remaining == 0 => self.done = true,
            Message::Data => {
                let b = get(self.session.child.stdout.as_mut().unwrap(), BLOCK)?;
                ensure!(
                    !b.is_empty() && b.len() as u64 <= self.remaining,
                    "Invalid archive member length"
                );
                self.remaining -= b.len() as u64;
                self.buf = io::Cursor::new(b);
            }
            _ => bail!("Incomplete archive member"),
        }
        Ok(())
    }
}
impl ArchiveReader for Index {
    fn rewrite(
        &self,
        changes: Changes<'_>,
        access: &dyn PasswordAccess,
        output: &mut dyn WriteSeek,
    ) -> Result<()> {
        // A separate worker allows a rewrite to read entries from the same snapshot.
        let mut s = self.resume(access)?;
        s.request(Message::Rewrite)?;
        for p in changes.remove {
            s.request(Message::Remove(p.clone()))?;
        }
        s.request(Message::Done)?;
        s.publish(changes.write, access, output)
    }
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
        let mut session = match slot.take() {
            Some(s) => s,
            None => {
                // Older read-only workers only understand Open. Reindex after
                // cancellation or a concurrent read takes the cached session.
                let mut s = start(&self.program, self.source.clone())?;
                s.request(Message::Open {
                    version: VERSION,
                    id: self.id.clone(),
                    len: self.source.len(),
                    protected: self.source.is_protected(),
                })?;
                loop {
                    match s.next(access)? {
                        Message::Item(..) => (),
                        Message::Done => break,
                        _ => bail!("Invalid reopened archive"),
                    }
                }
                s
            }
        };
        drop(slot);
        session.request(Message::Extract(member_name(path)?.into_owned()))?;
        let mut stream = Member {
            session: &mut session,
            access,
            buf: io::Cursor::new(vec![]),
            remaining: self.files[path].0,
            done: false,
        };
        // Resolve challenges before handing the stream to an io::Read consumer,
        // preserving the host's typed cancellation and password errors.
        stream.fill()?;
        read(&mut stream)?;
        io::copy(&mut stream, &mut io::sink())?;
        *self
            .session
            .lock()
            .map_err(|_| anyhow::anyhow!("Archive worker unavailable"))? = Some(session);
        Ok(())
    }
}
