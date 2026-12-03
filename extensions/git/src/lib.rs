//! Local, read-only Git integration. Repository handles stay on the scanning worker.
use git2::{Branch, Error, ErrorCode, Repository, Status, StatusOptions};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

/// Stop at the trust boundary, including when the user trusted only a subfolder.
pub fn discover(folder: &Path, trusted: &[PathBuf]) -> Option<PathBuf> {
    folder
        .ancestors()
        .take_while(|p| trusted.iter().any(|t| p.starts_with(t)))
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

#[derive(Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub root: PathBuf,
    pub branch: String,
    pub tracking: Option<(usize, usize)>,
    pub count: usize,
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
        let (branch, tracking) = match repo.head() {
            Ok(head) if head.is_branch() => {
                let name = String::from_utf8_lossy(head.shorthand_bytes()).into_owned();
                let tracking = head.target().and_then(|local| {
                    let upstream = Branch::wrap(head).upstream().ok()?;
                    repo.graph_ahead_behind(local, upstream.get().target()?)
                        .ok()
                });
                (name, tracking)
            }
            Ok(head) => (
                format!(
                    "{} (detached)",
                    &head.peel_to_commit()?.id().to_string()[..8]
                ),
                None,
            ),
            Err(e) if e.code() == ErrorCode::UnbornBranch => {
                let head = repo.find_reference("HEAD")?;
                let name = head.symbolic_target_bytes().unwrap_or(b"HEAD");
                (
                    String::from_utf8_lossy(name.strip_prefix(b"refs/heads/").unwrap_or(name))
                        .into_owned(),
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
        for entry in statuses.iter() {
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
        Ok(Self {
            root: root.to_owned(),
            branch,
            tracking,
            count: statuses.len(),
            changes,
        })
    }
}
