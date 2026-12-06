use dotdir_vcs_api::{Change, PROTOCOL_ARG, Request, Response, native_command, run};
use std::{fs, path::Path, process::Command, time::Duration};

fn checked(command: &mut Command) {
    run(command, None, Duration::from_secs(30)).unwrap();
}

fn request(root: &Path, request: Request) -> Response {
    let output = run(
        native_command(Path::new(env!("CARGO_BIN_EXE_dotdir-svn")))
            .arg(PROTOCOL_ARG)
            .arg(root),
        Some(&serde_json::to_vec(&request).unwrap()),
        Duration::from_secs(35),
    )
    .unwrap_or_else(|error| panic!("{request:?}: {error:#}"));
    serde_json::from_slice(&output).unwrap()
}

fn changes(root: &Path) -> Vec<(String, Change)> {
    let Response::Status(status) = request(root, Request::Status) else {
        panic!("Expected status")
    };
    status
        .files
        .into_iter()
        .map(|f| (f.path, f.change))
        .collect()
}

#[test]
#[ignore = "requires svn and svnadmin on PATH"]
fn local_working_copy_through_provider_protocol() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().join("repository");
    let working = temp.path().join("working");
    checked(Command::new("svnadmin").arg("create").arg(&repo));
    let url = url::Url::from_directory_path(&repo).unwrap();
    checked(
        Command::new("svn")
            .args(["checkout", url.as_str()])
            .arg(&working),
    );
    let file = "example @ file.txt";
    let fs_path = working.join(file);
    fs::write(&fs_path, "first line\n").unwrap();
    assert_eq!(changes(&working), [(file.to_owned(), Change::Untracked)]);
    request(&working, Request::Add { path: file.into() });
    assert_eq!(changes(&working), [(file.to_owned(), Change::Added)]);
    let Response::Text { text } = request(&working, Request::Diff { path: file.into() }) else {
        panic!("Expected diff")
    };
    assert!(text.contains("+first line"), "{text:?}");
    request(
        &working,
        Request::Commit {
            message: "Initial file".into(),
        },
    );
    assert!(changes(&working).is_empty());

    fs::write(&fs_path, "updated line\n").unwrap();
    assert_eq!(changes(&working), [(file.to_owned(), Change::Modified)]);
    let Response::Text { text } = request(&working, Request::Diff { path: file.into() }) else {
        panic!("Expected diff")
    };
    assert!(text.contains("+updated line"), "{text:?}");
    request(&working, Request::Revert { path: file.into() });
    assert_eq!(fs::read_to_string(&fs_path).unwrap(), "first line\n");

    let Response::History { revisions } = request(&working, Request::History) else {
        panic!("Expected history")
    };
    assert_eq!(revisions[0].summary, "Initial file");
    let Response::Text { text } = request(
        &working,
        Request::Revision {
            revision: revisions[0].number,
        },
    ) else {
        panic!("Expected revision diff")
    };
    assert!(text.contains("+first line"));

    fs::remove_file(&fs_path).unwrap();
    assert_eq!(changes(&working), [(file.to_owned(), Change::Missing)]);
    request(&working, Request::DeleteMissing { path: file.into() });
    assert_eq!(changes(&working), [(file.to_owned(), Change::Deleted)]);
    let Response::Text { text } = request(&working, Request::Diff { path: file.into() }) else {
        panic!("Expected diff")
    };
    assert!(text.contains("-first line"), "{text:?}");
    request(&working, Request::Update);
    assert_eq!(changes(&working), [(file.to_owned(), Change::Deleted)]);
}
