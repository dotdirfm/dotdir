use dotdir_git::{
    Action, Change, Comparison, FileChange, Group, Line, Snapshot, commit, compare, discover,
    perform,
};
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
fn recent_commits_follow_the_requested_tip_and_first_parent() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    git(&root, &["init", "-b", "main"]);
    assert!(Snapshot::read(&root).unwrap().head.is_none());
    git(&root, &["commit", "--allow-empty", "-m", "root"]);
    git(&root, &["switch", "-c", "topic"]);
    git(&root, &["commit", "--allow-empty", "-m", "topic"]);
    git(&root, &["switch", "main"]);
    git(&root, &["commit", "--allow-empty", "-m", "main"]);
    let old_head = Snapshot::read(&root).unwrap().head.unwrap();
    git(&root, &["merge", "--no-ff", "-m", "merge topic", "topic"]);

    let head = Snapshot::read(&root).unwrap().head.unwrap();
    let recent = dotdir_git::recent_commits(&root, &head, 2).unwrap();
    assert_eq!(recent.len(), 2);
    assert_eq!(recent[0].id, head);
    assert_eq!(recent[0].summary, "merge topic");
    assert_eq!(recent[0].author, "Fixture");
    assert!(recent[0].merge);
    assert_eq!(recent[1].id, old_head);
    assert_eq!(recent[1].summary, "main");
    assert!(!recent[1].merge);

    let previous = dotdir_git::recent_commits(&root, &old_head, 10).unwrap();
    assert_eq!(previous.len(), 2);
    assert_eq!(previous[1].summary, "root");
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
    assert_eq!(status.files[0].group, Group::Conflict);
    assert!(commit(&root, "unresolved").is_err());
    fs::write(&file, "resolved").unwrap();
    perform(&root, &status.files[0], Action::Stage).unwrap();
    assert_eq!(Snapshot::read(&root).unwrap().files[0].group, Group::Staged);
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

fn fixture() -> tempfile::TempDir {
    let t = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
    let r = t.path();
    git(r, &["init", "-b", "main"]);
    for (k, v) in [
        ("user.name", "Fixture"),
        ("user.email", "test@example.org"),
        ("commit.gpgsign", "false"),
        ("core.autocrlf", "false"),
        ("core.hooksPath", ".git/hooks"),
    ] {
        git(r, &["config", k, v]);
    }
    t
}

fn file(r: &Path, g: Group, p: &str) -> FileChange {
    Snapshot::read(r)
        .unwrap()
        .files
        .into_iter()
        .find(|f| f.group == g && f.path == Path::new(p))
        .unwrap()
}
fn staged(r: &Path, p: &str) -> String {
    let repo = git2::Repository::open(r).unwrap();
    let id = repo.index().unwrap().get_path(Path::new(p), 0).unwrap().id;
    String::from_utf8(repo.find_blob(id).unwrap().content().to_vec()).unwrap()
}

#[test]
fn stages_and_unstages_individual_hunks_and_rejects_stale_patches() {
    let t = fixture();
    let r = t.path();
    let original = (0..30).map(|n| format!("line {n}\n")).collect::<String>();
    fs::write(r.join("a"), &original).unwrap();
    git(r, &["add", "a"]);
    commit(r, "base").unwrap();
    let first = original.replace("line 0", "first");
    let both = first.replace("line 29", "last");
    fs::write(r.join("a"), &both).unwrap();
    let f = file(r, Group::Unstaged, "a");
    let h = perform(r, &f, Action::Hunks).unwrap();
    assert_eq!(h.len(), 2);
    perform(r, &f, Action::Apply(h[0].clone())).unwrap();
    assert_eq!(staged(r, "a"), first);
    assert!(perform(r, &f, Action::Apply(h[1].clone())).is_err());
    perform(r, &f, Action::Stage).unwrap();
    let f = file(r, Group::Staged, "a");
    let h = perform(r, &f, Action::Hunks).unwrap();
    perform(r, &f, Action::Apply(h[1].clone())).unwrap();
    assert_eq!(staged(r, "a"), first);
    commit(r, "only first").unwrap();
    assert_eq!(fs::read_to_string(r.join("a")).unwrap(), both);
    assert_eq!(staged(r, "a"), first);
}

#[test]
fn discard_restores_index_literally_and_unstage_preserves_worktree() {
    let t = fixture();
    let r = t.path();
    for p in ["[a]", "a"] {
        fs::write(r.join(p), p).unwrap();
    }
    let f = file(r, Group::Untracked, "[a]");
    perform(r, &f, Action::Stage).unwrap();
    assert!(perform(r, &f, Action::Discard).is_err());
    perform(r, &file(r, Group::Staged, "[a]"), Action::Unstage).unwrap();
    assert!(commit(r, "empty").is_err());
    git(r, &["add", "."]);
    commit(r, "base").unwrap();
    fs::write(r.join("[a]"), "index").unwrap();
    perform(r, &file(r, Group::Unstaged, "[a]"), Action::Stage).unwrap();
    for p in ["[a]", "a"] {
        fs::write(r.join(p), "later").unwrap();
    }
    perform(r, &file(r, Group::Unstaged, "[a]"), Action::Discard).unwrap();
    assert_eq!(fs::read_to_string(r.join("[a]")).unwrap(), "index");
    assert_eq!(fs::read_to_string(r.join("a")).unwrap(), "later");
    perform(r, &file(r, Group::Staged, "[a]"), Action::Unstage).unwrap();
    assert_eq!(staged(r, "[a]"), "[a]");
    assert_eq!(fs::read_to_string(r.join("[a]")).unwrap(), "index");
}

#[test]
fn unstaging_rename_restores_both_index_paths() {
    let t = fixture();
    let r = t.path();
    fs::write(r.join("old"), "content").unwrap();
    git(r, &["add", "."]);
    commit(r, "base").unwrap();
    git(r, &["mv", "old", "new"]);
    perform(r, &file(r, Group::Staged, "new"), Action::Unstage).unwrap();
    assert_eq!(staged(r, "old"), "content");
    file(r, Group::Untracked, "new");
    perform(r, &file(r, Group::Unstaged, "old"), Action::Stage).unwrap();
    file(r, Group::Staged, "old");
}

#[cfg(unix)]
#[test]
fn rejected_commit_reports_hook_output_and_keeps_staged_changes() {
    use std::os::unix::fs::PermissionsExt;
    let t = fixture();
    let r = t.path();
    fs::write(r.join("a"), "saved").unwrap();
    git(r, &["add", "a"]);
    let hook = r.join(".git/hooks/pre-commit");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\necho rejected-by-fixture >&2\nexit 1\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        commit(r, "attempt")
            .unwrap_err()
            .to_string()
            .contains("rejected-by-fixture")
    );
    assert_eq!(staged(r, "a"), "saved");
    file(r, Group::Staged, "a");
}

fn revisions(base: &str, target: &str) -> Comparison {
    Comparison::Revisions {
        base: base.into(),
        target: target.into(),
    }
}

#[test]
fn comparisons_refresh_saved_and_staged_changes_independently() {
    let t = fixture();
    let r = t.path();
    let path = r.join("[a]");
    let working = Comparison::Working("[a]".into());
    let index = Comparison::Staged {
        path: "[a]".into(),
        previous: None,
    };
    fs::write(&path, "initial\n").unwrap();
    fs::write(r.join("a"), "unrelated\n").unwrap();
    let first = compare(r, &working).unwrap();
    assert_eq!(first.stops, vec![0]);
    assert!(
        first.lines.iter().any(
            |l| matches!(l,Line::Text{old:None,new:Some(1),origin:'+',text} if text=="initial")
        )
    );
    perform(r, &file(r, Group::Untracked, "[a]"), Action::Stage).unwrap();
    assert!(compare(r, &working).unwrap().lines.is_empty());
    assert_eq!(compare(r, &index).unwrap().lines, first.lines);
    commit(r, "initial").unwrap();
    fs::write(&path, "staged\n").unwrap();
    git(r, &["--literal-pathspecs", "add", "[a]"]);
    fs::write(&path, "working\n").unwrap();
    let index_before = fs::read(r.join(".git/index")).unwrap();
    let changes = compare(r, &working).unwrap();
    assert!(
        changes
            .lines
            .iter()
            .any(|l| matches!(l,Line::Text{origin:'-',text,..} if text=="staged"))
    );
    assert!(
        changes
            .lines
            .iter()
            .any(|l| matches!(l,Line::Text{origin:'+',text,..} if text=="working"))
    );
    let staged = compare(r, &index).unwrap();
    assert!(
        staged
            .lines
            .iter()
            .any(|l| matches!(l,Line::Text{origin:'+',text,..} if text=="staged"))
    );
    fs::remove_file(&path).unwrap();
    assert!(matches!(
        &compare(r, &working).unwrap().lines[0],
        Line::File { new: None, .. }
    ));
    assert_eq!(compare(r, &index).unwrap(), staged);
    assert_eq!(fs::read(r.join(".git/index")).unwrap(), index_before);
}

#[test]
fn history_tracks_parent_renames_binary_and_change_navigation() {
    let t = fixture();
    let r = t.path();
    fs::write(r.join("old"), "same\n").unwrap();
    let lines = (0..30).map(|n| format!("line {n}\n")).collect::<String>();
    fs::write(r.join("text"), &lines).unwrap();
    git(r, &["add", "."]);
    commit(r, "initial").unwrap();
    git(r, &["tag", "base"]);
    let initial = compare(r, &revisions("", "HEAD")).unwrap();
    assert!(initial.parent.is_none());
    git(r, &["mv", "old", "new"]);
    let renamed = compare(
        r,
        &Comparison::Staged {
            path: "new".into(),
            previous: Some("old".into()),
        },
    )
    .unwrap();
    assert!(
        matches!(&renamed.lines[0],Line::File{old:Some(a),new:Some(b),status} if a==Path::new("old") && b==Path::new("new") && status=="Renamed")
    );
    fs::write(r.join("image"), b"\0binary").unwrap();
    fs::write(
        r.join("text"),
        lines.replace("line 0", "first").replace("line 29", "last"),
    )
    .unwrap();
    git(r, &["add", "."]);
    commit(r, "second").unwrap();
    let current = compare(r, &revisions("", "HEAD")).unwrap();
    assert_eq!(current, compare(r, &revisions("base", "main")).unwrap());
    assert_eq!(
        initial,
        compare(r, &revisions("", current.parent.as_ref().unwrap())).unwrap()
    );
    assert!(
        current
            .lines
            .iter()
            .any(|l| matches!(l,Line::Note(n) if n.contains(match dotdir_i18n::locale() { "ru" => "Двоичный", "zh-CN" => "二进制", _=>"Binary" })))
    );
    assert_eq!(current.stops.len(), 4);
    assert!(
        current
            .stops
            .iter()
            .all(|&i| matches!(current.lines[i], Line::File { .. } | Line::Hunk(_)))
    );
    assert!(compare(r, &revisions("missing", "HEAD")).is_err());
    assert!(
        compare(r, &revisions("HEAD", "HEAD"))
            .unwrap()
            .lines
            .is_empty()
    );
}

#[test]
fn branch_switch_protects_dirty_files_and_stashes_are_revalidated() {
    use dotdir_git::{Operation::*, RepositoryMenu, StashAction::*};
    let t = fixture();
    let r = t.path();
    let menu = || RepositoryMenu::read(r).unwrap();
    fs::write(r.join("a"), "base").unwrap();
    git(r, &["add", "."]);
    commit(r, "base").unwrap();
    Create("feature".into()).run(r, Some("main")).unwrap();
    assert_eq!(menu().current.as_deref(), Some("feature"));
    fs::write(r.join("a"), "feature").unwrap();
    git(r, &["add", "."]);
    commit(r, "feature").unwrap();
    Switch("main".into()).run(r, Some("feature")).unwrap();
    fs::write(r.join("a"), "dirty").unwrap();
    fs::write(r.join("new"), "untracked").unwrap();
    assert!(Switch("feature".into()).run(r, Some("main")).is_err());
    assert_eq!(fs::read_to_string(r.join("a")).unwrap(), "dirty");
    SaveStash {
        message: "first".into(),
        untracked: false,
    }
    .run(r, Some("main"))
    .unwrap();
    assert!(r.join("new").exists());
    let first = menu().stashes[0].clone();
    Stash(first.clone(), Apply).run(r, Some("main")).unwrap();
    SaveStash {
        message: "second".into(),
        untracked: true,
    }
    .run(r, Some("main"))
    .unwrap();
    assert!(!r.join("new").exists());
    assert!(Stash(first.clone(), Drop).run(r, Some("main")).is_err());
    assert_eq!(menu().stashes.len(), 2);
    Stash(menu().stashes[0].clone(), Pop)
        .run(r, Some("main"))
        .unwrap();
    assert_eq!(fs::read_to_string(r.join("new")).unwrap(), "untracked");
    assert_eq!(fs::read_to_string(r.join("a")).unwrap(), "dirty");
    Stash(first, Drop).run(r, Some("main")).unwrap();
    assert!(menu().stashes.is_empty());
}

#[test]
fn local_remote_publish_fetch_pull_track_and_refuse_divergence() {
    use dotdir_git::{Operation::*, RepositoryMenu};
    let t = fixture();
    let r = t.path();
    let remote = tempfile::tempdir().unwrap();
    git(remote.path(), &["init", "--bare", "-b", "main"]);
    git(
        r,
        &["remote", "add", "origin", remote.path().to_str().unwrap()],
    );
    let menu = || RepositoryMenu::read(r).unwrap();
    let origin = || menu().remotes[0].clone();
    let save = |root: &Path, name: &str| {
        fs::write(root.join(name), name).unwrap();
        git(root, &["add", "."]);
        git(root, &["commit", "-m", name]);
    };
    save(r, "initial");
    assert!(origin().publish);
    Push(origin()).run(r, Some("main")).unwrap();
    assert!(!origin().publish);
    let peer = tempfile::tempdir().unwrap();
    git(
        peer.path(),
        &["clone", remote.path().to_str().unwrap(), "."],
    );
    save(peer.path(), "incoming");
    git(peer.path(), &["push", "origin", "main", "main:topic"]);
    Fetch(origin()).run(r, Some("main")).unwrap();
    assert!(menu().tracking.contains(&"origin/topic".to_owned()));
    assert!(!r.join("incoming").exists());
    Pull(origin()).run(r, Some("main")).unwrap();
    assert!(r.join("incoming").exists());
    Track("origin/topic".into()).run(r, Some("main")).unwrap();
    assert_eq!(menu().current.as_deref(), Some("topic"));
    assert!(Push(origin()).run(r, Some("main")).is_err());
    Switch("main".into()).run(r, Some("topic")).unwrap();
    save(peer.path(), "theirs");
    git(peer.path(), &["push", "origin", "main"]);
    save(r, "ours");
    assert!(Pull(origin()).run(r, Some("main")).is_err());
    assert!(Push(origin()).run(r, Some("main")).is_err());
    assert!(r.join("ours").exists() && !r.join("theirs").exists());
}

#[test]
fn stage_all_rechecks_list_and_stages_additions_and_deletions() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    git(&root, &["init", "-b", "main"]);
    fs::write(root.join("old"), "old").unwrap();
    git(&root, &["add", "old"]);
    git(&root, &["commit", "-m", "initial"]);
    fs::remove_file(root.join("old")).unwrap();
    let stale = Snapshot::read(&root).unwrap();
    fs::write(root.join("new"), "new").unwrap();
    assert!(dotdir_git::stage_all(&root, &stale.files).is_err());
    let current = Snapshot::read(&root).unwrap();
    assert!(current.files.iter().all(|f| f.group != Group::Staged));
    dotdir_git::stage_all(&root, &current.files).unwrap();
    let staged = Snapshot::read(&root).unwrap();
    assert_eq!(staged.files.len(), 2);
    assert!(staged.files.iter().all(|f| f.group == Group::Staged));
}

#[test]
fn automatic_fetch_tracks_default_or_all_without_touching_local_work() {
    let upstream = fixture();
    let other = fixture();
    let local = fixture();
    let root = local.path();
    for dir in [upstream.path(), other.path(), root] {
        fs::write(dir.join("file"), "initial").unwrap();
        git(dir, &["add", "file"]);
        git(dir, &["commit", "-m", "base"]);
    }
    for (name, dir) in [("origin", other.path()), ("team", upstream.path())] {
        // All fixtures are siblings. Git interprets a Windows verbatim
        // drive path as an SSH remote because it contains a colon.
        assert_eq!(dir.parent(), root.parent());
        let remote = format!("../{}", dir.file_name().unwrap().to_str().unwrap());
        git(root, &["remote", "add", name, &remote]);
    }
    git(root, &["fetch", "team"]);
    git(root, &["reset", "--hard", "team/main"]);
    git(root, &["branch", "--set-upstream-to=team/main"]);
    fs::write(root.join("file"), "local edits").unwrap();
    fs::write(upstream.path().join("file"), "new").unwrap();
    git(upstream.path(), &["commit", "-am", "incoming"]);
    assert_eq!(Snapshot::read(root).unwrap().tracking, Some((0, 0)));
    dotdir_git::auto_fetch(root, false).unwrap();
    assert_eq!(Snapshot::read(root).unwrap().tracking, Some((0, 1)));
    let repo = git2::Repository::open(root).unwrap();
    assert!(repo.find_reference("refs/remotes/origin/main").is_err());
    dotdir_git::auto_fetch(root, true).unwrap();
    repo.find_reference("refs/remotes/origin/main").unwrap();
    assert_eq!(
        fs::read_to_string(root.join("file")).unwrap(),
        "local edits"
    );
    assert_eq!(Snapshot::read(root).unwrap().tracking, Some((0, 1)));
}

#[test]
fn auth_errors_pause_but_transient_network_errors_retry() {
    for message in [
        "Authentication failed",
        "Permission denied (publickey).",
        "could not read Username: terminal prompts disabled",
    ] {
        assert!(dotdir_git::authentication_failed(&anyhow::anyhow!(message)));
    }
    assert!(!dotdir_git::authentication_failed(&anyhow::anyhow!(
        "Could not resolve host"
    )));
}
