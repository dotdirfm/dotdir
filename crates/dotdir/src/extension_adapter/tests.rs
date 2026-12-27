use super::{
    Edit, EditBatch, Host, Reply, Settings, discover, editor_snapshot, offset_at, position_at,
};
use crate::extension_logs::ExtensionLogs;
use gpui_kit::component::input::Rope;
use lsp_types::Position;
use std::{path::PathBuf, sync::mpsc, time::Duration};

#[test]
fn approval_precedes_version_selection_and_catalog_registration() {
    let dir = tempfile::tempdir().unwrap();
    for major in [1, 2] {
        let root = dir.path().join(format!("fixture-{major}/extension"));
        std::fs::create_dir_all(&root).unwrap();
        let key = format!("fixture.setting{major}");
        let manifest = serde_json::json!({"name":"example","publisher":"Fixture","version":format!("{major}.0.0"),"main":"main.js",
                "contributes":{"commands":[{"command":"fixture.run","title":"Run"}],"configuration":{"properties":{(key):{"type":"boolean","default":false}}}}});
        std::fs::write(root.join("package.json"), manifest.to_string()).unwrap();
        std::fs::write(root.join("main.js"), "exports.activate=()=>{}").unwrap();
    }
    let mut policy = crate::policy::Snapshot {
        policy: serde_json::from_str(r#"{"AllowedExtensions":{"fixture.example":["1.0.0"]}}"#)
            .unwrap(),
        error: None,
    };
    let (extensions, catalog) =
        super::discover_permitted(dir.path(), &Settings::default(), None, &policy);
    assert_eq!(extensions.len(), 1);
    assert!(catalog.properties.contains_key("fixture.setting1"));
    assert!(!catalog.properties.contains_key("fixture.setting2"));
    policy.policy = serde_json::from_str(r#"{"AllowedExtensions":{}}"#).unwrap();
    let (extensions, catalog) =
        super::discover_permitted(dir.path(), &Settings::default(), None, &policy);
    assert!(extensions.is_empty());
    assert!(!catalog.properties.contains_key("fixture.setting1"));
}

#[test]
fn optional_api_requires_enabled_trusted_compatible_packages() {
    let dir = tempfile::tempdir().unwrap();
    for (name, deps) in [("api", vec!["fixture.helper"]), ("helper", vec![])] {
        let root = dir.path().join(name);
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("main.js"), "").unwrap();
        std::fs::write(
            root.join("package.json"),
            serde_json::json!({
                "name":name,"publisher":"fixture","version":"1.0.0","main":"main.js",
                "engines":{"node":">=24"},"extensionDependencies":deps,
                "capabilities":{"untrustedWorkspaces":{"supported":false}}
            })
            .to_string(),
        )
        .unwrap();
    }
    let mut settings = Settings {
        enabled: vec!["fixture.api".into(), "fixture.helper".into()],
        ..Default::default()
    };
    let extensions = super::discover(dir.path(), &settings);
    let load = |settings: &Settings, trusted, node: &str| {
        super::optional_packages(&extensions, settings, "fixture.api", trusted, node)
    };
    assert_eq!(
        load(&settings, true, "24.0.0")
            .unwrap()
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert!(load(&settings, false, "24.0.0").is_err());
    assert!(load(&settings, true, "22.16.0").is_err());
    settings.enabled.pop();
    assert!(load(&settings, true, "24.0.0").is_err());
}

#[test]
fn denied_dependencies_propagate_before_contributions_but_packs_are_independent() {
    let dir = tempfile::tempdir().unwrap();
    for (name, deps) in [
        ("a", vec!["Fixture.B"]),
        ("b", vec!["fixture.c"]),
        ("c", vec![]),
        ("pack", vec![]),
    ] {
        let root = dir.path().join(name);
        std::fs::create_dir(&root).unwrap();
        let key = format!("fixture.{name}");
        let manifest = serde_json::json!({"name":name,"publisher":"fixture","version":"1.0.0","extensionDependencies":deps,"extensionPack":["fixture.c"],"contributes":{"configuration":{"properties":{(key):{"type":"boolean"}}}}});
        std::fs::write(root.join("package.json"), manifest.to_string()).unwrap();
    }
    let policy = crate::policy::Snapshot {
        policy: serde_json::from_str(r#"{"AllowedExtensions":{"*":true,"fixture.c":false}}"#)
            .unwrap(),
        error: None,
    };
    let (_, catalog) = super::discover_permitted(dir.path(), &Settings::default(), None, &policy);
    assert!(catalog.policy_blocks["fixture.a"].contains(&crate::tr!(
        "extension-inventory-approved-with-stage-requires",
        id = "fixture.b",
        reason = crate::tr!(
            "extension-inventory-approved-with-stage-is-blocked-by-extension-policy",
            id = "fixture.c"
        )
    )));
    assert!(!catalog.properties.contains_key("fixture.a"));
    assert!(catalog.properties.contains_key("fixture.pack"));
    let (_, catalog) =
        super::discover_permitted(dir.path(), &Settings::default(), None, &Default::default());
    assert!(catalog.properties.contains_key("fixture.a"));
}

fn next_command_event(rx: &mpsc::Receiver<super::Event>) -> anyhow::Result<super::Event> {
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    loop {
        let event =
            rx.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))?;
        if !matches!(
            &event.reply,
            Ok(Reply::Window {
                event: crate::extension_window::Event::Catalog { .. }
            })
        ) {
            return Ok(event);
        }
    }
}

#[test]
#[ignore = "requires two installed compatible Node versions"]
fn separate_node_versions_route_commands_and_language_launches() -> anyhow::Result<()> {
    use serde_json::json;
    use std::fs;
    let root = tempfile::tempdir()?;
    let all = crate::node_runtime::inventory(None);
    let mut versions = all
        .iter()
        .filter(|r| crate::node_runtime::matches(&r.version, &[]).unwrap())
        .map(|r| r.version.to_string())
        .collect::<Vec<_>>();
    versions.dedup();
    assert!(versions.len() >= 2);
    let mut settings = Settings::default();
    for (name, engine, dependency, language) in [
        ("first", versions[0].as_str(), None, false),
        ("second", versions[1].as_str(), None, false),
        ("client", "*", Some("fixture.second"), false),
        ("language", versions[1].as_str(), None, true),
        ("broken", "^20", None, false),
    ] {
        let dir = root.path().join(name);
        fs::create_dir(&dir)?;
        let id = format!("fixture.{name}");
        settings.enabled.push(id.clone());
        fs::write(dir.join("package.json"),json!({"publisher":"fixture","name":name,"version":"1.0.0","main":"main.js","engines":{"node":engine},"activationEvents":if language{vec!["onLanguage:test"]}else{vec![]},"extensionDependencies":dependency.into_iter().collect::<Vec<_>>(),"contributes":{"commands":[{"command":id,"title":name}]}}).to_string())?;
        let expected = if name == "first" {
            &versions[0]
        } else {
            &versions[1]
        };
        fs::write(
            dir.join("main.js"),
            format!(
                r#"exports.activate=()=>{{
                const api=require('vscode');
                api.commands.registerCommand('{id}',()=>{{
                    require('node:assert').equal(process.versions.node,'{expected}');
                    if ('{name}'==='client') require('node:assert').equal(api.extensions.getExtension('fixture.second').exports,process.pid);
                }});
                return process.pid;
            }}"#
            ),
        )?;
    }
    let extensions = discover(root.path(), &settings);
    let (tx, rx) = mpsc::channel();
    let mut host = Host::new(
        root.path().join("cache"),
        root.path().join("state.sqlite3"),
        ExtensionLogs::default(),
        move |e| {
            let _ = tx.send(e);
        },
    );
    host.set_workspace(Some(root.path().into()), true, &settings)?;
    host.start(&settings, &extensions)?;
    assert_eq!(host.processes.len(), 2);
    assert!(host.select_extension("fixture.broken").is_err());
    for (i, name) in ["first", "second", "client", "first"].iter().enumerate() {
        let e = extensions
            .iter()
            .find(|e| e.id == format!("fixture.{name}"))
            .unwrap();
        if i == 2 {
            let survivor = host.routes["fixture.second"];
            let failed = host.routes["fixture.first"];
            host.disconnect(failed);
            assert!(!host.is_current(failed));
            assert_eq!(host.routes["fixture.second"], survivor);
        }
        host.run(
            &settings,
            &extensions,
            e.invocation(&e.commands[0], i as u64, None),
            None,
            Rope::from(""),
        )?;
        loop {
            let event = rx.recv_timeout(Duration::from_secs(6))?;
            if !host.select_process(event.process) {
                continue;
            }
            if let Reply::Done { id, error } = event.reply? {
                assert_eq!(id, i as u64);
                if let Some(err) = error {
                    return Err(err.into());
                }
                host.pending.take();
                break;
            }
        }
    }
    let lang = extensions
        .iter()
        .find(|e| e.id == "fixture.language")
        .unwrap();
    let launch = lang.language_launch(&settings, root.path(), true);
    let output = launch.test_command()?.arg("--version").output()?;
    assert_eq!(
        String::from_utf8(output.stdout)?.trim(),
        format!("v{}", versions[1])
    );
    Ok(())
}

#[test]
fn inlay_preference_persists_without_restarting_the_extension_host() {
    let default = Settings::default();
    let mut settings = default.clone();
    settings.set_show_inlay_hints(false);
    let restored: Settings =
        serde_json::from_value(serde_json::to_value(&settings).unwrap()).unwrap();
    assert!(!restored.show_inlay_hints());
    assert!(!default.requires_host_reload(&restored));
    settings.set_show_inlay_hints(true);
    assert!(settings.show_inlay_hints());
    assert!(!restored.requires_host_reload(&settings));
    settings.enabled.push("example.language".into());
    assert!(restored.requires_host_reload(&settings));
}

#[test]
fn localizes_extension_names_and_commands_with_locale_fallbacks() {
    let temp = tempfile::tempdir().unwrap();
    let package = temp.path().join("example/extension");
    std::fs::create_dir_all(package.join("l10n")).unwrap();
    for (file, contents) in [
        (
            "package.json",
            r#"{
                "name":"example", "publisher":"Fixture", "version":"1.0.0",
                "displayName":"%name%", "main":"main.js", "l10n":"./l10n",
                "contributes":{"commands":[
                    {"command":"example.open", "title":"%open%", "category":"%category%"},
                    {"command":"example.copy", "title":"%copy%"},
                    {"command":"example.help", "title":"100% help"}
                ]}
            }"#,
        ),
        (
            "package.nls.json",
            r#"{"name":"Example","category":{"message":"Files","comment":["category"]},"open":"Open","copy":"Copy"}"#,
        ),
        (
            "package.nls.fr.json",
            r#"{"name":"Exemple","category":"Fichiers","open":"Ouvrir"}"#,
        ),
        (
            "package.nls.fr-ca.json",
            r#"{"open":"Ouvrir ici","copy":42}"#,
        ),
        (
            "l10n/bundle.l10n.fr.json",
            r#"{"Hello, {name}":"Bonjour, {name}"}"#,
        ),
    ] {
        std::fs::write(package.join(file), contents).unwrap();
    }
    let settings = Settings {
        locale: Some("fr_CA.UTF-8".into()),
        ..Default::default()
    };
    let extensions = discover(temp.path(), &settings);
    let extension = &extensions[0];
    assert_eq!(extension.title, "Exemple");
    assert_eq!(
        extension.commands[0].id,
        "vscode:fixture.example:example.open"
    );
    assert_eq!(extension.commands[0].title, "Fichiers: Ouvrir ici");
    assert_eq!(
        extension.commands[0].original_title.as_deref(),
        Some("Files: Open")
    );
    assert_eq!(extension.commands[1].title, "Copy");
    assert_eq!(extension.commands[2].title, "100% help");
    let localization = serde_json::to_value(&extension.localization).unwrap();
    assert_eq!(localization["locale"], "fr-ca");
    assert_eq!(localization["packageJson"]["displayName"], "Exemple");
    assert_eq!(
        localization["bundle"]["messages"]["Hello, {name}"],
        "Bonjour, {name}"
    );

    let base = discover(
        temp.path(),
        &Settings {
            locale: Some("ja".into()),
            ..Default::default()
        },
    );
    assert_eq!(base[0].commands[0].title, "Files: Open");
    assert!(base[0].commands[0].original_title.is_none());
}

#[test]
fn file_association_and_dedicated_language_client_win_over_incidental_activation() {
    let dir = tempfile::tempdir().unwrap();
    for (name, languages) in [
        (
            "components",
            serde_json::json!([{"id":"component","extensions":[".component"]}]),
        ),
        ("typescript", serde_json::json!([])),
    ] {
        let path = dir.path().join(name);
        std::fs::create_dir(&path).unwrap();
        let manifest = serde_json::json!({"name":name,"publisher":"test","version":"1","main":"main.js",
                "activationEvents":["onLanguage:typescript"],"contributes":{"languages":languages}});
        std::fs::write(path.join("package.json"), manifest.to_string()).unwrap();
    }
    let native_languages: std::collections::BTreeSet<String> =
        ["typescript"].into_iter().map(String::from).collect();
    let settings = Settings {
        enabled: vec!["test.components".into(), "test.typescript".into()],
        native_languages: native_languages.clone(),
        ..Default::default()
    };
    let packages = discover(dir.path(), &settings);
    let companion_only = Settings {
        enabled: vec!["test.components".into()],
        native_languages: native_languages.clone(),
        ..Default::default()
    };
    let ts = std::path::Path::new("host.ts");
    assert!(super::language_extension(&packages, &companion_only, ts).is_none());
    assert_eq!(
        packages
            .iter()
            .find(|e| e.id == "test.components")
            .unwrap()
            .companion_language(ts, &native_languages),
        Some("typescript")
    );
    let mut fresh = discover(dir.path(), &settings);
    let broad = fresh
        .iter_mut()
        .find(|e| e.id == "test.typescript")
        .unwrap();
    broad.activation_events.push("onLanguage:python".into());
    assert_eq!(
        broad.companion_language(ts, &native_languages),
        Some("typescript")
    );
    for (file, expected) in [
        ("file.ts", "test.typescript"),
        ("file.component", "test.components"),
    ] {
        let (extension, _) =
            super::language_extension(&packages, &settings, std::path::Path::new(file)).unwrap();
        assert_eq!(extension.id, expected);
    }
}

#[test]
fn menu_visibility_is_independent_of_bindings_and_enablement() {
    let dir = tempfile::tempdir().unwrap();
    let package = dir.path().join("example");
    std::fs::create_dir(&package).unwrap();
    std::fs::write(package.join("package.json"),r#"{
            "name":"example","publisher":"fixture","version":"1","main":"main.js",
            "contributes":{
                "commands":[{"command":"example.run","title":"Run","enablement":"ready"}],
                "menus":{"commandPalette":[{"command":"example.run","when":"showIt"}]},
                "keybindings":[
                    {"command":"example.run","key":"ctrl+k ctrl+l","mac":"cmd+k cmd+l","when":"editorTextFocus","args":{"line":1}},
                    {"command":"example.private","key":"alt+f12"}
                ]
            }
        }"#).unwrap();
    let ext = discover(dir.path(), &Settings::default()).pop().unwrap();
    let cmd = &ext.commands[0];
    let mut values = serde_json::Map::new();
    values.insert("showIt".into(), true.into());
    assert!(!cmd.in_palette(&values));
    values.insert("ready".into(), true.into());
    assert!(cmd.in_palette(&values));
    values.remove("showIt");
    assert!(cmd.enabled.test(&values));
    assert!(!cmd.in_palette(&values));
    let shortcut = &cmd.shortcuts[0];
    assert_eq!(
        shortcut.key,
        if cfg!(target_os = "macos") {
            "cmd-k cmd-l"
        } else {
            "ctrl-k ctrl-l"
        }
    );
    assert_eq!(shortcut.args, Some(serde_json::json!({"line":1})));
    assert!(!shortcut.when.test(&values));
    values.insert("editorTextFocus".into(), true.into());
    assert!(shortcut.when.test(&values));
    assert!(!ext.commands[1].in_palette(&values));
    assert_eq!(ext.commands[1].shortcuts[0].key, "alt-f12");
}

#[test]
fn edit_batch_validates_utf16_and_preserves_text_between_replacements() {
    let source = Rope::from("z😀\r\nkeep\r\nβ");
    let edit = |start, end, text: &str| Edit {
        start,
        end,
        text: text.into(),
    };
    let batch = EditBatch::prepare(
        &source,
        vec![
            edit(Position::new(2, 0), Position::new(2, 1), "b"),
            edit(Position::new(0, 1), Position::new(0, 3), "a"),
        ],
    )
    .unwrap();
    assert_eq!(batch.range, 1..source.len());
    assert_eq!(batch.text, "a\r\nkeep\r\nb");
    assert_eq!(batch.translate(source.len()), 1 + batch.text.len());
    assert_eq!(position_at(&source, 6), Position::new(0, 3)); // Inside CRLF.
    assert_eq!(offset_at(&source, Position::new(0, 4)), None);
    assert_eq!(offset_at(&source, Position::new(0, 2)), None); // Inside surrogate pair.
    assert!(
        EditBatch::prepare(
            &source,
            vec![
                edit(Position::new(0, 0), Position::new(1, 0), ""),
                edit(Position::new(0, 1), Position::new(0, 3), "a"),
            ],
        )
        .is_none()
    );
}

fn custom_fixture(
    source: &str,
) -> anyhow::Result<(
    tempfile::TempDir,
    std::path::PathBuf,
    Host,
    mpsc::Receiver<super::Event>,
)> {
    use serde_json::json;
    use std::fs;
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let path = root.join("document.fixture");
    fs::write(&path, "before")?;
    let package = root.join("extension");
    fs::create_dir(&package)?;
    fs::write(package.join("package.json"),json!({"name":"custom","publisher":"fixture","version":"1.0.0","main":"main.cjs","contributes":{"customEditors":[{"viewType":"fixture.edit","displayName":"Fixture","selector":[{"filenamePattern":"*.fixture"}]}]}}).to_string())?;
    fs::write(package.join("main.cjs"), source)?;
    let mut settings = Settings {
        enabled: vec!["fixture.custom".into()],
        ..Default::default()
    };
    super::adapter::install_fixture(&root, &mut settings)?;
    let packages = discover(&root, &settings);
    let (send, recv) = mpsc::channel();
    let mut host = Host::new(
        root.join("cache"),
        root.join("state.sqlite3"),
        ExtensionLogs::default(),
        move |e| {
            let _ = send.send(e);
        },
    );
    host.set_workspace(Some(root.clone()), true, &settings)?;
    host.run(
        &settings,
        &packages,
        super::Invocation {
            id: 1,
            extension: "fixture.custom".into(),
            command: packages[0].commands[0].command.clone(),
            args: Some(json!({"path":path,"column":1})),
            editor: None,
        },
        None,
        Default::default(),
    )?;
    Ok((temp, path, host, recv))
}
#[test]
#[ignore = "requires Node, DOTDIR_TEST_VSIX, DOTDIR_TEST_PUBLIC_DER and DOTDIR_TEST_WEBVIEW_EXE built with --features standalone-webview"]
fn custom_editor_text_changes() -> anyhow::Result<()> {
    use crate::{app::extension_documents::Request, extension_window::Event};
    use serde_json::json;
    let (_temp, _, host, recv) = custom_fixture(
        r#"
          const v=require('vscode');
          exports.activate=()=>v.window.registerCustomEditorProvider('fixture.edit',{
            async resolveCustomTextEditor(doc,panel){
              v.workspace.onDidChangeTextDocument(e=>{if(e.document===doc)console.log(doc.getText())});
              const edit=new v.WorkspaceEdit();
              edit.replace(doc.uri,new v.Range(0,0,0,6),'after');
              if(!await v.workspace.applyEdit(edit))throw Error('edit rejected');
            }
          });
        "#,
    )?;
    let endpoint = host.window_peer().unwrap().upgrade().unwrap();
    let mut snapshot = json!({"column":1,"anchor":{"line":0,"character":0},"active":{"line":0,"character":0},"fileName":"document.fixture","languageId":"plaintext","text":"before","version":1,"revision":"1:0","isDirty":false});
    let mut observed = false;
    loop {
        match next_command_event(&recv)?.reply? {
            Reply::Window {
                event: Event::Document { id, request, .. },
            } => {
                match request {
                    Request::Open { uri, .. } => snapshot["uri"] = json!(uri),
                    Request::Show { preview: false, .. } => {}
                    Request::Edit {
                        revision, edits, ..
                    } => {
                        assert_eq!(revision, "1:0");
                        assert_eq!(edits[0].text, "after");
                        snapshot["text"] = json!("after");
                        snapshot["revision"] = json!("1:1");
                        snapshot["version"] = json!(2);
                        snapshot["isDirty"] = json!(true);
                    }
                    _ => panic!("unexpected document request"),
                }
                (endpoint.0)(json!({"kind":"documentResponse","id":id,"value":snapshot}));
            }
            Reply::Log { message, .. } => observed |= message.trim() == "after",
            Reply::Window {
                event: Event::Custom { action, data, .. },
            } if action == "update" => {
                assert!(observed);
                assert_eq!(data["dirty"], true);
                break;
            }
            Reply::Done { error: Some(e), .. } => return Err(e.into()),
            Reply::ShowMessage { request } => anyhow::bail!("{}", request.message),
            _ => {}
        }
    }
    Ok(())
}
#[test]
#[ignore = "requires Node, DOTDIR_TEST_VSIX, DOTDIR_TEST_PUBLIC_DER and DOTDIR_TEST_WEBVIEW_EXE built with --features standalone-webview"]
fn custom_editor_two_native_views() -> anyhow::Result<()> {
    use crate::extension_window::Event;
    use serde_json::json;
    use std::fs;
    let (_temp, path, host, recv) = custom_fixture(
        r#"
        const v=require('vscode'),fs=require('node:fs');
        exports.activate=()=>{
          const changes=new v.EventEmitter(), panels=new Set();
          v.window.registerCustomEditorProvider('fixture.edit',{
            onDidChangeCustomDocument:changes.event,
            openCustomDocument(uri){return {uri,value:'before',dispose(){console.log('disposed')}}},
            resolveCustomEditor(d,p){
              panels.add(p);p.onDidDispose(()=>panels.delete(p));
              p.webview.options={enableScripts:true};
              const set=value=>{d.value=value;for(const panel of panels)panel.webview.postMessage(value)};
              p.webview.onDidReceiveMessage(msg=>{
                if(msg==='edit'){set('after');changes.fire({document:d,undo:()=>set('before'),redo:()=>set('after')})}
                else console.log('seen '+p.viewColumn+' '+msg)
              });
              p.webview.html='<script>const api=acquireVsCodeApi();window.addEventListener("message",e=>api.postMessage(e.data));'+(p.viewColumn===2?'api.postMessage("edit")':'')+'</script>';
            },
            backupCustomDocument(d,{destination}){fs.writeFileSync(destination.fsPath,d.value);console.log('backup');return {id:destination.fsPath,delete(){fs.unlinkSync(destination.fsPath)}}},
            saveCustomDocument(d){fs.writeFileSync(d.uri.fsPath,d.value)}
          },{supportsMultipleEditorsPerDocument:true});
        }"#,
    )?;
    let endpoint = host.window_peer().unwrap().upgrade().unwrap();
    let send = |handle: u64, action: &str| {
        (endpoint.0)(json!({"kind":"custom","handle":handle,"action":action}))
    };
    let mut seen = std::collections::HashSet::new();
    let mut wait = |wanted: &[&str]| -> anyhow::Result<()> {
        while !wanted.iter().all(|s| seen.contains(*s)) {
            match next_command_event(&recv)
                .map_err(|e| anyhow::anyhow!("{e}, waiting for {wanted:?}, saw {seen:?}"))?
                .reply?
            {
                // This headless host has no GPUI parent. Exercise the standalone
                // transport used on platforms without child webview support.
                Reply::Window {
                    event: Event::Webview { host, action, .. },
                } if action == "open" => {
                    (endpoint.0)(json!({"kind":"webview","host":host,"data":{"event":"fallback"}}));
                }
                Reply::Window {
                    event:
                        Event::Custom {
                            handle,
                            action,
                            data,
                        },
                } => {
                    seen.insert(format!("{action} {handle} {}", data["dirty"]));
                }
                Reply::Log { message, .. } => {
                    seen.insert(message.trim().to_owned());
                }
                Reply::Done { error: Some(e), .. } => return Err(e.into()),
                Reply::ShowMessage { request } => anyhow::bail!("{}", request.message),
                _ => {}
            }
        }
        for s in wanted {
            seen.remove(*s);
        }
        Ok(())
    };
    wait(&["open 1 false"])?;
    send(1, "another");
    wait(&[
        "seen 1 after",
        "seen 2 after",
        "backup",
        "update 1 true",
        "update 2 true",
    ])?;
    send(1, "save");
    wait(&["update 1 false", "update 2 false"])?;
    assert_eq!(fs::read_to_string(path)?, "after");
    send(1, "close");
    wait(&["closed 1 null"])?;
    send(2, "undo");
    wait(&["seen 2 before", "update 2 true", "backup"])?;
    send(2, "redo");
    wait(&["seen 2 after", "update 2 false"])?;
    send(2, "close");
    wait(&["closed 2 null", "disposed"])?;
    Ok(())
}

#[test]
#[ignore = "requires Node.js 22.15 or newer, DOTDIR_TEST_VSIX and DOTDIR_TEST_PUBLIC_DER"]
fn cancelled_untitled_save_keeps_the_document_open() -> anyhow::Result<()> {
    use crate::app::extension_documents::Request;
    use crate::extension_window::Event;
    use serde_json::json;
    use std::fs;

    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let package = root.join("extension");
    fs::create_dir(&package)?;
    fs::write(
        package.join("package.json"),
        json!({
            "name":"documents","publisher":"fixture","version":"1.0.0","main":"main.cjs",
            "activationEvents":["onStartupFinished"]
        })
        .to_string(),
    )?;
    fs::write(
        package.join("main.cjs"),
        r#"
            const v = require('vscode');
            const assert = require('node:assert/strict');
            exports.activate = async () => {
                const doc = await v.workspace.openTextDocument({language:'typescript',content:'draft'});
                assert(v.workspace.textDocuments.includes(doc));
                assert.equal(await doc.save(), false);
                assert(doc.isUntitled && doc.isDirty && !doc.isClosed);
                assert.equal(doc.getText(), 'draft');
                console.log('cancelled');
            };
        "#,
    )?;
    let mut settings = Settings {
        enabled: vec!["fixture.documents".into()],
        ..Default::default()
    };
    super::adapter::install_fixture(&root, &mut settings)?;
    let packages = discover(&root, &settings);
    let (send, recv) = mpsc::channel();
    let mut host = Host::new(
        root.join("cache"),
        root.join("state.sqlite3"),
        ExtensionLogs::default(),
        move |event| {
            let _ = send.send(event);
        },
    );
    host.set_workspace(Some(root.clone()), true, &settings)?;
    host.activate(&settings, &packages, "fixture.documents")?;
    let endpoint = host.window_peer().unwrap().upgrade().unwrap();
    let Reply::Window {
        event:
            Event::Document {
                owner,
                id,
                request:
                    Request::Open {
                        uri,
                        content,
                        language,
                        encoding: None,
                    },
            },
    } = next_command_event(&recv)?.reply?
    else {
        panic!("expected open")
    };
    assert_eq!(owner.as_deref(), Some("fixture.documents"));
    assert!(uri.starts_with("untitled:"));
    (endpoint.0)(json!({"kind":"documentResponse","id":id,"value":{
        "uri":uri,"fileName":"Untitled","text":content,"languageId":language,"version":1,"revision":"1:0","isDirty":true
    }}));
    let Reply::Window {
        event:
            Event::Document {
                owner,
                id,
                request:
                    Request::Save {
                        uri: target,
                        save_as: false,
                    },
            },
    } = next_command_event(&recv)?.reply?
    else {
        panic!("expected save")
    };
    assert_eq!(owner.as_deref(), Some("fixture.documents"));
    assert_eq!(uri, target);
    (endpoint.0)(json!({"kind":"documentResponse","id":id,"value":null}));
    assert!(
        matches!(next_command_event(&recv)?.reply?,Reply::Log{message,..} if message.trim()=="cancelled")
    );
    Ok(())
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn startup_extension_activates_once_without_an_editor() -> anyhow::Result<()> {
    use serde_json::json;
    use std::fs;
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let package = root.join("extension");
    fs::create_dir(&package)?;
    fs::write(
        package.join("package.json"),
        json!({
            "name":"startup","publisher":"fixture","version":"1.0.0","main":"main.cjs",
            "activationEvents":["*"]
        })
        .to_string(),
    )?;
    fs::write(
        package.join("main.cjs"),
        r#"
            const v = require('vscode');
            const fs = require('node:fs');
            exports.activate = async context => {
                const count = context.globalState.get('count', 0);
                if (count !== context.workspaceState.get('count', 0)) throw Error('Scopes disagree');
                await context.globalState.update('count', count + 1);
                await context.workspaceState.update('count', count + 1);
                if (v.window.activeTextEditor) throw Error('Unexpected editor');
                const folder = v.workspace.workspaceFolders[0];
                fs.appendFileSync(require('node:path').join(folder.uri.fsPath, 'activations'), String(count + 1));
                console.log('activated');
            };
        "#,
    )?;
    let settings = Settings {
        enabled: vec!["fixture.startup".into()],
        ..Default::default()
    };
    let packages = discover(&root, &settings);
    assert!(packages[0].on_startup());
    let (send, recv) = mpsc::channel();
    let mut host = Host::new(
        root.join("cache"),
        root.join("state.sqlite3"),
        ExtensionLogs::default(),
        move |e| {
            let _ = send.send(e);
        },
    );
    host.set_workspace(Some(root.clone()), true, &settings)?;
    for _ in 0..2 {
        host.activate(&settings, &packages, "fixture.startup")?;
    }
    let event = next_command_event(&recv)?.reply?;
    assert!(
        matches!(event, Reply::Log { extension, message } if extension == "fixture.startup" && message.trim() == "activated")
    );
    assert_eq!(fs::read_to_string(root.join("activations"))?, "1");
    let old = host.process_id().unwrap();
    let peer = host.window_peer().unwrap();
    host.processes.get_mut(&old).unwrap().child.kill()?;
    let exit = next_command_event(&recv)?;
    assert_eq!(exit.process, old);
    assert!(exit.reply.is_err());
    host.disconnect(old);
    assert!(peer.upgrade().is_none());
    host.activate(&settings, &packages, "fixture.startup")?;
    assert_ne!(host.process_id(), Some(old));
    assert!(
        matches!(next_command_event(&recv)?.reply?,Reply::Log{message,..} if message.trim()=="activated")
    );
    assert_eq!(fs::read_to_string(root.join("activations"))?, "12");
    Ok(())
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn save_listeners_await_delayed_edits_in_registration_order() -> anyhow::Result<()> {
    use serde_json::json;
    use std::{fs, time::Instant};

    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let package = root.join("fixture");
    fs::create_dir(&package)?;
    fs::write(
        package.join("package.json"),
        json!({
            "name":"save","publisher":"fixture","version":"1.0.0","main":"main.cjs",
            "activationEvents":["onStartupFinished"]
        })
        .to_string(),
    )?;
    fs::write(
        package.join("main.cjs"),
        r#"
            const v = require('vscode');
            const insert = (line, text) => v.TextEdit.insert(new v.Position(line, 0), text);
            exports.activate = () => {
                v.workspace.onWillSaveTextDocument(event => {
                    event.waitUntil(new Promise(resolve => setTimeout(() => {
                        let lateRejected = false;
                        try { event.waitUntil(Promise.resolve()); }
                        catch { lateRejected = true; }
                        resolve(lateRejected && event.reason === v.TextDocumentSaveReason.Manual
                            ? [insert(0, 'header\r\n')] : []);
                    }, 30)));
                });
                v.workspace.onWillSaveTextDocument(event => {
                    if (event.document.lineAt(0).text === 'header' && event.document.isDirty)
                        event.waitUntil(Promise.resolve([insert(1, 'body: ')]));
                });
                v.workspace.onWillSaveTextDocument(() => { throw Error('disposed listener'); }).dispose();
                console.log('ready');
            };"#,
    )?;
    let settings = Settings {
        enabled: vec!["fixture.save".into()],
        ..Default::default()
    };
    let packages = discover(&root, &settings);
    let (send, events) = mpsc::channel();
    let mut host = Host::new(
        root.join("cache"),
        root.join("state.sqlite3"),
        ExtensionLogs::default(),
        move |event| {
            let _ = send.send(event);
        },
    );
    host.set_workspace(Some(root.clone()), true, &settings)?;
    host.activate(&settings, &packages, "fixture.save")?;
    let deadline = Instant::now() + Duration::from_secs(8);
    let receive = || events.recv_timeout(deadline.saturating_duration_since(Instant::now()));
    loop {
        match receive()?.reply? {
            Reply::SaveListeners { active } => host.save_listener(active),
            Reply::Log { message, .. } if message.trim() == "ready" => break,
            _ => {}
        }
    }
    assert!(!host.listeners.is_empty());
    let mut text = Rope::from("β");
    let snapshot = editor_snapshot(&root.join("file.txt"), 7, &text, 0..0, false);
    let result = host.will_save(snapshot, true)?;
    loop {
        if let Reply::SaveEdits { id, batches } = receive()?.reply? {
            host.receive_save_edits(id, batches);
            break;
        }
    }
    let groups = result.recv_blocking()?;
    assert_eq!(groups.len(), 2);
    for group in groups {
        let edit = EditBatch::prepare(&text, group.into_iter().map(Into::into).collect()).unwrap();
        text.remove(edit.range.clone());
        text.insert(edit.range.start, &edit.text);
    }
    assert_eq!(text.to_string(), "header\r\nbody: β");
    Ok(())
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn restricted_command_host_respects_grant_and_revocation() -> anyhow::Result<()> {
    exercise_trust(None)
}
pub(super) fn exercise_trust(adapter: Option<&std::path::Path>) -> anyhow::Result<()> {
    use serde_json::{Value, json};
    use std::{fs, time::Instant};
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    for (name, support, deps) in [
        ("limited", json!("limited"), vec![]),
        ("full", json!(true), vec![]),
        ("blocked", json!(false), vec![]),
        ("dependent", json!(true), vec!["fixture.blocked"]),
    ] {
        let dir = root.join(name);
        fs::create_dir(&dir)?;
        fs::write(
            dir.join("package.json"),
            json!({
                "name": name, "publisher": "fixture", "version": "1.0.0", "main": "main.cjs",
                "extensionDependencies": deps, "activationEvents": ["onStartupFinished"],
                "capabilities": {"untrustedWorkspaces": {"supported": support,
                    "restrictedConfigurations": ["tool.path", "tool.options.runtime"]}}
            })
            .to_string(),
        )?;
        fs::write(
            dir.join("main.cjs"),
            r#"
                const v = require('vscode');
                exports.activate = () => {
                    const config = v.workspace.getConfiguration('tool', { languageId: 'go' });
                    console.log(JSON.stringify([
                        v.workspace.isTrusted, config.get('path'), config.options.runtime,
                        config.get('options.keep'), config.inspect('path').workspaceLanguageValue,
                        !!v.extensions.getExtension('fixture.blocked'),
                        !!v.extensions.getExtension('fixture.dependent'),
                        !!v.extensions.getExtension('fixture.full')
                    ]));
                };"#,
        )?;
    }
    let mut settings = Settings {
        enabled: ["limited", "full", "blocked", "dependent"]
            .map(|id| format!("fixture.{id}"))
            .into(),
        configuration: json!({"tool.path": "user", "tool.options": {"runtime": "user"}})
            .as_object()
            .unwrap()
            .clone(),
        ..Default::default()
    };
    fs::create_dir(root.join(".vscode"))?;
    fs::write(
        crate::project_settings::path(&root),
        json!({
            "tool.path": "workspace", "tool.options": {"runtime": "workspace", "keep": true},
            "[go][rust]": {"tool.path": "language"}, "[go]": {"tool.path": "single"}
        })
        .to_string(),
    )?;
    if let Some(archive) = adapter {
        let package = crate::open_vsx::install_from_vsix(archive, &root)?;
        settings.enabled.push(super::adapter::ID.into());
        assert_eq!(
            super::discover_with_catalog(&root, &settings)
                .1
                .vscode_adapter,
            Some(package.root.canonicalize()?)
        );
    }
    let packages = discover(&root, &settings);
    let (send, events) = mpsc::channel();
    let mut host = Host::new(
        root.join("cache"),
        root.join("state.sqlite3"),
        ExtensionLogs::default(),
        move |e| {
            let _ = send.send(e);
        },
    );
    for trusted in [false, true, false] {
        host.set_workspace(Some(root.clone()), trusted, &settings)?;
        host.activate(&settings, &packages, "fixture.limited")?;
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let event = events.recv_timeout(deadline.saturating_duration_since(Instant::now()))?;
            if !host.is_current(event.process) {
                continue;
            }
            if let Reply::Log { message, .. } = event.reply? {
                let observed: Value = serde_json::from_str(message.trim())?;
                assert_eq!(
                    observed,
                    if trusted {
                        json!([
                            true,
                            "single",
                            "workspace",
                            true,
                            "single",
                            true,
                            true,
                            true
                        ])
                    } else {
                        json!([false, "user", "user", true, null, false, false, true])
                    }
                );
                break;
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn command_extensions_activate_dependencies_and_share_exports() {
    use serde_json::json;
    let root = tempfile::tempdir().unwrap();
    for (name, commands, dependencies, js) in [
        (
            "api",
            vec![],
            vec![],
            r#"
                const vscode = require('vscode');
                exports.activate = context => {
                    if (context.extension.isActive) throw Error('premature activation');
                    return { localize: () => vscode.l10n.t('origin'), echo: x => x };
                };
            "#,
        ),
        (
            "lazy",
            vec!["fixture.echo"],
            vec![],
            r#"
                const vscode = require('vscode');
                let previous;
                exports.activate = ctx => {
                    const content = vscode.workspace.registerTextDocumentContentProvider('fixture', {
                        provideTextDocumentContent: () => 'restored'
                    });
                    const serializer = vscode.window.registerWebviewPanelSerializer('fixture', {
                        deserializeWebviewPanel: async () => {}
                    });
                    if (!previous) {
                        previous = content;
                        throw Error('interrupted activation');
                    }
                    previous.dispose();
                    ctx.subscriptions.push(content, serializer);
                    return vscode.commands.registerCommand('fixture.echo', x => x);
                };
            "#,
        ),
        (
            "middle",
            vec![],
            vec!["fixture.api"],
            "exports.activate = () => ({})",
        ),
        (
            "client",
            vec!["fixture.run"],
            vec!["fixture.middle"],
            r#"
                const v = require('vscode');
                const assert = require('node:assert/strict');
                exports.activate = ctx => {
                    const api = v.extensions.getExtension('Fixture.API');
                    assert.ok(api.isActive);
                    assert.equal(api.exports.localize(), 'api');
                    assert.equal(v.l10n.t('origin'), 'client');
                    assert.ok(v.extensions.all.includes(ctx.extension));
                    assert.equal(v.extensions.getExtension('fixture.disabled'), undefined);
                    return v.commands.registerCommand('fixture.run', async () => {
                        const lazy = v.extensions.getExtension('fixture.lazy');
                        assert.equal(lazy.isActive, false);
                        assert.ok((await v.commands.getCommands()).includes('fixture.echo'));
                        const value = {};
                        await assert.rejects(lazy.activate(), /interrupted activation/);
                        assert.equal(await v.commands.executeCommand('fixture.echo', value), value);
                        const doc = await v.workspace.openTextDocument(v.Uri.parse('fixture:/test'));
                        assert.equal(doc.getText(), 'restored');
                        assert.equal(lazy.isActive, true);
                        assert.equal(await api.activate(), api.exports);
                        assert.equal(api.exports.echo(value),value);
                    });
                };
            "#,
        ),
        (
            "disabled",
            vec![],
            vec![],
            "throw Error('disabled extension loaded')",
        ),
    ] {
        let dir = root.path().join(name);
        std::fs::create_dir_all(dir.join("l10n")).unwrap();
        let commands = commands
            .into_iter()
            .map(|id| json!({"command":id,"title":id}))
            .collect::<Vec<_>>();
        std::fs::write(dir.join("package.json"), json!({
                "publisher":"fixture", "name":name, "version":"1.0.0", "main":"main.js", "l10n":"./l10n",
                "extensionDependencies": dependencies, "contributes":{"commands":commands,
                    "languages": if name == "api" || name == "middle" { vec![json!({"id":name})] } else { vec![] }}
            }).to_string()).unwrap();
        std::fs::write(dir.join("main.js"), js).unwrap();
        std::fs::write(
            dir.join("l10n/bundle.l10n.fr.json"),
            json!({"origin":name}).to_string(),
        )
        .unwrap();
    }
    let settings = Settings {
        locale: Some("fr".into()),
        enabled: ["api", "middle", "client", "lazy"]
            .map(|n| format!("fixture.{n}"))
            .to_vec(),
        ..Default::default()
    };
    let packages = discover(root.path(), &settings);
    let client = packages.iter().find(|e| e.id == "fixture.client").unwrap();
    let (send, recv) = mpsc::channel();
    let mut host = Host::new(
        root.path().join("cache"),
        root.path().join("state.sqlite3"),
        ExtensionLogs::default(),
        move |e| {
            let _ = send.send(e);
        },
    );
    host.set_workspace(Some(root.path().to_owned()), true, &settings)
        .unwrap();
    let text = Rope::from("abc");
    let editor = editor_snapshot(&root.path().join("test.txt"), 1, &text, 0..0, false);
    host.run(
        &settings,
        &packages,
        client.invocation(&client.commands[0], 1, editor),
        1,
        text,
    )
    .unwrap();
    match next_command_event(&recv).unwrap().reply.unwrap() {
        Reply::Done { error: None, .. } => {}
        Reply::Done {
            error: Some(error), ..
        } => panic!("{:#}", anyhow::Error::from(error)),
        _ => panic!("expected command result"),
    }
}

#[test]
#[ignore = "requires Node.js 22.15 or newer and Git"]
fn native_git_dependency_and_commands() -> anyhow::Result<()> {
    use serde_json::json;
    use std::fs;
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().canonicalize()?;
    let repo = root.join("repo");
    assert!(
        std::process::Command::new("git")
            .args(["init", "-q", "-b", "main"])
            .arg(&repo)
            .status()?
            .success()
    );
    fs::write(repo.join("sample"), "hello")?;
    let dir = root.join("fixture");
    fs::create_dir(&dir)?;
    fs::write(dir.join("package.json"),json!({"publisher":"fixture","name":"client","version":"1.0.0","main":"main.js","extensionDependencies":["vscode.git","vscode.git-base"],"contributes":{"commands":[{"command":"fixture.run","title":"Run"}]}}).to_string())?;
    fs::write(
        dir.join("main.js"),
        include_str!("../../tests/fixtures/native-git.cjs"),
    )?;
    let settings = Settings {
        enabled: vec!["fixture.client".into()],
        ..Default::default()
    };
    let packages = discover(&root, &settings);
    let client = &packages[0];
    let (send, recv) = mpsc::channel();
    let mut host = Host::new(
        root.join("cache"),
        root.join("state.sqlite3"),
        ExtensionLogs::default(),
        move |e| {
            let _ = send.send(e);
        },
    );
    host.set_workspace(Some(repo.clone()), true, &settings)?;
    let text = Rope::from("hello");
    let editor = editor_snapshot(&repo.join("sample"), 1, &text, 0..0, false);
    host.run(
        &settings,
        &packages,
        client.invocation(&client.commands[0], 1, editor),
        1,
        text,
    )?;
    match next_command_event(&recv)?.reply? {
        Reply::Done { error: None, .. } => Ok(()),
        Reply::Done {
            error: Some(error), ..
        } => Err(anyhow::Error::from(error)),
        _ => panic!("expected command result"),
    }
}

#[test]
#[ignore = "requires Node.js and the published Sort Lines VSIX unpacked in DOTDIR_SORT_LINES_EXTENSIONS"]
fn real_sort_lines_runs_in_node_and_waits_for_the_editor() {
    let root = PathBuf::from(std::env::var_os("DOTDIR_SORT_LINES_EXTENSIONS").unwrap());
    let extensions = discover(&root, &Settings::default());
    let extension = extensions
        .iter()
        .find(|extension| extension.id == "tyriar.sort-lines")
        .unwrap();
    let command = extension
        .commands
        .iter()
        .find(|entry| entry.command == "sortLines.sortLines")
        .unwrap();
    let cache = tempfile::tempdir().unwrap();
    let (send, receive) = mpsc::channel();
    let mut host = Host::new(
        cache.path().into(),
        cache.path().join("state.sqlite3"),
        ExtensionLogs::default(),
        move |event| {
            let _ = send.send(event);
        },
    );
    let settings = Settings {
        enabled: vec![extension.id.clone()],
        ..Default::default()
    };
    host.set_workspace(Some(root.clone()), true, &settings)
        .unwrap();
    let path = root.join("fixture.txt");
    let text = Rope::from("header\r\nzebra\r\nbanana\r\napple\r\nfooter");
    let selection = 8..28;
    let snapshot = editor_snapshot(&path, 1, &text, selection, false);
    host.run(
        &settings,
        &extensions,
        extension.invocation(command, 1, snapshot),
        42,
        text.clone(),
    )
    .unwrap();
    let event = next_command_event(&receive).unwrap();
    assert!(host.is_current(event.process));
    let Reply::Edit {
        id,
        serial,
        version,
        edits,
    } = event.reply.unwrap()
    else {
        panic!("Sort Lines did not ask the editor to apply an edit");
    };
    assert_eq!((id, version), (1, 1));
    let batch = EditBatch::prepare(&text, edits).unwrap();
    assert_eq!(batch.range, 8..28);
    assert_eq!(batch.text, "apple\r\nbanana\r\nzebra");
    assert!(receive.try_recv().is_err());
    let after = Rope::from("header\r\napple\r\nbanana\r\nzebra\r\nfooter");
    host.acknowledge(
        id,
        serial,
        Some(editor_snapshot(&path, 2, &after, 8..28, false)),
    )
    .unwrap();
    let event = next_command_event(&receive).unwrap();
    assert!(matches!(
        event.reply.unwrap(),
        Reply::Done { id: 1, error: None }
    ));
}
