//! A single traversal policy for disk, SFTP mounts and archive members.
use super::*;
use anyhow::{Result, ensure};

use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;

const REMOTE_ENTRIES: usize = 50_000;
const REMOTE_DEPTH: usize = 64;
const REMOTE_FILE: u64 = 4 << 20;
const REMOTE_TOTAL: u64 = 64 << 20;
const FILE_LIMIT: u64 = 64 << 20;
const ARCHIVE_BUDGET: u64 = 512 << 20;
const MEMBER_LIMIT: usize = 250_000;
pub const LIMIT: usize = 10_000;
pub static MODES: std::sync::LazyLock<[&str; 3]> = std::sync::LazyLock::new(|| {
    [
        tr_static!("search-engine-modes-text"),
        tr_static!("search-engine-modes-regular-expression"),
        tr_static!("search-engine-modes-hex-bytes"),
    ]
});
pub static ENCODINGS: std::sync::LazyLock<[&str; 7]> = std::sync::LazyLock::new(|| {
    [
        tr_static!("search-engine-encodings-automatic"),
        "UTF-8",
        "UTF-16LE",
        "UTF-16BE",
        "Windows-1252",
        "Windows-1251",
        tr_static!("search-engine-encodings-try-common-encodings"),
    ]
});

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    pub recursive: bool,
    pub links: bool,
    pub hidden: bool,
    pub ignores: bool,
    pub folders: bool,
    pub archives: bool,
    pub names_case: bool,
    pub text_case: bool,
    pub words: bool,
    pub preserve_case: bool,
    pub first: bool,
    pub count_only: bool,
    pub literal_names: bool,
    pub mode: usize,
    pub encoding: usize,
    pub exclude: String,
    pub histories: [Vec<String>; 3],
}
impl Default for Options {
    fn default() -> Self {
        Self {
            recursive: true,
            links: false,
            hidden: true,
            ignores: true,
            folders: false,
            archives: false,
            names_case: false,
            text_case: false,
            words: false,
            preserve_case: false,
            first: false,
            count_only: false,
            literal_names: false,
            mode: 0,
            encoding: 0,
            exclude: ".git;node_modules;target".into(),
            histories: Default::default(),
        }
    }
}
use crate::file_masks::Masks;
enum Content {
    Names,
    Text(regex::Regex),
    Bytes(regex::bytes::Regex, usize),
}
pub struct Query {
    pub replacement: Option<String>,
    pub roots: Vec<Location>,
    pub label: String,
    options: Options,
    include: Masks,
    exclude: Masks,
    content: Content,
}
impl Query {
    pub fn counting(&self) -> bool {
        self.options.count_only && self.replacement.is_none()
    }
    pub fn names_only(&self) -> bool {
        matches!(self.content, Content::Names)
    }
    pub fn new(roots: Vec<Location>, mask: &str, text: &str, o: Options) -> Result<Self> {
        ensure!(!roots.is_empty(), "Select one or more folders");
        ensure!(
            o.mode < MODES.len() && o.encoding < ENCODINGS.len(),
            "Reset invalid search options"
        );
        let include = Masks::new(mask, o.names_case, o.literal_names).context("File masks")?;
        let exclude = Masks::new(&o.exclude, o.names_case, false).context("Exclude paths")?;
        let content = if text.is_empty() {
            Content::Names
        } else if o.mode == 2 {
            let hex: String = text.chars().filter(|c| !c.is_whitespace()).collect();
            ensure!(
                !hex.is_empty() && hex.len() % 2 == 0 && hex.bytes().all(|b| b.is_ascii_hexdigit()),
                "Hex requires pairs of hexadecimal digits, e.g. 00 FF"
            );
            let pattern = hex
                .as_bytes()
                .chunks_exact(2)
                .map(|p| format!("\\x{}", std::str::from_utf8(p).unwrap()))
                .collect::<String>();
            Content::Bytes(
                regex::bytes::RegexBuilder::new(&pattern)
                    .unicode(false)
                    .build()?,
                hex.len() / 2,
            )
        } else {
            let mut pattern = if o.mode == 1 {
                text.into()
            } else {
                regex::escape(text)
            };
            if o.words {
                pattern = format!(r"\b(?:{pattern})\b")
            }
            Content::Text(
                regex::RegexBuilder::new(&pattern)
                    .multi_line(true)
                    .crlf(true)
                    .case_insensitive(!o.text_case)
                    .build()
                    .context("Containing text")?,
            )
        };
        let label = if text.is_empty() {
            if mask.is_empty() { "*" } else { mask }
        } else {
            text
        }
        .to_owned();
        Ok(Self {
            roots,
            replacement: None,
            label,
            options: o,
            include,
            exclude,
            content,
        })
    }
    fn allowed(&self, path: &Path) -> bool {
        !(self.options.hidden
            && path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('.')))
            && !self.exclude.matches(path)
    }
}
// Count mode keeps one reference per matching entry for Temporary Panel.
struct Matches<'a> {
    path: &'a Location,
    folder: bool,
    counted: usize,
    hits: Vec<Hit>,
}
pub struct Batch {
    pub total: usize,
    pub paths: Vec<(Location, bool)>,
    pub groups: Vec<Group>,
    pub summary: String,
    pub errors: Vec<String>,
    pub done: bool,
}
struct Worker<'a> {
    q: &'a Query,
    fs: Filesystems,
    open: HashMap<Location, Rope>,
    cancel: CancelToken,
    send: async_channel::Sender<Batch>,
    groups: RefCell<Vec<Group>>,
    paths: RefCell<Vec<(Location, bool)>>,
    errors: Vec<String>,
    skipped: usize,
    count: Cell<usize>,
    visited: usize,
    members: usize,
    replacement_budget: Cell<usize>,
    remote_entries: usize,
    remote_reserved: u64,
    remote_bytes: u64,
    started: Instant,
    budget: u64,
    seen: HashSet<Location>,
    last: Cell<Instant>,
}
pub fn run(
    q: &Query,
    fs: Filesystems,
    open: HashMap<Location, Rope>,
    cancel: CancelToken,
    send: async_channel::Sender<Batch>,
) {
    let mut w = Worker {
        q,
        fs: fs.archive_search(),
        open,
        cancel,
        send,
        groups: Default::default(),
        paths: Default::default(),
        errors: vec![],
        skipped: 0,
        count: Cell::new(0),
        visited: 0,
        members: 0,
        replacement_budget: Cell::new(64 << 20),
        remote_entries: 0,
        remote_reserved: 0,
        remote_bytes: 0,
        started: Instant::now(),
        budget: ARCHIVE_BUDGET,
        seen: HashSet::new(),
        last: Cell::new(Instant::now()),
    };
    for root in &q.roots {
        if w.stop() {
            break;
        }
        let result = match root {
            Location::Local(path) => w.disk(path),
            Location::Archive { .. } => w.archive(root, Path::new("")),
            Location::Provider(p) if p.scheme() == "sftp" && p.mount_root().is_some() => w.sftp(p),
            _ => Err(anyhow::anyhow!(tr_static!("search-unsupported-root"))),
        };
        if let Err(e) = result {
            w.skip(format!("{} · {e:#}", root.input_path()))
        }
    }
    w.publish(true);
}
impl Worker<'_> {
    fn at_limit(&self) -> bool {
        !self.q.counting() && self.count.get() >= LIMIT
    }
    fn tally(&self, found: &mut Matches) {
        if found.counted == 0 {
            self.paths
                .borrow_mut()
                .push((found.path.clone(), found.folder));
        }
        found.counted += 1;
        self.count.set(self.count.get() + 1);
        // Also report progress while scanning a single large file.
        if self.count.get() == 1 {
            self.publish(false);
        } else if found.counted % 1024 == 0 {
            self.flush_if_due();
        }
    }
    fn stop(&self) -> bool {
        self.at_limit() || self.cancel.is_cancelled() || self.send.is_closed()
    }
    fn skip(&mut self, reason: String) {
        self.skipped += 1;
        if self.errors.len() < 50 {
            self.errors.push(reason)
        }
    }
    fn flush_if_due(&self) {
        if self.groups.borrow().len() >= 100
            || self.paths.borrow().len() >= 512
            || self.last.get().elapsed() >= Duration::from_millis(100)
        {
            self.publish(false);
        }
    }
    fn publish(&self, done: bool) {
        let state = if self.cancel.is_cancelled() {
            tr_static!("search-engine-publish-stopped")
        } else if self.at_limit() {
            tr_static!("search-engine-publish-first-10-000-matches")
        } else if done {
            tr_static!("search-engine-publish-complete")
        } else {
            tr_static!("search-engine-publish-searching")
        };
        let summary = crate::tr!(
            "search-engine-publish-checked-skipped",
            state = state.to_string(),
            checked = self.visited,
            skipped = self.skipped
        );
        let summary = if self
            .q
            .roots
            .iter()
            .any(|r| matches!(r, Location::Provider(p) if p.scheme()=="sftp"))
        {
            crate::tr!(
                "search-remote-progress",
                status = summary,
                bytes = self.remote_bytes,
                elapsed = self.started.elapsed().as_millis() as u64
            )
        } else {
            summary
        };
        let _ = self.send.send_blocking(Batch {
            groups: self.groups.take(),
            total: self.count.get(),
            paths: self.paths.take(),
            summary,
            errors: self.errors.clone(),
            done,
        });
        self.last.set(Instant::now());
    }
    // Each listing is relative to one selected mount. The SFTP worker uses
    // lstat, rejects non-regular reads and validates canonical parents.
    fn sftp(&mut self, root: &ProviderPath) -> Result<()> {
        let mut pending = vec![(root.clone(), PathBuf::new(), 0)];
        while let Some((dir, prefix, depth)) = pending.pop() {
            if self.stop() {
                break;
            }
            let entries = match self.fs.read_directory_cancellable(&dir, &self.cancel) {
                Ok(entries) => entries,
                Err(e) => {
                    self.skip(format!("{dir} · {e:#}"));
                    continue;
                }
            };
            for entry in entries {
                if self.stop() {
                    return Ok(());
                }
                ensure!(
                    self.remote_entries < REMOTE_ENTRIES,
                    tr_static!("search-remote-limit")
                );
                self.remote_entries += 1;
                let rel = prefix.join(&entry.name);
                if !self.q.allowed(&rel) {
                    continue;
                }
                let child = dir.checked_child(&entry.name)?;
                if entry.directory && self.q.options.recursive {
                    if depth + 1 < REMOTE_DEPTH {
                        pending.push((child.clone(), rel.clone(), depth + 1));
                    } else {
                        self.skip(tr_static!("search-remote-limit").into());
                    }
                }
                self.item(Location::Provider(child), &rel, entry.directory, entry.size);
            }
        }
        Ok(())
    }
    fn disk(&mut self, root: &Path) -> Result<()> {
        ensure!(root.is_dir(), "Folder unavailable");
        let o = &self.q.options;
        let excludes = Masks::new(&o.exclude, o.names_case, false)?;
        let base = root.to_owned();
        let walk = ignore::WalkBuilder::new(root)
            .standard_filters(o.ignores)
            .hidden(o.hidden)
            .require_git(false)
            .follow_links(o.links)
            .max_depth((!o.recursive).then_some(1))
            .filter_entry(move |e| {
                e.depth() == 0
                    || !excludes.matches(e.path().strip_prefix(&base).unwrap_or(e.path()))
            })
            .build();
        for entry in walk {
            if self.stop() {
                break;
            }
            let e = match entry {
                Ok(e) => e,
                Err(e) => {
                    self.skip(e.to_string());
                    continue;
                }
            };
            if e.depth() == 0 {
                continue;
            }
            let Some(t) = e.file_type() else { continue };
            if !t.is_file() && !t.is_dir() {
                continue;
            }
            let rel = e.path().strip_prefix(root)?;
            self.item(Location::Local(e.path().into()), rel, t.is_dir(), 0);
        }
        Ok(())
    }
    fn archive(&mut self, root: &Location, prefix: &Path) -> Result<()> {
        let Location::Archive { archive, member } = root else {
            unreachable!()
        };
        let mount = archive.mounted(&self.fs, &self.cancel)?;
        let index = mount.checked_index(Some(&self.cancel), MEMBER_LIMIT)?;
        ensure!(
            member.as_os_str().is_empty() || index.get(member).is_some_and(|m| m.directory),
            "Archive folder unavailable"
        );
        let mut prune: Option<PathBuf> = None;
        for (path, m) in index
            .range(member.clone()..)
            .take_while(|(p, _)| p.starts_with(member))
        {
            if self.stop() {
                break;
            }
            self.members += 1;
            ensure!(self.members <= MEMBER_LIMIT, "Archive member limit reached");
            if path == member || prune.as_ref().is_some_and(|dir| path.starts_with(dir)) {
                continue;
            }
            let inner = path.strip_prefix(member)?;
            if !self.q.options.recursive && inner.components().count() > 1 {
                continue;
            }
            let rel = prefix.join(inner);
            if m.symlink || !self.q.allowed(&rel) {
                if m.directory {
                    prune = Some(path.clone())
                }
                continue;
            }
            self.item(archive.location(path.clone()), &rel, m.directory, m.size);
        }
        Ok(())
    }
    fn item(&mut self, path: Location, rel: &Path, folder: bool, size: u64) {
        self.visited += 1;
        self.flush_if_due();
        let names = matches!(self.q.content, Content::Names);
        let candidate = (!folder || (names && self.q.options.folders))
            && (self.q.include.is_empty() || self.q.include.matches(rel));
        let descend = !folder && self.q.options.archives && !matches!(path, Location::Provider(_));
        if !candidate && !descend {
            return;
        }
        let key = match &path {
            Location::Local(p) => Location::Local(p.canonicalize().unwrap_or_else(|_| p.clone())),
            _ => path.clone(),
        };
        if (self.q.roots.len() > 1 || self.q.options.links) && !self.seen.insert(key.clone()) {
            return;
        }
        let mut format = descend
            .then(|| ARCHIVE_FORMATS.for_path(path.name_path()))
            .flatten();
        if descend && format.is_none() {
            format = path.local().and_then(crate::detection::local_archive)
        }
        let probe = descend && format.is_none() && path.archive_source().is_some();
        let live = matches!(self.q.content, Content::Text(_))
            .then(|| self.open.get(&key))
            .flatten();
        let mut found = Matches {
            path: &path,
            folder,
            counted: 0,
            hits: vec![],
        };
        let limit = if self.q.options.first {
            1
        } else {
            LIMIT.saturating_sub(self.count.get())
        };
        if candidate && names && self.q.counting() {
            self.tally(&mut found);
        } else if candidate && names {
            found.hits.push(Hit {
                replacement: None,
                position: Default::default(),
                line: path.input_path(),
                highlight: 0..0,
                target: Target::Name(folder),
            })
        }
        let read = candidate && !names && live.is_none();
        if candidate && let Some(text) = live {
            if let Err(e) = self.text(&text.to_string(), limit, &mut found) {
                self.skip(format!("{} · {e}", path.input_path()))
            }
        }
        if read || probe {
            let required = if read { size } else { size.min(32774) };
            let result = if let Location::Provider(p) = &path {
                self.remote_candidate(p, size, limit, &mut found)
            } else if required > self.budget || required > FILE_LIMIT {
                Err(anyhow::anyhow!("Archive read limit exceeded"))
            } else {
                self.budget -= required;
                self.read_candidate(&path, size, read, probe, limit, &mut found)
                    .map(|detected| format = format.or(detected))
            };
            if let Err(e) = result {
                self.skip(format!("{} · {e:#}", path.input_path()))
            }
        }
        let hits = found.hits;
        if !hits.is_empty() {
            self.count.set(self.count.get() + hits.len());
            let revision = path
                .archive_source()
                .and_then(Location::host_path)
                .and_then(|p| p.metadata().ok())
                .map(Into::into);
            self.groups.borrow_mut().push(Group {
                path: path.clone(),
                hits,
                revision,
            })
        }
        if !self.stop()
            && let Some(format) = format
        {
            if size > self.budget || size > FILE_LIMIT {
                self.skip(crate::tr!(
                    "search-engine-item-nested-archive-limit",
                    path = path.input_path().to_string()
                ));
                return;
            }
            self.budget -= size;
            let result = Archive::mount_location(path.clone(), format)
                .and_then(|root| self.archive(&root, rel));
            if let Err(e) = result {
                self.skip(format!("{} · {e:#}", path.input_path()))
            }
        }
    }
    fn remote_candidate(
        &mut self,
        p: &ProviderPath,
        size: u64,
        limit: usize,
        found: &mut Matches,
    ) -> Result<()> {
        ensure!(
            size <= REMOTE_FILE && size <= REMOTE_TOTAL - self.remote_reserved,
            tr_static!("search-remote-limit")
        );
        // Charge attempts too, including interrupted transfers.
        self.remote_reserved += size;
        // Do not allow a growing file to exceed the listing's allocation.
        let bytes = self.fs.read_file(p, size as usize, &self.cancel)?;
        self.remote_bytes += bytes.len() as u64;
        ensure!(
            bytes.len() as u64 == size,
            tr_static!("search-remote-changed")
        );
        if let Content::Bytes(re, width) = &self.q.content {
            self.hex(&mut bytes.as_slice(), re, *width, limit, found)
        } else {
            self.bytes(&bytes, limit, found)
        }
    }
    fn read_candidate(
        &self,
        path: &Location,
        size: u64,
        read: bool,
        probe: bool,
        limit: usize,
        found: &mut Matches,
    ) -> Result<Option<&'static dyn ArchiveFormat>> {
        let mut detected = None;
        let mut consume = |reader: &mut dyn Read| -> Result<()> {
            let mut prefix = vec![];
            if probe {
                reader.take(32774).read_to_end(&mut prefix)?;
                detected = crate::detection::archive_bytes(&prefix);
            }
            if !read {
                return Ok(());
            }
            let mut input = prefix.as_slice().chain(reader);
            if let Content::Bytes(re, width) = &self.q.content {
                return self.hex(&mut input, re, *width, limit, found);
            }
            let mut bytes = Vec::new();
            let mut chunk = [0; 65536];
            loop {
                if self.cancel.is_cancelled() {
                    return Ok(());
                }
                let n = input.read(&mut chunk)?;
                if n == 0 {
                    break;
                }
                ensure!(
                    bytes.len() + n <= FILE_LIMIT as usize,
                    "Text exceeds 64 MiB"
                );
                bytes.extend_from_slice(&chunk[..n]);
            }
            self.bytes(&bytes, limit, found)
        };
        match path {
            Location::Local(p) => {
                let mut file = std::fs::File::open(p)?;
                ensure!(file.metadata()?.is_file(), "Not a regular file");
                consume(&mut file)?;
            }
            Location::Archive { archive, member } => {
                archive.mounted(&self.fs, &self.cancel)?.with_member(
                    member,
                    &self.fs,
                    &self.cancel,
                    &mut |r| consume(&mut r.take(size)),
                )?;
            }
            _ => anyhow::bail!("Unsupported search location"),
        }
        Ok(detected)
    }
    // Retain only the possible partial match between reads. Offsets refer to
    // stored bytes even when a text editor has unsaved changes.
    fn hex(
        &self,
        reader: &mut dyn Read,
        re: &regex::bytes::Regex,
        width: usize,
        limit: usize,
        found: &mut Matches,
    ) -> Result<()> {
        let mut chunk = [0; 65536];
        let mut pending = vec![];
        let mut base = 0u64;
        while !self.cancel.is_cancelled() {
            let n = reader.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            pending.extend_from_slice(&chunk[..n]);
            let mut discard = pending.len().saturating_sub(width - 1);
            for m in re.find_iter(&pending) {
                if self.q.counting() {
                    self.tally(found);
                    if self.q.options.first || self.cancel.is_cancelled() || self.send.is_closed() {
                        return Ok(());
                    }
                    discard = discard.max(m.end());
                    continue;
                }
                let hits = &mut found.hits;
                let line = pending[m.start()..m.end().min(m.start() + 40)]
                    .iter()
                    .map(|v| format!("{v:02X}"))
                    .collect::<Vec<_>>()
                    .join(" ");
                hits.push(Hit {
                    replacement: None,
                    position: Default::default(),
                    highlight: 0..line.len(),
                    line,
                    target: Target::Byte(base + m.start() as u64),
                });
                if hits.len() >= limit {
                    return Ok(());
                }
                discard = discard.max(m.end());
            }
            pending.drain(..discard);
            base += discard as u64;
        }
        Ok(())
    }
    fn bytes(&self, b: &[u8], limit: usize, found: &mut Matches) -> Result<()> {
        use encoding_rs::*;
        match &self.q.content {
            Content::Names | Content::Bytes(..) => (),
            Content::Text(_) => {
                let enc = self.q.options.encoding;
                let bom = Encoding::for_bom(b);
                let auto = bom.map_or(UTF_8, |p| p.0);
                let choices: &[&Encoding] = match enc {
                    1 => &[UTF_8],
                    2 => &[UTF_16LE],
                    3 => &[UTF_16BE],
                    4 => &[WINDOWS_1252],
                    5 => &[WINDOWS_1251],
                    6 if bom.is_none() && !b.contains(&0) => &[UTF_8, WINDOWS_1252, WINDOWS_1251],
                    _ => &[auto],
                };
                let mut decoded = false;
                for encoding in choices {
                    if *encoding != UTF_16LE && *encoding != UTF_16BE && b.contains(&0) {
                        continue;
                    }
                    let (text, errors) = encoding.decode_with_bom_removal(b);
                    if errors {
                        continue;
                    }
                    decoded = true;
                    if text.contains('\0') {
                        continue;
                    }
                    self.text(&text, limit, found)?;
                    if found.counted > 0 {
                        break;
                    }
                    let hits = &mut found.hits;
                    if !hits.is_empty() {
                        if *encoding != UTF_8 || bom.is_some() {
                            for hit in hits.iter_mut() {
                                hit.target = Target::Text(Some(encoding.name()));
                            }
                        }
                        break;
                    }
                }
                ensure!(
                    decoded || b.contains(&0),
                    "Cannot decode with the selected encoding"
                );
            }
        }
        Ok(())
    }
    fn text(&self, text: &str, limit: usize, found: &mut Matches) -> Result<()> {
        let Content::Text(re) = &self.q.content else {
            return Ok(());
        };
        if self.q.counting() {
            for _ in re.find_iter(text) {
                if self.cancel.is_cancelled() || self.send.is_closed() {
                    break;
                }
                self.tally(found);
                if self.q.options.first {
                    break;
                }
            }
            return Ok(());
        }
        let hits = &mut found.hits;
        use sha2::{Digest, Sha256};
        let mut digest = None;
        let mut pos = lsp_types::Position::default();
        let mut last = 0;
        let expansion_count = self
            .q
            .replacement
            .as_deref()
            .filter(|_| self.q.options.mode == 1)
            .map_or(0, |s| s.matches('$').count());
        // Only pay for capture groups when the replacement uses them.
        let matches: Box<dyn Iterator<Item = (_, _)> + '_> = if expansion_count == 0 {
            Box::new(re.find_iter(text).map(|m| (m, None)))
        } else {
            Box::new(re.captures_iter(text).map(|c| (c.get(0).unwrap(), Some(c))))
        };
        for (m, caps) in matches.take(limit) {
            if self.cancel.is_cancelled() {
                break;
            }

            let (a, b) = (m.start(), m.end());
            advance(&mut pos, &text[last..a]);
            // LSP cannot address the middle of CRLF. Extend a partial match
            // to the full line ending and retain the unmatched byte in the edit.
            let inside_crlf = |i: usize| i > 0 && text.as_bytes().get(i - 1..=i) == Some(b"\r\n");
            let mut start = pos;
            if inside_crlf(a) {
                start.character -= 1;
            }
            advance(&mut pos, m.as_str());
            last = b;
            let left = &text[text.ceil_char_boundary(a.saturating_sub(64))..a];
            let prefix = left.rsplit('\n').next().unwrap().trim_start();
            let tail = &text[b..text.floor_char_boundary((b + 128).min(text.len()))];
            let suffix = tail.split(['\r', '\n']).next().unwrap();
            let short = |v: &str| {
                if v.len() > 512 {
                    format!("{}…", &v[..v.floor_char_boundary(512)])
                } else {
                    v.to_owned()
                }
            };
            let matched = short(m.as_str());
            let label = matched.replace('\r', "").replace('\n', " ↵ ");
            // Bound expansion before allocating. Every capture lies inside the full match.
            if let Some(template) = &self.q.replacement {
                ensure!(
                    template
                        .len()
                        .saturating_add(expansion_count.saturating_mul(b - a))
                        <= self.replacement_budget.get(),
                    "Replacement size limit reached. Narrow the search."
                );
            }
            let replacement = self.q.replacement.as_ref().map(|template| {
                let new_text = if let Some(caps) = caps {
                    let mut out = String::new();
                    caps.expand(template, &mut out);
                    out
                } else {
                    template.clone()
                };
                let new_text = if self.q.options.preserve_case {
                    preserve_case(m.as_str(), new_text)
                } else {
                    new_text
                };
                self.replacement_budget
                    .set(self.replacement_budget.get().saturating_sub(new_text.len()));
                let mut end = pos;
                let mut edit_text = new_text.clone();
                if inside_crlf(a) {
                    edit_text.insert(0, '\r')
                }
                if inside_crlf(b) {
                    end.line += 1;
                    end.character = 0;
                    edit_text.push('\n')
                }
                Replacement {
                    digest: *digest.get_or_insert_with(|| Sha256::digest(text.as_bytes()).into()),
                    before: format!("{prefix}{matched}{suffix}"),
                    after: format!("{prefix}{}{suffix}", short(&new_text)),
                    edit: lsp_types::TextEdit {
                        range: lsp_types::Range::new(start, end),
                        new_text: edit_text,
                    },
                }
            });
            hits.push(Hit {
                replacement,
                position: start,
                line: format!("{prefix}{label}{suffix}"),
                highlight: prefix.len()..prefix.len() + label.len(),
                target: Target::Text(None),
            });
        }
        Ok(())
    }
}
fn preserve_case(source: &str, replacement: String) -> String {
    let mut letters = source
        .chars()
        .filter(|c| c.is_uppercase() || c.is_lowercase());
    let Some(first) = letters.next() else {
        return replacement;
    };
    if first.is_uppercase() && letters.clone().all(char::is_uppercase) {
        return replacement.to_uppercase();
    }
    if letters.all(char::is_lowercase) {
        if first.is_lowercase() {
            return replacement.to_lowercase();
        }
        if let Some((i, c)) = replacement
            .char_indices()
            .find(|(_, c)| c.is_uppercase() || c.is_lowercase())
        {
            return format!(
                "{}{}{}",
                &replacement[..i],
                c.to_uppercase(),
                replacement[i + c.len_utf8()..].to_lowercase()
            );
        }
    }
    replacement
}
#[cfg(test)]
#[::core::prelude::v1::test]
fn replacement_case_patterns() {
    for (src, expected) in [
        ("NAME", "ÉCOLE"),
        ("Name", "École"),
        ("name", "école"),
        ("nAme", "éCole"),
        ("123", "éCole"),
    ] {
        assert_eq!(preserve_case(src, "éCole".into()), expected)
    }
}
fn advance(p: &mut lsp_types::Position, s: &str) {
    for c in s.chars() {
        if c == '\n' {
            p.line += 1;
            p.character = 0
        } else {
            p.character += c.len_utf16() as u32
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extension_adapter::PrepareWorkspaceEdit;
    use std::{
        fs,
        io::{Cursor, Write},
    };
    fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut z = zip::ZipWriter::new(Cursor::new(vec![]));
        for (name, data) in entries {
            z.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(data).unwrap()
        }
        z.finish().unwrap().into_inner()
    }
    fn search(q: Query, open: HashMap<Location, Rope>, cancel: CancelToken) -> (Vec<Group>, Batch) {
        let (tx, rx) = async_channel::unbounded();
        run(&q, Filesystems::new(Default::default()), open, cancel, tx);
        let mut groups = vec![];
        loop {
            let mut b = rx.recv_blocking().unwrap();
            groups.append(&mut b.groups);
            if b.done {
                return (groups, b);
            }
        }
    }
    fn find(root: Location, mask: &str, text: &str, o: Options) -> Vec<Group> {
        search(
            Query::new(vec![root], mask, text, o).unwrap(),
            Default::default(),
            CancelToken::new(),
        )
        .0
    }
    #[::core::prelude::v1::test]
    fn multiline_capture_preview_applies_exact_utf16_ranges_and_rejects_stale_edits() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("text.txt");
        let original = "😀 one\r\ntwo!\n😀 one\ntwo!";
        fs::write(&path, original).unwrap();
        let mut q = Query::new(
            vec![tmp.path().into()],
            "*",
            r"(?P<a>one)\r?\n(two)",
            Options {
                mode: 1,
                ..Default::default()
            },
        )
        .unwrap();
        q.replacement = Some("$2 ${a} $$".into());
        let (g, _) = search(q, Default::default(), CancelToken::new());
        let hits = &g[0].hits;
        assert_eq!(hits.len(), 2);
        let first = hits[0].replacement.as_ref().unwrap();
        assert_eq!(first.after, "😀 two one $!");
        assert_eq!(first.edit.range.start, lsp_types::Position::new(0, 3));
        assert_eq!(hits[1].position, lsp_types::Position::new(2, 3));
        let edits = crate::extension_adapter::WorkspaceTextEdit {
            uri: url::Url::from_file_path(&path)
                .unwrap()
                .as_str()
                .parse()
                .unwrap(),
            digest: first.digest,
            edits: hits
                .iter()
                .map(|h| h.replacement.as_ref().unwrap().edit.clone())
                .collect(),
        };
        assert!(edits.prepare(&Rope::from("changed")).is_err());
        let batch = edits.prepare(&Rope::from(original)).unwrap();
        let mut result = original.to_owned();
        result.replace_range(batch.range, &batch.text);
        assert_eq!(result, "😀 two one $!\n😀 two one $!");
        assert_eq!(fs::read_to_string(path).unwrap(), original);
    }
    #[::core::prelude::v1::test]
    fn replacing_lf_inside_crlf_preserves_the_unmatched_carriage_return() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("a.txt");
        fs::write(&path, "a\r\nb").unwrap();
        let mut q = Query::new(
            vec![tmp.path().into()],
            "*",
            r"\n",
            Options {
                mode: 1,
                ..Default::default()
            },
        )
        .unwrap();
        q.replacement = Some("!".into());
        let (g, _) = search(q, Default::default(), CancelToken::new());
        let r = g[0].hits[0].replacement.as_ref().unwrap();
        assert_eq!(r.edit.range.start, lsp_types::Position::new(0, 1));
        assert_eq!(r.edit.range.end, lsp_types::Position::new(1, 0));
        assert_eq!(r.edit.new_text, "\r!");
    }
    #[::core::prelude::v1::test]
    fn zero_width_and_multiline_in_archives() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("a.zip"), zip(&[("a.txt", b"one\ntwo")])).unwrap();
        for (pattern, count) in [("(?s)one.two", 1), ("^", 2)] {
            let groups = find(
                tmp.path().into(),
                "*.txt",
                pattern,
                Options {
                    archives: true,
                    mode: 1,
                    ..Default::default()
                },
            );
            assert_eq!(groups[0].hits.len(), count);
            assert!(groups[0].path.local().is_none());
        }
    }
    #[::core::prelude::v1::test]
    fn disk_nested_and_open_archive_roots() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let inner = zip(&[
            ("src/a.RS", b"TODO"),
            ("sibling.rs", b"TODO"),
            ("../escape.rs", b"TODO"),
            ("src/target/b.rs", b"TODO"),
        ]);
        let outer = zip(&[("nested.zip", &inner), ("other.rs", b"TODO")]);
        let file = root.join("container.strange");
        fs::write(&file, &outer).unwrap();
        fs::write(root.join("local.rs"), "TODO").unwrap();
        let groups = find(
            root.into(),
            "*.rs;*.go",
            "todo",
            Options {
                archives: true,
                ..Default::default()
            },
        );
        assert_eq!(groups.len(), 4);
        let hit = groups.iter().find(|g| g.path.label() == "a.RS").unwrap();
        assert!(breadcrumb(&hit.path).ends_with("container.strange → nested.zip → src/a.RS"));
        let dir = hit.path.parent().unwrap();
        let q = Query::new(vec![dir.clone()], "*.rs", "unsaved", Default::default()).unwrap();
        let (g, _) = search(
            q,
            HashMap::from([(hit.path.clone(), Rope::from("unsaved"))]),
            CancelToken::new(),
        );
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].path, hit.path);
        assert_eq!(find(dir, "", "TODO", Default::default()).len(), 1);
        assert_eq!(fs::read(file).unwrap(), outer);
    }
    #[::core::prelude::v1::test]
    fn tar_and_disk_share_filters() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let mut tar = tar::Builder::new(fs::File::create(root.join("source.tar")).unwrap());
        for name in ["LICENSE", "hidden/.secret", "target/skip", "dir/test"] {
            let mut h = tar::Header::new_gnu();
            h.set_size(4);
            h.set_mode(0o644);
            h.set_cksum();
            tar.append_data(&mut h, name, &b"test"[..]).unwrap();
        }
        tar.finish().unwrap();
        drop(tar);
        let opts = Options {
            archives: true,
            recursive: false,
            ..Default::default()
        };
        let g = find(root.into(), "LICENSE;test", "test", opts);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].path.label(), "LICENSE");
        assert_eq!(
            find(
                root.into(),
                "*",
                "test",
                Options {
                    archives: true,
                    ..Default::default()
                }
            )
            .len(),
            2
        );
    }
    #[::core::prelude::v1::test]
    fn live_text_utf16_regex_and_first_per_file() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let path = root.join("open.rs");
        fs::write(&path, "stale").unwrap();
        fs::write(
            root.join("closed.rs"),
            "\u{feff}x\r\n😀 Needle needle"
                .encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
        )
        .unwrap();
        fs::write(root.join(".gitignore"), "ignored.rs").unwrap();
        fs::write(root.join("ignored.rs"), "needle").unwrap();
        fs::write(root.join("binary.rs"), b"\0needle").unwrap();
        let q = Query::new(
            vec![root.into()],
            "*.rs",
            "need(le|ed)",
            Options {
                mode: 1,
                words: true,
                first: true,
                ..Default::default()
            },
        )
        .unwrap();
        let (g, _) = search(
            q,
            HashMap::from([(path.into(), Rope::from("needless\n😀 Needle needle"))]),
            CancelToken::new(),
        );
        assert_eq!(g.len(), 2);
        for group in g {
            assert_eq!(group.hits.len(), 1);
            let h = &group.hits[0];
            assert_eq!(h.position, lsp_types::Position::new(1, 3));
            assert_eq!(&h.line[h.highlight.clone()], "Needle")
        }
    }
    #[::core::prelude::v1::test]
    fn raw_bytes_and_validation() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let mut b = vec![1; 65535];
        b.extend([0, 255, 42]);
        fs::write(root.join("a,b"), b).unwrap();
        let g = find(
            root.into(),
            "\"a,b\"",
            "00 ff2a",
            Options {
                mode: 2,
                ..Default::default()
            },
        );
        assert_eq!(g[0].hits[0].target, Target::Byte(65535));
        for (m, t, mode) in [
            ("[", "", 0),
            ("\"a", "", 0),
            ("*", "(", 1),
            ("*", "FF0", 2),
            ("*", "gh", 2),
        ] {
            assert!(
                Query::new(
                    vec![root.into()],
                    m,
                    t,
                    Options {
                        mode,
                        ..Default::default()
                    }
                )
                .is_err()
            )
        }
    }
    fn counts(q: Query) -> (usize, Vec<(Location, bool)>) {
        let (tx, rx) = async_channel::unbounded();
        run(
            &q,
            Filesystems::new(Default::default()),
            Default::default(),
            CancelToken::new(),
            tx,
        );
        let mut paths = vec![];
        let mut previous = 0;
        loop {
            let b = rx.recv_blocking().unwrap();
            assert!(b.groups.is_empty());
            assert!(b.total >= previous);
            paths.extend(b.paths);
            if b.done {
                assert!(
                    b.summary
                        .starts_with(tr_static!("search-engine-publish-complete"))
                );
                assert!(previous > 0, "expected a live update before completion");
                return (b.total, paths);
            }
            previous = b.total;
        }
    }
    #[::core::prelude::v1::test]
    fn count_streams_beyond_display_limit_and_replace_still_previews() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("many.txt");
        fs::write(&path, "ab\n".repeat(LIMIT + 17)).unwrap();
        let query = |first| {
            Query::new(
                vec![tmp.path().into()],
                "*",
                r"ab\n",
                Options {
                    count_only: true,
                    mode: 1,
                    encoding: 6,
                    first,
                    ..Default::default()
                },
            )
            .unwrap()
        };
        assert_eq!(
            counts(query(false)),
            (LIMIT + 17, vec![(Location::Local(path), false)])
        );
        assert_eq!(counts(query(true)).0, 1);
        let mut q = query(true);
        q.replacement = Some("new".into());
        let (groups, _) = search(q, Default::default(), CancelToken::new());
        assert!(groups[0].hits[0].replacement.is_some());
    }
    #[::core::prelude::v1::test]
    fn count_exports_archive_folders_and_hex_matches_once() {
        let tmp = tempfile::tempdir().unwrap();
        let mut bytes = vec![0; 65535];
        bytes.extend([0xab, 0xcd, 0xab, 0xcd]);
        fs::write(
            tmp.path().join("data.zip"),
            zip(&[("inner/sample.bin", &bytes)]),
        )
        .unwrap();
        let query = |mask, text| {
            Query::new(
                vec![tmp.path().into()],
                mask,
                text,
                Options {
                    count_only: true,
                    mode: 2,
                    archives: true,
                    folders: true,
                    ..Default::default()
                },
            )
            .unwrap()
        };
        let (n, paths) = counts(query("inner", ""));
        assert_eq!(n, 1);
        assert!(matches!(&paths[..], [(Location::Archive { .. }, true)]));
        let (n, paths) = counts(query("*.bin", "AB CD"));
        assert_eq!(n, 2);
        assert!(matches!(&paths[..], [(Location::Archive { .. }, false)]));
    }
    #[::core::prelude::v1::test]
    fn folders_limits_and_cancel() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir(root.join("abc")).unwrap();
        fs::write(root.join("data"), "x".repeat(LIMIT + 1)).unwrap();
        let g = find(
            root.into(),
            "a?c",
            "",
            Options {
                folders: true,
                ..Default::default()
            },
        );
        assert_eq!(g[0].hits[0].target, Target::Name(true));
        let q = || Query::new(vec![root.into()], "", "x", Default::default()).unwrap();
        let (g, b) = search(q(), Default::default(), CancelToken::new());
        assert_eq!(g[0].hits.len(), LIMIT);
        assert!(b.summary.contains("10,000"));
        let token = CancelToken::new();
        token.cancel();
        let (g, b) = search(q(), Default::default(), token);
        assert!(
            g.is_empty()
                && b.summary
                    .contains(tr_static!("search-engine-publish-stopped"))
        );
    }

    #[::core::prelude::v1::test]
    fn corrupt_archive_does_not_hide_good_results_or_duplicate_overlapping_roots() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::write(root.join("broken.zip"), "broken").unwrap();
        fs::create_dir(root.join("src")).unwrap();
        fs::write(root.join("src/main.rs"), "ok").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(root, root.join("src/loop")).unwrap();
        let q = Query::new(
            vec![root.into(), root.join("src").into()],
            "*.rs",
            "ok",
            Options {
                archives: true,
                links: true,
                ..Default::default()
            },
        )
        .unwrap();
        let (g, b) = search(q, Default::default(), CancelToken::new());
        assert_eq!(g.len(), 1);
        assert!(b.errors.iter().any(|s| s.contains("broken.zip")));
    }
    #[::core::prelude::v1::test]
    fn hex_in_archive_and_legacy_decoding() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::write(
            root.join("code.zip"),
            zip(&[
                ("data", &[0, 255, 0]),
                ("legacy", &[0xcf, 0xf0, 0xe8, 0xe2, 0xe5, 0xf2]),
            ]),
        )
        .unwrap();
        let g = find(
            root.into(),
            "data",
            "ff00",
            Options {
                archives: true,
                mode: 2,
                ..Default::default()
            },
        );
        assert_eq!(g[0].hits[0].target, Target::Byte(1));
        let g = find(
            root.into(),
            "legacy",
            "Привет",
            Options {
                archives: true,
                encoding: 6,
                ..Default::default()
            },
        );
        assert_eq!(g.len(), 1);
    }

    #[::core::prelude::v1::test]
    fn interrupted_index_is_never_cached_and_replacement_invalidates_hits() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("test.zip");
        fs::write(&path, zip(&[("src/a", b"first"), ("b", b"second")])).unwrap();
        let root = Archive::mount_location(
            path.clone().into(),
            ARCHIVE_FORMATS.for_path(&path).unwrap(),
        )
        .unwrap();
        let Location::Archive { archive, .. } = &root else {
            unreachable!()
        };
        let fs = Filesystems::new(Default::default());
        let mount = archive.mounted(&fs, &CancelToken::new()).unwrap();
        assert!(mount.checked_index(None, 1).is_err());
        let cancel = CancelToken::new();
        cancel.cancel();
        assert!(mount.checked_index(Some(&cancel), 10).is_err());
        let groups = find(root, "a", "first", Default::default());
        assert_eq!(groups.len(), 1);
        fs::write(&path, zip(&[("c", b"replacement")])).unwrap();
        assert_ne!(groups[0].revision, Some(fs::metadata(path).unwrap().into()));
    }
}

#[cfg(test)]
mod remote_tests {
    use super::*;
    use crate::filesystems::{LibraryMount, LibrarySource};
    use std::sync::atomic::{AtomicUsize, Ordering};
    #[derive(Default)]
    struct Fixture(AtomicUsize);
    impl LibrarySource for Fixture {
        fn list(&self) -> Result<Vec<u8>> {
            Ok(serde_json::to_vec(&serde_json::json!([
                {"name":"closed","directory":true},
                {"name":"denied.txt","size":1},
                {"name":"big.txt","size":REMOTE_FILE+1},
                {"name":".ignored.txt","size":1},
                {"name":"binary.txt","size":4},
                {"name":"文件.txt","size":6}
            ]))?)
        }
        fn read(&self, name: &str) -> Result<Vec<u8>> {
            self.0.fetch_add(1, Ordering::Relaxed);
            match name {
                "文件.txt" => Ok(b"x\nfind".to_vec()),
                "binary.txt" => Ok(vec![0; 4]),
                "denied.txt" => anyhow::bail!("permission denied"),
                _ => panic!("unexpected read"),
            }
        }
    }
    #[::core::prelude::v1::test]
    fn mounted_search_is_bounded_and_keeps_partial_matches() {
        let fixture = Arc::new(Fixture::default());
        let mut fs = Filesystems::new(Default::default());
        fs.configure_library_mounts(vec![LibraryMount {
            scheme: "sftp".into(),
            directory: "mount".into(),
            source: fixture.clone(),
        }]);
        let mount = ProviderPath::root("sftp").child("mount".into());
        let search = |text: &str, cancel: CancelToken| {
            let q = Query::new(
                vec![Location::Provider(mount.clone())],
                "*.txt",
                text,
                Options::default(),
            )
            .unwrap();
            let (tx, rx) = async_channel::unbounded();
            run(&q, fs.clone(), Default::default(), cancel, tx);
            let mut hits = vec![];
            loop {
                let b = rx.recv_blocking().unwrap();
                hits.extend(b.groups);
                if b.done {
                    return (hits, b.errors);
                }
            }
        };
        let cancelled = CancelToken::new();
        cancelled.cancel();
        assert!(search("find", cancelled).0.is_empty());
        assert_eq!(search("", CancelToken::new()).0.len(), 4);
        assert_eq!(fixture.0.load(Ordering::Relaxed), 0);
        let (groups, errors) = search("find", CancelToken::new());
        assert_eq!(groups.len(), 1);
        assert_eq!(
            groups[0].path,
            Location::Provider(mount.child("文件.txt".into()))
        );
        assert_eq!(groups[0].hits[0].position.line, 1);
        assert!(errors.iter().any(|s| s.contains("permission denied")));
        assert!(errors.iter().any(|s| s.contains("big.txt")));
        assert!(errors.iter().any(|s| s.contains("closed")));
        assert_eq!(fixture.0.load(Ordering::Relaxed), 3);
    }

    #[::core::prelude::v1::test]
    fn recursive_remote_search_preserves_paths_and_rejects_cancelled_reads() {
        use crate::app::interaction_tests::remote_fixture::*;
        for cancel_on_read in [false, true] {
            let mut fs = Filesystems::new(Default::default());
            let root = install(
                &mut fs,
                Tree {
                    cancel_on_read,
                    large: true,
                    ..Default::default()
                },
            );
            let q = Query::new(
                vec![Location::Provider(root.clone())],
                "*.txt",
                "find",
                Options::default(),
            )
            .unwrap();
            let (tx, rx) = async_channel::unbounded();
            let cancel = CancelToken::new();
            run(&q, fs, Default::default(), cancel.clone(), tx);
            let mut groups = vec![];
            let mut errors = vec![];
            while let Ok(batch) = rx.recv_blocking() {
                groups.extend(batch.groups);
                errors.extend(batch.errors);
            }
            assert_eq!(cancel.is_cancelled(), cancel_on_read);
            if cancel_on_read {
                assert!(groups.is_empty());
                continue;
            }
            assert!(errors.iter().any(|e| e.contains("connection lost")));
            assert_eq!(groups.len(), 2);
            for dir in ["一", "二"] {
                let path = Location::Provider(root.child(dir.into()).child("same.txt".into()));
                assert!(
                    groups
                        .iter()
                        .any(|g| g.path == path && g.hits[0].position.line == 1)
                );
            }
        }
    }

    #[::core::prelude::v1::test]
    fn obsolete_session_cannot_publish_a_listing() {
        use crate::app::interaction_tests::remote_fixture::*;
        let mut fs = Filesystems::new(Default::default());
        let (tx, rx) = std::sync::mpsc::channel::<(Filesystems, ProviderPath)>();
        let rx = std::sync::Mutex::new(rx);
        let root = install(
            &mut fs,
            Tree {
                reset_on_list: Some(Box::new(move || {
                    let (fs, root) = rx.lock().unwrap().try_recv().unwrap();
                    assert!(fs.reset_mount(&root));
                })),
                ..Default::default()
            },
        );
        tx.send((fs.clone(), root.clone())).unwrap();
        assert!(
            fs.read_directory_cancellable(&root, &CancelToken::new())
                .is_err()
        );
    }
}
