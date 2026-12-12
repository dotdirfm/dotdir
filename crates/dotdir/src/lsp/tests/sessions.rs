//! See the parent `tests` module for shared helpers.
use super::*;

use crate::lsp::sessions::{Provider, Sessions};

fn peer(id: u64) -> (Rc<Connection>, mpsc::Receiver<Event>) {
    let (events, receiver) = mpsc::channel();
    let connection = Rc::new(Connection {
        protocol: Protocol::ExtensionHost,
        id,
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
    (connection, receiver)
}

#[test]
fn active_workspace_protects_only_its_extension_and_trust_scope() {
    let mut sessions = Sessions::default();
    let project = Project {
        root: "workspace".into(),
        trusted: true,
        detached: None,
    };
    let ext = Provider::Extension("fixture".into());
    let open = |id, _: &Project| peer(id).0;
    let active = sessions.connect(ext.clone(), project.clone(), open);
    sessions.activate("fixture", project.clone());
    let native = sessions.connect(
        Provider::Native {
            id: "fixture".into(),
            partition: None,
        },
        project.clone(),
        open,
    );
    let restricted = sessions.connect(
        ext.clone(),
        Project {
            trusted: false,
            ..project.clone()
        },
        open,
    );
    let deadline = Instant::now();
    for c in [&active, &native, &restricted] {
        c.idle_until.set(Some(deadline));
    }
    sessions.expire(deadline);
    assert!(!native.running() && !restricted.running());
    sessions.retire_unused(active.id);
    assert!(active.running());
    sessions.leave_workspace();
    sessions.expire(active.idle_until.get().unwrap());
    assert!(!active.running());
    let replacement = sessions.connect(ext, project, open);
    assert_ne!(replacement.id, active.id);
    sessions.reset();
    assert!(!replacement.running());
    assert!(sessions.allocate_id() > replacement.id);
}

#[test]
fn virtual_providers_share_edits_but_own_their_transports() {
    let temp = tempfile::tempdir().unwrap();
    let mut servers = LanguageServers::new(temp.path().into(), ExtensionLogs::default(), |_| {});
    let root = crate::archive::Archive::mount_location(
        temp.path().join("project.zip").into(),
        &dotdir_zip::ZIP,
    )
    .unwrap();
    let path = root.resolve_archive_member("index.ts").unwrap();
    let mut peers = Vec::new();
    for provider in ["primary", "companion"] {
        let session = servers
            .sessions
            .connect_virtual(root.clone(), provider, |id, root| {
                let (mut connection, receiver) = peer(id);
                Rc::get_mut(&mut connection).unwrap().virtual_workspace =
                    Some(Arc::new(Workspace::new(
                        root.clone(),
                        temp.path(),
                        id,
                        Filesystems::new(Default::default()),
                        servers.virtual_files.clone(),
                    )?));
                peers.push((connection.clone(), receiver));
                Ok(connection)
            })
            .unwrap();
        let same = servers
            .sessions
            .connect_virtual(root.clone(), provider, |_, _| {
                panic!("restarted a live provider")
            })
            .unwrap();
        assert!(Rc::ptr_eq(&session, &same));
    }
    assert_ne!(peers[0].0.id, peers[1].0.id);
    servers.virtual_text(&path, Some(Rope::from("edited")));
    servers.virtual_text(&path, None);
    for (_, receiver) in &peers {
        assert!(matches!(receiver.try_recv(), Ok(Event::VirtualChanged(_))));
        assert!(matches!(receiver.try_recv(), Ok(Event::VirtualChanged(_))));
    }
    let remote = Location::Provider(
        crate::filesystems::ProviderPath::parse("webdav://one/main.ts")
            .unwrap()
            .unwrap(),
    );
    let remote = servers
        .sessions
        .connect_virtual(remote, "primary", |id, _| Ok(peer(id).0))
        .unwrap();
    servers.disconnect_remote();
    assert!(!remote.running());
    assert_eq!(servers.sessions.mounted_at(&root).count(), 2);
    servers.restart_session(peers[0].0.id);
    assert!(!peers[0].0.running() && peers[1].0.running());
    peers[1].0.stop();
    let new = servers
        .sessions
        .connect_virtual(root, "companion", |id, _| Ok(peer(id).0))
        .unwrap();
    assert_ne!(peers[1].0.id, new.id);
    drop(servers);
    assert!(!new.running());
}

#[test]
fn closing_the_last_buffer_starts_a_cancelable_shutdown_deadline() {
    let (connection, receiver) = peer(1);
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
