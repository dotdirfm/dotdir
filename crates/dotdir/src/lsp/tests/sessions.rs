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
        launch_stop: Default::default(),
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

#[test]
fn shared_native_leases_route_by_window_and_close_on_last_view() {
    let pool = NativePool::default();
    let project = Project {
        root: "work".into(),
        trusted: true,
        detached: None,
    };
    let provider = Provider::Native {
        id: "fixture".into(),
        partition: None,
    };
    let (connection, events) = peer(42);
    let mut dispatch = None;
    let a = pool.acquire(
        provider.clone(),
        project.clone(),
        1,
        "{}".into(),
        |_, notify| {
            dispatch = Some(notify);
            connection.clone()
        },
    );
    let b = pool.acquire(provider.clone(), project.clone(), 1, "{}".into(), |_, _| {
        panic!("duplicate launch")
    });
    assert!(Rc::ptr_eq(&a, &b));
    for (trusted, options, revision, partition) in [
        (false, "{}", 1, None),
        (true, "{x}", 1, None),
        (true, "{}", 2, None),
        (true, "{}", 1, Some("other".to_string())),
    ] {
        let c = pool.acquire(
            Provider::Native {
                id: "fixture".into(),
                partition,
            },
            Project {
                trusted,
                ..project.clone()
            },
            revision,
            options.into(),
            |id, _| peer(id).0,
        );
        assert!(!Rc::ptr_eq(&a, &c));
    }
    let (tx, rx) = mpsc::channel();
    let listener = move |window| -> Notify {
        let tx = tx.clone();
        Arc::new(move |n| match n {
            Notice::Ready { document, .. } | Notice::Diagnostics { document, .. } => {
                tx.send((window, document)).unwrap()
            }
            _ => panic!(),
        })
    };
    let open = |session: &shared::Session, id, window, text: &str| {
        session.open(
            id,
            "file:///a.ts".into(),
            Rope::from(text),
            "typescript",
            None,
            listener(window),
        )
    };
    let first = open(&a, 12, 1, "original").unwrap();
    let second = open(&b, 23, 2, "original").unwrap();
    assert!(open(&b, 45, 2, "recovered").is_none());
    let Event::Open { id, .. } = events.try_recv().unwrap() else {
        panic!()
    };
    assert!(events.try_recv().is_err());
    let dispatch = dispatch.unwrap();
    dispatch(Notice::Ready {
        session: 42,
        document: id,
    });
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), [(1, 12), (2, 23)]);
    first.change(Rope::from("new"));
    second.change(Rope::from("new"));
    assert_eq!(second.revision(), 2);
    assert!(matches!(
        events.try_recv(),
        Ok(Event::Change { revision: 2, .. })
    ));
    let mut one = Sessions::default();
    let mut two = Sessions::default();
    one.track(provider.clone(), project.clone(), a);
    two.track(provider, project, b);
    first.close();
    one.reset();
    drop(first);
    assert!(connection.running() && events.try_recv().is_err());
    dispatch(Notice::Diagnostics {
        session: 42,
        document: id,
        revision: 2,
        items: vec![],
    });
    assert_eq!(rx.try_iter().collect::<Vec<_>>(), [(2, 23)]);
    drop(second);
    assert!(matches!(events.try_recv(),Ok(Event::Close(wire)) if wire==id));
    two.reset();
    assert!(!connection.running());
}

#[test]
fn separate_native_partitions_receive_rename_once_each() {
    let (mut a, events_a) = peer(11);
    let (mut b, events_b) = peer(12);
    for c in [&mut a, &mut b] {
        Rc::get_mut(c).unwrap().protocol = Protocol::Standard;
    }
    let mut listeners = RenameListeners::default();
    listeners.include(&a);
    listeners.include(&a);
    listeners.include(&b);
    let root = tempfile::tempdir().unwrap();
    listeners.notify(&root.path().join("before"), &root.path().join("after"), &[]);
    for events in [events_a, events_b] {
        assert!(matches!(events.try_recv(), Ok(Event::FilesRenamed { .. })));
        assert!(events.try_recv().is_err());
    }
}

#[test]
fn advertised_quick_fixes_can_target_healthy_text() {
    let (mut connection, _rx) = peer(1);
    Rc::get_mut(&mut connection).unwrap().protocol = Protocol::Standard;
    let b = Buffer::open(
        1,
        "file:///test".into(),
        Rope::from("a"),
        "fixture",
        connection,
    )
    .unwrap();
    let range = Range::new(Position::new(0, 0), Position::new(0, 1));
    assert!(b.native_action_params(range, "quickfix").is_none());
    b.providers.borrow_mut().supported_code_action = "quickfix.update".into();
    let params = b.native_action_params(range, "quickfix").unwrap();
    assert_eq!(
        params["context"],
        json!({"only":["quickfix"],"diagnostics":[]})
    );
}
