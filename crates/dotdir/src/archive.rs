use crate::{
    archive_passwords::{ArchiveKey, UnlockCancelled, UnlockRequired},
    filesystems::{Filesystems, ProviderPath},
};
use anyhow::{Context, Result, bail, ensure};
pub use dotdir_archive_api::VirtualFile;
use dotdir_archive_api::{ArchiveFormat, ArchiveReader, Changes, FormatInfo, Input, WriteSeek};
use dotdir_core::copy::{CancelToken, ConflictPolicy, ConflictResolution, CopyEvent, CopyProgress};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    ffi::OsStr,
    fs::{self, File},
    hash::{Hash, Hasher},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
    time::{Instant, SystemTime},
};

pub const PREVIEW_LIMIT: u64 = 16 * 1024 * 1024;
pub const SEEKABLE_LIMIT: u64 = 64 * 1024 * 1024;
const REMOTE_READ_BLOCK: u64 = 256 * 1024;
const MAX_ARCHIVE_DEPTH: usize = 8;
pub(crate) static ARCHIVE_WRITE_LOCK: Mutex<()> = Mutex::new(());

pub type InstalledArchiveFormats = fn() -> Vec<&'static dyn ArchiveFormat>;

pub struct ArchiveFormats(
    &'static [&'static dyn ArchiveFormat],
    Option<InstalledArchiveFormats>,
);

impl ArchiveFormats {
    #[cfg(test)]
    pub const fn new(formats: &'static [&'static dyn ArchiveFormat]) -> Self {
        Self(formats, None)
    }

    pub const fn with_installed(
        formats: &'static [&'static dyn ArchiveFormat],
        installed: InstalledArchiveFormats,
    ) -> Self {
        Self(formats, Some(installed))
    }
    pub fn static_formats(&self) -> impl Iterator<Item = &'static dyn ArchiveFormat> + '_ {
        // The isolated installation smoke test must see only marketplace workers.
        #[cfg(test)]
        if std::env::var_os("DOTDIR_TEST_IMAGE").is_some() {
            return [].iter().copied();
        }
        self.0.iter().copied()
    }
    fn available(&self) -> impl Iterator<Item = &'static dyn ArchiveFormat> + '_ {
        let installed = self.1.map(|installed| installed());
        self.static_formats().chain(installed.into_iter().flatten())
    }
    pub fn iter(&self) -> impl Iterator<Item = &'static FormatInfo> + '_ {
        self.available().map(|format| format.info())
    }

    pub fn creators(&self) -> impl Iterator<Item = &'static dyn ArchiveFormat> + '_ {
        self.available()
            .filter(|format| format.creation().is_some())
    }

    pub fn for_path(&self, path: &Path) -> Option<&'static dyn ArchiveFormat> {
        let name = path.file_name()?.to_string_lossy();
        let bytes = name.as_bytes();
        self.available()
            .flat_map(|format| {
                format.info().suffixes.iter().filter_map(move |suffix| {
                    let prefix = bytes.len().checked_sub(suffix.len() + 1)?;
                    (prefix > 0
                        && bytes[prefix] == b'.'
                        && bytes[prefix + 1..].eq_ignore_ascii_case(suffix.as_bytes()))
                    .then_some((suffix.len(), format))
                })
            })
            .max_by_key(|(length, _)| *length)
            .map(|(_, format)| format)
    }

    pub(crate) fn by_id(&self, id: &str) -> Option<&'static dyn ArchiveFormat> {
        self.available().find(|format| format.info().id == id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Location {
    Local(PathBuf),
    Archive {
        archive: Arc<Archive>,
        member: PathBuf,
    },
    Provider(ProviderPath),
}

#[derive(schemars::JsonSchema, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SavedLocation {
    Local(PathBuf),
    Archive {
        format: String,
        source: Box<SavedLocation>,
        member: PathBuf,
    },
    Provider {
        uri: ProviderPath,
    },
}

impl SavedLocation {
    pub fn restore(self, formats: &ArchiveFormats) -> Option<Location> {
        self.restore_at(formats, 0, false)
    }

    pub fn restore_file(self, formats: &ArchiveFormats) -> Option<Location> {
        self.restore_at(formats, 0, true)
    }

    fn restore_at(self, formats: &ArchiveFormats, depth: usize, file: bool) -> Option<Location> {
        let (format, source, member) = match self {
            Self::Local(path) => {
                let available = if file || depth > 0 {
                    path.is_file()
                } else {
                    path.is_dir()
                };
                return available.then_some(Location::Local(path));
            }
            Self::Provider { uri } => return Some(Location::Provider(uri)),
            Self::Archive {
                format,
                source,
                member,
            } => (format, *source, member),
        };
        if depth >= MAX_ARCHIVE_DEPTH {
            return None;
        }
        let source = source.restore_at(formats, depth + 1, true)?;
        Some(Arc::new(Archive::new(source, formats.by_id(&format)?)).location(member))
    }
}

impl From<&Location> for SavedLocation {
    fn from(location: &Location) -> Self {
        match location {
            Location::Local(path) => Self::Local(path.clone()),
            Location::Archive { archive, member } => Self::Archive {
                format: archive.info().id.into(),
                source: Box::new(Self::from(&archive.source)),
                member: member.clone(),
            },
            Location::Provider(uri) => Self::Provider { uri: uri.clone() },
        }
    }
}

impl From<PathBuf> for Location {
    fn from(path: PathBuf) -> Self {
        Self::Local(path)
    }
}

impl From<&Path> for Location {
    fn from(path: &Path) -> Self {
        Self::Local(path.into())
    }
}

pub(crate) fn display_local_path(path: &Path) -> String {
    #[cfg(windows)]
    return windows_display_path(&path.to_string_lossy());
    #[cfg(not(windows))]
    path.display().to_string()
}

// Keep the two leading separators of a share, and one separator between its parts.
// Device paths and names which require verbatim Win32 semantics must stay verbatim.
#[cfg(any(windows, test))]
pub(crate) fn windows_display_path(value: &str) -> String {
    let path = value.replace('/', r"\");
    let unc_tail = path
        .strip_prefix(r"\\")
        .map(|tail| tail.trim_start_matches('\\'));
    let (prefix, rest) = if let Some(tail) = unc_tail.and_then(|tail| tail.strip_prefix(r"?\")) {
        let drive = tail.as_bytes();
        let unc = tail
            .get(..4)
            .is_some_and(|s| s.eq_ignore_ascii_case(r"UNC\"));
        if !unc && !(drive.len() >= 3 && drive[0].is_ascii_alphabetic() && &drive[1..3] == br":\") {
            return value.to_owned();
        }
        let parts = if unc { &tail[4..] } else { &tail[3..] };
        if parts
            .split('\\')
            .filter(|part| !part.is_empty())
            .any(|part| !valid_windows_component(part))
        {
            return value.to_owned();
        }
        if unc { (r"\\", parts) } else { ("", tail) }
    } else if let Some(tail) = unc_tail {
        if tail.starts_with(r".\") {
            return value.to_owned();
        }
        (r"\\", tail)
    } else {
        ("", path.as_str())
    };
    let mut result = String::from(prefix);
    for c in rest.chars() {
        if c != '\\' || !result.ends_with('\\') {
            result.push(c);
        }
    }
    result
}

impl Location {
    // An archive root occupies the same place in its parent listing as the container file.
    pub fn matches_listing_entry(&self, entry: &Self) -> bool {
        let Self::Archive { archive, member } = self else {
            return self == entry;
        };
        if !member.as_os_str().is_empty() {
            return self == entry;
        }
        // Mounting canonicalizes local paths, while the listing may use a symlink.
        archive.source == *entry
            || matches!((entry.local(),archive.source.local()),(Some(path),Some(source)) if path.canonicalize().ok().as_deref()==Some(source))
    }

    pub fn archive_source(&self) -> Option<&Location> {
        match self {
            Self::Archive { archive, .. } => Some(&archive.source),
            _ => None,
        }
    }
    pub fn editable(&self) -> bool {
        match self {
            Self::Local(_) => true,
            Self::Archive { archive, .. } => archive.writable(),
            Self::Provider(_) => false,
        }
    }

    pub(crate) fn is_within(&self, ancestor: &Self) -> bool {
        match (self, ancestor) {
            (Self::Local(path), Self::Local(parent)) => path.starts_with(parent),
            (
                Self::Archive { archive, member },
                Self::Archive {
                    archive: parent,
                    member: prefix,
                },
            ) if archive == parent => member.starts_with(prefix),
            (Self::Archive { archive, .. }, _) => archive.source.is_within(ancestor),
            _ => self == ancestor,
        }
    }

    pub fn archive_root(&self) -> Option<Self> {
        match self {
            Self::Archive { archive, .. } => Some(archive.location(PathBuf::new())),
            _ => None,
        }
    }

    pub fn archive_member(&self) -> Option<&Path> {
        match self {
            Self::Archive { member, .. } => Some(member),
            _ => None,
        }
    }

    pub fn resolve_archive_member(&self, path: &str) -> Option<Self> {
        let Self::Archive { archive, .. } = self else {
            return None;
        };
        if path.is_empty() {
            return Some(archive.location(PathBuf::new()));
        }
        path.split('/')
            .all(valid_component)
            .then(|| archive.location(path.into()))
    }

    pub fn archive_metadata(&self, filesystems: &Filesystems) -> Result<Option<Member>> {
        let Self::Archive { archive, member } = self else {
            return Ok(None);
        };
        Ok(archive.index(filesystems)?.get(member).cloned())
    }

    pub fn local(&self) -> Option<&Path> {
        match self {
            Self::Local(path) => Some(path),
            _ => None,
        }
    }

    /// The local file whose download marker applies to data read from this
    /// location, or `None` when the data comes from a remote filesystem.
    pub fn host_path(&self) -> Option<&Path> {
        match self {
            Self::Local(path) => Some(path),
            Self::Archive { archive, .. } => archive.source.host_path(),
            Self::Provider(_) => None,
        }
    }

    pub fn name_path(&self) -> &Path {
        match self {
            Self::Archive { archive, member } => {
                if member.as_os_str().is_empty() {
                    archive.source.name_path()
                } else {
                    member
                }
            }
            Self::Provider(path) => Path::new(path.name().unwrap_or_default()),
            Self::Local(path) => path,
        }
    }

    pub fn file_name(&self) -> Option<&OsStr> {
        match self {
            Self::Provider(path) => path.name().map(OsStr::new),
            _ => self.name_path().file_name(),
        }
    }

    pub fn label(&self) -> String {
        self.file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| {
                if let Self::Local(path) = self {
                    return if path.has_root() {
                        display_local_path(path)
                    } else {
                        std::path::MAIN_SEPARATOR.to_string()
                    };
                }
                if matches!(self, Self::Provider(_)) {
                    self.display()
                } else {
                    "/".into()
                }
            })
    }

    pub fn extension(&self) -> Option<&OsStr> {
        self.name_path().extension()
    }

    pub fn parent(&self) -> Option<Self> {
        match self {
            Self::Archive { archive, member } if !member.as_os_str().is_empty() => {
                Some(archive.location(member.parent()?.into()))
            }
            Self::Archive { archive, .. } => archive.source.parent(),
            Self::Provider(path) => Some(Self::Provider(path.parent()?)),
            Self::Local(path) => Some(path.parent()?.into()),
        }
    }

    pub(crate) fn input_path(&self) -> String {
        match self {
            Self::Local(path) => display_local_path(path),
            Self::Archive { archive, member } => {
                format!("{}!/{}", archive.source.input_path(), member.display())
            }
            Self::Provider(path) => path.to_string(),
        }
    }

    pub fn display(&self) -> String {
        match self {
            Self::Local(path) => path.display().to_string(),
            Self::Archive { archive, member } => {
                format!("{}!/{}", archive.source.display(), member.display())
            }
            Self::Provider(path) => path.to_string(),
        }
    }

    pub fn read_preview(&self, filesystems: &Filesystems) -> Result<Vec<u8>> {
        self.read_limited(filesystems, PREVIEW_LIMIT, &CancelToken::new())
    }

    pub fn read_limited(
        &self,
        filesystems: &Filesystems,
        limit: u64,
        cancel: &CancelToken,
    ) -> Result<Vec<u8>> {
        ensure!(!cancel.is_cancelled(), "File read cancelled");
        match self {
            Self::Local(path) => {
                let file = File::open(path)?;
                let size = file.metadata()?.len();
                ensure!(
                    size <= limit,
                    "File exceeds the {} MiB preview limit",
                    limit / (1024 * 1024)
                );
                read_exact_bytes(file, size, cancel)
            }
            Self::Archive { archive, member } => {
                archive.read_member(member, &filesystems.archive_operation(), limit, cancel)
            }
            Self::Provider(path) => filesystems.read_file(path, limit as usize, cancel),
        }
    }

    pub fn open_seekable(
        &self,
        filesystems: &Filesystems,
        cancel: &CancelToken,
    ) -> Result<VirtualFile> {
        ensure!(!cancel.is_cancelled(), "File read cancelled");
        match self {
            Self::Local(path) => VirtualFile::local(path),
            Self::Archive { archive, member } => archive.open_member(
                member,
                &filesystems.archive_operation(),
                cancel,
                SEEKABLE_LIMIT,
            ),
            Self::Provider(path) => {
                if filesystems.is_remote(path) {
                    let file = filesystems.open_remote(path, cancel)?;
                    // Archive readers issue many small and repeated reads.
                    // Cache aligned blocks so each remote range is fetched once.
                    Ok(VirtualFile::streaming(
                        BufferedRemoteReader::new(file.reader, file.size),
                        file.size,
                    ))
                } else {
                    Ok(VirtualFile::memory(filesystems.read_file(
                        path,
                        SEEKABLE_LIMIT as usize,
                        cancel,
                    )?))
                }
            }
        }
    }

    fn archive_depth(&self) -> usize {
        match self {
            Self::Archive { archive, .. } => archive.depth,
            _ => 0,
        }
    }

    pub fn save_archive_member(
        &self,
        expected: crate::document::ContentHash,
        text: &str,
        filesystems: &Filesystems,
    ) -> Result<()> {
        let Self::Archive { archive, member } = self else {
            bail!("Expected an archive file entry");
        };
        let filesystems = &filesystems.archive_operation();
        let _guard = ARCHIVE_WRITE_LOCK.lock().unwrap();
        let stamp = archive.stamp()?;
        ensure!(
            text.len() as u64 <= PREVIEW_LIMIT,
            "Archive text entries are limited to 16 MiB"
        );
        let current = crate::document::ContentHash::new(&self.read_preview(filesystems)?);
        if current != expected {
            return Err(crate::document::ExternalChange(Some(current)).into());
        }

        let input = input_bytes(member.clone(), text.as_bytes());
        archive.rewrite(
            Changes {
                remove: &[],
                write: &[input],
            },
            &stamp,
            filesystems,
            &CancelToken::new(),
        )?;
        Ok(())
    }
}

fn input_bytes(path: PathBuf, bytes: &[u8]) -> Input<'_> {
    Input {
        path,
        size: bytes.len() as u64,
        modified: None,
        unix_mode: None,
        contents: Some(Box::new(move |read| read(&mut io::Cursor::new(bytes)))),
    }
}

pub(crate) struct CancellableOutput<'a> {
    pub output: &'a mut dyn WriteSeek,
    pub cancel: &'a CancelToken,
}

impl Write for CancellableOutput<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.cancel.is_cancelled() {
            return Err(io::Error::other("Archive operation cancelled"));
        }
        self.output.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.output.flush()
    }
}

impl Seek for CancellableOutput<'_> {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.output.seek(position)
    }
}

#[derive(Default)]
struct NestedArchiveOutput(io::Cursor<Vec<u8>>);

impl Write for NestedArchiveOutput {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if (bytes.len() as u64).saturating_add(self.0.position()) > SEEKABLE_LIMIT {
            return Err(io::Error::other(
                "The updated nested archive exceeds the 64 MiB memory limit",
            ));
        }
        self.0.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Seek for NestedArchiveOutput {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        self.0.seek(from)
    }
}

fn read_exact_bytes(reader: impl Read, size: u64, cancel: &CancelToken) -> Result<Vec<u8>> {
    let mut reader = reader.take(size + 1);
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(usize::try_from(size)?)?;
    let mut buffer = [0; 64 * 1024];
    loop {
        ensure!(!cancel.is_cancelled(), "File read cancelled");
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        ensure!(
            bytes.len() as u64 + count as u64 <= size,
            "File exceeds its declared size"
        );
        bytes.extend_from_slice(&buffer[..count]);
    }
    ensure!(
        bytes.len() as u64 == size,
        "File size does not match its contents"
    );
    Ok(bytes)
}

#[derive(Debug)]
pub struct Archive {
    source: Location,
    format: &'static dyn ArchiveFormat,
    depth: usize,
    cache: Mutex<Option<CachedArchive>>,
}

#[derive(Debug)]
struct CachedArchive {
    generation: u64,
    revision: Option<ArchiveRevision>,
    remote_source: bool,
    mounted: Weak<MountedArchive>,
}

/// Remote reads are protocol round trips. Keep one aligned block so archive
/// readers can move around the same region without refetching it.
struct BufferedRemoteReader<R> {
    inner: R,
    length: u64,
    position: u64,
    block_start: u64,
    block: Vec<u8>,
    eof: bool,
}

impl<R: Read + Seek> BufferedRemoteReader<R> {
    fn new(inner: R, length: u64) -> Self {
        Self {
            inner,
            length,
            position: 0,
            block_start: 0,
            block: Vec::new(),
            eof: false,
        }
    }

    fn fill(&mut self, start: u64) -> io::Result<()> {
        let length = (self.length - start).min(REMOTE_READ_BLOCK) as usize;
        if start != self.block_start + self.block.len() as u64 {
            self.inner.seek(SeekFrom::Start(start))?;
        }
        let mut block = vec![0; length];
        let mut filled = 0;
        while filled < length {
            match self.inner.read(&mut block[filled..]) {
                Ok(0) => break,
                Ok(count) => filled += count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        block.truncate(filled);
        self.eof = filled == 0;
        self.block_start = start;
        self.block = block;
        Ok(())
    }
}

impl<R: Read + Seek> Read for BufferedRemoteReader<R> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        if bytes.is_empty() || self.position >= self.length || self.eof {
            return Ok(0);
        }
        let start = self.position / REMOTE_READ_BLOCK * REMOTE_READ_BLOCK;
        if self.block_start != start || self.block.is_empty() {
            self.fill(start)?;
        }
        if self.eof {
            return Ok(0);
        }
        let offset = (self.position - self.block_start) as usize;
        let available = self.block.get(offset..).unwrap_or_default();
        let count = bytes
            .len()
            .min(available.len())
            .min((self.length - self.position) as usize);
        bytes[..count].copy_from_slice(&available[..count]);
        self.position += count as u64;
        Ok(count)
    }
}

impl<R: Read + Seek> Seek for BufferedRemoteReader<R> {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        self.position = match from {
            SeekFrom::Start(offset) => Some(offset),
            SeekFrom::Current(offset) => self.position.checked_add_signed(offset),
            SeekFrom::End(offset) => self.length.checked_add_signed(offset),
        }
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid file offset"))?;
        self.eof = false;
        Ok(self.position)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ArchiveRevision {
    length: u64,
    modified: Option<SystemTime>,
    created: Option<SystemTime>,
    #[cfg(unix)]
    identity: (u64, u64),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SourceStamp {
    revision: ArchiveRevision,
    identity: same_file::Handle,
}

impl SourceStamp {
    pub(crate) fn from_path(path: &Path) -> Result<Self> {
        Self::from_file(&File::open(path)?)
    }

    pub(crate) fn from_file(file: &File) -> Result<Self> {
        Ok(Self {
            revision: file.metadata()?.into(),
            identity: same_file::Handle::from_file(file.try_clone()?)?,
        })
    }

    pub(crate) fn same_file(&self, other: &Self) -> bool {
        self.identity == other.identity
    }

    pub(crate) fn check(&self, path: &Path) -> Result<()> {
        ensure!(
            *self == Self::from_path(path)?,
            "Source changed during the operation: {}",
            path.display()
        );
        Ok(())
    }
}

impl From<fs::Metadata> for ArchiveRevision {
    fn from(metadata: fs::Metadata) -> Self {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Self {
            length: metadata.len(),
            modified: metadata.modified().ok(),
            created: metadata.created().ok(),
            #[cfg(unix)]
            identity: (metadata.dev(), metadata.ino()),
        }
    }
}

#[derive(Debug)]
pub(crate) struct MountedArchive {
    reader: Box<dyn ArchiveReader>,
    index: Mutex<Option<Arc<Index>>>,
    memory_usage: u64,
    key: ArchiveKey,
    source_protected: bool,
}

// Directory history keeps locations alive. Limit how much of their decompressed
// data and how many open archive handles can remain cached after navigation.
fn retain_mount(mount: &Arc<MountedArchive>) {
    static RECENT: Mutex<VecDeque<Arc<MountedArchive>>> = Mutex::new(VecDeque::new());
    let mut recent = RECENT.lock().unwrap();
    recent.retain(|previous| !Arc::ptr_eq(previous, mount));
    recent.push_back(mount.clone());
    let mut bytes: u64 = recent.iter().map(|item| item.memory_usage).sum();
    while recent.len() > 16 || bytes > 2 * SEEKABLE_LIMIT {
        bytes -= recent.pop_front().unwrap().memory_usage;
    }
}

#[derive(Debug, Clone)]
pub struct Member {
    pub name: String,
    pub directory: bool,
    pub symlink: bool,
    encrypted: bool,
    pub size: u64,
    pub modified: f64,
}

pub(crate) type Index = BTreeMap<PathBuf, Member>;

impl PartialEq for Archive {
    fn eq(&self, other: &Self) -> bool {
        self.info().id == other.info().id && self.source == other.source
    }
}
impl Eq for Archive {}
impl Hash for Archive {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.info().id.hash(state);
        self.source.hash(state);
    }
}

impl Archive {
    fn new(source: Location, format: &'static dyn ArchiveFormat) -> Self {
        Self {
            depth: source.archive_depth() + 1,
            source,
            format,
            cache: Mutex::new(None),
        }
    }

    pub fn info(&self) -> &'static FormatInfo {
        self.format.info()
    }

    pub fn mount_location(
        source: Location,
        format: &'static dyn ArchiveFormat,
    ) -> Result<Location> {
        ensure!(
            source.archive_depth() < MAX_ARCHIVE_DEPTH,
            "Archive nesting is limited to {MAX_ARCHIVE_DEPTH} layers"
        );
        let source = match source {
            Location::Local(path) => Location::Local(path.canonicalize().unwrap_or(path)),
            source => source,
        };
        Ok(Arc::new(Self::new(source, format)).location(PathBuf::new()))
    }

    pub(crate) fn location(self: &Arc<Self>, member: PathBuf) -> Location {
        Location::Archive {
            archive: self.clone(),
            member,
        }
    }

    pub(crate) fn mounted(
        &self,
        filesystems: &Filesystems,
        cancel: &CancelToken,
    ) -> Result<Arc<MountedArchive>> {
        ensure!(
            self.depth <= MAX_ARCHIVE_DEPTH,
            "Archive nesting is limited to {MAX_ARCHIVE_DEPTH} layers"
        );
        let revision = self
            .source
            .host_path()
            .map(fs::metadata)
            .transpose()?
            .map(ArchiveRevision::from);
        let generation = crate::archive_registry::generation();
        let mut cache = self.cache.lock().unwrap();
        if let Some(cached) = &*cache
            && cached.generation == generation
            && if cached.remote_source {
                true
            } else {
                revision
                    .as_ref()
                    .is_some_and(|revision| cached.revision.as_ref() == Some(revision))
            }
            && let Some(mounted) = cached.mounted.upgrade()
        {
            retain_mount(&mounted);
            return Ok(mounted);
        }
        *cache = None;
        let remote_source = matches!(
            &self.source,
            Location::Provider(path) if filesystems.is_remote(path)
        );
        let source = match &self.source {
            Location::Provider(path) if remote_source => {
                match crate::remote_cache::open(
                    filesystems,
                    path,
                    filesystems.remote_archive_cache_limit(),
                    cancel,
                ) {
                    Ok(Some(source)) => source,
                    Ok(None) => self.source.open_seekable(filesystems, cancel)?,
                    Err(error) => {
                        if cancel.is_cancelled() {
                            return Err(error);
                        }
                        self.source.open_seekable(filesystems, cancel)?
                    }
                }
            }
            _ => self.source.open_seekable(filesystems, cancel)?,
        };
        let memory_usage = source.memory_usage();
        let key = ArchiveKey {
            source: self.source.clone(),
            format: self.info().id,
        };
        let access = filesystems.password_access(&key, cancel);
        let encrypted_source = source.is_protected();
        let reader = self.format.open(source, &access).map_err(|error| {
            if error.is::<UnlockCancelled>() || error.is::<UnlockRequired>() {
                error
            } else {
                error.context(format!("Open archive {}", self.source.display()))
            }
        })?;
        let source_protected = encrypted_source || access.requested.get();
        let mounted = Arc::new(MountedArchive {
            reader,
            index: Mutex::new(None),
            memory_usage,
            key,
            source_protected,
        });
        if !source_protected && (revision.is_some() || remote_source) {
            *cache = Some(CachedArchive {
                generation,
                revision,
                remote_source,
                mounted: Arc::downgrade(&mounted),
            });
            retain_mount(&mounted);
        }
        Ok(mounted)
    }

    pub(crate) fn index(&self, filesystems: &Filesystems) -> Result<Arc<Index>> {
        self.mounted(filesystems, &CancelToken::new())?.index()
    }

    pub(crate) fn writable(&self) -> bool {
        self.info().writable && self.source.editable()
    }

    pub(crate) fn stamp(&self) -> Result<SourceStamp> {
        SourceStamp::from_path(
            self.source
                .host_path()
                .context("The archive has no local source")?,
        )
    }

    /// The caller holds ARCHIVE_WRITE_LOCK across validation and publication.
    pub(crate) fn rewrite(
        &self,
        changes: Changes<'_>,
        stamp: &SourceStamp,
        filesystems: &Filesystems,
        cancel: &CancelToken,
    ) -> Result<SourceStamp> {
        ensure!(self.writable(), "This archive is read-only");
        let outer = self
            .source
            .host_path()
            .context("The archive has no writable local source")?;
        stamp.check(outer)?;
        let permissions = fs::metadata(outer)?.permissions();
        ensure!(!permissions.readonly(), "The archive file is read-only");
        let snapshot = self.mounted(filesystems, cancel)?;
        let passwords = filesystems.password_access(&snapshot.key, cancel);
        let rewrite = |output: &mut dyn WriteSeek| {
            snapshot.reader.rewrite(
                changes,
                &passwords,
                &mut CancellableOutput { output, cancel },
            )
        };
        match &self.source {
            Location::Local(_) => {
                let original = File::open(outer)?;
                dotdir_core::replacement::replace_existing(
                    outer,
                    &original,
                    |out| rewrite(out),
                    |out| {
                        let written = SourceStamp::from_file(out)?;
                        stamp.check(outer)?;
                        ensure!(!cancel.is_cancelled(), "Archive operation cancelled");
                        Ok(written)
                    },
                )
            }
            Location::Archive { archive, member } => {
                let mut output = NestedArchiveOutput::default();
                rewrite(&mut output)?;
                let bytes = output.0.into_inner();
                let input = input_bytes(member.clone(), &bytes);
                archive.rewrite(
                    Changes {
                        remove: &[],
                        write: &[input],
                    },
                    stamp,
                    filesystems,
                    cancel,
                )
            }
            Location::Provider(_) => bail!("This archive is read-only"),
        }
    }

    pub fn list(
        self: &Arc<Self>,
        dir: &Path,
        filesystems: &Filesystems,
    ) -> Result<Vec<(Location, Member)>> {
        self.list_cancellable(dir, filesystems, &CancelToken::new())
    }

    pub fn list_cancellable(
        self: &Arc<Self>,
        dir: &Path,
        filesystems: &Filesystems,
        cancel: &CancelToken,
    ) -> Result<Vec<(Location, Member)>> {
        let entries = self.mounted(filesystems, cancel)?.index()?;
        if !dir.as_os_str().is_empty() {
            ensure!(
                entries.get(dir).is_some_and(|entry| entry.directory),
                "Archive folder is missing"
            );
        }
        Ok(entries
            .range(dir.to_path_buf()..)
            .take_while(|(path, _)| path.starts_with(dir))
            .filter(|(path, _)| path.parent() == Some(dir))
            .map(|(path, member)| (self.location(path.clone()), member.clone()))
            .collect())
    }

    fn read_member(
        &self,
        path: &Path,
        filesystems: &Filesystems,
        limit: u64,
        cancel: &CancelToken,
    ) -> Result<Vec<u8>> {
        self.mounted(filesystems, cancel)?
            .read_member(path, limit, filesystems, cancel)
    }

    fn open_member(
        &self,
        path: &Path,
        filesystems: &Filesystems,
        cancel: &CancelToken,
        limit: u64,
    ) -> Result<VirtualFile> {
        let mounted = self.mounted(filesystems, cancel)?;
        let (size, encrypted) = mounted.regular_entry(path)?;
        if let Some(file) = mounted.reader.seekable_member(path)? {
            ensure!(
                file.len() == size,
                "Archive entry size does not match its contents"
            );
            return Ok(if encrypted || mounted.source_protected {
                file.mark_protected()
            } else {
                file
            });
        }
        ensure!(
            size <= limit,
            "Compressed or encrypted archive entries over {} MiB cannot be opened in memory",
            limit / (1024 * 1024)
        );
        let file = VirtualFile::memory(mounted.read_member(path, limit, filesystems, cancel)?);
        Ok(if encrypted || mounted.source_protected {
            file.mark_protected()
        } else {
            file
        })
    }

    pub fn extract(
        &self,
        members: Vec<PathBuf>,
        destination: &Path,
        moving: bool,
        mut policy: ConflictPolicy,
        ctx: &crate::archive_ops::TransferContext<'_>,
    ) -> Result<Vec<PathBuf>> {
        let (filesystems, cancel, emit, conflict) =
            (ctx.filesystems, ctx.cancel, ctx.emit, ctx.conflict);
        let mounted = self.mounted(filesystems, cancel)?;
        let entries = mounted.index()?;
        let base = destination.canonicalize()?;
        let archive_path = self
            .source
            .host_path()
            .map(Path::canonicalize)
            .transpose()?;
        let mut jobs = BTreeMap::new();
        let mut completed = members.iter().cloned().collect::<BTreeSet<_>>();
        let mut published = Vec::new();
        for member in members.iter().collect::<BTreeSet<_>>() {
            ensure!(
                entries.contains_key(member),
                "Archive entry is missing: {}",
                member.display()
            );
            let parent = member
                .parent()
                .context("Select an archive entry to extract")?;
            for (path, entry) in entries
                .range(member.clone()..)
                .take_while(|(path, _)| path.starts_with(member))
            {
                let relative = match ctx.root_name {
                    Some(name) if path == member => PathBuf::from(name),
                    Some(name) => Path::new(name).join(path.strip_prefix(member)?),
                    None => path.strip_prefix(parent)?.to_owned(),
                };
                ensure!(
                    !entry.symlink,
                    "Archive contains a symbolic link: {}",
                    path.display()
                );
                if let Some(previous) = jobs.insert(relative, (path, entry)) {
                    ensure!(
                        previous.0 == path,
                        "Selected archive entries have the same extraction path"
                    );
                }
            }
        }
        let mut progress = CopyProgress {
            bytes_copied: 0,
            bytes_total: jobs
                .values()
                .fold(0u64, |total, (_, entry)| total.saturating_add(entry.size)),
            files_done: 0,
            files_total: jobs.len().min(u32::MAX as usize) as u32,
            current_file: String::new(),
        };
        let mut last_progress = Instant::now();
        let mut buffer = vec![0; 128 * 1024];
        let mut moved_targets = BTreeMap::new();
        for (relative, (path, entry)) in jobs {
            if cancel.is_cancelled() {
                break;
            }
            progress.current_file = path.display().to_string();
            let target = base.join(&relative);
            if entry.directory {
                ensure_directory(&base, &relative)?;
                if moving && completed.contains(path) {
                    moved_targets.insert(path.clone(), destination.join(&relative));
                }
            } else {
                let parent = relative.parent().context("Invalid extraction path")?;
                ensure_directory(&base, parent)?;
                let source_label =
                    PathBuf::from(format!("{}!/{}", self.source.display(), path.display()));
                if let Some((target, mode)) = extraction_target(
                    &source_label,
                    target,
                    entry.modified,
                    &mut policy,
                    cancel,
                    conflict,
                )? {
                    ensure!(
                        archive_path.as_ref().is_none_or(|source| target != *source
                            && !same_file::is_same_file(&target, source).unwrap_or(false)),
                        "Extraction would overwrite the source archive"
                    );
                    ensure_directory(&base, parent)?;
                    let mut file = tempfile::NamedTempFile::new_in(base.join(parent))?;
                    if matches!(mode, WriteMode::Append) {
                        ensure!(
                            target.symlink_metadata()?.is_file(),
                            "Extraction destination changed: {}",
                            target.display()
                        );
                        let mut original = File::open(&target)?;
                        loop {
                            if cancel.is_cancelled() {
                                return Ok(Vec::new());
                            }
                            let count = original.read(&mut buffer)?;
                            if count == 0 {
                                break;
                            }
                            file.write_all(&buffer[..count])?;
                        }
                    }
                    mounted.with_member(path, filesystems, cancel, &mut |input| {
                        let mut written = 0u64;
                        loop {
                            if cancel.is_cancelled() {
                                return Ok(());
                            }
                            let count = input.read(&mut buffer)?;
                            if count == 0 {
                                break;
                            }
                            written += count as u64;
                            ensure!(
                                written <= entry.size,
                                "Archive entry exceeds its declared size"
                            );
                            file.write_all(&buffer[..count])?;
                            if last_progress.elapsed().as_millis() >= 50 {
                                let mut snapshot = progress.clone();
                                snapshot.bytes_copied =
                                    snapshot.bytes_copied.saturating_add(written);
                                emit(CopyEvent::Progress(snapshot));
                                last_progress = Instant::now();
                            }
                        }
                        ensure!(
                            written == entry.size,
                            "Archive entry size does not match its contents"
                        );
                        Ok(())
                    })?;
                    if cancel.is_cancelled() {
                        return Ok(Vec::new());
                    }
                    if moving {
                        file.as_file().sync_all()?;
                    }
                    // Extracted files inherit the archive's quarantine / Mark of the Web.
                    if !ctx.remove_quarantine {
                        if matches!(mode, WriteMode::Append) {
                            let _ = dotdir_core::provenance::inherit(&target, file.path());
                        }
                        apply_origin(&self.source, file.path());
                    }
                    let written = if matches!(mode, WriteMode::New) {
                        file.persist_noclobber(&target)?
                    } else {
                        file.persist(&target)?
                    };
                    if moving {
                        if completed.contains(path) {
                            moved_targets.insert(
                                path.clone(),
                                destination.join(target.strip_prefix(&base)?),
                            );
                        }
                        published.push((target, ArchiveRevision::from(written.metadata()?)));
                    }
                } else {
                    completed.retain(|root| !path.starts_with(root));
                }
            }
            progress.bytes_copied = progress.bytes_copied.saturating_add(entry.size);
            progress.files_done = progress.files_done.saturating_add(1);
            if last_progress.elapsed().as_millis() >= 50
                || progress.files_done == progress.files_total
            {
                emit(CopyEvent::Progress(progress.clone()));
                last_progress = Instant::now();
            }
        }
        for (path, revision) in published {
            ensure!(
                ArchiveRevision::from(path.symlink_metadata()?) == revision,
                "Extraction destination changed during the move: {}",
                path.display()
            );
        }
        Ok(if cancel.is_cancelled() {
            Vec::new()
        } else {
            if let Some(target) = completed.iter().find_map(|root| moved_targets.remove(root)) {
                (ctx.moved)(target.into());
            }
            completed.into_iter().collect()
        })
    }
}

impl MountedArchive {
    pub(crate) fn with_member(
        &self,
        path: &Path,
        filesystems: &Filesystems,
        cancel: &CancelToken,
        read: &mut dyn FnMut(&mut dyn Read) -> Result<()>,
    ) -> Result<()> {
        self.reader
            .with_member(path, &filesystems.password_access(&self.key, cancel), read)
    }

    pub(crate) fn index(&self) -> Result<Arc<Index>> {
        self.checked_index(None, usize::MAX)
    }

    // Only cache complete indexes. Cancelling a search must never leave a
    // partial directory listing for the next user of this mount.
    pub(crate) fn checked_index(
        &self,
        cancel: Option<&CancelToken>,
        limit: usize,
    ) -> Result<Arc<Index>> {
        let mut cached = self.index.lock().unwrap();
        if let Some(entries) = &*cached {
            ensure!(entries.len() <= limit, "Archive member limit reached");
            return Ok(entries.clone());
        }
        let entries = Arc::new(build_index(&*self.reader, cancel, limit)?);
        *cached = Some(entries.clone());
        Ok(entries)
    }

    fn regular_entry(&self, path: &Path) -> Result<(u64, bool)> {
        let entries = self.index()?;
        let entry = entries.get(path).context("Archive entry is missing")?;
        ensure!(
            !entry.directory && !entry.symlink,
            "Archive entry is not a regular file"
        );
        Ok((entry.size, entry.encrypted))
    }

    fn read_member(
        &self,
        path: &Path,
        limit: u64,
        filesystems: &Filesystems,
        cancel: &CancelToken,
    ) -> Result<Vec<u8>> {
        let (size, _) = self.regular_entry(path)?;
        ensure!(
            size <= limit,
            "Archive previews are limited to {} MiB",
            limit / (1024 * 1024)
        );
        let mut bytes = None;
        self.with_member(path, filesystems, cancel, &mut |input| {
            bytes = Some(read_exact_bytes(input, size, cancel)?);
            Ok(())
        })?;
        bytes.context("Archive extension did not return entry data")
    }
}

fn build_index(
    reader: &dyn ArchiveReader,
    cancel: Option<&CancelToken>,
    limit: usize,
) -> Result<Index> {
    let mut entries = Index::new();
    let mut visited = 0usize;
    reader.visit_entries(&mut |file| {
        visited += 1;
        ensure!(
            visited <= limit && entries.len() < limit,
            "Archive member limit reached"
        );
        ensure!(
            !cancel.is_some_and(CancelToken::is_cancelled),
            "Archive search cancelled"
        );
        let clean = file.path.strip_suffix('/').unwrap_or(&file.path);
        if clean.is_empty() || !clean.split('/').all(valid_component) {
            return Ok(());
        }
        let path = PathBuf::from(clean);
        let is_directory = file.directory;
        let entry = Member {
            name: clean.rsplit('/').next().unwrap_or_default().into(),
            directory: is_directory,
            symlink: file.symlink,
            encrypted: file.encrypted,
            size: if is_directory { 0 } else { file.size },
            modified: file.modified,
        };
        ensure!(
            entries
                .get(&path)
                .is_none_or(|old| old.directory && is_directory),
            "Conflicting archive entries: {}",
            path.display()
        );
        entries.insert(path.clone(), entry);
        for parent in path
            .ancestors()
            .skip(1)
            .filter(|p| !p.as_os_str().is_empty())
        {
            ensure!(
                entries.len() < limit || entries.contains_key(parent),
                "Archive member limit reached"
            );
            let entry = entries.entry(parent.into()).or_insert_with(|| Member {
                name: parent
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                directory: true,
                symlink: false,
                encrypted: false,
                size: 0,
                modified: 0.,
            });
            ensure!(
                entry.directory && !entry.symlink,
                "Conflicting archive entries: {}",
                parent.display()
            );
        }
        Ok(())
    })?;
    Ok(entries)
}

/// Gives a file written from `source` the same download marker as its origin:
/// the local archive's quarantine / Mark of the Web, or a fresh marker when the
/// data came from a remote filesystem. Failures are ignored because marking is
/// best effort on filesystems without extended attributes or streams.
pub(crate) fn apply_origin(source: &Location, target: &Path) {
    let _ = match source.host_path() {
        Some(host) => dotdir_core::provenance::inherit(host, target),
        None => dotdir_core::provenance::mark_downloaded(target, Some(&source.display())),
    };
}

pub(crate) fn valid_component(name: &str) -> bool {
    if name.is_empty() || matches!(name, "." | "..") || name.contains(['\\', ':', '\0']) {
        return false;
    }
    #[cfg(windows)]
    return valid_windows_component(name);
    #[cfg(not(windows))]
    true
}

#[cfg(any(windows, test))]
fn valid_windows_component(name: &str) -> bool {
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    !(name.ends_with([' ', '.'])
        || name.contains(['<', '>', '"', '|', '?', '*', ':'])
        || name.chars().any(char::is_control)
        || matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        || ["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(prefix).is_some_and(|n| {
                matches!(
                    n,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        }))
}

pub(crate) fn ensure_directory(base: &Path, relative: &Path) -> Result<()> {
    let mut path = base.to_path_buf();
    for component in relative.components() {
        path.push(component);
        match fs::create_dir(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                ensure!(
                    path.symlink_metadata()?.file_type().is_dir(),
                    "Extraction destination is not a regular folder: {}",
                    path.display()
                );
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

pub(crate) enum WriteMode {
    New,
    Replace,
    Append,
}

pub(crate) fn extraction_target(
    source: &Path,
    target: PathBuf,
    modified_ms: f64,
    policy: &mut ConflictPolicy,
    cancel: &CancelToken,
    conflict: &dyn Fn(&Path, &Path) -> ConflictResolution,
) -> Result<Option<(PathBuf, WriteMode)>> {
    let metadata = match target.symlink_metadata() {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Some((target, WriteMode::New)));
        }
        Err(error) => return Err(error.into()),
    };
    ensure!(
        metadata.is_file(),
        "Extraction destination is not a regular file: {}",
        target.display()
    );
    let resolution = match policy {
        ConflictPolicy::Ask => conflict(source, &target),
        ConflictPolicy::Overwrite => ConflictResolution::Overwrite,
        ConflictPolicy::Skip => ConflictResolution::Skip,
        ConflictPolicy::Rename => {
            let stem = target.file_stem().unwrap_or_default().to_string_lossy();
            let ext = target
                .extension()
                .map(|ext| format!(".{}", ext.to_string_lossy()))
                .unwrap_or_default();
            let name = (1..)
                .map(|n| format!("{stem} ({n}){ext}"))
                .find(|name| target.with_file_name(name).symlink_metadata().is_err())
                .context("No available extraction filename")?;
            ConflictResolution::Rename(name)
        }
        ConflictPolicy::Append => return Ok(Some((target, WriteMode::Append))),
        ConflictPolicy::Resume => bail!("Resume is available for local copies only"),
        ConflictPolicy::OnlyNewer => {
            let modified = metadata
                .modified()?
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default();
            if modified_ms > modified.as_millis() as f64 {
                ConflictResolution::Overwrite
            } else {
                ConflictResolution::Skip
            }
        }
    };
    Ok(match resolution {
        ConflictResolution::Overwrite => Some((target, WriteMode::Replace)),
        ConflictResolution::OverwriteAll => {
            *policy = ConflictPolicy::Overwrite;
            Some((target, WriteMode::Replace))
        }
        ConflictResolution::Skip => None,
        ConflictResolution::SkipAll => {
            *policy = ConflictPolicy::Skip;
            None
        }
        ConflictResolution::Cancel => {
            cancel.cancel();
            None
        }
        ConflictResolution::Rename(name) => {
            if !valid_component(&name) || name.contains('/') {
                bail!("Invalid extraction filename");
            }
            Some((target.with_file_name(name), WriteMode::New))
        }
    })
}

#[cfg(test)]
mod tests;
