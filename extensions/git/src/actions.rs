use crate::{Change, Snapshot};
use anyhow::{Context, Result, bail, ensure};
use git2::{
    ApplyLocation, ApplyOptions, AttrCheckFlags, AttrValue, DiffOptions, ErrorCode, Patch,
    Repository, Status, StatusEntry,
};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Conflict,
    Staged,
    Unstaged,
    Untracked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub group: Group,
    pub change: Change,
    pub path: PathBuf,
    pub previous: Option<PathBuf>,
}

impl FileChange {
    pub(super) fn collect(entry: &StatusEntry<'_>, out: &mut Vec<Self>) {
        let s = entry.status();
        let mut push = |group, change, delta: git2::DiffDelta<'_>| {
            let Some(path) = delta.new_file().path() else {
                return;
            };
            let previous = delta
                .old_file()
                .path()
                .filter(|p| *p != path)
                .map(Path::to_owned);
            out.push(Self {
                group,
                change,
                path: path.into(),
                previous,
            });
        };
        if s.is_conflicted() {
            if let Some(d) = entry.index_to_workdir().or_else(|| entry.head_to_index()) {
                push(Group::Conflict, Change::Conflict, d);
            }
            return;
        }
        if let Some(d) = entry.head_to_index() {
            push(
                Group::Staged,
                Change::from_status(
                    s & (Status::INDEX_NEW
                        | Status::INDEX_MODIFIED
                        | Status::INDEX_DELETED
                        | Status::INDEX_RENAMED
                        | Status::INDEX_TYPECHANGE),
                ),
                d,
            );
        }
        if let Some(d) = entry.index_to_workdir() {
            push(
                if s.is_wt_new() {
                    Group::Untracked
                } else {
                    Group::Unstaged
                },
                Change::from_status(
                    s & (Status::WT_NEW
                        | Status::WT_MODIFIED
                        | Status::WT_DELETED
                        | Status::WT_RENAMED
                        | Status::WT_TYPECHANGE),
                ),
                d,
            );
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub preview: String,
    fingerprint: git2::Oid,
    index: usize,
}

#[derive(Clone, Debug)]
pub enum Action {
    Stage,
    Unstage,
    Discard,
    Hunks,
    Apply(Hunk),
}

fn check_path(root: &Path, path: &Path) -> Result<()> {
    use std::path::Component;
    ensure!(
        !path.as_os_str().is_empty()
            && path.components().all(|c| matches!(c, Component::Normal(_))),
        "Invalid repository path"
    );
    let mut dir = root.to_owned();
    for part in path.parent().unwrap() {
        dir.push(part);
        match fs::symlink_metadata(&dir) {
            Ok(m) => ensure!(m.is_dir(), "Parent folder changed. Refresh and try again."),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

fn check_filters(repo: &Repository, path: &Path) -> Result<()> {
    for name in ["filter", "working-tree-encoding"] {
        let attr = repo.get_attr_bytes(path, name, AttrCheckFlags::FILE_THEN_INDEX)?;
        ensure!(
            matches!(
                AttrValue::from_bytes(attr),
                AttrValue::Unspecified | AttrValue::False
            ),
            "This file uses a Git {name} attribute. Use system Git to preserve its conversion rules."
        );
    }
    Ok(())
}

fn restore_index(repo: &Repository, file: &FileChange) -> Result<()> {
    // Copy exact tree entries. A pathspec reset can also match unrelated names.
    let mut original = git2::Index::new()?;
    match repo.head() {
        Ok(head) => original.read_tree(&head.peel_to_tree()?)?,
        Err(e) if e.code() == ErrorCode::UnbornBranch => {}
        Err(e) => return Err(e.into()),
    }
    let mut index = repo.index()?;
    for path in std::iter::once(&file.path).chain(file.previous.iter()) {
        if let Some(entry) = original.get_path(path, 0) {
            index.add(&entry)?;
        } else if index.get_path(path, 0).is_some() {
            index.remove(path, 0)?;
        }
    }
    index.write()?;
    Ok(())
}

fn hunks(repo: &Repository, file: &FileChange, selected: Option<&Hunk>) -> Result<Vec<Hunk>> {
    ensure!(
        file.change == Change::Modified,
        "Only tracked text modifications support individual hunks"
    );
    let mut opts = DiffOptions::new();
    opts.disable_pathspec_match(true).pathspec(&file.path);
    let diff = if file.group == Group::Staged {
        // Apply the inverse of the staged patch to the index to unstage a hunk.
        opts.reverse(true);
        let tree = repo.head()?.peel_to_tree()?;
        repo.diff_tree_to_index(Some(&tree), None, Some(&mut opts))?
    } else {
        repo.diff_index_to_workdir(None, Some(&mut opts))?
    };
    ensure!(
        diff.deltas().len() == 1,
        "The file changed. Refresh and try again."
    );
    let mut patch = Patch::from_diff(&diff, 0)?.context("No text hunks for this file")?;
    ensure!(patch.num_hunks() > 0, "No text hunks for this file");
    let fingerprint = git2::Oid::hash_object(git2::ObjectType::Blob, patch.to_buf()?.as_ref())?;
    if let Some(h) = selected {
        ensure!(
            h.fingerprint == fingerprint && h.index < patch.num_hunks(),
            "The patch changed. Review the hunks again."
        );
        let mut n = 0;
        let mut options = ApplyOptions::new();
        options.hunk_callback(|_| {
            let take = n == h.index;
            n += 1;
            take
        });
        repo.apply(&diff, ApplyLocation::Index, Some(&mut options))?;
        return Ok(vec![]);
    }
    (0..patch.num_hunks())
        .map(|index| {
            let (header, lines) = patch.hunk(index)?;
            let mut preview = String::from_utf8_lossy(header.header()).into_owned();
            for line in 0..lines {
                let l = patch.line_in_hunk(index, line)?;
                // EOF markers already include a newline and the patch annotation.
                if matches!(l.origin(), ' ' | '+' | '-') {
                    preview.push(l.origin());
                }
                preview.push_str(&String::from_utf8_lossy(l.content()));
            }
            Ok(Hunk {
                preview,
                fingerprint,
                index,
            })
        })
        .collect()
}

/// Stage the displayed saved changes in one index write. A rejected path
/// leaves the on-disk index untouched, including previously staged changes.
pub fn stage_all(root: &Path, expected: &[FileChange]) -> Result<()> {
    let snapshot = Snapshot::read(root)?;
    ensure!(
        snapshot.files == expected,
        "Git status changed. Review the files again."
    );
    ensure!(
        !expected.iter().any(|f| f.group == Group::Conflict),
        "Resolve conflicts individually before staging all changes"
    );
    let repo = Repository::open(root)?;
    let mut index = repo.index()?;
    for file in expected.iter().filter(|f| f.group != Group::Staged) {
        check_path(root, &file.path)?;
        check_filters(&repo, &file.path)?;
        match fs::symlink_metadata(root.join(&file.path)) {
            Ok(m) => {
                ensure!(
                    !m.is_dir(),
                    "Use Git directly for directories and submodules"
                );
                index.add_path(&file.path)?;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => index.remove_path(&file.path)?,
            Err(e) => return Err(e.into()),
        }
    }
    index.write()?;
    Ok(())
}

/// The caller confirms discard before submitting it. Always recheck group membership.
pub fn perform(root: &Path, file: &FileChange, action: Action) -> Result<Vec<Hunk>> {
    check_path(root, &file.path)?;
    if let Some(old) = &file.previous {
        check_path(root, old)?;
    }
    ensure!(
        Snapshot::read(root)?.files.contains(file),
        "Git status changed. Review the file again."
    );
    let repo = Repository::open(root)?;
    let path = root.join(&file.path);
    let metadata = match fs::symlink_metadata(&path) {
        Ok(m) => Some(m),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    ensure!(
        !metadata.as_ref().is_some_and(|m| m.is_dir()),
        "Use Git directly for directories and submodules"
    );
    match action {
        Action::Stage if file.group != Group::Staged => {
            check_filters(&repo, &file.path)?;
            let mut index = repo.index()?;
            if metadata.is_some() {
                index.add_path(&file.path)?;
            } else {
                index.remove_path(&file.path)?;
            }
            index.write()?;
        }
        Action::Unstage if file.group == Group::Staged => restore_index(&repo, file)?,
        Action::Discard if file.group == Group::Untracked => {
            let trash = trash::TrashContext::new();
            #[cfg(target_os = "macos")]
            let trash = {
                use trash::macos::{DeleteMethod, TrashContextExtMacos};
                let mut trash = trash;
                trash.set_delete_method(DeleteMethod::NsFileManager);
                trash
            };
            trash.delete_all([path])?;
        }
        Action::Discard if file.group == Group::Unstaged => {
            check_filters(&repo, &file.path)?;
            let mut index = repo.index()?;
            ensure!(
                index.get_path(&file.path, 0).is_some(),
                "No staged version to restore"
            );
            let mut checkout = git2::build::CheckoutBuilder::new();
            checkout
                .force()
                .disable_pathspec_match(true)
                .path(&file.path);
            repo.checkout_index(Some(&mut index), Some(&mut checkout))?;
        }
        Action::Hunks | Action::Apply(_) => {
            check_filters(&repo, &file.path)?;
            return hunks(
                &repo,
                file,
                if let Action::Apply(ref h) = action {
                    Some(h)
                } else {
                    None
                },
            );
        }
        _ => bail!("This action is unavailable for the current Git status"),
    }
    Ok(vec![])
}

/// Only call after checking Workspace Trust. System Git honors hooks and signing.
pub fn commit(root: &Path, message: &str) -> Result<()> {
    ensure!(!message.trim().is_empty(), "Enter a commit message");
    let current = Snapshot::read(root)?;
    ensure!(
        !current.files.iter().any(|f| f.group == Group::Conflict),
        "Resolve conflicts before committing"
    );
    ensure!(
        current.files.iter().any(|f| f.group == Group::Staged),
        "Stage changes before committing"
    );
    system_git(root, &["commit", "-m", message]).map(|_| ())
}

pub(super) fn system_git(root: &Path, args: &[&str]) -> Result<String> {
    run_git(root, args, false)
}

pub(super) fn run_git(root: &Path, args: &[&str], background: bool) -> Result<String> {
    let mut command = Command::new("git");
    if background {
        command
            .env("LC_ALL", "C")
            .env("GIT_ASKPASS", "")
            .env("SSH_ASKPASS_REQUIRE", "never")
            .env("GCM_INTERACTIVE", "never")
            .args(["-c", "credential.interactive=false"]);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let output = command
        .current_dir(root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(args)
        .output()
        .context("Could not start system Git")?;
    ensure!(
        output.status.success(),
        "Git operation failed ({})\n{}{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
    .trim()
    .to_owned())
}
