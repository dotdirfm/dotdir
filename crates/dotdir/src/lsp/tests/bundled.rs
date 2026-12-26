//! See the parent `tests` module for shared helpers.
use super::*;

#[test]
#[ignore = "run scripts/test-json-marketplace.py in an isolated profile"]
fn json_schema_completions_and_diagnostics_follow_unsaved_text() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let package = root.join("extensions/example");
    fs::create_dir_all(&package)?;
    fs::write(package.join("package.json"), json!({
            "name":"example","publisher":"fixture","version":"1.0.0",
            "contributes":{
                "configuration":{"properties":{"example.mode":{"type":"string","enum":["fast","slow"]}}},
                "jsonValidation":[{"fileMatch":[".toolrc","*.tool.json","!skip.tool.json"],"url":"./schema.json"}]
            }
        }).to_string())?;
    fs::write(
        package.join("schema.json"),
        r#"{"type":"object","properties":{"choice":{"$ref":"values.json"}}}"#,
    )?;
    fs::write(
        package.join("values.json"),
        r#"{"type":"string","enum":["first","second"]}"#,
    )?;
    let dir = root.join("extensions");
    let package =
        crate::open_vsx::install_from_vsix(&crate::profile::config().join("json.dotdirext"), &dir)?;
    assert!(package.requires_enablement);
    let mut settings = extension_adapter::Settings::default();
    assert!(
        extension_adapter::discover_with_catalog(&dir, &settings)
            .1
            .json
            .provider
            .is_none()
    );
    settings.enabled.push(package.entry.id());
    let (_, catalog) = extension_adapter::discover_with_catalog(&dir, &settings);
    assert!(
        catalog
            .json
            .language(&root.join("skip.tool.json"))
            .is_some()
    ); // still a JSON file
    let mut servers = LanguageServers::new(root.join("profile"), ExtensionLogs::default(), |_| {});
    let path = crate::project_settings::path(&root);
    let source = "{\n  // draft settings\n  \"[rust]\": {\n    \"example.mo\"\n  },\n}";
    let doc = servers
        .attach_json(
            1,
            &path,
            Rope::from(source),
            "jsonc",
            &root,
            false,
            &catalog,
        )
        .unwrap();
    let list = query(&doc, "textDocument/completion", 3, 15);
    let items = completion_items(
        &Rope::from(source),
        source.find("example.mo").unwrap() + 10,
        serde_json::from_value(list)?,
    );
    let key = items
        .iter()
        .find(|i| i.label == "example.mode")
        .context("Missing extension setting inside [rust]")?;
    assert!(!serde_json::to_string(&key.text_edit)?.contains("${1"));
    let check = |buffer: &Buffer| {
        query(buffer, "textDocument/diagnostic", 0, 0)["items"]
            .as_array()
            .unwrap()
            .clone()
    };
    doc.change(Rope::from(
        r#"{"[rust]":{"example.mode":"nope"},"editor.formatOnSave":"wrong","unknown.name":true}"#,
    ));
    let errors = check(&doc);
    assert_eq!(errors.len(), 3, "{errors:?}");
    doc.change(Rope::from(
        "{ // allowed\n \"[rust]\": {\"example.mode\": \"fast\",},}",
    ));
    assert!(check(&doc).is_empty());
    let native = servers
        .attach_json(
            5,
            &root.join("profile/settings.json"),
            Rope::from("{\n  \"show_hi\"\n}"),
            "json",
            &root,
            false,
            &catalog,
        )
        .unwrap();
    let completions = query(&native, "textDocument/completion", 1, 9);
    assert!(
        completions["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["label"] == "show_hidden")
    );
    native.change(Rope::from(
        r#"{"show_hidden":"yes","vscode":{"configuration":{"[rust]":{"example.mode":"nope"}}}}"#,
    ));
    assert_eq!(check(&native).len(), 2);
    native.change(Rope::from(
        serde_json::to_string(&crate::model::Settings::default())?.as_str(),
    ));
    assert!(check(&native).is_empty(), "{:?}", check(&native));
    let unrelated = servers
        .attach_json(
            6,
            &root.join("settings.json"),
            Rope::from(r#"{"show_hidden":"yes"}"#),
            "json",
            &root,
            false,
            &catalog,
        )
        .unwrap();
    assert!(check(&unrelated).is_empty());
    let target = root.join(".toolrc");
    let language = catalog
        .json
        .language(&target)
        .context("Extensionless schema association")?;
    let source = r#"{"choice": ""}"#;
    let tool = servers
        .attach_json(
            2,
            &target,
            Rope::from(source),
            language,
            &root,
            false,
            &catalog,
        )
        .unwrap();
    let values = query(&tool, "textDocument/completion", 0, 12);
    assert!(values.to_string().contains("second"), "{values}");
    assert!(!check(&tool).is_empty());
    tool.change(Rope::from(r#"{"choice":"second"}"#));
    assert!(check(&tool).is_empty());
    tool.change(Rope::from("{ // strict JSON\n}"));
    assert!(!check(&tool).is_empty());
    let excluded = servers
        .attach_json(
            3,
            &root.join("skip.tool.json"),
            Rope::from(source),
            "json",
            &root,
            false,
            &catalog,
        )
        .unwrap();
    assert!(check(&excluded).is_empty());
    fs::write(
        root.join("local-schema.json"),
        r#"{"type":"object","required":["projectKey"]}"#,
    )?;
    let explicit = r#"{"$schema":"./local-schema.json"}"#;
    excluded.change(Rope::from(explicit));
    assert!(check(&excluded).iter().any(|d| {
        d["message"]
            .to_string()
            .contains("outside the permitted folders")
    }));
    excluded.change(Rope::from(
        r#"{"$schema":"https://example.invalid/schema.json"}"#,
    ));
    assert!(
        check(&excluded)
            .iter()
            .any(|d| d["message"].to_string().contains("trusted workspace"))
    );
    let trusted = servers
        .attach_json(
            4,
            &root.join("other.json"),
            Rope::from(explicit),
            "json",
            &root,
            true,
            &catalog,
        )
        .unwrap();
    assert!(
        check(&trusted)
            .iter()
            .any(|d| d["message"].to_string().contains("projectKey"))
    );
    let service = &catalog.json.provider.as_ref().unwrap().service;
    assert!(service.language_binary()?.is_file());
    assert!(
        service.binary().is_err(),
        "must not launch under another protocol"
    );
    fs::write(service.root.join("extension.sig"), b"invalid")?;
    assert!(service.language_binary().is_err());
    assert!(
        extension_adapter::discover_with_catalog(&dir, &settings)
            .1
            .json
            .provider
            .is_none()
    );
    Ok(())
}

#[test]
#[ignore = "requires DOTDIR_TEST_BINARY and installed Svelte"]
fn bundled_typescript_with_svelte_companion() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let path = std::env::var_os("DOTDIR_TEST_TS_IMPORTER")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            fs::write(root.join("tsconfig.json"), "{}").unwrap();
            fs::write(root.join("api.ts"), "export interface Api {}").unwrap();
            let path = root.join("host.ts");
            fs::write(&path, "import type { Api } from './api';").unwrap();
            path
        });
    let text = Rope::from(fs::read_to_string(&path).unwrap().as_str());
    let settings = extension_adapter::Settings {
        enabled: vec!["svelte.svelte-vscode".into()],
        ..Default::default()
    };
    let extensions = extension_adapter::discover(&installed_extensions_root(), &settings);
    assert!(extension_adapter::language_extension(&extensions, &settings, &path).is_none());
    let (tx, rx) = mpsc::channel();
    let mut servers = LanguageServers::new(root, ExtensionLogs::default(), move |n| {
        let _ = tx.send(n);
    });
    let mut project = servers.typescript_project(&path, "typescript").unwrap();
    project.trusted = true;
    let primary = servers
        .attach_typescript(
            project,
            1,
            &path,
            text.clone(),
            "typescript",
            std::env::var_os("DOTDIR_TEST_BINARY").unwrap().into(),
        )
        .unwrap();
    let mut services = Services::default();
    services.buffers.push(primary.clone());
    servers.attach_companions(
        &mut services,
        1,
        &path,
        &text,
        None,
        &extensions,
        &settings,
        |_| true,
    );
    assert_eq!(services.buffers.len(), 2);
    let companion = services.extension("svelte.svelte-vscode").unwrap().clone();
    let mut ready = HashSet::new();
    while ready.len() < 2 {
        match rx.recv_timeout(Duration::from_secs(25)).unwrap() {
            Notice::Ready { session, .. } => {
                ready.insert(session);
            }
            Notice::Failed { error, .. } => panic!("{error}"),
            _ => (),
        }
    }
    let definition = query(&primary, "textDocument/definition", 0, 15);
    eprintln!("Definition {definition}");
    assert!(definition.to_string().contains("file:"));
    for (i, b) in services.buffers.iter().enumerate() {
        b.report.replace(vec![Diagnostic {
            source: Some(b.server_name().into()),
            message: format!("issue {i}"),
            ..Default::default()
        }]);
    }
    services.merge_diagnostics();
    assert_eq!(primary.diagnostics().as_ref().unwrap().iter().count(), 2);
    services.remove(companion.session(), "disconnected");
    services.merge_diagnostics();
    assert_eq!(primary.diagnostics().as_ref().unwrap().iter().count(), 1);
    assert_eq!(
        query(&primary, "textDocument/definition", 0, 15),
        definition
    );
    primary.change(Rope::from(
        "function greet(name: string, count: number) {}\ngreet('Ada', 2);",
    ));
    let sig = query(&primary, "textDocument/signatureHelp", 1, 13);
    assert!(
        sig["signatures"][0]["label"]
            .as_str()
            .unwrap()
            .contains("count")
    );
    services.clear();
    assert!(primary.closed.get() && companion.closed.get());
}

#[test]
fn native_typescript_languages() {
    let service = crate::native_language::Service::test(PathBuf::new());
    for (ext, id) in [
        ("js", "javascript"),
        ("mjs", "javascript"),
        ("cjs", "javascript"),
        ("jsx", "javascriptreact"),
        ("ts", "typescript"),
        ("mts", "typescript"),
        ("cts", "typescript"),
        ("tsx", "typescriptreact"),
    ] {
        assert_eq!(
            service.language(Path::new(&format!("file.{ext}"))),
            Some(id)
        );
    }
    assert_eq!(service.language(Path::new("file.svelte")), None);
}

#[test]
#[ignore = "set DOTDIR_TEST_BINARY to a built DotDir executable"]
fn native_typescript_projects() {
    let exe = PathBuf::from(std::env::var_os("DOTDIR_TEST_BINARY").unwrap());
    let service = crate::native_language::Service::test_for_app(&exe);
    let mut filesystems = crate::filesystems::Filesystems::new(ExtensionLogs::default());
    filesystems.configure_library_mounts(
        crate::native_language::Registry::test(vec![service.clone()]).library_mounts(),
    );
    let temp = tempfile::tempdir().unwrap();
    let (tx, rx) = mpsc::channel();
    let mut servers = LanguageServers::new(
        temp.path().into(),
        ExtensionLogs::default(),
        move |notice| {
            let _ = tx.send(notice);
        },
    );
    let mut open = Vec::new();
    for (id, name, ext) in [(1, "first", "tsx"), (2, "second", "js")] {
        let root = temp.path().canonicalize().unwrap().join(name);
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(
            root.join("tsconfig.json"),
            r#"{"compilerOptions":{"allowJs":true,"checkJs":true,"jsx":"preserve","types":[]}}"#,
        )
        .unwrap();
        let lib = root.join("lib.ts");
        fs::write(&lib, format!("export const data = {{ {name}: 42 }};")).unwrap();
        let path = root.join(format!("src/main.{ext}"));
        fs::write(&path, "").unwrap();
        let language = service.language(&path).unwrap();
        let mut project = servers.typescript_project(&path, language).unwrap();
        assert_eq!(project.root, root);
        let text = Rope::from("import { data } from '../lib';\ndata.missing;");
        assert!(
            servers
                .attach_typescript(
                    project.clone(),
                    id,
                    &path,
                    text.clone(),
                    language,
                    exe.clone()
                )
                .is_none()
        );
        project.trusted = true;
        let attach = |servers: &mut LanguageServers, id| {
            servers
                .attach_typescript(
                    project.clone(),
                    id,
                    &path,
                    text.clone(),
                    language,
                    exe.clone(),
                )
                .unwrap()
        };
        let buffer = attach(&mut servers, id);
        let wait = |revision, missing| {
            let deadline = Instant::now() + Duration::from_secs(15);
            loop {
                match rx
                    .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                    .unwrap()
                {
                    Notice::Failed { error, .. } => panic!("{error}"),
                    Notice::Diagnostics {
                        document,
                        revision: r,
                        items,
                        ..
                    } if document == id && r == revision => {
                        assert_eq!(
                            items.iter().any(|d| d.message.contains("missing")),
                            missing,
                            "{items:?}"
                        );
                        break;
                    }
                    _ => (),
                }
            }
        };
        wait(1, true);
        assert!(
            query(&buffer, "textDocument/definition", 1, 2)
                .to_string()
                .contains(&file_uri(&lib).unwrap())
        );
        let response: CompletionResponse =
            serde_json::from_value(query(&buffer, "textDocument/completion", 1, 5)).unwrap();
        assert!(
            completion_items(
                &text,
                text.to_string().find("missing").unwrap(),
                Some(response)
            )
            .iter()
            .any(|item| item.label == name)
        );
        buffer.change(Rope::from(
            format!("import {{ data }} from '../lib';\ndata.{name};").as_str(),
        ));
        wait(2, false);
        buffer.change(Rope::from("const value = (42).toFixed(2);"));
        let mut links = location_links(
            serde_json::from_value(query(&buffer, "textDocument/definition", 0, 21)).unwrap(),
        );
        let link = links.pop().unwrap();
        assert!(uri_to_path(&link.target_uri).is_none());
        let target = buffer.source_location(&link.target_uri).unwrap();
        assert!(!target.editable());
        let source = String::from_utf8(target.read_preview(&filesystems).unwrap()).unwrap();
        let pos = link.target_selection_range.start;
        assert!(
            source.lines().nth(pos.line as usize).unwrap()[pos.character as usize..]
                .starts_with("toFixed(")
        );
        let session = buffer.session();
        buffer.close();
        let reopened = attach(&mut servers, id + 10);
        assert_eq!(reopened.session(), session);
        assert!(
            query(&reopened, "textDocument/hover", 1, 2)
                .to_string()
                .contains(name)
        );
        open.push(reopened);
    }
    assert_ne!(open[0].session(), open[1].session());
    for buffer in open {
        buffer.close();
    }
    servers.expire_idle(Instant::now() + SESSION_IDLE_TIMEOUT + Duration::from_secs(1));
    assert!(servers.sessions.local().next().is_none());
}

#[test]
#[ignore = "run scripts/test-native-typescript-remote.py"]
fn bundled_typescript_remote_mounts() {
    let base = std::env::var("DOTDIR_TEST_TS_HTTP").unwrap();
    assert!(base.starts_with("http://127.0.0.1:"));
    let exe = PathBuf::from(std::env::var_os("DOTDIR_TEST_BINARY").unwrap());
    let temp = tempfile::tempdir().unwrap();
    let profiles:Vec<dotdir_remote::Profile>=serde_json::from_value(json!([
            {"name":"one","protocol":"webdav","endpoint":format!("{base}/one"),"user":"fixture","credentialId":"fixture"},
            {"name":"two","protocol":"webdav","endpoint":format!("{base}/two")}
        ])).unwrap();
    let mut fs = Filesystems::new(Default::default());
    fs.set_remote_profiles(&profiles, &temp.path().join("settings.json"));
    fs.use_test_remote_credentials(&profiles, "fixture")
        .unwrap();
    let mut servers = LanguageServers::new(temp.path().into(), ExtensionLogs::default(), |_| {});
    let path =
        |s: &str| Location::Provider(crate::filesystems::ProviderPath::parse(s).unwrap().unwrap());
    let main = "import { value } from './lib';\nexport const n: string = value;";
    let mut open = vec![];
    for (i, root) in ["webdav://one", "webdav://two"].iter().enumerate() {
        let source = path(&format!("{root}/main.ts"));
        let dep = path(&format!("{root}/lib.ts"));
        let b = servers
            .attach_virtual(
                i as u64 + 1,
                &source,
                Rope::from(main),
                &crate::native_language::Service::test_for_app(&exe),
                "typescript",
                fs.clone(),
            )
            .unwrap();
        let def = query(&b, "textDocument/definition", 1, 26);
        let uri = def[0].get("targetUri").unwrap_or(&def[0]["uri"]);
        assert_eq!(
            b.source_location(
                &serde_json::from_value(uri.clone()).unwrap_or_else(|_| panic!("{def}"))
            ),
            Some(dep.clone())
        );
        open.push((b, dep));
    }
    let errors = |b: &Buffer| query(b, "textDocument/diagnostic", 0, 0)["items"].clone();
    assert_ne!(open[0].0.session(), open[1].0.session());
    assert_eq!(errors(&open[0].0)[0]["code"], 2322);
    assert_eq!(errors(&open[1].0), json!([]));
    servers.virtual_text(&open[0].1, Some(Rope::from("export const value='edited'")));
    assert_eq!(errors(&open[0].0), json!([]));
    servers.virtual_text(&open[0].1, None);
    assert_eq!(errors(&open[0].0)[0]["code"], 2322);
    let remote = open[0]
        .0
        .connection
        .virtual_workspace
        .as_ref()
        .unwrap()
        .remote
        .as_ref()
        .unwrap();
    let (tx, rx) = mpsc::channel();
    let read = |path: &str| {
        remote
            .request(
                json!({"id":"fixture","params":{"path":path,"operation":"readFile"}}),
                tx.clone(),
            )
            .unwrap()
    };
    read("lib.ts");
    assert!(
        rx.recv_timeout(Duration::from_secs(3)).unwrap()["result"]
            .as_str()
            .unwrap()
            .contains("42")
    );
    read("../two/lib.ts");
    assert!(rx.recv_timeout(Duration::from_secs(3)).unwrap()["error"].is_object());
    read("slow.txt");
    let started = PathBuf::from(std::env::var_os("DOTDIR_TEST_TS_STARTED").unwrap());
    let deadline = Instant::now() + Duration::from_secs(5);
    while !started.exists() {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(20));
    }
    servers.disconnect_remote();
    assert!(rx.recv_timeout(Duration::from_secs(2)).unwrap()["error"].is_object());
    assert!(servers.sessions.all().next().is_none());
    for (b, _) in open {
        assert!(!b.connection.running.load(Ordering::Relaxed));
    }
}

#[test]
#[ignore = "requires DOTDIR_TEST_BINARY"]
fn bundled_typescript_nested_archive() {
    check_archive()
}

#[test]
#[ignore = "requires DOTDIR_TEST_BINARY"]
fn bundled_typescript_unsaved_projection_roundtrip() {
    use dotdir_core::projection::{Output, Provider, Span};
    struct Template;
    impl Provider for Template {
        fn project(&self, _: &Path, source: &str) -> Result<Vec<Output>, String> {
            // Strip template delimiters and inject a synthetic Unicode prefix.
            let body = &source[2..source.len() - 2];
            let prefix = "/* 🦀 */ ";
            Ok(vec![Output {
                id: "template".into(),
                language: "typescriptreact".into(),
                text: format!("{prefix}{body}"),
                spans: vec![Span {
                    source: 2..source.len() - 2,
                    generated: prefix.len()..prefix.len() + body.len(),
                }],
            }])
        }
    }
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::write(
        root.join("tsconfig.json"),
        r#"{"compilerOptions":{"jsx":"preserve"}}"#,
    )
    .unwrap();
    let path = root.join("Page.template");
    let virtual_path = root.join("Page.template.tsx");
    let (tx, rx) = mpsc::channel();
    let mut servers =
        LanguageServers::new(root.join("profile"), ExtensionLogs::default(), move |n| {
            let _ = tx.send(n);
        });
    let mut project = servers
        .typescript_project(&virtual_path, "typescriptreact")
        .unwrap();
    let exe = PathBuf::from(std::env::var_os("DOTDIR_TEST_BINARY").unwrap());
    project.trusted = false;
    assert!(
        servers
            .attach_typescript(
                project.clone(),
                3,
                &path,
                Rope::from(""),
                "typescriptreact",
                exe.clone()
            )
            .is_none()
    );
    project.trusted = true;
    servers
        .projections
        .insert("template".into(), Arc::new(Template));
    let mut live = None;
    for name in ["first", "renamed"] {
        let source = format!("{{{{const {name} = 42; <div>{{{name}}}</div>}}}}");
        let text = Rope::from(source.as_str());
        let buffer = live.get_or_insert_with(|| {
            let exe = PathBuf::from(std::env::var_os("DOTDIR_TEST_BINARY").unwrap());
            let b = servers
                .attach_typescript(
                    project.clone(),
                    1,
                    &path,
                    text.clone(),
                    "typescriptreact",
                    exe,
                )
                .unwrap();
            loop {
                match rx.recv_timeout(Duration::from_secs(20)).unwrap() {
                    Notice::EditorProviders { .. } => break,
                    Notice::Failed { error, .. } => panic!("{error}"),
                    _ => {}
                }
            }
            b
        });
        buffer.change(text.clone());
        let cursor = source.rfind(name).unwrap() + 1;
        let pos = wire_position(&text, cursor);
        let reply = query(buffer, "textDocument/definition", pos.line, pos.character);
        let hit = &reply[0];
        assert_eq!(
            hit.get("targetUri").unwrap_or(&hit["uri"]),
            &json!(buffer.uri()),
            "{reply}"
        );
        let range: Range = serde_json::from_value(
            hit.get("targetSelectionRange")
                .unwrap_or(&hit["range"])
                .clone(),
        )
        .unwrap();
        assert_eq!(range.start.character as usize, source.find(name).unwrap());
        let hover = query(buffer, "textDocument/hover", 0, pos.character);
        assert!(hover.to_string().contains(name), "{hover}");
        assert!(!virtual_path.exists());
    }
    let other = root.join("Other.template");
    let other_buffer = servers
        .attach_typescript(
            project,
            2,
            &other,
            Rope::from("{{export const shared = 42;}}"),
            "typescriptreact",
            exe,
        )
        .unwrap();
    let source = "{{import {shared} from './Other.template'; shared;}}";
    let buffer = live.unwrap();
    buffer.change(Rope::from(source));
    let reply = query(
        &buffer,
        "textDocument/definition",
        0,
        source.rfind("shared").unwrap() as u32,
    );
    let hit = &reply[0];
    assert_eq!(
        hit.get("targetUri").unwrap_or(&hit["uri"]),
        &json!(other_buffer.uri()),
        "{reply}"
    );
    assert_eq!(
        hit.get("targetSelectionRange").unwrap_or(&hit["range"])["start"]["character"],
        15
    );
}

#[test]
#[ignore = "requires DOTDIR_TEST_BINARY"]
fn bundled_typescript_typing_annotation() {
    let exe = PathBuf::from(std::env::var_os("DOTDIR_TEST_BINARY").unwrap());
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let path = if let Some(path) = std::env::var_os("DOTDIR_TEST_AUTH_FILE") {
        PathBuf::from(path)
    } else {
        fs::write(root.join("tsconfig.json"), "{}").unwrap();
        let path = root.join("auth.ts");
        fs::write(&path, "export const auth = {};").unwrap();
        path
    };
    let source = fs::read_to_string(&path).unwrap();
    let offset = source.find("const auth =").unwrap() + "const auth".len();
    let prefix = &source[..offset];
    let (tx, rx) = mpsc::channel();
    let mut servers = LanguageServers::new(
        root.join("profile"),
        ExtensionLogs::default(),
        move |notice| {
            let _ = tx.send(notice);
        },
    );
    let mut project = servers.typescript_project(&path, "typescript").unwrap();
    project.trusted = true;
    let b = servers
        .attach_typescript(
            project,
            1,
            &path,
            Rope::from(source.as_str()),
            "typescript",
            exe,
        )
        .unwrap();
    loop {
        match rx.recv_timeout(Duration::from_secs(20)).unwrap() {
            Notice::EditorProviders { .. } => break,
            Notice::Failed { error, .. } => panic!("{error}"),
            _ => {}
        }
    }
    let line = prefix.matches('\n').count();
    let column = prefix.rsplit('\n').next().unwrap().encode_utf16().count();
    for annotation in [": a", ": an", ": any"] {
        let mut text = source.clone();
        text.insert_str(offset, annotation);
        b.change(Rope::from(text.as_str()));
        let params = json!({"textDocument":{"uri":b.uri()},"position":{"line":line,"character":column+annotation.len()},"context":{"triggerKind":2,"triggerCharacter":annotation.chars().last().unwrap()}});
        let response = b
            .request("textDocument/completion", params)
            .unwrap()
            .recv_blocking()
            .unwrap()
            .unwrap();
        let items = response
            .as_array()
            .or_else(|| response["items"].as_array())
            .unwrap();
        assert!(items.iter().any(|item| item["label"] == "any"));
        if annotation == ": a" {
            let angle = items
                .iter()
                .find(|item| item["label"] == "ANGLE_instanced_arrays")
                .expect("DOM completion");
            let resolved = b
                .request("completionItem/resolve", angle.clone())
                .unwrap()
                .recv_blocking()
                .unwrap()
                .unwrap();
            assert_eq!(resolved["documentation"]["kind"], "markdown");
            assert!(
                resolved["documentation"]["value"]
                    .as_str()
                    .unwrap()
                    .contains("WebGL")
            );
            assert!(
                resolved["detail"]
                    .as_str()
                    .unwrap()
                    .contains("ANGLE_instanced_arrays")
            );
        }
    }
    let hover = query(&b, "textDocument/hover", line as u32, column as u32 - 1);
    assert!(hover.to_string().contains("any"));
    assert_eq!(fs::read_to_string(path).unwrap(), source);
}

#[test]
#[ignore = "requires DOTDIR_TEST_BINARY"]
fn bundled_typescript_settings_and_moves() {
    let exe = PathBuf::from(std::env::var_os("DOTDIR_TEST_BINARY").unwrap());
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::write(
        root.join("tsconfig.json"),
        r#"{"compilerOptions":{"types":[]}}"#,
    )
    .unwrap();
    let old = root.join("lib.ts");
    fs::write(root.join("consts.ts"), "export const factor = 2;").unwrap();
    fs::write(
        &old,
        "import {factor} from './consts'; export function twice(n:number){return n*factor}",
    )
    .unwrap();
    let path = root.join("main.ts");
    fs::write(&path, "// disk").unwrap();
    let source = "import {twice} from './lib';\nconst result=twice(2);\n";
    fs::write(root.join("closed.ts"), source).unwrap();
    let (tx, rx) = mpsc::channel();
    let mut servers = LanguageServers::new(
        root.join("profile"),
        ExtensionLogs::default(),
        move |notice| {
            let _ = tx.send(notice);
        },
    );
    let mut project = servers.typescript_project(&path, "typescript").unwrap();
    project.trusted = true;
    let b = servers
        .attach_typescript(
            project.clone(),
            1,
            &path,
            Rope::from(source),
            "typescript",
            exe.clone(),
        )
        .unwrap();
    let catalog = crate::configuration::Catalog::builtin();
    let mut settings = extension_adapter::Settings::default();
    servers.configure_typescript(&catalog, &settings);
    loop {
        match rx.recv_timeout(Duration::from_secs(20)).unwrap() {
            Notice::EditorProviders { providers, .. } => {
                b.providers.replace(providers);
                break;
            }
            Notice::Failed { error, .. } => panic!("{error}"),
            _ => {}
        }
    }
    let ask = |method: &'static str, params| {
        b.request(method, params)
            .unwrap()
            .recv_blocking()
            .unwrap()
            .unwrap()
    };
    let doc = json!({"uri":b.uri()});
    let info = ask("custom/projectInfo", json!({"textDocument":doc}));
    assert!(
        info["configFilePath"]
            .as_str()
            .unwrap_or_default()
            .ends_with("tsconfig.json"),
        "{info}"
    );
    let hints = || {
        ask(
            "textDocument/inlayHint",
            json!({"textDocument":doc,"range":{"start":{"line":0,"character":0},"end":{"line":2,"character":0}}}),
        )
    };
    assert_eq!(hints()[0]["label"][0]["value"], "n");
    settings.configuration.insert(
        "js/ts.inlayHints.parameterNames.enabled".into(),
        json!("none"),
    );
    servers.configure_typescript(&catalog, &settings);
    assert!(hints().as_array().is_none_or(Vec::is_empty));
    assert!(
        !ask(
            "textDocument/formatting",
            json!({"textDocument":doc,"options":{"tabSize":2,"insertSpaces":true}})
        )
        .as_array()
        .unwrap()
        .is_empty()
    );
    let list = ask(
        "textDocument/completion",
        json!({"textDocument":doc,"position":{"line":1,"character":15}}),
    );
    let item = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["label"] == "twice")
        .unwrap();
    let resolved = ask("completionItem/resolve", item.clone());
    assert!(resolved.to_string().contains("number"), "{resolved}");
    let mut old = old;
    fs::create_dir(root.join("123")).unwrap();
    for (name, specifier) in [
        ("renamed.ts", "./renamed"),
        ("lib.ts", "./lib"),
        ("123/lib.ts", "./123/lib"),
    ] {
        let new = root.join(name);
        let mut listeners = RenameListeners::default();
        servers.collect_rename_listeners(&old, &new, &mut listeners);
        let (tx, rx) = mpsc::channel();
        listeners.prepare(&old, &new, tx);
        let batch = rx
            .into_iter()
            .find_map(|m| match m {
                MovePreparation::Edits(e) => Some(e),
                _ => None,
            })
            .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "// disk");
        fs::rename(&old, &new).unwrap();
        let edits = batch.into_files(&old, &new).unwrap();
        assert_eq!(
            edits.len(),
            if name.contains('/') { 3 } else { 2 },
            "{name}"
        );
        let mut changed = Vec::new();
        for file in edits {
            let target = uri_to_path(&file.uri).unwrap();
            let expected = if target == new {
                "../consts"
            } else {
                specifier
            };
            assert_eq!(file.edits[0].new_text, expected);
            let text = if target == new {
                "import {factor} from '../consts'; export function twice(n:number){return n*factor}"
                    .to_owned()
            } else {
                source.replace("./lib", specifier)
            };
            if target == path {
                b.change(Rope::from(text.as_str()));
            } else {
                fs::write(target, text).unwrap();
            }
            changed.push(file.uri.as_str().to_owned());
        }
        let mut listeners = RenameListeners::default();
        servers.collect_rename_listeners(&old, &new, &mut listeners);
        listeners.notify(&old, &new, &changed);
        old = new;
    }
    servers.restart_session(b.session());
    let next = servers
        .attach_typescript(project, 1, &path, Rope::from(source), "typescript", exe)
        .unwrap();
    assert_ne!(next.session(), b.session());
}

#[test]
#[ignore = "requires DOTDIR_TEST_BINARY"]
fn bundled_typescript_import_actions_and_quick_fixes() {
    let exe = PathBuf::from(std::env::var_os("DOTDIR_TEST_BINARY").unwrap());
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    fs::write(
        root.join("tsconfig.json"),
        r#"{"compilerOptions":{"types":[],"noUnusedLocals":true}}"#,
    )
    .unwrap();
    fs::write(
        root.join("lib.ts"),
        "export const zebra=0, apple=1, missing=2, unused=3;",
    )
    .unwrap();
    let path = root.join("main.ts");
    fs::write(&path, "// disk").unwrap();
    let source =
        "import { zebra, unused, apple } from './lib';\nconsole.log(apple, zebra, missing);\n";
    let text = Rope::from(source);
    let (tx, rx) = mpsc::channel();
    let mut servers = LanguageServers::new(
        root.join("profile"),
        ExtensionLogs::default(),
        move |notice| {
            let _ = tx.send(notice);
        },
    );
    let mut project = servers.typescript_project(&path, "typescript").unwrap();
    project.trusted = true;
    let b = servers
        .attach_typescript(project, 1, &path, text.clone(), "typescript", exe)
        .unwrap();
    let diagnostic = loop {
        match rx.recv_timeout(Duration::from_secs(20)).unwrap() {
            Notice::EditorProviders { providers, .. } => {
                b.providers.replace(providers);
            }
            Notice::Diagnostics { items, .. } => {
                let range = items
                    .iter()
                    .find(|d| d.message.contains("Cannot find name 'missing'"))
                    .map(|d| d.range);
                b.report.replace(items);
                if let Some(range) = range {
                    break range;
                }
            }
            Notice::Failed { error, .. } => panic!("{error}"),
            _ => {}
        }
    };
    let full = Range::new(Position::new(0, 0), wire_position(&text, text.len()));
    for (kind, expected) in [
        ("source.organizeImports", "apple, zebra"),
        ("source.sortImports", "apple, unused, zebra"),
        ("source.removeUnusedImports", "zebra, apple"),
        ("quickfix", "missing"),
    ] {
        let range = if kind == "quickfix" {
            diagnostic
        } else {
            assert!(b.supports_source(kind));
            full
        };
        let params = b.native_action_params(range, kind).unwrap();
        let result = b
            .request("textDocument/codeAction", params)
            .unwrap()
            .recv_blocking()
            .unwrap()
            .unwrap();
        let actions: Vec<CodeAction> = serde_json::from_value(result).unwrap();
        let action = actions
            .into_iter()
            .find(|a| {
                a.kind
                    .as_ref()
                    .is_some_and(|k| kind_matches(k.as_str(), kind))
            })
            .unwrap_or_else(|| panic!("missing {kind}"));
        assert!(action.edit.is_none());
        let mut changes: Vec<extension_adapter::WorkspaceChange> =
            serde_json::from_value(action.data.unwrap()).unwrap();
        assert_eq!(changes.len(), 1);
        let extension_adapter::WorkspaceChange::Text(file) = changes.pop().unwrap() else {
            panic!()
        };
        assert_eq!(file.uri.as_str(), b.uri());
        assert!(file.prepare(&Rope::from("changed")).is_err());
        let batch = file.prepare(&text).unwrap();
        let mut edited = source.to_string();
        edited.replace_range(batch.range, &batch.text);
        assert!(
            edited.lines().next().unwrap().contains(expected),
            "{kind}: {edited}"
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "// disk");
    }
}
