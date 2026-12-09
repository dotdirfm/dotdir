//! See the parent `tests` module for shared helpers.
use super::*;

#[test]
fn closing_the_last_buffer_starts_a_cancelable_shutdown_deadline() {
    let (events, receiver) = mpsc::channel();
    let connection = Rc::new(Connection {
        protocol: Protocol::ExtensionHost,
        id: 1,
        root: PathBuf::new(),
        extension: "fixture".into(),
        name: "fixture".into(),
        events: Transport::Process(events),
        documents: Cell::new(0),
        idle_until: Cell::new(None),
        running: Arc::new(AtomicBool::new(true)),
        commands: Default::default(),
        virtual_workspace: None,
    });
    let open = |id| {
        Buffer::open(
            id,
            format!("file:///{id}"),
            Rope::from(""),
            "fixture",
            connection.clone(),
        )
        .unwrap()
    };
    let a = open(1);
    let b = open(2);
    a.close();
    assert!(connection.idle_until.get().is_none());
    b.close();
    let deadline = connection.idle_until.get().unwrap();
    assert!(connection.retain_until_idle(deadline - Duration::from_millis(1)));
    let c = open(3);
    assert!(connection.retain_until_idle(deadline));
    // GPUI can release already-closed editor handles later.
    drop((a, b));
    assert!(connection.idle_until.get().is_none());
    drop(c);
    assert!(!connection.retain_until_idle(connection.idle_until.get().unwrap()));
    assert!(matches!(receiver.try_iter().last(), Some(Event::Stop)));
}

#[test]
fn workspace_markers_choose_nearest_matching_directory_for_the_language() {
    let temp = tempfile::tempdir().unwrap();
    let package = temp.path().join("extensions/fixture");
    fs::create_dir_all(&package).unwrap();
    fs::write(
        package.join("package.json"),
        r#"{"publisher":"test","name":"fixture","version":"1.0.0","main":"main.js"}"#,
    )
    .unwrap();
    let extensions =
        extension_adapter::discover(&temp.path().join("extensions"), &Default::default());
    let mut markers = WorkspaceMarkers::bundled();
    markers
        .register(json!({"api_version": 1, "workspaceRootMarkers": [
            {"languages": ["fixture"], "files": ["project.cfg"]}
        ]}))
        .unwrap();
    let project = temp.path().join("project");
    let nested = project.join("packages/nested");
    let file = nested.join("src/code");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::create_dir(project.join(".git")).unwrap();
    fs::write(project.join("package.json"), "{}").unwrap();
    fs::write(nested.join("tsconfig.json"), "{}").unwrap();
    let root = |language| {
        Project::for_extension(&file, &extensions[0], markers.files(language))
            .unwrap()
            .root
    };
    assert_eq!(
        Project::marked_root(&file, None, markers.files("typescript")),
        Some(nested.clone())
    );
    assert!(
        Project::marked_root(
            &temp.path().join("loose.ts"),
            None,
            markers.files("typescript")
        )
        .is_none()
    );
    assert_eq!(root("typescript"), nested);
    assert_eq!(root("svelte"), nested);
    assert_eq!(root("fixture"), project);
    fs::write(nested.join("project.cfg"), "").unwrap();
    assert_eq!(root("fixture"), nested);
    fs::remove_file(nested.join("tsconfig.json")).unwrap();
    assert_eq!(root("typescript"), project);
    fs::create_dir(nested.join(".git")).unwrap();
    assert_eq!(root("typescript"), nested);
}

#[test]
fn uses_manifest_workspace_markers_and_isolates_detached_files() {
    let temp = tempfile::tempdir().unwrap();
    let package = temp.path().join("extensions/fixture.language");
    fs::create_dir_all(&package).unwrap();
    fs::write(package.join("package.json"), json!({
            "publisher": "fixture", "name": "language", "version": "1.0.0", "main": "./main.js",
            "activationEvents": ["workspaceContains:project.toml", "workspaceContains:*/project.toml"],
            "contributes": {"languages": [{"id": "fixture", "extensions": [".src"]}]}
        }).to_string()).unwrap();
    let extensions = extension_adapter::discover(
        &temp.path().join("extensions"),
        &extension_adapter::Settings::default(),
    );
    let extension = &extensions[0];
    let root = temp.path().join("project");
    let path = root.join("src/lib.src");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(root.join("project.toml"), "").unwrap();
    assert_eq!(
        extension.language_for(&path, &Default::default()),
        Some("fixture")
    );
    assert_eq!(
        Project::for_extension(&path, extension, &[]),
        Some(Project {
            trusted: false,
            root,
            detached: None
        })
    );
    let standalone = temp.path().join("example.src");
    assert_eq!(
        Project::for_extension(&standalone, extension, &[]),
        Some(Project {
            trusted: false,
            root: temp.path().into(),
            detached: Some(standalone),
        })
    );
}
