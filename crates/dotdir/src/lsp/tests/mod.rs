//! LSP protocol, session and provider tests. Kept out of lsp.rs so the
//! client and session code can be reviewed separately; see #386.
//!
//! `protocol` covers wire encoding and result aggregation, `sessions` covers
//! connection lifetime and project resolution, `bundled` covers in-process
//! providers, `installed` holds opt-in installed-extension smoke tests,
//! `hosts` covers Node host and participant integration, and `resilience`
//! drives a deterministic fake stdio peer. Shared helpers live here.

use super::*;

mod bundled;
mod hosts;
mod installed;
mod protocol;
mod resilience;
mod sessions;

use crate::extension_adapter::PrepareWorkspaceEdit;
use std::fs;

fn installed_extensions_root() -> PathBuf {
    std::env::var_os("DOTDIR_TEST_LSP_EXTENSIONS")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::profile::config().join("extensions"))
}

fn query(buffer: &Buffer, method: &'static str, line: u32, character: u32) -> Value {
    let (reply, result) = async_channel::bounded(1);
    buffer.connection.send(Event::Query {
            id: buffer.id,
            method,
            params: json!({"textDocument": {"uri": buffer.uri}, "position": {"line": line, "character": character}}),
            reply,
        }).unwrap();
    result.recv_blocking().unwrap().unwrap()
}

fn installed_typescript_sdk(extension: &extension_adapter::Extension, executable: &str) -> PathBuf {
    fs::read_dir(extension.directory().join("node_modules/@typescript"))
        .unwrap()
        .filter_map(|entry| Some(entry.ok()?.path().join("lib")))
        .find(|dir| dir.join(executable).is_file())
        .expect("TypeScript SDK in the installed package")
}

fn exercise_navigation(id: &str) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let rust = id == "rust-lang.rust-analyzer";
    let (path, model, source, implementations) = if rust {
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname='navigation_test'\nversion='0.1.0'\nedition='2024'\n",
        )
        .unwrap();
        let dir = root.join("src");
        fs::create_dir(&dir).unwrap();
        let model = dir.join("model.rs");
        fs::write(
            &model,
            "// model\npub struct Packet;\npub trait Worker { fn work(&self, packet: Packet); }\n",
        )
        .unwrap();
        let implementations = ["First", "Second"].map(|name| {
                let path = dir.join(format!("{}.rs", name.to_lowercase()));
                fs::write(&path, format!("use crate::model::*;\npub struct {name};\nimpl Worker for {name} {{\n    fn work(&self, _: Packet) {{}}\n}}\n")).unwrap();
                path
            });
        (
            dir.join("lib.rs"),
            model,
            "mod model; mod first; mod second;\nuse model::*;\npub fn run(worker: &dyn Worker, packet: Packet) { /* 🦀 */ worker.work(packet); }\npub fn combine(left:u32,right:u32)->u32{left+right}\npub fn demo(){combine(1, 2);}\n",
            implementations,
        )
    } else {
        fs::write(
            root.join("tsconfig.json"),
            r#"{"compilerOptions":{"strict":true,"types":[]}}"#,
        )
        .unwrap();
        let model = root.join("model.ts");
        fs::write(&model, "// model\nexport interface Packet { value: number }\nexport interface Worker { work(packet: Packet): void }\n").unwrap();
        let implementations = ["First", "Second"].map(|name| {
                let path = root.join(format!("{name}.ts"));
                fs::write(&path, format!("import {{ Packet, Worker }} from './model';\nexport class {name} implements Worker {{\n    work(packet: Packet) {{}}\n}}\n")).unwrap();
                path
            });
        (
            root.join("entry.ts"),
            model,
            "import { Packet, Worker } from './model';\nexport function run(worker: Worker, packet: Packet) { /* 🦀 */ worker.work(packet); }\nexport function combine(left:number,right:number){return left+right}\ncombine(1, 2);\n",
            implementations,
        )
    };
    fs::write(&path, "// disk version\n").unwrap();
    let extensions = extension_adapter::discover(
        &installed_extensions_root(),
        &extension_adapter::Settings::default(),
    );
    let mut settings = extension_adapter::Settings {
        enabled: vec![id.into()],
        ..Default::default()
    };
    let (extension, language) =
        extension_adapter::language_extension(&extensions, &settings, &path).unwrap();
    if !rust {
        let sdk =
            installed_typescript_sdk(extension, if cfg!(windows) { "tsc.exe" } else { "tsc" });
        settings
            .configuration
            .insert("js/ts.experimental.useTsgo".into(), json!(true));
        settings
            .configuration
            .insert("js/ts.tsdk.path".into(), json!(sdk));
        settings
            .configuration
            .insert("js/ts.inlayHints.variableTypes.enabled".into(), json!(true));
    }
    let (tx, rx) = mpsc::channel();
    let mut servers =
        LanguageServers::new(root.join("profile"), ExtensionLogs::default(), move |n| {
            let _ = tx.send(n);
        });
    let text = Rope::from(source);
    let buffer = servers
        .attach_extension(
            1,
            &path,
            Rope::from("// disk version\n"),
            language,
            extension,
            &settings,
        )
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(40);
    let mut generation = loop {
        match rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("navigation registrations")
        {
            Notice::EditorProviders { providers, .. }
                if providers.semantic_tokens.is_some()
                    && providers.inlay_hints
                    && providers.implementation
                    && providers.type_definition
                    && providers.signature_help
                    && providers.document_symbols
                    && providers.workspace_symbols
                    && providers.signature_triggers.iter().any(|t| t == "(") =>
            {
                break providers.semantic_generation;
            }
            Notice::Failed { error, .. } => panic!("{error}"),
            _ => {}
        }
    };
    buffer.change(text.clone());
    for (method, cursor, targets) in [
        (
            "textDocument/typeDefinition",
            "packet);",
            vec![(model.clone(), "Packet")],
        ),
        (
            "textDocument/implementation",
            "work(packet);",
            implementations.map(|p| (p, "work")).to_vec(),
        ),
    ] {
        let params = buffer.position_params(&text, source.rfind(cursor).unwrap() + 1);
        loop {
            let response = buffer
                .request(method, params.clone())
                .unwrap()
                .recv_blocking()
                .unwrap()
                .unwrap();
            let locations: Vec<lsp_types::Location> =
                serde_json::from_value(response.clone()).unwrap();
            if targets.iter().all(|(file, symbol)| {
                let target_text = Rope::from(fs::read_to_string(file).unwrap());
                locations.iter().any(|loc| {
                    if uri_to_path(&loc.uri).as_ref() != Some(file) {
                        return false;
                    }
                    let pos = editor_position(&target_text, loc.range.start);
                    let offset = target_text.position_to_offset(&pos);
                    target_text.slice(offset..).to_string().starts_with(symbol)
                })
            }) {
                break;
            }
            assert!(Instant::now() < deadline, "{method} targets: {response}");
            std::thread::sleep(Duration::from_millis(150));
        }
    }
    let request = |method, params| {
        buffer
            .request(method, params)
            .unwrap()
            .recv_blocking()
            .unwrap()
            .unwrap()
    };
    // Ask for tokens from the unsaved buffer, including a call after a non-BMP character.
    loop {
        for notice in rx.try_iter() {
            if let Notice::EditorProviders { providers, .. } = notice {
                generation = providers.semantic_generation;
            }
        }
        let value = request(
            "dotdir/semanticTokens",
            json!({
                "textDocument": {"uri": buffer.uri()}, "version": buffer.revision(),
                "generation": generation, "range": {
                    "start":{"line":0,"character":0}, "end":wire_position(&text, text.len())
                }
            }),
        );
        let tokens: Option<crate::app::semantic_highlights::Tokens> =
            serde_json::from_value(value).expect("semantic tokens with the provider's legend");
        let highlights = tokens
            .map(|tokens| tokens.highlights(&text))
            .unwrap_or_default();
        let has_function = |symbol: &str| {
            let start = source.rfind(symbol).unwrap();
            let end = start + symbol.find('(').unwrap();
            highlights.iter().any(|(range, capture)| {
                capture.as_ref() == "function"
                    && text.position_to_offset(&range.start) == start
                    && text.position_to_offset(&range.end) == end
            })
        };
        if has_function("combine(1, 2)") && has_function("work(packet);") {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "{id} failed to highlight calls: {highlights:?}"
        );
        std::thread::sleep(Duration::from_millis(150));
    }
    for (needle, trigger, parameter) in [("combine(", "(", "left"), ("combine(1,", ",", "right")] {
        let offset = source.rfind(needle).unwrap() + needle.len();
        let mut params = buffer.position_params(&text, offset);
        params["context"] =
            json!({"triggerKind":2,"triggerCharacter":trigger,"isRetrigger":parameter == "right"});
        let response = request("textDocument/signatureHelp", params);
        let label = response["label"].as_str().expect("signature label");
        let [start, end]: [usize; 2] =
            serde_json::from_value(response["highlight"].clone()).unwrap();
        assert!(label[start..end].contains(parameter), "{response}");
    }
    let outline = request(
        "dotdir/documentSymbols",
        json!({"textDocument":{"uri":buffer.uri()}}),
    );
    assert!(
        outline.as_array().unwrap().iter().any(|s| {
            s["name"].as_str().is_some_and(|n| n.starts_with("combine"))
                && s["uri"] == buffer.uri()
                && s["position"]["line"]
                    == source
                        .lines()
                        .position(|line| {
                            line.contains("fn combine") || line.contains("function combine")
                        })
                        .unwrap()
        }),
        "{outline}"
    );
    loop {
        let results = request("dotdir/workspaceSymbols", json!({"query":"Packet"}));
        if let Some(symbol) = results
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == "Packet")
        {
            let pos = if let Some(id) = symbol["resolve"].as_u64() {
                request("dotdir/resolveWorkspaceSymbol", json!({"id":id}))["range"]["start"].clone()
            } else {
                symbol["position"].clone()
            };
            let uri: lsp_types::Uri = serde_json::from_value(symbol["uri"].clone()).unwrap();
            assert_eq!(uri_to_path(&uri).as_ref(), Some(&model));
            assert_eq!(pos["line"], 1, "{symbol}");
            break;
        }
        assert!(Instant::now() < deadline, "Workspace symbols: {results}");
        std::thread::sleep(Duration::from_millis(150));
    }
    // Exercise the same viewport requests as the editor, including an unsaved edit
    // that moves every hint past a non-BMP character on the same line.
    for prefix in ["", "/* 🦀 */ "] {
        let binding = if rust { "let" } else { "const" };
        let draft = source.replace(
            "combine(1, 2);",
            &format!("{prefix}{binding} inferred = combine(1, 2);"),
        );
        let text = Rope::from(draft.as_str());
        buffer.change(text.clone());
        let call = draft.rfind("combine(1, 2)").unwrap();
        let pos = |at| wire_position(&text, at);
        let first = pos(call + "combine(".len());
        let second = pos(call + "combine(1, ".len());
        let variable = pos(draft.rfind("inferred =").unwrap() + "inferred".len());
        let range = json!({"start":Position::new(first.line,0),"end":pos(text.len())});
        loop {
            let hints = request(
                "textDocument/inlayHint",
                json!({"textDocument":{"uri":buffer.uri()},"range":range}),
            );
            let expected = [
                (first, 2, "left"),
                (second, 2, "right"),
                (variable, 1, if rust { "u32" } else { "number" }),
            ];
            if expected.iter().all(|(pos, kind, name)| {
                hints.as_array().unwrap().iter().any(|h| {
                    h["position"] == json!(pos)
                        && h["kind"] == *kind
                        && h["label"]
                            .as_str()
                            .is_some_and(|label| label.contains(name))
                })
            }) {
                break;
            }
            assert!(Instant::now() < deadline, "{id} inlay hints: {hints}");
            std::thread::sleep(Duration::from_millis(150));
        }
    }
    let mut values = serde_json::Map::new();
    let name = if rust {
        "rust-analyzer.joinLines"
    } else {
        "typescript.native-preview.restart"
    };
    let command = extension
        .commands
        .iter()
        .find(|c| c.command == name)
        .unwrap();
    assert!(!command.in_palette(&values));
    buffer.extend_context(&mut values);
    assert!(buffer.command_available(name));
    assert!(command.in_palette(&values), "{name} with {values:?}");
    if rust {
        let shortcut = &command.shortcuts[0];
        assert_eq!(shortcut.key, "ctrl-shift-j");
        values.insert("editorLangId".into(), json!("rust"));
        assert!(!shortcut.when.test(&values));
        values.insert("editorTextFocus".into(), json!(true));
        assert!(shortcut.when.test(&values));
        values.insert("editorLangId".into(), json!("typescript"));
        assert!(!shortcut.when.test(&values));

        let draft = "pub fn demo() {\n    let n = 1 +\n        2;\n    let _ = n;\n}\n";
        let text = Rope::from(draft);
        let cursor = draft.find("+").unwrap() + 1;
        let result = buffer.execute_command(name, &text, cursor, cursor).unwrap();
        loop {
            if let Ok(result) = result.try_recv() {
                panic!("Join Lines returned without an edit: {result:?}");
            }
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(Notice::EditorEdit {
                    document,
                    revision,
                    edits,
                    respond,
                    ..
                }) => {
                    assert_eq!(document, 1);
                    assert_eq!(revision, buffer.revision());
                    let batch = extension_adapter::EditBatch::prepare(&text, edits).unwrap();
                    let mut edited = draft.to_string();
                    edited.replace_range(batch.range, &batch.text);
                    assert!(edited.contains("1 + 2;"), "{edited}");
                    respond(true);
                    break;
                }
                Ok(Notice::Failed { error, .. }) => panic!("{error}"),
                _ => assert!(Instant::now() < deadline, "Join Lines edit"),
            }
        }
        result.recv_blocking().unwrap().unwrap();
    }
}

fn exercise_formatter(id: &str) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let rust = id == "rust-lang.rust-analyzer";
    let (path, first, second) = if rust {
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname='format_test'\nversion='0.1.0'\nedition='2024'\n",
        )
        .unwrap();
        fs::write(
            root.join("rust-toolchain.toml"),
            "[toolchain]\nchannel='nightly'\n",
        )
        .unwrap();
        fs::create_dir(root.join("src")).unwrap();
        (
            root.join("src/lib.rs"),
            "fn one()->i32{1+2}",
            "fn two()->i32{3+4}",
        )
    } else {
        fs::write(root.join("tsconfig.json"), "{}").unwrap();
        (
            root.join("source.ts"),
            "function one(){return 1+2;}",
            "function two(){return 3+4;}",
        )
    };
    fs::write(&path, "// on disk\n").unwrap();
    let extensions = extension_adapter::discover(
        &installed_extensions_root(),
        &extension_adapter::Settings::default(),
    );
    let mut settings = extension_adapter::Settings {
        enabled: vec![id.into()],
        ..Default::default()
    };
    let (extension, language) =
        extension_adapter::language_extension(&extensions, &settings, &path).unwrap();
    if rust {
        settings.configuration.insert(
            "rust-analyzer.server.extraEnv".into(),
            json!({"RUSTUP_TOOLCHAIN":"nightly"}),
        );
        settings.configuration.insert(
            "rust-analyzer.rustfmt.rangeFormatting.enable".into(),
            json!(true),
        );
    } else {
        let sdk =
            installed_typescript_sdk(extension, if cfg!(windows) { "tsc.exe" } else { "tsc" });
        settings
            .configuration
            .insert("js/ts.experimental.useTsgo".into(), json!(true));
        settings
            .configuration
            .insert("js/ts.tsdk.path".into(), json!(sdk));
    }
    let logs = ExtensionLogs::default();
    let (tx, rx) = mpsc::channel();
    let mut servers = LanguageServers::new(root.join("profile"), logs.clone(), move |notice| {
        let _ = tx.send(notice);
    });
    let buffer = servers
        .attach_extension(
            1,
            &path,
            Rope::from("// on disk\n"),
            language,
            extension,
            &settings,
        )
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("formatter registrations")
        {
            Notice::EditorProviders { providers, .. }
                if providers.formatting && providers.range_formatting =>
            {
                break;
            }
            Notice::Failed { error, .. } => panic!("{error}"),
            _ => {}
        }
    }
    let source = format!("{first}\n\n{second}\n");
    let text = Rope::from(source.as_str());
    buffer.change(text.clone());
    for whole_document in [false, true] {
        let range = (!whole_document).then_some(0..first.len());
        let (method, params) = buffer.formatting_params(&text, range);
        let result = buffer
            .request(method, params)
            .unwrap()
            .recv_blocking()
            .unwrap()
            .unwrap();
        let edits: Vec<lsp_types::TextEdit> = serde_json::from_value(result.clone()).unwrap();
        let batch = extension_adapter::EditBatch::prepare(
            &text,
            edits.into_iter().map(Into::into).collect(),
        )
        .unwrap_or_else(|| panic!("{method}: {result}\n{}", logs.snapshot()));
        let mut formatted = source.clone();
        formatted.replace_range(batch.range, &batch.text);
        assert!(formatted.contains("1 + 2"), "{method}: {formatted}");
        if whole_document {
            assert!(formatted.contains("3 + 4"), "{formatted}");
        } else {
            assert!(formatted.ends_with(&format!("{second}\n")), "{formatted}");
        }
    }
    assert_eq!(fs::read_to_string(path).unwrap(), "// on disk\n");
}

fn check_archive(native: bool) {
    use crate::archive::Archive;
    use std::io::Write;
    use zip::{ZipWriter, write::SimpleFileOptions};

    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("project.zip");
    let config = r#"{"compilerOptions":{"strict":true,"paths":{"model":["./model.d.ts"]}},"files":["main.ts"]}"#;
    let lib = "export const count: number = 1;";
    let main = "import { count } from './lib';\n/* 😀 */ export const value: string = count;\nconst object = { answer: 42 }; object.answer;\n";
    let mut zip = ZipWriter::new(fs::File::create(&path).unwrap());
    for (name, text) in [
        ("project/tsconfig.json", config),
        ("project/main.ts", main),
        (
            "project/lib.ts",
            "import type { Count } from 'model'; export const count: Count = 1;",
        ),
        ("project/model.d.ts", "export type Count = number;"),
        ("loose/main.ts", main),
        ("loose/lib.ts", lib),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    if native {
        let content = fs::read(&path).unwrap();
        let mut outer = ZipWriter::new(fs::File::create(&path).unwrap());
        outer
            .start_file("inner.zip", SimpleFileOptions::default())
            .unwrap();
        outer.write_all(&content).unwrap();
        outer.finish().unwrap();
    }
    let pristine = fs::read(&path).unwrap();
    let archive = Archive::mount_location(path.clone().into(), &dotdir_zip::ZIP).unwrap();
    let archive = if native {
        Archive::mount_location(
            archive.resolve_archive_member("inner.zip").unwrap(),
            &dotdir_zip::ZIP,
        )
        .unwrap()
    } else {
        archive
    };
    let source = archive.resolve_archive_member("project/main.ts").unwrap();
    let dependency = archive.resolve_archive_member("project/lib.ts").unwrap();
    let settings = extension_adapter::Settings {
        enabled: vec!["typescriptteam.native-preview".into()],
        ..Default::default()
    };
    let extensions = if native {
        vec![]
    } else {
        extension_adapter::discover(&installed_extensions_root(), &settings)
    };
    let extension = (!native).then(|| {
        archive_typescript::extension(&source, &extensions, &settings)
            .unwrap()
            .0
    });
    let language = "typescript";
    let exe = PathBuf::from(std::env::var_os("DOTDIR_TEST_BINARY").unwrap_or_default());
    let logs = ExtensionLogs::default();
    let mut servers = LanguageServers::new(temp.path().into(), logs, |_| {});
    let fs = Filesystems::new(Default::default());
    let buffer = servers
        .attach_virtual(
            1,
            &source,
            Rope::from(main),
            extension,
            &exe,
            language,
            &settings,
            fs.clone(),
        )
        .unwrap();
    let diagnostics = query(&buffer, "textDocument/diagnostic", 0, 0);
    let items = diagnostics["items"].as_array().unwrap();
    let assignment = items
        .iter()
        .find(|item| item["code"] == 2322)
        .expect("type mismatch from an imported ZIP entry");
    assert_eq!(
        assignment["range"]["start"],
        json!({"line": 1, "character": 22})
    );
    let definition = query(&buffer, "textDocument/definition", 1, 39);
    let target = definition[0]
        .get("targetUri")
        .unwrap_or(&definition[0]["uri"]);
    let uri: lsp_types::Uri =
        serde_json::from_value(target.clone()).unwrap_or_else(|_| panic!("{definition}"));
    assert_eq!(buffer.source_location(&uri), Some(dependency.clone()));
    let hover = query(&buffer, "textDocument/hover", 1, 39);
    assert!(hover["contents"].to_string().contains("number"), "{hover}");
    let completion = query(&buffer, "textDocument/completion", 2, 38);
    assert!(
        completion["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["label"] == "answer")
    );

    let edited = "export const count: string = 'one';";
    servers.virtual_text(&dependency, Some(Rope::from(edited)));
    let after = query(&buffer, "textDocument/diagnostic", 0, 0);
    assert!(after["items"].as_array().unwrap().is_empty(), "{after}");
    servers.virtual_text(&dependency, None);
    assert!(
        query(&buffer, "textDocument/diagnostic", 0, 0)["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["code"] == 2322)
    );
    let loose = archive.resolve_archive_member("loose/main.ts").unwrap();
    let loose_lib = archive.resolve_archive_member("loose/lib.ts").unwrap();
    let loose_buffer = servers
        .attach_virtual(
            2,
            &loose,
            Rope::from(main),
            extension,
            &exe,
            language,
            &settings,
            fs,
        )
        .unwrap();
    assert!(
        query(&loose_buffer, "textDocument/diagnostic", 0, 0)["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["code"] == 2322)
    );
    servers.virtual_text(&loose_lib, Some(Rope::from(edited)));
    let loose_after = query(&loose_buffer, "textDocument/diagnostic", 0, 0);
    assert!(
        loose_after["items"].as_array().unwrap().is_empty(),
        "{loose_after}"
    );
    assert_eq!(std::fs::read(path).unwrap(), pristine);
    assert!(
        !buffer
            .connection
            .virtual_workspace
            .as_ref()
            .unwrap()
            .root
            .exists()
    );
}

fn exercise_code_action(
    buffer: &Buffer,
    notices: &mpsc::Receiver<Notice>,
    pos: Position,
    title: &str,
) -> String {
    let actions = buffer.request("textDocument/codeAction", json!({
            "textDocument":{"uri":buffer.uri}, "version":buffer.revision(), "range":Range::new(pos,pos)
        })).unwrap().recv_blocking().unwrap().unwrap();
    let action = actions
        .as_array()
        .unwrap()
        .iter()
        .find(|action| {
            action["title"]
                .as_str()
                .is_some_and(|t| t.to_lowercase().contains(&title.to_lowercase()))
        })
        .unwrap_or_else(|| panic!("Missing {title}: {actions}"));
    let request = buffer
        .request(
            "dotdir/performCodeAction",
            json!({
                "textDocument":{"uri":buffer.uri}, "anchor":pos,"active":pos,"action":action["data"]
            }),
        )
        .unwrap();
    accept_workspace_edit(buffer, notices, request)
}

fn accept_workspace_edit(
    buffer: &Buffer,
    notices: &mpsc::Receiver<Notice>,
    request: async_channel::Receiver<Result<Value>>,
) -> String {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(result) = request.try_recv() {
            panic!("Action finished without an edit: {result:?}");
        }
        let notice = notices.recv_timeout(Duration::from_millis(100));
        // rust-analyzer can open and show the live editor before applying an assist.
        if let Ok(Notice::Window(
            peer,
            crate::extension_window::Event::Document {
                owner: _,
                id,
                request: operation,
            },
        )) = notice
        {
            use crate::app::extension_documents::Request;
            let revision = || format!("{}:{}", buffer.id, buffer.revision());
            let uri = match operation {
                Request::Open { uri, .. } | Request::Show { uri, .. } => uri,
                _ => panic!("unexpected document request"),
            };
            assert_eq!(uri, buffer.uri());
            let path = uri_to_path(&uri.parse().unwrap()).unwrap();
            let mut value = json!(extension_adapter::editor_snapshot(
                &path,
                buffer.revision() as u64,
                &buffer.text.borrow(),
                0..0,
                false
            ));
            value["uri"] = json!(uri);
            value["revision"] = json!(revision());
            value["isDirty"] = json!(true);
            value["column"] = json!(1);
            (peer.upgrade().unwrap().0)(json!({"kind":"documentResponse","id":id,"value":value}));
            continue;
        }
        if let Ok(Notice::WorkspaceEdit {
            session,
            origin: WorkspaceEditOrigin::Command { document, revision },
            mut files,
            respond,
        }) = notice
        {
            assert_eq!(
                (session, document, revision),
                (buffer.session(), buffer.id, buffer.revision())
            );
            assert_eq!(files.len(), 1);
            let extension_adapter::WorkspaceChange::Text(file) = files.pop().unwrap() else {
                panic!("expected text edit")
            };
            assert_eq!(file.uri.as_str(), buffer.uri());
            let draft = buffer.text.borrow().clone();
            let batch = file.prepare(&draft).unwrap();
            let mut edited = draft.to_string();
            edited.replace_range(batch.range, &batch.text);
            let updated = buffer
                .acknowledge_workspace_text(&Rope::from(edited.as_str()))
                .unwrap();
            respond(json!([updated]));
            request.recv_blocking().unwrap().unwrap();
            return edited;
        }
        assert!(
            Instant::now() < deadline,
            "Code action did not submit a workspace edit"
        );
    }
}
