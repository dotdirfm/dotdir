//! Native discovery, with explicit trusted operations delegated to system Git.
use crate::actions::system_git;
use anyhow::{Result, ensure};
use git2::{BranchType, Oid, Repository};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stash {
    pub index: usize,
    pub id: Oid,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    pub name: String,
    pub branch: Option<String>,
    pub publish: bool,
}

#[derive(Debug, Default, Clone)]
pub struct RepositoryMenu {
    pub current: Option<String>,
    pub local: Vec<String>,
    pub tracking: Vec<String>,
    pub remotes: Vec<Remote>,
    pub stashes: Vec<Stash>,
}

impl RepositoryMenu {
    pub fn read(root: &Path) -> Result<Self> {
        let mut repo = Repository::open(root)?;
        ensure!(
            repo.workdir()
                .and_then(|p| p.canonicalize().ok())
                .as_deref()
                == Some(root),
            "Git work tree changed"
        );
        let head = repo.find_reference("HEAD")?;
        let reference = head.symbolic_target()?.unwrap_or("");
        let current = reference.strip_prefix("refs/heads/").map(str::to_owned);
        let upstream = repo.branch_upstream_remote(reference).ok();
        let merge = repo.branch_upstream_merge(reference).ok();
        let mut menu = Self {
            current,
            ..Self::default()
        };
        for entry in repo.branches(None)? {
            let (branch, kind) = entry?;
            if branch.get().symbolic_target()?.is_some() {
                continue;
            }
            if let Some(name) = branch.name()? {
                match kind {
                    BranchType::Local => menu.local.push(name.into()),
                    BranchType::Remote => menu.tracking.push(name.into()),
                }
            }
        }
        menu.local.sort();
        menu.tracking.sort();
        for name in repo.remotes()?.iter() {
            let Some(name) = name? else { continue };
            let tracked = upstream.as_ref().and_then(|v| v.as_str().ok()) == Some(name);
            let branch = if tracked {
                merge
                    .as_ref()
                    .and_then(|v| v.as_str().ok())
                    .and_then(|s| s.strip_prefix("refs/heads/"))
                    .map(str::to_owned)
            } else {
                menu.current.clone()
            };
            menu.remotes.push(Remote {
                name: name.into(),
                branch,
                publish: upstream.is_none(),
            });
        }
        drop(head);
        repo.stash_foreach(|index, message, id| {
            menu.stashes.push(Stash {
                index,
                id: *id,
                message: message.into(),
            });
            true
        })?;
        Ok(menu)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StashAction {
    Apply,
    Pop,
    Drop,
}

#[derive(Debug, Clone)]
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

    /// Call only after checking workspace trust. Revalidate menu targets before running Git.
    pub fn run(&self, root: &Path, expected_branch: Option<&str>) -> Result<String> {
        let menu = RepositoryMenu::read(root)?;
        ensure!(
            menu.current.as_deref() == expected_branch,
            "The active branch changed. Refresh and try again."
        );
        let git = |args: &[&str]| system_git(root, args);
        match self {
            Self::Create(name) => {
                ensure!(
                    !name.is_empty()
                        && !name.starts_with('-')
                        && name != "HEAD"
                        && git2::Reference::is_valid_name(&format!("refs/heads/{name}")),
                    "Enter a valid branch name"
                );
                git(&["switch", "-c", name])
            }
            Self::Switch(name) => {
                ensure!(menu.local.contains(name), "Branch no longer exists");
                git(&["switch", "--no-guess", "--", name])
            }
            Self::Track(name) => {
                ensure!(
                    menu.tracking.contains(name),
                    "Remote branch no longer exists"
                );
                git(&["switch", "--track", "--", &format!("refs/remotes/{name}")])
            }
            Self::Fetch(remote) | Self::Pull(remote) | Self::Push(remote) => {
                ensure!(
                    menu.remotes.contains(remote),
                    "Remote or upstream changed. Refresh and try again."
                );
                let name = remote.name.as_str();
                if matches!(self, Self::Fetch(_)) {
                    return git(&["fetch", "--", name]);
                }
                let branch = remote
                    .branch
                    .as_deref()
                    .ok_or_else(|| anyhow::anyhow!("Select a local branch first"))?;
                if matches!(self, Self::Pull(_)) {
                    git(&[
                        "pull",
                        "--ff-only",
                        "--no-rebase",
                        "--no-autostash",
                        "--",
                        name,
                        &format!("refs/heads/{branch}"),
                    ])
                } else {
                    let mut args = vec!["push", "--no-force"];
                    if remote.publish {
                        args.push("--set-upstream");
                    }
                    let spec = format!("HEAD:refs/heads/{branch}");
                    args.extend(["--", name, &spec]);
                    git(&args)
                }
            }
            Self::SaveStash { message, untracked } => {
                let mut args = vec!["stash", "push"];
                if *untracked {
                    args.push("--include-untracked");
                }
                if !message.trim().is_empty() {
                    args.extend(["-m", message.as_str()]);
                }
                git(&args)
            }
            Self::Stash(stash, action) => {
                ensure!(
                    menu.stashes.get(stash.index) == Some(stash),
                    "The stash list changed. Refresh before choosing a stash."
                );
                let verb = match action {
                    StashAction::Apply => "apply",
                    StashAction::Pop => "pop",
                    StashAction::Drop => "drop",
                };
                git(&["stash", verb, &format!("stash@{{{}}}", stash.index)])
            }
        }
    }
}

/// Only called for a trusted work tree. Let Git select the configured default
/// remote. An independently checked out submodule needs its own trust decision.
pub fn auto_fetch(root: &Path, all: bool) -> Result<()> {
    let repo = Repository::open(root)?;
    ensure!(
        repo.workdir()
            .and_then(|p| p.canonicalize().ok())
            .as_deref()
            == Some(root),
        "Git work tree changed"
    );
    if repo.remotes()?.is_empty() {
        return Ok(());
    }
    let mut args = vec!["fetch", "--quiet", "--no-recurse-submodules"];
    if all {
        args.push("--all")
    }
    crate::actions::run_git(root, &args, true).map(drop)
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
