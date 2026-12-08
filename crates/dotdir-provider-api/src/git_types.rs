// Shared wire types. Both endpoints implement their own operations on these values.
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

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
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
}
#[derive(serde::Serialize, serde::Deserialize, Debug, Default, PartialEq, Eq)]
pub struct ChangeCounts {
    pub staged: usize,
    pub unstaged: usize,
    pub untracked: usize,
    pub conflicts: usize,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub counts: ChangeCounts,
    pub head: Option<String>,
    pub root: PathBuf,
    pub branch: String,
    pub has_remote: bool,
    pub tracking: Option<(usize, usize)>,
    pub count: usize,
    pub files: Vec<FileChange>,
    pub(crate) changes: HashMap<PathBuf, Change>,
}

impl Snapshot {
    pub fn change(&self, path: &Path) -> Option<Change> {
        self.changes
            .get(path.strip_prefix(&self.root).ok()?)
            .copied()
    }
}
#[derive(serde::Serialize, serde::Deserialize, Debug)]
pub struct RecentCommit {
    pub id: String,
    pub summary: String,
    pub author: String,
    pub merge: bool,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Conflict,
    Staged,
    Unstaged,
    Untracked,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub group: Group,
    pub change: Change,
    pub path: PathBuf,
    pub previous: Option<PathBuf>,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub preview: String,
    pub(crate) fingerprint: String,
    pub(crate) index: usize,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub enum Action {
    Stage,
    Unstage,
    Discard,
    Hunks,
    Apply(Hunk),
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub enum Comparison {
    Working(PathBuf),
    Staged {
        path: PathBuf,
        previous: Option<PathBuf>,
    },
    // Empty base selects the first parent, or the empty tree for an initial commit.
    Revisions {
        base: String,
        target: String,
    },
}

#[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq, Eq)]
pub enum Line {
    File {
        old: Option<PathBuf>,
        new: Option<PathBuf>,
        status: String,
    },
    Note(String),
    Hunk(String),
    Text {
        old: Option<u32>,
        new: Option<u32>,
        origin: char,
        text: String,
    },
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub title: String,
    pub parent: Option<String>,
    pub lines: Vec<Line>,
    pub stops: Vec<usize>,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Stash {
    pub index: usize,
    pub id: String,
    pub message: String,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    pub name: String,
    pub branch: Option<String>,
    pub publish: bool,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Default, Clone)]
pub struct RepositoryMenu {
    pub current: Option<String>,
    pub local: Vec<String>,
    pub tracking: Vec<String>,
    pub remotes: Vec<Remote>,
    pub stashes: Vec<Stash>,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub enum StashAction {
    Apply,
    Pop,
    Drop,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone)]
pub enum Operation {
    Create(String),
    Switch(String),
    Track(String),
    Fetch(Remote),
    Pull(Remote),
    Push(Remote),
    SaveStash { message: String, untracked: bool },
    Stash(Stash, StashAction),
}

impl Operation {
    pub fn progress(&self) -> &'static str {
        match self {
            Self::Create(_) => "Creating branch…",
            Self::Switch(_) | Self::Track(_) => "Switching branch…",
            Self::Fetch(_) => "Fetching…",
            Self::Pull(_) => "Pulling…",
            Self::Push(_) => "Pushing…",
            Self::SaveStash { .. } => "Stashing changes…",
            Self::Stash(_, StashAction::Drop) => "Dropping stash…",
            Self::Stash(_, StashAction::Apply | StashAction::Pop) => "Restoring stash…",
        }
    }
    pub fn changes_worktree(&self) -> bool {
        !matches!(
            self,
            Self::Fetch(_) | Self::Push(_) | Self::Stash(_, StashAction::Drop)
        )
    }
}
pub fn authentication_failed(error: &anyhow::Error) -> bool {
    let message = format!("{error:#}").to_ascii_lowercase();
    [
        "authentication failed",
        "could not read username",
        "could not read password",
        "terminal prompts disabled",
        "permission denied (publickey",
        "invalid username or password",
        "authentication is required",
        "returned error: 401",
        "returned error: 403",
        "interactive prompts have been disabled",
    ]
    .iter()
    .any(|s| message.contains(s))
}

#[derive(serde::Serialize, serde::Deserialize, Debug)]
pub enum Request {
    Snapshot(PathBuf),
    Menu(PathBuf),
    Run(PathBuf, Operation, Option<String>),
    Fetch(PathBuf, bool),
    History(PathBuf, String, usize),
    Text(PathBuf, PathBuf, Option<String>, bool, usize),
    Compare(PathBuf, Comparison),
    Stage(PathBuf, Vec<FileChange>),
    Perform(PathBuf, FileChange, Action),
    Commit(PathBuf, String),
    Extension(Option<PathBuf>, bool, serde_json::Value),
}
pub type Response = Result<serde_json::Value, String>;
