//! Workers request streams by ordinal. Only the host opens user files and
//! publishes the staged output. Passwords travel in separate binary frames.
use super::*;

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct Item {
    path: PathBuf,
    size: u64,
    modified: Option<SystemTime>,
    unix_mode: Option<u32>,
    file: bool,
}
#[derive(serde::Serialize, serde::Deserialize)]
pub(super) enum Position {
    Start(u64),
    Current(i64),
    End(i64),
}
impl From<SeekFrom> for Position {
    fn from(s: SeekFrom) -> Self {
        match s {
            SeekFrom::Start(n) => Self::Start(n),
            SeekFrom::End(n) => Self::End(n),
            SeekFrom::Current(n) => Self::Current(n),
        }
    }
}
impl From<Position> for SeekFrom {
    fn from(s: Position) -> Self {
        match s {
            Position::Start(n) => Self::Start(n),
            Position::End(n) => Self::End(n),
            Position::Current(n) => Self::Current(n),
        }
    }
}
pub(super) struct Keys;
impl PasswordAccess for Keys {
    fn unlock(
        &self,
        path: &Path,
        verify: &mut dyn FnMut(&[u8]) -> Result<bool>,
    ) -> Result<Password> {
        send(io::stdout(), &Message::Unlock(path.to_owned()))?;
        loop {
            let key = Password::new(get(io::stdin(), BLOCK)?);
            let ok = verify(&key)?;
            send(io::stdout(), &Message::Accepted(ok))?;
            if ok {
                return Ok(key);
            }
        }
    }
}
struct Output;
impl Write for Output {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let n = bytes.len().min(BLOCK);
        send(io::stdout(), &Message::Write)?;
        put(io::stdout(), &bytes[..n])?;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl Seek for Output {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        send(io::stdout(), &Message::Seek(pos.into()))?;
        let mut b = [0; 8];
        io::stdin().read_exact(&mut b)?;
        Ok(u64::from_le_bytes(b))
    }
}
struct Contents;
impl Read for Contents {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let n = out.len().min(BLOCK);
        if n == 0 {
            return Ok(0);
        }
        send(io::stdout(), &Message::Read(n))?;
        let bytes = get(io::stdin(), n)?;
        out[..bytes.len()].copy_from_slice(&bytes);
        Ok(bytes.len())
    }
}
fn inputs() -> Result<Vec<Input<'static>>> {
    let mut entries = vec![];
    loop {
        match recv(io::stdin())? {
            Message::ItemInput(item) => {
                let i = entries.len();
                let contents: Option<Box<ReadContents<'static>>> = if item.file {
                    Some(Box::new(move |read| {
                        send(io::stdout(), &Message::Input(i))?;
                        read(&mut BufReader::with_capacity(BLOCK, Contents))?;
                        send(io::stdout(), &Message::EndInput)?;
                        Ok(())
                    }))
                } else {
                    None
                };
                entries.push(Input {
                    path: item.path,
                    size: item.size,
                    modified: item.modified,
                    unix_mode: item.unix_mode,
                    contents,
                });
            }
            Message::Done => return Ok(entries),
            _ => bail!("Expected archive input"),
        }
    }
}
pub(super) fn build(
    format: &dyn ArchiveFormat,
    id: String,
    options: BTreeMap<String, Option<String>>,
) -> Result<()> {
    ensure!(format.info().id == id, "Archive provider mismatch");
    let schema = format.creation().context("Creation unavailable")?;
    let mut values = CreationOptions::new();
    for (key, value) in options {
        let field = schema
            .fields
            .iter()
            .find(|f| f.id == key)
            .context("Unknown creation option")?;
        let value = match (&field.kind, value) {
            (OptionKind::Secret, None) => {
                OptionValue::Secret(Password::new(get(io::stdin(), BLOCK)?))
            }
            (OptionKind::Secret, Some(_)) | (_, None) => bail!("Invalid secret option"),
            (_, Some(s)) => OptionValue::Text(s),
        };
        values.insert(field.id, value);
    }
    let mut output = io::BufWriter::with_capacity(BLOCK, Output);
    format.create(&inputs()?, &values, &mut output)?;
    output.flush()?;
    Ok(send(io::stdout(), &Message::Done)?)
}
pub(super) fn modify(reader: &dyn ArchiveReader) -> Result<()> {
    let mut remove = vec![];
    loop {
        match recv(io::stdin())? {
            Message::Remove(path) => remove.push(path),
            Message::Done => break,
            _ => bail!("Expected removal list"),
        }
    }
    let mut output = io::BufWriter::with_capacity(BLOCK, Output);
    reader.rewrite(
        Changes {
            remove: &remove,
            write: &inputs()?,
        },
        &Keys,
        &mut output,
    )?;
    output.flush()?;
    Ok(send(io::stdout(), &Message::Done)?)
}
struct NoPrompt;
impl PasswordAccess for NoPrompt {
    fn unlock(&self, _: &Path, _: &mut dyn FnMut(&[u8]) -> Result<bool>) -> Result<Password> {
        bail!("Unexpected password request during creation")
    }
}
pub fn create(
    program: &Path,
    id: &str,
    entries: &[Input<'_>],
    options: &CreationOptions,
    output: &mut dyn WriteSeek,
) -> Result<()> {
    let mut s = start(program, VirtualFile::memory(vec![]))?;
    s.request(Message::Create(
        id.into(),
        options
            .iter()
            .map(|(k, v)| (k.to_string(), v.as_text().map(str::to_owned)))
            .collect(),
    ))?;
    for v in options.values() {
        if let Some(secret) = v.as_secret() {
            ensure!(secret.len() <= BLOCK, "Password too long");
            put(s.child.stdin.as_mut().unwrap(), secret)?
        }
    }
    s.publish(entries, &NoPrompt, output)
}
impl Session {
    pub(super) fn publish(
        &mut self,
        entries: &[Input<'_>],
        access: &dyn PasswordAccess,
        output: &mut dyn WriteSeek,
    ) -> Result<()> {
        for e in entries {
            access.check_cancelled()?;
            self.request(Message::ItemInput(Item {
                path: e.path.clone(),
                size: e.size,
                modified: e.modified,
                unix_mode: e.unix_mode,
                file: e.contents.is_some(),
            }))?;
        }
        self.request(Message::Done)?;
        let mut used = vec![false; entries.len()];
        loop {
            match self.output_event(access, output)? {
                Message::Input(i) => {
                    let e = entries.get(i).context("Unknown archive input")?;
                    ensure!(
                        !std::mem::replace(&mut used[i], true),
                        "Repeated archive input"
                    );
                    e.contents.as_ref().context("Directory has no stream")?(&mut |stream| {
                        let mut remaining = e.size;
                        loop {
                            match self.output_event(access, output)? {
                                Message::Read(n) if n > 0 && n <= BLOCK => {
                                    let mut buf = vec![0; n];
                                    let len = stream.read(&mut buf)?;
                                    ensure!(
                                        len as u64 <= remaining && (len != 0 || remaining == 0),
                                        "Archive input size changed"
                                    );
                                    remaining -= len as u64;
                                    put(self.child.stdin.as_mut().unwrap(), &buf[..len])?;
                                }
                                Message::EndInput => {
                                    ensure!(remaining == 0, "Incomplete archive input");
                                    return Ok(());
                                }
                                _ => bail!("Unexpected input stream response"),
                            }
                        }
                    })?;
                }
                Message::Done => {
                    ensure!(
                        entries
                            .iter()
                            .zip(used)
                            .all(|(e, read)| read || e.contents.is_none()),
                        "Provider skipped an archive input"
                    );
                    output.flush()?;
                    return Ok(());
                }
                _ => bail!("Incomplete archive write"),
            }
        }
    }
    fn output_event(
        &mut self,
        access: &dyn PasswordAccess,
        output: &mut dyn WriteSeek,
    ) -> Result<Message> {
        loop {
            match self.next(access)? {
                Message::Write => {
                    output.write_all(&get(self.child.stdout.as_mut().unwrap(), BLOCK)?)?
                }
                Message::Seek(pos) => self
                    .child
                    .stdin
                    .as_mut()
                    .unwrap()
                    .write_all(&output.seek(pos.into())?.to_le_bytes())?,
                msg => return Ok(msg),
            }
        }
    }
}
