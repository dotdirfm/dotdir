use crate::{
    archive::{ArchiveRevision, Location, PREVIEW_LIMIT, SourceStamp},
    filesystems::Filesystems,
};
use anyhow::{Context as _, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, Metadata},
    io::{self, Read},
    path::Path,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct ContentHash {
    len: u64,
    digest: [u8; 32],
}

impl ContentHash {
    pub fn new(bytes: &[u8]) -> Self {
        Self::from_chunks([bytes])
    }

    pub fn from_chunks(chunks: impl IntoIterator<Item = impl AsRef<[u8]>>) -> Self {
        let mut hash = Sha256::new();
        let mut len = 0;
        for chunk in chunks {
            let bytes = chunk.as_ref();
            len += bytes.len() as u64;
            hash.update(bytes);
        }
        Self {
            len,
            digest: hash.finalize().into(),
        }
    }

    pub fn from_file(file: &mut File) -> Result<Self> {
        let mut hash = Sha256::new();
        let len = io::copy(file, &mut hash)?;
        Ok(Self {
            len,
            digest: hash.finalize().into(),
        })
    }

    pub fn matches_chunks(
        self,
        len: usize,
        chunks: impl IntoIterator<Item = impl AsRef<[u8]>>,
    ) -> bool {
        self.len == len as u64 && self == Self::from_chunks(chunks)
    }

    fn appended_lines(self, bytes: &[u8]) -> bool {
        let len = self.len as usize;
        bytes.len() > len
            && (len == 0 || bytes[len - 1] == b'\n' || bytes[len..].contains(&b'\n'))
            && Self::new(&bytes[..len]) == self
    }
}

#[derive(Debug)]
pub(crate) struct ExternalChange(pub Option<ContentHash>);

impl std::fmt::Display for ExternalChange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The file changed on disk. Your edits are still open.")
    }
}
impl std::error::Error for ExternalChange {}

pub(crate) struct TextUpdate {
    pub text: String,
    pub hash: ContentHash,
    pub appended_lines: bool,
}

pub(crate) type DiskRevision = std::result::Result<FileRevision, io::ErrorKind>;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileRevision {
    metadata: ArchiveRevision,
    #[cfg(unix)]
    changed: (i64, i64),
}

impl From<Metadata> for FileRevision {
    fn from(metadata: Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Self {
            #[cfg(unix)]
            changed: (metadata.ctime(), metadata.ctime_nsec()),
            metadata: metadata.into(),
        }
    }
}

pub(crate) fn disk_revision(path: &Path) -> DiskRevision {
    fs::metadata(path)
        .map(FileRevision::from)
        .map_err(|error| error.kind())
}

pub(crate) fn check_for_update(
    path: &Location,
    last_revision: Option<DiskRevision>,
    previous: ContentHash,
    filesystems: &Filesystems,
    readonly: bool,
    forced_text: bool,
    codec: crate::encoding::Codec,
) -> Option<(DiskRevision, Result<Option<TextUpdate>>)> {
    let host = path.host_path()?;
    let revision = disk_revision(host);
    if last_revision == Some(revision) {
        return None;
    }
    let result = revision
        .map_err(io::Error::from)
        .map_err(Into::into)
        .and_then(|_| reload(path, previous, filesystems, readonly, forced_text, codec));
    // A writer may still be modifying the file. Read the next stable revision.
    (disk_revision(host) == revision).then_some((revision, result))
}

fn reload(
    path: &Location,
    previous: ContentHash,
    filesystems: &Filesystems,
    readonly: bool,
    forced_text: bool,
    codec: crate::encoding::Codec,
) -> Result<Option<TextUpdate>> {
    let bytes = match path.local() {
        Some(local) => read_local(local)?,
        None => path.read_preview(&filesystems.without_password_prompts())?,
    };
    let hash = ContentHash::new(&bytes);
    if hash == previous {
        return Ok(None);
    }

    let appended_lines = readonly && previous.appended_lines(&bytes);
    let text = if codec != Default::default() {
        codec.decode(&bytes)?
    } else if forced_text {
        String::from_utf8_lossy(&bytes).into_owned()
    } else {
        ensure!(!bytes.contains(&0), "The file now contains binary data");
        String::from_utf8(bytes).context("The file is no longer valid UTF-8")?
    };
    Ok(Some(TextUpdate {
        text,
        hash,
        appended_lines,
    }))
}

fn read_local(path: &Path) -> Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let metadata = file.metadata()?;
    ensure!(metadata.is_file(), "Expected a regular file");
    ensure!(
        metadata.len() <= PREVIEW_LIMIT,
        "The file exceeds the 16 MiB text limit"
    );
    let stamp = SourceStamp::from_file(&file)?;
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    (&mut file)
        .take(PREVIEW_LIMIT + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= PREVIEW_LIMIT,
        "The file exceeds the 16 MiB text limit"
    );
    stamp.check(path)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continues_a_log_at_the_tail_only_when_lines_were_appended() {
        let history = ContentHash::new(b"old\nlast\n");
        assert!(history.appended_lines(b"old\nlast\nnext"));
        assert!(!history.appended_lines(b"new\nlast\nnext"));
        assert!(!history.appended_lines(b"old\n"));

        let partial = ContentHash::new(b"old\nlast");
        assert!(partial.appended_lines(b"old\nlast\nnext\n"));
        assert!(!partial.appended_lines(b"old\nlast line"));
    }
}
