//! See the parent `tests` module for shared helpers.
use super::*;

#[test]
#[ignore = "requires the installed rust-analyzer extension"]
fn rust_inlay_hints_signature_help_and_symbol_navigation() {
    exercise_navigation();
}

#[test]
#[ignore = "requires the installed rust-analyzer extension"]
fn two_rust_projects_reload_independent_inlay_settings() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let settings = extension_adapter::Settings {
        enabled: vec!["rust-lang.rust-analyzer".into()],
        ..Default::default()
    };
    let packages = extension_adapter::discover(&installed_extensions_root(), &settings);
    let extension = packages
        .iter()
        .find(|e| e.id == "rust-lang.rust-analyzer")
        .context("Install rust-analyzer")?;
    let mut servers = LanguageServers::new(root.join("profile"), ExtensionLogs::default(), |_| {});
    let source = "fn sum(first:i32,second:i32)->i32 {first+second}\nfn main(){ let total = sum(10,20); println!(\"{total}\"); }\n";
    let write_settings = |project: &Path, types: bool| -> Result<()> {
        let values = json!({"rust-analyzer.inlayHints.typeHints.enable":types, "rust-analyzer.inlayHints.parameterHints.enable":!types});
        fs::write(
            crate::project_settings::path(project),
            serde_json::to_string_pretty(&values)?,
        )?;
        Ok(())
    };
    let mut buffers = vec![];
    for (i, name) in ["left", "right"].iter().enumerate() {
        let project = root.join(name);
        fs::create_dir_all(project.join("src"))?;
        fs::create_dir(project.join(".vscode"))?;
        fs::write(
            project.join("Cargo.toml"),
            format!("[package]\nname='{name}'\nversion='0.1.0'\nedition='2024'\n"),
        )?;
        let file = project.join("src/main.rs");
        fs::write(&file, source)?;
        write_settings(&project, i == 0)?;
        buffers.push(
            servers
                .attach_extension(
                    i as u64 + 1,
                    &file,
                    Rope::from(source),
                    "rust",
                    extension,
                    &settings,
                )
                .context("Rust workspace")?,
        );
    }
    assert_ne!(buffers[0].session(), buffers[1].session());
    for swap in [false, true] {
        for (i, buffer) in buffers.iter().enumerate() {
            let types = (i == 0) != swap;
            if swap {
                let project = buffer.workspace_root();
                write_settings(project, types)?;
                let change = crate::project_settings::poll(project.to_owned(), None)
                    .context("settings read")?;
                servers.configuration_changed(project, &change.values?);
            }
            let deadline = Instant::now() + Duration::from_secs(40);
            loop {
                let params = json!({"textDocument":{"uri":buffer.uri()},"range":{"start":Position::new(0,0),"end":Position::new(2,0)}});
                let hints = buffer
                    .request("textDocument/inlayHint", params)?
                    .recv_blocking()??;
                let hints = hints.as_array().context("Expected inlay hints")?;
                let has = |kind| hints.iter().any(|h| h["kind"].as_u64() == Some(kind));
                if has(1) == types && has(2) != types {
                    break;
                }
                ensure!(
                    Instant::now() < deadline,
                    "Wrong hints for {}: {hints:?}",
                    buffer.workspace_root().display()
                );
                std::thread::sleep(Duration::from_millis(150));
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires the installed rust-analyzer extension and nightly rustfmt"]
fn installed_rust_analyzer_formats_document_and_selection() {
    exercise_formatter();
}

#[test]
#[ignore = "requires the locally installed rust-analyzer extension"]
fn installed_rust_analyzer_serves_a_cargo_project() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname = \"dotdir_lsp_probe\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    let file = root.join("src/lib.rs");
    let helper = root.join("src/helper.rs");
    let broken = root.join("src/broken.rs");
    let source = "mod helper;\npub fn example() -> u32 {\n    helper::answer()\n}\nmod broken;\n";
    let saved_error = "fn broken() { let _ = ; }\n";
    fs::write(&file, source).unwrap();
    fs::write(
        &helper,
        "/// The answer for this example.\npub fn answer() -> u32 { 42 }\n",
    )
    .unwrap();
    fs::write(&broken, saved_error).unwrap();

    let (events, notices) = mpsc::channel();
    let extensions = extension_adapter::discover(
        &installed_extensions_root(),
        &extension_adapter::Settings::default(),
    );
    let cargo = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| dirs::home_dir().unwrap().join(".cargo"));
    let path = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(
        std::iter::once(cargo.join("bin")).chain(std::env::split_paths(&path)),
    )
    .unwrap();
    let mut settings = extension_adapter::Settings {
        enabled: vec!["rust-lang.rust-analyzer".into()],
        ..Default::default()
    };
    settings.configuration.insert(
        "rust-analyzer.server.extraEnv".into(),
        json!({"PATH": path.to_str().unwrap()}),
    );
    let (extension, language) =
        extension_adapter::language_extension(&extensions, &settings, &file).unwrap();
    let mut servers = LanguageServers::new(
        temp.path().into(),
        ExtensionLogs::default(),
        move |notice| {
            let _ = events.send(notice);
        },
    );
    let owner = extension.markers.owner(file.parent().unwrap()).unwrap();
    assert_eq!(owner, root);
    assert!(
        servers
            .activate_extension(extension, owner, true, &settings)
            .is_empty()
    );
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match notices
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap()
        {
            Notice::CommandsChanged => break,
            Notice::Failed { error, .. } => panic!("{error}"),
            _ => {}
        }
    }
    let buffer = servers
        .attach_extension(1, &file, Rope::from(source), language, extension, &settings)
        .expect("rust-analyzer VS Code client");
    assert_eq!(servers.sessions.local().count(), 1);
    assert_eq!(buffer.extension_id(), "rust-lang.rust-analyzer");
    let other = servers
        .attach_extension(
            2,
            &helper,
            Rope::from(fs::read_to_string(&helper).unwrap()),
            language,
            extension,
            &settings,
        )
        .expect("analyzer for second document");
    assert_eq!(buffer.session(), other.session());
    let broken = servers
        .attach_extension(
            3,
            &broken,
            Rope::from(saved_error),
            language,
            extension,
            &settings,
        )
        .expect("analyzer for the document with a compiler error");
    assert_eq!(buffer.session(), broken.session());
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match notices.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Notice::Diagnostics {
                document: 3, items, ..
            }) if items.iter().any(|item| {
                item.source.as_deref() == Some("rustc")
                    && item.severity == Some(lsp_types::DiagnosticSeverity::ERROR)
            }) =>
            {
                break;
            }
            Ok(Notice::Failed { error, .. }) => panic!("{error}"),
            Ok(_) => {}
            Err(error) => panic!("No Rust compiler diagnostic arrived: {error}"),
        }
    }

    let helper_uri = file_uri(&helper).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let definition = query(&buffer, "textDocument/definition", 2, 14);
        let hover = query(&buffer, "textDocument/hover", 2, 14);
        let completion = query(&buffer, "textDocument/completion", 2, 12);
        let understood = definition.to_string().contains(&helper_uri)
            && hover.to_string().contains("answer")
            && completion.to_string().contains("answer");
        if understood {
            assert!(serde_json::from_value::<GotoDefinitionResponse>(definition).is_ok());
            assert!(serde_json::from_value::<Hover>(hover).is_ok());
            let answer = completion["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| {
                    item["label"]
                        .as_str()
                        .is_some_and(|label| label.starts_with("answer"))
                })
                .unwrap();
            let resolved = buffer
                .request("completionItem/resolve", answer.clone())
                .unwrap()
                .recv_blocking()
                .unwrap()
                .unwrap();
            assert!(
                resolved["documentation"]
                    .to_string()
                    .contains("The answer for this example"),
                "{resolved}"
            );
            assert!(serde_json::from_value::<CompletionResponse>(completion).is_ok());
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Rust analysis was incomplete: {definition}, {hover}, {completion}"
        );
        std::thread::sleep(Duration::from_millis(200));
    }

    let expect_diagnostics = |revision, has_errors| {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            match notices
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap()
            {
                Notice::Diagnostics {
                    document: 1,
                    revision: actual,
                    items,
                    ..
                } if actual == revision => {
                    if items
                        .iter()
                        .any(|item| item.severity == Some(lsp_types::DiagnosticSeverity::ERROR))
                        == has_errors
                    {
                        break;
                    }
                }
                Notice::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
    };
    buffer.change(Rope::from(format!("{source}fn broken() {{ let _ = ; }}\n")));
    expect_diagnostics(2, true);
    buffer.change(Rope::from(source));
    expect_diagnostics(3, false);
    assert_eq!(fs::read_to_string(file).unwrap(), source);

    let text = buffer.text.borrow().clone();
    let view = buffer
        .execute_command("dotdir.view.rustDependencies", &text, 0, 0)
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        match notices
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap()
        {
            Notice::Prompt(update)
                if update
                    .request
                    .state
                    .as_ref()
                    .and_then(|s| s.rows.as_ref())
                    .is_some_and(|r| !r.is_empty()) =>
            {
                update.route.event(json!({"kind":"hide"}));
                break;
            }
            Notice::Failed { error, .. } => panic!("{error}"),
            _ => {}
        }
    }
    view.recv_blocking().unwrap().unwrap();
    let at = source.find("example").unwrap();
    let reply = buffer
        .execute_command("dotdir.hierarchy.outgoing-calls", &text, at, at)
        .unwrap();
    for label in ["answer", "Open answer"] {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if let Ok(result) = reply.try_recv() {
                panic!("expected hierarchy picker for {label}, got {result:?}")
            }
            match notices.recv_timeout(Duration::from_millis(100)) {
                Ok(Notice::Prompt(update)) => {
                    if let Some(row) = update
                        .request
                        .state
                        .as_ref()
                        .and_then(|s| s.rows.as_ref())
                        .and_then(|rows| rows.iter().find(|r| r.label == label))
                    {
                        update
                            .route
                            .event(json!({"kind":"selection","ids":[row.id]}));
                        update.route.event(json!({"kind":"accept"}));
                        break;
                    }
                }
                Ok(Notice::Failed { error, .. }) => panic!("{error}"),
                _ => {}
            }
            assert!(Instant::now() < deadline, "missing hierarchy item {label}");
        }
    }
    let result = reply.recv_blocking().unwrap().unwrap();
    assert!(
        result["location"]["uri"]
            .as_str()
            .unwrap()
            .ends_with("/helper.rs"),
        "{result}"
    );
    assert_eq!(result["location"]["range"]["start"]["line"], 1);
    if std::env::var_os("DOTDIR_TEST_WEBVIEW_EXE").is_some() {
        buffer
            .execute_command("rust-analyzer.viewCrateGraph", &text, 0, 0)
            .unwrap()
            .recv_blocking()
            .unwrap()
            .unwrap();
    }
    assert!(!query(&buffer, "textDocument/hover", 2, 14).is_null());

    buffer.change(Rope::from("pub fn sample() -> u32 { 1 + 2 }"));
    let edited = exercise_code_action(&buffer, &notices, Position::new(0, 27), "Flip binary");
    assert!(edited.contains("2 + 1"), "{edited}");
}

#[test]
#[ignore = "requires the installed Go extension, Go toolchain, gopls and Node.js"]
fn installed_go_serves_a_module_and_tracks_unsaved_edits() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let path = root.join("sample.go");
    let helper = root.join("helper.go");
    let source = "package sample\nfunc Value() int { return Answer() }\nvar _ = missingValue\n";
    fs::write(
        root.join("go.mod"),
        "module example.test/sample\n\ngo 1.21\n",
    )
    .unwrap();
    fs::write(&path, source).unwrap();
    fs::write(&helper, "package sample\nfunc Answer() int { return 42 }\n").unwrap();
    let settings = extension_adapter::Settings {
        enabled: vec!["golang.go".into()],
        ..Default::default()
    };
    let extensions = extension_adapter::discover(&installed_extensions_root(), &settings);
    let (extension, language) =
        extension_adapter::language_extension(&extensions, &settings, &path)
            .expect("the installed golang.go extension should handle .go files");
    let (events, notices) = mpsc::channel();
    let logs = ExtensionLogs::default();
    let mut servers = LanguageServers::new(root.join("profile"), logs.clone(), move |notice| {
        let _ = events.send(notice);
    });
    let buffer = servers
        .attach_extension(1, &path, Rope::from(source), language, extension, &settings)
        .unwrap();
    let expect_diagnostics = |revision, has_error| {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            match notices.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(Notice::Diagnostics {
                    document: 1,
                    revision: actual,
                    items,
                    ..
                }) if actual == revision
                    && if has_error {
                        items
                            .iter()
                            .any(|item| item.message.contains("undefined: missingValue"))
                    } else {
                        items.is_empty()
                    } =>
                {
                    break;
                }
                Ok(Notice::Failed { error, .. }) => panic!("{error}\n{}", logs.snapshot()),
                Ok(_) => {}
                Err(error) => panic!("Go diagnostics: {error}\n{}", logs.snapshot()),
            }
        }
    };
    expect_diagnostics(1, true);
    let position = source.lines().nth(1).unwrap().find("Answer").unwrap() as u32 + 2;
    let definition = query(&buffer, "textDocument/definition", 1, position);
    assert!(
        definition.to_string().contains(&file_uri(&helper).unwrap()),
        "{definition}"
    );
    let hover = query(&buffer, "textDocument/hover", 1, position);
    assert!(hover.to_string().contains("Answer() int"), "{hover}");
    let completion = query(&buffer, "textDocument/completion", 1, position);
    let items = completion["items"]
        .as_array()
        .or_else(|| completion.as_array())
        .unwrap();
    assert!(
        items.iter().any(|item| item["label"] == "Answer"),
        "{completion}"
    );
    buffer.change(Rope::from(source.replace("missingValue", "42")));
    expect_diagnostics(2, false);
    assert_eq!(fs::read_to_string(path).unwrap(), source);
}

#[test]
#[ignore = "requires Oxc, Node.js and DOTDIR_TEST_OXC_FILE in a project with oxlint"]
fn installed_oxc_lints_with_directory_tabs() {
    let temp = tempfile::tempdir().unwrap();
    let path = PathBuf::from(std::env::var_os("DOTDIR_TEST_OXC_FILE").unwrap());
    let original = fs::read(&path).unwrap();
    let settings = extension_adapter::Settings {
        enabled: vec!["oxc.oxc-vscode".into()],
        ..Default::default()
    };
    let extensions = extension_adapter::discover(&installed_extensions_root(), &settings);
    let extension = extensions
        .iter()
        .find(|e| e.id == "oxc.oxc-vscode")
        .unwrap();
    let (tx, rx) = mpsc::channel();
    let logs = ExtensionLogs::default();
    let mut servers = LanguageServers::new(temp.path().into(), logs.clone(), move |event| {
        let _ = tx.send(event);
    });
    let buffer = servers
        .attach_extension(
            1,
            &path,
            Rope::from("export const example = { repeated: 1, repeated: 2 };"),
            "typescript",
            extension,
            &settings,
        )
        .unwrap();
    let mut published = false;
    let mut warned = false;
    let deadline = Instant::now() + Duration::from_secs(45);
    loop {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(Notice::Window(peer, _)) if !published => {
                (peer.upgrade().unwrap().0)(json!({"kind":"editors","active":0,"panes":[[
                        {"id":10,"label":"folder"},
                        {"id":11,"label":"source","uri":buffer.uri(),"active":true}
                    ],[]]}));
                published = true;
            }
            Ok(Notice::Diagnostics {
                document: 1,
                revision: 1,
                items,
                ..
            }) if !warned && items.iter().any(|item| item.message.contains("repeated")) => {
                warned = true;
                buffer.change(Rope::from("export const example = { repeated: 1 };"));
            }
            Ok(Notice::Diagnostics {
                document: 1,
                revision: 2,
                items,
                ..
            }) if warned && items.is_empty() => break,
            Ok(Notice::Failed { error, .. }) => panic!("{error}\n{}", logs.snapshot()),
            Ok(_) => {}
            Err(error) => panic!(
                "Oxc diagnostics (warned={warned}): {error}\n{}",
                logs.snapshot()
            ),
        }
    }
    assert!(published);
    assert_eq!(fs::read(path).unwrap(), original);
}

#[test]
#[ignore = "requires the installed Svelte extension and Node.js"]
fn installed_svelte_with_directory_tabs() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let path = if let Some(file) = std::env::var_os("DOTDIR_TEST_SVELTE_FILE") {
        PathBuf::from(file)
    } else {
        fs::write(root.join("package.json"), "{}").unwrap();
        let path = root.join("App.svelte");
        fs::write(
            &path,
            "<script lang=\"ts\">let count = 1;</script><p>{count}</p>",
        )
        .unwrap();
        path
    };
    let source = fs::read_to_string(&path).unwrap();
    let name = source
        .split("let ")
        .skip(1)
        .filter_map(|s| s.split_whitespace().next())
        .find(|s| s.chars().all(char::is_alphanumeric))
        .unwrap();
    let offset = source.match_indices(name).nth(1).unwrap().0;
    let prefix = &source[..offset];
    let settings = extension_adapter::Settings {
        enabled: vec!["svelte.svelte-vscode".into()],
        ..Default::default()
    };
    let extensions = extension_adapter::discover(&installed_extensions_root(), &settings);
    let (extension, language) =
        extension_adapter::language_extension(&extensions, &settings, &path).unwrap();
    let (tx, rx) = mpsc::channel();
    let mut servers = LanguageServers::new(
        root.join("profile"),
        ExtensionLogs::default(),
        move |event| {
            let _ = tx.send(event);
        },
    );
    let b = servers
        .attach_extension(
            1,
            &path,
            Rope::from(source.as_str()),
            language,
            extension,
            &settings,
        )
        .unwrap();
    let mut published = false;
    let mut ready = false;
    let deadline = Instant::now() + Duration::from_secs(30);
    while !published || !ready {
        match rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap()
        {
            Notice::Window(peer, _) if !published => {
                (peer.upgrade().unwrap().0)(
                    json!({"kind":"editors","active":0,"panes":[[{"id":10,"label":"folder"},{"id":11,"label":"page","uri":b.uri(),"active":true}],[]]}),
                );
                published = true;
            }
            Notice::EditorProviders { providers, .. } if providers.references => ready = true,
            Notice::Failed { error, .. } => panic!("{error}"),
            _ => {}
        }
    }
    let hover = query(
        &b,
        "textDocument/hover",
        prefix.matches('\n').count() as u32,
        prefix.rsplit('\n').next().unwrap().encode_utf16().count() as u32 + 1,
    );
    assert!(!hover.is_null(), "{hover}");
    let links = query(
        &b,
        "textDocument/definition",
        prefix.matches('\n').count() as u32,
        prefix.rsplit('\n').next().unwrap().encode_utf16().count() as u32 + 1,
    );
    assert!(
        links.as_array().is_some_and(|items| !items.is_empty()),
        "{links}"
    );
}

#[test]
#[ignore = "requires the installed Svelte for VS Code extension and Node.js"]
fn installed_svelte_navigates_to_an_imported_component() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::create_dir(root.join("demo")).unwrap();
    fs::create_dir(root.join("src")).unwrap();
    let path = root.join("demo/App.svelte");
    let component = root.join("src/Child.svelte");
    fs::write(&component, "<button>Click</button>").unwrap();
    fs::write(root.join("package.json"), "{}").unwrap();
    let source =
        "<script lang=\"ts\">\nimport Child from '../src/Child.svelte';\n</script>\n<Child />";
    fs::write(&path, source).unwrap();
    let settings = extension_adapter::Settings {
        enabled: vec!["svelte.svelte-vscode".into()],
        ..Default::default()
    };
    let extensions = extension_adapter::discover(&installed_extensions_root(), &settings);
    let (extension, language) =
        extension_adapter::language_extension(&extensions, &settings, &path).unwrap();
    let (events, notices) = mpsc::channel();
    let mut servers = LanguageServers::new(
        root.join("profile"),
        ExtensionLogs::default(),
        move |event| {
            let _ = events.send(event);
        },
    );
    let buffer = servers
        .attach_extension(1, &path, Rope::from(source), language, extension, &settings)
        .unwrap();
    let child = servers
        .attach_extension(
            2,
            &component,
            Rope::from("<button>Click</button>"),
            language,
            extension,
            &settings,
        )
        .unwrap();
    assert_eq!(buffer.session(), child.session());
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match notices
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap()
        {
            Notice::EditorProviders { providers, .. } if providers.references => break,
            Notice::Failed { error, .. } => panic!("{error}"),
            _ => {}
        }
    }
    let locations = query(&buffer, "textDocument/definition", 3, 3);
    let links: Vec<LocationLink> = serde_json::from_value(locations).unwrap();
    assert!(
        links
            .iter()
            .any(|link| uri_to_path(&link.target_uri).as_ref() == Some(&component))
    );
}

#[test]
#[ignore = "requires the installed Svelte for VS Code extension and Node.js"]
fn installed_svelte_updates_unsaved_and_closed_importers_after_moves() {
    use crate::operations::{Operation, OperationEvent, OperationKind};
    use dotdir_core::copy::ConflictResolution;

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let path = root.join("App.svelte");
    let closed = root.join("other.ts");
    let component = root.join("Child.svelte");
    let folder = root.join("components");
    fs::create_dir(&folder).unwrap();
    fs::write(root.join("package.json"), "{}").unwrap();
    fs::write(root.join("tsconfig.json"), r#"{"include":["**/*.svelte","**/*.ts"],"compilerOptions":{"moduleResolution":"bundler","module":"esnext","allowJs":true}}"#).unwrap();
    let source = "<script lang=\"ts\">\nimport Child from './Child.svelte';\n</script>\n<Child />";
    let draft = format!("<!-- unsaved -->\n{source}");
    let peer = folder.join("Peer.svelte");
    fs::write(&peer, "<p>Peer</p>").unwrap();
    let other = "export { default as Child } from './Child.svelte'; export {default as Peer} from './components/Peer.svelte';\n";
    fs::write(&path, source).unwrap();
    fs::write(&component, "<button>Click</button>").unwrap();
    fs::write(&closed, other).unwrap();
    let settings = extension_adapter::Settings {
        enabled: vec!["svelte.svelte-vscode".into()],
        ..Default::default()
    };
    let extensions = extension_adapter::discover(&installed_extensions_root(), &settings);
    let (extension, language) =
        extension_adapter::language_extension(&extensions, &settings, &path).unwrap();
    let (events, notices) = mpsc::channel();
    let mut servers = LanguageServers::new(
        root.join("profile"),
        ExtensionLogs::default(),
        move |event| {
            let _ = events.send(event);
        },
    );
    let buffer = servers
        .attach_extension(1, &path, Rope::from(source), language, extension, &settings)
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match notices
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap()
        {
            Notice::EditorProviders { providers, .. } if providers.references => break,
            Notice::Failed { error, .. } => panic!("{error}"),
            _ => {}
        }
    }
    let locations: Vec<LocationLink> =
        serde_json::from_value(query(&buffer, "textDocument/definition", 3, 3)).unwrap();
    assert!(
        locations
            .iter()
            .any(|link| uri_to_path(&link.target_uri).as_ref() == Some(&component))
    );
    buffer.change(Rope::from(draft.as_str()));

    let check_edits = |expected: &str, targets: usize| {
        let deadline = Instant::now() + Duration::from_secs(25);
        loop {
            match notices
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|e| {
                    panic!(
                        "No import edits for {expected}: {e}: {}",
                        servers.logs.snapshot()
                    )
                }) {
                Notice::WorkspaceEdit {
                    origin: WorkspaceEditOrigin::FileRename,
                    session,
                    files,
                    respond,
                } => {
                    servers.validate_rename_edits(session, &files).unwrap();
                    assert_eq!(files.len(), targets, "Unexpected importers for {expected}");
                    let mut snapshots = Vec::new();
                    for change in files {
                        let extension_adapter::WorkspaceChange::Text(file) = change else {
                            panic!("expected text edits")
                        };
                        let target = uri_to_path(&file.uri).unwrap();
                        let is_open = target == path;
                        let text = if is_open {
                            buffer.text.borrow().to_string()
                        } else {
                            assert_eq!(target, closed);
                            fs::read_to_string(&target).unwrap()
                        };
                        let batch = file
                            .prepare(&Rope::from(text.as_str()))
                            .unwrap_or_else(|e| {
                                panic!("{target:?} {:?} {text:?}: {e:#}", file.edits)
                            });
                        let mut result = text;
                        result.replace_range(batch.range, &batch.text);
                        if is_open {
                            snapshots.push(
                                buffer
                                    .acknowledge_workspace_text(&Rope::from(result.as_str()))
                                    .unwrap(),
                            );
                        } else {
                            fs::write(target, result).unwrap();
                        }
                    }
                    respond(json!(snapshots));
                    break;
                }
                Notice::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
    };
    let transfer = |sources: &[&Path], to: &Path, named: bool, cancel: bool| {
        let operation = Operation::transfer(
            1,
            Default::default(),
            OperationKind::Move,
            sources.iter().map(|p| Location::from(*p)).collect(),
            to.into(),
            Default::default(),
            Filesystems::new(Default::default()),
            named,
        );
        let mut committed = Vec::new();
        loop {
            match operation
                .events
                .recv_timeout(Duration::from_secs(10))
                .unwrap()
            {
                OperationEvent::PrepareLocalMove {
                    source,
                    destination,
                    ready,
                } => {
                    let mut listeners = RenameListeners::default();
                    servers.collect_rename_listeners(&source, &destination, &mut listeners);
                    listeners.prepare(&source, &destination, ready);
                }
                OperationEvent::LocalMoveCommitted {
                    source,
                    destination,
                    ..
                } => {
                    let mut listeners = RenameListeners::default();
                    servers.collect_rename_listeners(&source, &destination, &mut listeners);
                    listeners.notify(&source, &destination, &[]);
                    check_edits(
                        destination.to_str().unwrap(),
                        if source == peer { 1 } else { 2 },
                    );
                    committed.push((source, destination));
                }
                OperationEvent::Conflict { reply, .. } => {
                    assert!(cancel);
                    reply.send(ConflictResolution::Cancel).unwrap();
                }
                OperationEvent::Settled(result) => {
                    if !cancel {
                        result.unwrap();
                    }
                    break;
                }
                _ => {}
            }
        }
        committed
    };
    let taken = root.join("Taken.svelte");
    fs::write(&taken, "existing").unwrap();
    assert!(transfer(&[&component], &taken, true, true).is_empty());
    assert!(component.exists());
    assert_eq!(fs::read_to_string(&taken).unwrap(), "existing");
    assert_eq!(fs::read_to_string(&closed).unwrap(), other);
    assert_eq!(buffer.text.borrow().to_string(), draft);

    let renamed = root.join("Renamed.svelte");
    for (from, to, destination, named, expected) in [
        (
            &component,
            &renamed,
            renamed.clone(),
            true,
            "./Renamed.svelte",
        ),
        (
            &renamed,
            &folder,
            folder.join("Renamed.svelte"),
            false,
            "./components/Renamed.svelte",
        ),
    ] {
        assert_eq!(
            transfer(&[from], to, named, false),
            vec![(from.clone(), destination)]
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), source);
        assert_eq!(
            buffer.text.borrow().to_string(),
            draft.replace("./Child.svelte", expected)
        );
        assert_eq!(
            fs::read_to_string(&closed).unwrap(),
            other.replace("./Child.svelte", expected)
        );
    }
    let both = root.join("both");
    let from = folder.join("Renamed.svelte");
    let paths = transfer(&[&from, &peer], &both, false, false);
    assert_eq!(paths.len(), 2);
    assert_eq!(
        fs::read_to_string(&closed).unwrap(),
        other
            .replace("./Child.svelte", "./both/Renamed.svelte")
            .replace("./components/Peer.svelte", "./both/Peer.svelte")
    );
}

#[test]
#[ignore = "requires the installed rust-analyzer extension and Cargo"]
fn installed_rust_analyzer_prepares_module_rename_before_move() -> Result<()> {
    use crate::operations::{Operation, OperationEvent, OperationKind};
    use dotdir_core::copy::ConflictResolution;

    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let src = root.join("src");
    fs::create_dir(&src)?;
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname='rename_probe'\nversion='0.1.0'\nedition='2024'\n",
    )?;
    let open = src.join("lib.rs");
    let closed = src.join("caller.rs");
    let old = src.join("widget.rs");
    let new = src.join("panel.rs");
    let saved = "mod widget;\nmod caller;\n";
    let draft = format!("// unsaved 🦀\n{saved}pub use widget::Widget;\n");
    let unopened = "use crate::widget::Widget;\npub fn make() -> Widget { Widget }\n";
    fs::write(&open, saved)?;
    fs::write(&closed, unopened)?;
    fs::write(&old, "pub struct Widget;\n")?;
    let settings = extension_adapter::Settings {
        enabled: vec!["rust-lang.rust-analyzer".into()],
        ..Default::default()
    };
    let extensions = extension_adapter::discover(&installed_extensions_root(), &settings);
    let (extension, language) =
        extension_adapter::language_extension(&extensions, &settings, &open).unwrap();
    let logs = ExtensionLogs::default();
    let mut servers = LanguageServers::new(root.join("profile"), logs.clone(), |_| {});
    let buffer = servers
        .attach_extension(1, &open, Rope::from(saved), language, extension, &settings)
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    let module_uri = file_uri(&old).unwrap();
    loop {
        let locations = query(&buffer, "textDocument/definition", 0, 6);
        if locations.to_string().contains(&module_uri) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "rust-analyzer did not index widget.rs: {}",
            logs.snapshot()
        );
        std::thread::sleep(Duration::from_millis(150));
    }
    buffer.change(Rope::from(draft.as_str()));

    // Intercept the preparation reply so cancellation can be tested after
    // the real provider has returned both edits but before the file moves.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Outcome {
        Cancel,
        DestinationChanged,
        Success,
    }

    for outcome in [
        Outcome::Cancel,
        Outcome::DestinationChanged,
        Outcome::Success,
    ] {
        let operation = Operation::transfer(
            1,
            Default::default(),
            OperationKind::Move,
            vec![old.clone().into()],
            new.clone().into(),
            Default::default(),
            Filesystems::new(Default::default()),
            true,
        );
        let mut committed = false;
        loop {
            match operation.events.recv_timeout(Duration::from_secs(25))? {
                OperationEvent::PrepareLocalMove {
                    source,
                    destination,
                    ready,
                } => {
                    let mut listeners = RenameListeners::default();
                    servers.collect_rename_listeners(&source, &destination, &mut listeners);
                    let (send, receive) = mpsc::channel();
                    listeners.prepare(&source, &destination, send);
                    let mut targets = 0;
                    for response in receive {
                        if let MovePreparation::Edits(batch) = &response {
                            targets += batch.files.len();
                        }
                        ready.send(response).unwrap();
                    }
                    assert_eq!(targets, 2, "{}", logs.snapshot());
                    assert!(old.is_file() && !new.exists());
                    assert_eq!(fs::read_to_string(&closed)?, unopened);
                    assert_eq!(buffer.text.borrow().to_string(), draft);
                    match outcome {
                        Outcome::Cancel => operation.token.cancel(),
                        Outcome::DestinationChanged => fs::write(&new, "created during preflight")?,
                        Outcome::Success => {}
                    }
                }
                OperationEvent::Conflict { reply, .. } => {
                    reply.send(ConflictResolution::Cancel).unwrap();
                    panic!("unexpected conflict");
                }
                OperationEvent::LocalMoveCommitted {
                    source,
                    destination,
                    edits,
                    reconciled: _reconciled,
                } => {
                    assert!(
                        outcome == Outcome::Success && !source.exists() && destination.is_file()
                    );
                    for batch in edits {
                        for file in batch.into_files(&source, &destination)? {
                            let path = uri_to_path(&file.uri).unwrap();
                            let mut text = if path == open {
                                buffer.text.borrow().to_string()
                            } else {
                                assert_eq!(path, closed);
                                fs::read_to_string(&path)?
                            };
                            let change = file.prepare(&Rope::from(text.as_str()))?;
                            text.replace_range(change.range, &change.text);
                            if path == open {
                                buffer.change(Rope::from(text));
                            } else {
                                fs::write(path, text)?;
                            }
                        }
                    }
                    committed = true;
                }
                OperationEvent::Settled(result) => {
                    if outcome == Outcome::DestinationChanged {
                        assert!(
                            result
                                .unwrap_err()
                                .to_string()
                                .contains("Destination changed")
                        );
                        assert_eq!(fs::read_to_string(&new)?, "created during preflight");
                        fs::remove_file(&new)?;
                    } else {
                        result?;
                    }
                    break;
                }
                _ => {}
            }
        }
        assert_eq!(committed, outcome == Outcome::Success);
        assert_eq!(fs::read_to_string(&open)?, saved);
        if outcome != Outcome::Success {
            assert!(old.is_file() && !new.exists());
            assert_eq!(fs::read_to_string(&closed)?, unopened);
            assert_eq!(buffer.text.borrow().to_string(), draft);
        } else {
            assert_eq!(
                fs::read_to_string(&closed)?,
                unopened.replace("widget", "panel")
            );
            assert_eq!(
                buffer.text.borrow().to_string(),
                draft.replace("widget", "panel")
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires the installed Svelte for VS Code extension and Node.js"]
fn installed_svelte_runs_in_restricted_mode() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let path = root.join("Example.svelte");
    let text = "<button>Click</button>";
    fs::write(&path, text).unwrap();
    fs::write(root.join("package.json"), "{}").unwrap();
    let settings = extension_adapter::Settings {
        enabled: vec!["svelte.svelte-vscode".into()],
        workspaces: [(
            root.clone(),
            json!({
                "svelte.language-server.runtime": root.join("missing-runtime"),
                "svelte.language-server.ls-path": root.join("missing-server")
            })
            .as_object()
            .unwrap()
            .clone(),
        )]
        .into(),
        ..Default::default()
    };
    let extensions = extension_adapter::discover(&installed_extensions_root(), &settings);
    let (extension, language) =
        extension_adapter::language_extension(&extensions, &settings, &path).unwrap();
    assert_eq!(
        extension.restricted_support(),
        extension_adapter::RestrictedSupport::Limited
    );
    let (events, notices) = mpsc::channel();
    let mut servers = LanguageServers::new(
        root.join("profile"),
        ExtensionLogs::default(),
        move |event| {
            let _ = events.send(event);
        },
    );
    let project = servers.project_for(&path, extension, language).unwrap();
    assert!(!project.trusted);
    let buffer = servers
        .attach_project(
            project,
            1,
            &path,
            Rope::from(text),
            language,
            extension,
            &settings,
        )
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match notices
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap()
        {
            Notice::EditorProviders { providers, .. } if providers.references => break,
            Notice::Failed { error, .. } => panic!("{error}"),
            _ => {}
        }
    }
    let hover = query(&buffer, "textDocument/hover", 0, 3);
    assert!(hover.get("contents").is_some(), "{hover}");
}

#[test]
#[ignore = "requires the installed Svelte for VS Code extension and Node.js"]
fn installed_svelte_compiled_previews_follow_unsaved_source() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let path = root.join("Hello.svelte");
    let initial = "<h1>firstMarker</h1><style>h1 { color: coral; }</style>";
    fs::write(&path, initial).unwrap();
    fs::write(root.join("package.json"), "{}").unwrap();
    let settings = extension_adapter::Settings {
        enabled: vec!["svelte.svelte-vscode".into()],
        ..Default::default()
    };
    let extensions = extension_adapter::discover(&installed_extensions_root(), &settings);
    let (extension, language) =
        extension_adapter::language_extension(&extensions, &settings, &path).unwrap();
    let (events, notices) = mpsc::channel();
    let logs = ExtensionLogs::default();
    let mut servers = LanguageServers::new(root.join("profile"), logs.clone(), move |event| {
        let _ = events.send(event);
    });
    let mut source = initial.to_string();
    let buffer = servers
        .attach_extension(
            1,
            &path,
            Rope::from(initial),
            language,
            extension,
            &settings,
        )
        .unwrap();
    let next = |deadline: Instant| match notices
        .recv_timeout(deadline.saturating_duration_since(Instant::now()))
    {
        Ok(Notice::Failed { error, .. }) => panic!("{error}"),
        Ok(notice) => notice,
        Err(error) => panic!("{error}\n{}", logs.snapshot()),
    };
    for (command, name, before, after) in [
        (
            "svelte.showCompiledCodeToSide",
            "preview.js",
            "firstMarker",
            "secondMarker",
        ),
        (
            "svelte.showCompiledCSSToSide",
            "preview.css",
            "coral",
            "tomato",
        ),
    ] {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !buffer.command_available(command) {
            next(deadline);
        }
        let result = buffer
            .execute_command(command, &Rope::from(source.as_str()), 0, 0)
            .unwrap();
        let mut compiling = None;
        let subscription = loop {
            match next(deadline) {
                Notice::Progress(task) if task.title == "Compiling..." => {
                    assert!(!task.notification && task.cancel.is_none());
                    compiling = Some(task.reports);
                }
                Notice::ShowVirtualDocument {
                    source,
                    document,
                    subscription,
                    respond,
                } => {
                    assert_eq!(source, 1);
                    assert_eq!(document.uri, format!("svelte-compiled:///{name}"));
                    assert!(document.preview && document.preserve_focus);
                    assert_eq!(document.column, -2);
                    assert!(document.text.contains(before), "{}", document.text);
                    respond(Some(2));
                    break subscription;
                }
                _ => {}
            }
        };
        result.recv_blocking().unwrap().unwrap();
        // Svelte starts withProgress without returning it from the command.
        let compiling = compiling.expect("Svelte requested window progress");
        while !compiling.is_closed() {
            assert!(
                Instant::now() < deadline,
                "Compiling status remained active"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        source = source.replace(before, after);
        buffer.change(Rope::from(source.as_str()));
        loop {
            if let Notice::VirtualDocumentChanged {
                session,
                view,
                text,
            } = next(deadline)
                && session == buffer.session()
                && view == subscription.view
                && text.contains(after)
            {
                assert!(!text.contains(before));
                break;
            }
        }
    }
    assert_eq!(fs::read_to_string(path).unwrap(), initial);
}

#[test]
#[ignore = "requires the locally installed Red Hat YAML extension and Node.js"]
fn installed_yaml_validates_and_completes_against_a_local_schema() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().canonicalize().unwrap().join("sample.yml");
    let source = "# yaml-language-server: $schema=./schema.json\nreplicas: wrong\n";
    fs::write(&path, source).unwrap();
    fs::write(
        path.with_file_name("schema.json"),
        json!({
            "type": "object",
            "properties": {
                "replicas": {"type": "integer", "description": "Number of instances"},
                "image": {"type": "string"}
            }
        })
        .to_string(),
    )
    .unwrap();
    let (events, notices) = mpsc::channel();
    let extensions = extension_adapter::discover(
        &installed_extensions_root(),
        &extension_adapter::Settings::default(),
    );
    let mut settings = extension_adapter::Settings {
        enabled: vec!["redhat.vscode-yaml".into()],
        ..Default::default()
    };
    settings
        .configuration
        .insert("yaml.schemaStore.enable".into(), Value::Bool(false));
    let (extension, language) =
        extension_adapter::language_extension(&extensions, &settings, &path).unwrap();
    let mut servers = LanguageServers::new(
        temp.path().into(),
        ExtensionLogs::default(),
        move |notice| {
            let _ = events.send(notice);
        },
    );
    let buffer = servers
        .attach_extension(1, &path, Rope::from(source), language, extension, &settings)
        .unwrap();
    assert_eq!(buffer.extension_id(), "redhat.vscode-yaml");
    let expect_diagnostics = |revision, matches: &dyn Fn(&[Diagnostic]) -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match notices
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap()
            {
                Notice::Diagnostics {
                    document: 1,
                    revision: actual,
                    items,
                    ..
                } if actual == revision && matches(&items) => break,
                Notice::Failed { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
    };
    expect_diagnostics(1, &|items| {
        items.iter().any(|item| item.message.contains("integer"))
    });
    let hover = query(&buffer, "textDocument/hover", 1, 2);
    assert!(
        hover["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("Number of instances")
    );
    let completion = query(&buffer, "textDocument/completion", 2, 0);
    assert!(
        completion["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["label"] == "image")
    );

    buffer.change(Rope::from(source.replace("wrong", "2")));
    expect_diagnostics(2, &|items| items.is_empty());
    assert_eq!(fs::read_to_string(path).unwrap(), source);
}
