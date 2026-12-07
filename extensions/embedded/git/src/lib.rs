//! Local Git integration. Repository handles stay on background workers.
mod operations;
pub use operations::*;
mod comparison;
pub use comparison::*;
mod actions;
pub use actions::*;
use git2::{Branch, Error, ErrorCode, Repository, Status, StatusOptions};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

/// Read-only discovery is available in Restricted Mode. Keep this path free of
/// subprocesses, external filters and hooks, even when the repository defines them.
pub fn discover(folder: &Path) -> Option<PathBuf> {
    folder
        .ancestors()
        .find(|p| p.join(".git").exists())
        .map(Path::to_owned)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Untracked,
    Added,
    Modified,
    Deleted,
    Renamed,
    Conflict,
    Mixed,
}

impl Change {
    pub fn badge(self) -> &'static str {
        match self {
            Self::Untracked => "U",
            Self::Added => "A",
            Self::Modified => "M",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::Conflict => "!",
            Self::Mixed => "•",
        }
    }
    fn from_status(s: Status) -> Self {
        if s.is_conflicted() {
            Self::Conflict
        } else if s.is_wt_deleted() || s.is_index_deleted() {
            Self::Deleted
        } else if s.is_index_renamed() || s.is_wt_renamed() {
            Self::Renamed
        } else if s.is_index_new() {
            Self::Added
        } else if s.is_wt_new() {
            Self::Untracked
        } else {
            Self::Modified
        }
    }
    fn merge(self, other: Self) -> Self {
        if self == other {
            self
        } else if self == Self::Conflict || other == Self::Conflict {
            Self::Conflict
        } else {
            Self::Mixed
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ChangeCounts {
    pub staged: usize,
    pub unstaged: usize,
    pub untracked: usize,
    pub conflicts: usize,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub counts: ChangeCounts,
    pub head: Option<String>,
    pub root: PathBuf,
    pub branch: String,
    pub has_remote: bool,
    pub tracking: Option<(usize, usize)>,
    pub count: usize,
    pub files: Vec<FileChange>,
    changes: HashMap<PathBuf, Change>,
}

impl Snapshot {
    pub fn change(&self, path: &Path) -> Option<Change> {
        self.changes
            .get(path.strip_prefix(&self.root).ok()?)
            .copied()
    }

    pub fn read(root: &Path) -> Result<Self, Error> {
        let repo = Repository::open(root)?;
        if repo
            .workdir()
            .and_then(|p| p.canonicalize().ok())
            .as_deref()
            != Some(root)
        {
            return Err(Error::from_str(
                "Git work tree differs from requested folder",
            ));
        }
        let (branch, tracking, head) = match repo.head() {
            Ok(head) if head.is_branch() => {
                let name = String::from_utf8_lossy(head.shorthand_bytes()).into_owned();
                let oid = head.target();
                let tracking = oid.and_then(|local| {
                    let upstream = Branch::wrap(head).upstream().ok()?;
                    repo.graph_ahead_behind(local, upstream.get().target()?)
                        .ok()
                });
                (name, tracking, oid)
            }
            Ok(head) => {
                let oid = head.peel_to_commit()?.id();
                (
                    format!("{} (detached)", &oid.to_string()[..8]),
                    None,
                    Some(oid),
                )
            }
            Err(e) if e.code() == ErrorCode::UnbornBranch => {
                let head = repo.find_reference("HEAD")?;
                let name = head.symbolic_target_bytes().unwrap_or(b"HEAD");
                (
                    String::from_utf8_lossy(name.strip_prefix(b"refs/heads/").unwrap_or(name))
                        .into_owned(),
                    None,
                    None,
                )
            }
            Err(e) => return Err(e),
        };
        let mut options = StatusOptions::new();
        options
            .include_untracked(true)
            .recurse_untracked_dirs(true)
            .include_ignored(false)
            .renames_head_to_index(true);
        let statuses = repo.statuses(Some(&mut options))?;
        let mut changes = HashMap::new();
        let mut files = Vec::new();
        for entry in statuses.iter() {
            FileChange::collect(&entry, &mut files);
            let change = Change::from_status(entry.status());
            let delta = entry.index_to_workdir().or_else(|| entry.head_to_index());
            let Some(delta) = delta else { continue };
            let Some(path) = delta.new_file().path() else {
                continue;
            };
            for part in path.ancestors().take_while(|p| !p.as_os_str().is_empty()) {
                changes
                    .entry(part.to_owned())
                    .and_modify(|c: &mut Change| *c = c.merge(change))
                    .or_insert(change);
            }
        }
        let mut counts = ChangeCounts::default();
        for file in &files {
            match file.group {
                Group::Staged => counts.staged += 1,
                Group::Unstaged => counts.unstaged += 1,
                Group::Untracked => counts.untracked += 1,
                Group::Conflict => counts.conflicts += 1,
            }
        }
        Ok(Self {
            counts,
            head: head.map(|oid| oid.to_string()),
            root: root.to_owned(),
            branch,
            has_remote: !repo.remotes()?.is_empty(),
            tracking,
            count: statuses.len(),
            files,
            changes,
        })
    }
}

pub struct RecentCommit {
    pub id: String,
    pub summary: String,
    pub author: String,
    pub merge: bool,
}

pub fn recent_commits(root: &Path, tip: &str, limit: usize) -> Result<Vec<RecentCommit>, Error> {
    let repo = Repository::open(root)?;
    let mut next = Some(git2::Oid::from_str(tip)?);
    let mut commits = Vec::new();
    while let Some(oid) = next.filter(|_| commits.len() < limit) {
        let commit = match repo.find_commit(oid) {
            Ok(commit) => commit,
            Err(error)
                if error.code() == ErrorCode::NotFound
                    && !commits.is_empty()
                    && repo.is_shallow() =>
            {
                break;
            }
            Err(error) => return Err(error),
        };
        commits.push(RecentCommit {
            id: oid.to_string(),
            summary: commit
                .summary_bytes()
                .map(String::from_utf8_lossy)
                .unwrap_or_else(|| "(No commit message)".into())
                .into_owned(),
            author: String::from_utf8_lossy(commit.author().name_bytes()).into_owned(),
            merge: commit.parent_count() > 1,
        });
        next = (commit.parent_count() > 0)
            .then(|| commit.parent_id(0))
            .transpose()?;
    }
    Ok(commits)
}

mod api;
pub use api::extension_request;

/// Read raw committed text without invoking worktree filters or external tools.
pub fn committed_text(
    root: &Path,
    path: &Path,
    head: Option<&str>,
    new_file: bool,
    limit: usize,
) -> Option<String> {
    let Some(head) = head else {
        return new_file.then(String::new);
    };
    let repo = Repository::open(root).ok()?;
    let tree = repo
        .find_commit(git2::Oid::from_str(head).ok()?)
        .ok()?
        .tree()
        .ok()?;
    let entry = match tree.get_path(path) {
        Ok(entry) => entry,
        Err(e) if new_file && e.code() == ErrorCode::NotFound => return Some(String::new()),
        Err(_) => return None,
    };
    if entry.filemode() == 0o120000 {
        return None;
    }
    let odb = repo.odb().ok()?;
    if odb.read_header(entry.id()).ok()?.0 > limit {
        return None;
    }
    let blob = repo.find_blob(entry.id()).ok()?;
    if blob.is_binary() {
        return None;
    }
    Some(
        std::str::from_utf8(blob.content())
            .ok()?
            .trim_start_matches('\u{feff}')
            .to_owned(),
    )
}
