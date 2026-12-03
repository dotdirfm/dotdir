use dotdir_git::{Change, Snapshot, discover};
use std::{fs, path::Path, process::Command};

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(root)
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.org",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn changes_refresh_and_propagate_without_counting_directories() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    git(&root, &["init", "-b", "main"]);
    assert_eq!(Snapshot::read(&root).unwrap().branch, "main");
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join(".gitignore"), "ignored\n").unwrap();
    fs::write(root.join("src/a"), "initial").unwrap();
    git(&root, &["add", "."]);
    git(&root, &["commit", "-m", "first"]);
    git(&root, &["branch", "base"]);
    git(&root, &["branch", "--set-upstream-to=base"]);
    fs::write(root.join("src/a"), "modified").unwrap();
    fs::write(root.join("src/b"), "new").unwrap();
    fs::write(root.join("ignored"), "ignored").unwrap();
    let s = Snapshot::read(&root).unwrap();
    assert_eq!(s.count, 2);
    assert_eq!(s.change(&root.join("src/a")), Some(Change::Modified));
    assert_eq!(s.change(&root.join("src/b")), Some(Change::Untracked));
    assert_eq!(s.change(&root.join("src")), Some(Change::Mixed));
    assert_eq!(s.change(&root.join("ignored")), None);
    git(&root, &["add", "."]);
    assert_eq!(
        Snapshot::read(&root).unwrap().change(&root.join("src/b")),
        Some(Change::Added)
    );
    git(&root, &["commit", "-m", "second"]);
    let clean = Snapshot::read(&root).unwrap();
    assert_eq!(clean.count, 0);
    assert_eq!(clean.tracking, Some((1, 0)));
    git(&root, &["mv", "src/a", "src/renamed"]);
    let renamed = Snapshot::read(&root).unwrap();
    assert_eq!(
        renamed.change(&root.join("src/renamed")),
        Some(Change::Renamed)
    );
    assert_eq!(renamed.count, 1);
    git(&root, &["checkout", "--detach"]);
    assert!(
        Snapshot::read(&root)
            .unwrap()
            .branch
            .ends_with("(detached)")
    );
}

#[test]
fn discovery_follows_nested_repos_and_linked_worktrees() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let outer = root.join("outer");
    let inner = outer.join("inner");
    let linked = root.join("linked");
    git(&root, &["init", "-b", "main", "outer"]);
    git(&outer, &["commit", "--allow-empty", "-m", "initial"]);
    git(&outer, &["init", "inner"]);
    git(&outer, &["worktree", "add", "-b", "feature", "../linked"]);
    assert_eq!(discover(&root), None);
    assert_eq!(discover(&inner), Some(inner.clone()));
    assert_eq!(discover(&linked), Some(linked.clone()));
    assert_eq!(Snapshot::read(&linked).unwrap().branch, "feature");
    fs::create_dir(outer.join("src")).unwrap();
    assert_eq!(discover(&outer.join("src")), Some(outer));
}

#[test]
fn diverged_branches_and_conflicted_folders() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    git(&root, &["init", "-b", "main"]);
    fs::create_dir(root.join("src")).unwrap();
    let file = root.join("src/a");
    fs::write(&file, "base\n").unwrap();
    git(&root, &["add", "."]);
    git(&root, &["commit", "-m", "base"]);
    git(&root, &["checkout", "-b", "other"]);
    fs::write(&file, "other\n").unwrap();
    git(&root, &["commit", "-am", "other"]);
    git(&root, &["checkout", "main"]);
    fs::write(&file, "main\n").unwrap();
    git(&root, &["commit", "-am", "main"]);
    git(&root, &["branch", "--set-upstream-to=other"]);
    let merge = Command::new("git")
        .current_dir(&root)
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=test@example.org",
            "merge",
            "--no-commit",
            "other",
        ])
        .output()
        .unwrap();
    assert!(!merge.status.success());
    let status = Snapshot::read(&root).unwrap();
    assert_eq!(status.tracking, Some((1, 1)));
    assert_eq!(status.change(&file), Some(Change::Conflict));
    assert_eq!(status.change(&root.join("src")), Some(Change::Conflict));
}

#[cfg(unix)]
#[test]
fn reading_status_leaves_external_helpers_and_index_alone() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    git(&root, &["init", "-b", "main"]);
    fs::write(root.join("tracked"), "initial").unwrap();
    fs::write(root.join(".gitattributes"), "tracked filter=fixture\n").unwrap();
    git(&root, &["add", "."]);
    git(&root, &["commit", "-m", "initial"]);
    let hook = root.join(".git/hooks/pre-commit");
    fs::write(&hook, "#!/bin/sh\ntouch .git/helper-ran\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    git(
        &root,
        &["config", "filter.fixture.clean", ".git/hooks/pre-commit"],
    );
    git(
        &root,
        &["config", "core.fsmonitor", ".git/hooks/pre-commit"],
    );
    fs::write(root.join("tracked"), "changed content").unwrap();
    let index = fs::read(root.join(".git/index")).unwrap();

    let status = Snapshot::read(&root).unwrap();
    assert_eq!(status.change(&root.join("tracked")), Some(Change::Modified));
    assert!(!root.join(".git/helper-ran").exists());
    assert_eq!(fs::read(root.join(".git/index")).unwrap(), index);
}
