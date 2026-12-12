//! See the parent `tests` module for shared helpers.
use super::*;

#[test]
#[ignore = "run scripts/test-vscode-adapter.py with Node 22.15 or newer"]
fn both_node_hosts_read_contributed_defaults_and_scoped_overrides() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    fs::write(root.join("package.json"), "{}")?;
    let defaults = root.join("defaults");
    fs::create_dir(&defaults)?;
    let manifest = match std::env::var_os("DOTDIR_TEST_PYREFLY_MANIFEST") {
        Some(path) => fs::read(path)?,
        None => serde_json::to_vec(&json!({
            "publisher":"meta", "name":"pyrefly", "version":"1",
            "contributes":{"configurationDefaults":{
                "basedpyright.disableLanguageServices":true,
                "editor.semanticTokenColorCustomizations":{"rules":{"variable.readonly:python":{"bold":true}}}
            }}
        }))?,
    };
    fs::write(defaults.join("package.json"), manifest)?;
    for name in ["command", "language"] {
        let dir = root.join(name);
        fs::create_dir(&dir)?;
        let events = if name == "language" {
            vec!["onLanguage:typescript"]
        } else {
            vec![]
        };
        fs::write(dir.join("package.json"), json!({
                "publisher":"fixture","name":name,"version":"1","main":"main.cjs",
                "capabilities":{"untrustedWorkspaces":{"supported":"limited","restrictedConfigurations":["fixture.binary"]}},
                "activationEvents":events,"contributes":{"commands":[{"command":"fixture.inspect","title":"Inspect"}]}
            }).to_string())?;
        fs::write(
            dir.join("main.cjs"),
            r#"
                const assert = require('node:assert/strict');
                const v = require('vscode');
                exports.activate = context => v.commands.registerCommand('fixture.inspect', async () => {
                    await context.workspaceState.update('probe', {ok:true});
                    assert.deepEqual(context.workspaceState.get('probe'), {ok:true});
                    const config = v.workspace.getConfiguration('basedpyright');
                    const info = config.inspect('disableLanguageServices');
                    assert.equal(info.defaultValue, true);
                    assert.equal(info.globalValue, false);
                    assert.equal(info.workspaceValue, true);
                    assert.equal(config.get('disableLanguageServices'), true);
                    const editor = v.workspace.getConfiguration('editor', { languageId:'typescript' });
                    const rules = editor.get('semanticTokenColorCustomizations.rules');
                    assert.equal(rules['variable.readonly:python'].bold, true);
                    assert.equal(rules.function, '#123456');
                    assert.equal(editor.get('inlayHints.enabled'), 'off');
                    const scope = { languageId:'typescript' };
                    assert.equal(v.workspace.getConfiguration('fixture', scope).get('binary'), v.workspace.isTrusted ? 'project' : 'user');
                    if (!v.workspace.isTrusted) {
                        await assert.rejects(() => v.workspace.getConfiguration('fixture', scope).update('binary', 'changed', 2, true));
                    }
                    let changed = 0;
                    const sub = v.workspace.onDidChangeConfiguration(e => {
                        if (e.affectsConfiguration('fixture.setting', scope)) changed++;
                    });
                    for (const value of ['written', null, undefined]) {
                        await v.workspace.getConfiguration('fixture', scope).update('setting', value, 3, true);
                        assert.equal(v.workspace.getConfiguration('fixture', scope).inspect('setting')?.workspaceLanguageValue, value);
                    }
                    assert.equal(changed, 3);
                    if (!v.workspace.isTrusted) {
                        // The language host must see its own user writes immediately,
                        // even if the live notification also delivers the same values.
                        for (const [target,value] of [[v.ConfigurationTarget.Global,'python3'],[true,undefined]]) {
                            await v.workspace.getConfiguration('fixture', scope).update('setting', value, target, true);
                            const info = v.workspace.getConfiguration('fixture', scope).inspect('setting');
                            assert.equal(info?.globalLanguageValue, value);
                            assert.equal(info?.workspaceLanguageValue, undefined);
                        }
                        assert.equal(changed, 5);
                    }
                    sub.dispose();
                });
            "#,
        )?;
    }
    let mut settings = extension_adapter::Settings {
        enabled: vec!["fixture.command".into(), "fixture.language".into()],
        ..Default::default()
    };
    let key = "basedpyright.disableLanguageServices";
    settings.configuration.insert(key.into(), json!(false));
    settings
        .configuration
        .insert("fixture.binary".into(), json!("user"));
    settings.configuration.insert(
        crate::configuration::SEMANTIC.into(),
        json!({"rules":{"function":"#123456"}}),
    );
    let workspace = settings.workspaces.entry(root.clone()).or_default();
    workspace.insert(key.into(), json!(true));
    fs::create_dir(root.join(".vscode"))?;
    fs::write(
        crate::project_settings::path(&root),
        r#"{
            // Shared by both hosts.
            "[typescript]":{"editor.inlayHints.enabled":"off","fixture.binary":"project",},
        }"#,
    )?;
    extension_adapter::adapter::install_fixture(&root, &mut settings)?;
    let packages = extension_adapter::discover(&root, &settings);
    let path = root.join("file.ts");
    fs::write(&path, "")?;
    let text = Rope::from("");
    let (tx, events) = mpsc::channel();
    let mut host = extension_adapter::Host::new(
        root.join("cache"),
        root.join("state.sqlite3"),
        ExtensionLogs::default(),
        move |e| {
            let _ = tx.send(e);
        },
    );
    host.set_workspace(Some(root.clone()), true, &settings)?;
    let ext = packages.iter().find(|e| e.id == "fixture.command").unwrap();
    let snapshot = extension_adapter::editor_snapshot(&path, 1, &text, 0..0, false);
    host.run(
        &settings,
        &packages,
        ext.invocation(&ext.commands[0], 1, snapshot),
        1,
        text.clone(),
    )?;
    loop {
        match events.recv_timeout(Duration::from_secs(10))?.reply? {
            extension_adapter::Reply::UpdateConfiguration {
                id,
                directory,
                update,
            } => host.update_configuration(id, &directory, update, &settings)?,
            extension_adapter::Reply::Done { error, .. } => {
                if let Some(e) = error {
                    return Err(e.into());
                }
                break;
            }
            _ => {}
        }
    }
    let (tx, events) = mpsc::channel();
    let mut servers =
        LanguageServers::new(root.join("profile"), ExtensionLogs::default(), move |e| {
            let _ = tx.send(e);
        });
    let ext = packages
        .iter()
        .find(|e| e.id == "fixture.language")
        .unwrap();
    let project = servers.project_for(&path, ext, "typescript").unwrap();
    assert!(!project.trusted);
    let buffer = servers
        .attach_project(
            project,
            1,
            &path,
            text.clone(),
            "typescript",
            ext,
            &settings,
        )
        .unwrap();
    while !buffer.command_available("fixture.inspect") {
        if let Notice::Failed { error, .. } = events.recv_timeout(Duration::from_secs(10))? {
            bail!("{error}");
        }
    }
    let result = buffer.execute_command("fixture.inspect", &text, 0, 0)?;
    for remove in [false, true] {
        loop {
            match events.recv_timeout(Duration::from_secs(10))? {
                Notice::UserConfiguration {
                    session,
                    update,
                    respond,
                } => {
                    assert_eq!(servers.extension_session_trust(session), Some(false));
                    assert_eq!(update.key, "fixture.setting");
                    assert_eq!(update.language.as_deref(), Some("typescript"));
                    assert_eq!(update.remove, remove);
                    if remove {
                        settings.configuration.remove("[typescript]");
                    } else {
                        assert_eq!(update.value, "python3");
                        settings.configuration.insert(
                            "[typescript]".into(),
                            json!({"fixture.setting":update.value}),
                        );
                    }
                    servers.user_configuration_changed(&settings.configuration);
                    respond(json!({"values":settings.configuration}));
                    break;
                }
                Notice::Failed { error, .. } => bail!("{error}"),
                _ => {}
            }
        }
    }
    result.recv_blocking()??;
    Ok(())
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn workspace_create_delete_participants() -> Result<()> {
    use crate::operations::{Operation, OperationEvent, OperationKind};
    use dotdir_core::copy::CopyOptions;
    use sha2::{Digest, Sha256};
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    fs::write(root.join("package.json"), "{}")?;
    let ext = root.join("extension");
    fs::create_dir(&ext)?;
    fs::write(ext.join("package.json"),json!({"publisher":"fixture","name":"events","version":"1.0.0","main":"main.cjs","activationEvents":["onLanguage:typescript"],"contributes":{"commands":[{"command":"fixture.ready","title":"Ready"}]}}).to_string())?;
    fs::write(
        ext.join("main.cjs"),
        include_str!("../../../tests/fixtures/file-events.cjs"),
    )?;
    let settings = extension_adapter::Settings {
        enabled: vec!["fixture.events".into()],
        ..Default::default()
    };
    let ext = extension_adapter::discover(&root, &settings);
    let path = root.join("open.ts");
    fs::write(&path, "disk")?;
    fs::write(root.join("closed.ts"), "closed")?;
    let (tx, rx) = mpsc::channel();
    let mut servers = LanguageServers::new(root.join("profile"), Default::default(), move |n| {
        let _ = tx.send(n);
    });
    let b = servers
        .attach_extension(
            1,
            &path,
            Rope::from("disk"),
            "typescript",
            &ext[0],
            &settings,
        )
        .unwrap();
    while !b.command_available("fixture.ready") {
        if let Notice::Failed { error, .. } = rx.recv_timeout(Duration::from_secs(10))? {
            bail!("{error}")
        }
    }
    b.change(Rope::from("dirty"));
    let run = |op: Operation, cancel: bool, fail: bool| -> Result<usize> {
        let mut committed = 0;
        loop {
            match op.events.recv_timeout(Duration::from_secs(10))? {
                OperationEvent::PrepareChange(kind, p, ready) => {
                    let mut listeners = RenameListeners::default();
                    servers.collect_file_listeners(&p, &p, Some(kind), &mut listeners);
                    if cancel {
                        op.token.cancel()
                    }
                    listeners.prepare_change(&p, kind, ready);
                }
                OperationEvent::Committed(kind, p, edits) => {
                    assert!(!cancel && !fail);
                    committed += 1;
                    assert_eq!(p.exists(), kind == FileChange::Create);
                    assert_eq!(edits.len(), 1);
                    let files = edits.into_iter().next().unwrap().into_files(&p, &p)?;
                    assert_eq!(files.len(), 2);
                    for f in files {
                        let expected = if uri_to_path(&f.uri).unwrap() == path {
                            "dirty"
                        } else {
                            "closed"
                        };
                        assert_eq!(
                            f.digest,
                            <[u8; 32]>::from(Sha256::digest(expected.as_bytes()))
                        );
                        assert_eq!(f.edits[0].new_text, format!("// {kind:?}\n"));
                    }
                    let mut listeners = RenameListeners::default();
                    servers.collect_file_listeners(&p, &p, Some(kind), &mut listeners);
                    listeners.committed(&p, kind);
                }
                OperationEvent::Settled(result) => {
                    assert_eq!(result.is_err(), fail, "{result:?}");
                    return Ok(committed);
                }
                _ => {}
            }
        }
    };
    let create = |name: &str, folder| {
        Operation::create_entry(
            2,
            root.clone().into(),
            vec![root.join(name).into()],
            folder,
            Filesystems::new(Default::default()),
        )
    };
    assert_eq!(run(create("new.ts", false), false, false)?, 1);
    assert_eq!(run(create("new.ts", false), false, false)?, 0);
    assert_eq!(run(create("folder", true), false, false)?, 1);
    assert_eq!(run(create("cancel.ts", false), true, false)?, 0);
    assert!(!root.join("cancel.ts").exists());
    let delete = |name: &str| {
        Operation::start(
            3,
            crate::operations::SourceRevisions::capture([root.join(name)]).unwrap_or_default(),
            OperationKind::DeletePermanently,
            vec![root.join(name)],
            PathBuf::new(),
            CopyOptions::default(),
        )
    };
    assert_eq!(run(delete("missing"), false, true)?, 0);
    assert_eq!(run(delete("new.ts"), false, false)?, 1);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let log = fs::read_to_string(root.join("events"))?;
        if log.ends_with("didDelete new.ts\n") {
            assert_eq!(
                log.lines()
                    .filter(|s| s.starts_with("did"))
                    .collect::<Vec<_>>(),
                ["didCreate new.ts", "didCreate folder", "didDelete new.ts"]
            );
            break;
        }
        ensure!(Instant::now() < deadline, "{log}");
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn language_editing_provider_roundtrip() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let ext = root.join("extension");
    fs::create_dir(&ext)?;
    fs::write(ext.join("package.json"),json!({"name":"editing","publisher":"fixture","version":"1.0.0","main":"main.cjs","activationEvents":["onLanguage:typescript"],"contributes":{"commands":[{"command":"fixture.dispose","title":"Dispose"}]}}).to_string())?;
    fs::write(
        ext.join("main.cjs"),
        r#"
exports.activate = () => {
  const v = require('vscode');
  let calls = 0;
  const registrations = [
    v.languages.setLanguageConfiguration('typescript', {
      comments:{lineComment:{comment:'//',noIndent:true},blockComment:['/*','*/']},
      autoClosingPairs: [{open:'«',close:'»'}],
      indentationRules: {increaseIndentPattern:/BEGIN$/,decreaseIndentPattern:/^END/}
    }),
    v.languages.registerOnTypeFormattingEditProvider('typescript', {
      async provideOnTypeFormattingEdits(doc,pos,ch,options) {
        // Hold the second response until the debounced document change arrives.
        if (++calls === 2) await new Promise(resolve => {
          const listener = v.workspace.onDidChangeTextDocument(() => {
            listener.dispose();
            resolve();
          });
        });
        return [{range:new v.Range(0,0,0,0),newText:ch.repeat(options.tabSize)}];
      }
    }, ';'),
    v.languages.registerLinkedEditingRangeProvider('typescript', {
      provideLinkedEditingRanges() {
        return new v.LinkedEditingRanges([new v.Range(0,1,0,4),new v.Range(0,7,0,10)],/[a-z]+/);
      }
    })
  ];
  v.commands.registerCommand('fixture.dispose',()=>registrations.forEach(d=>d.dispose()));
};
"#,
    )?;
    let settings = extension_adapter::Settings {
        enabled: vec!["fixture.editing".into()],
        ..Default::default()
    };
    let extensions = extension_adapter::discover(&root, &settings);
    let path = root.join("source.ts");
    let text = Rope::from("<tag></tag>;");
    fs::write(&path, text.to_string())?;
    let (send, rx) = mpsc::channel();
    let mut servers =
        LanguageServers::new(root.join("profile"), ExtensionLogs::default(), move |n| {
            let _ = send.send(n);
        });
    let buffer = servers
        .attach_extension(
            1,
            &path,
            text.clone(),
            "typescript",
            &extensions[0],
            &settings,
        )
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(15);
    let wait = |enabled| -> Result<EditorProviders> {
        loop {
            match rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))? {
                Notice::EditorProviders { providers, .. }
                    if providers.linked_editing == enabled =>
                {
                    return Ok(providers);
                }
                Notice::Failed { error, .. } => bail!("{error}"),
                _ => {}
            }
        }
    };
    let p = wait(true)?;
    assert_eq!(p.on_type_triggers, vec![";"]);
    let config = p.language_configuration.unwrap();
    assert_eq!(config["comments"]["lineComment"]["noIndent"], true);
    assert_eq!(config["comments"]["blockComment"][1], "*/");
    assert_eq!(config["autoClosingPairs"][0]["close"], "»");
    assert_eq!(
        config["indentationRules"]["increaseIndentPattern"],
        "BEGIN$"
    );
    let links = query(&buffer, "textDocument/linkedEditingRange", 0, 2);
    assert_eq!(links["wordPattern"], "[a-z]+");
    assert_eq!(links["ranges"][1]["start"]["character"], 7);
    let format = || {
        buffer.request("textDocument/onTypeFormatting",json!({"textDocument":{"uri":buffer.uri},"position":{"line":0,"character":12},"ch":";","options":{"tabSize":2,"insertSpaces":true}}))
    };
    assert_eq!(format()?.recv_blocking()??[0]["newText"], ";;");
    let pending = format()?;
    let changed = Rope::from("<tag></tag>;x");
    buffer.change(changed.clone());
    assert!(pending.recv_blocking()??.is_null());
    buffer
        .execute_command("fixture.dispose", &changed, 0, 0)?
        .recv_blocking()??;
    let p = wait(false)?;
    assert!(p.language_configuration.is_none() && p.on_type_triggers.is_empty());
    Ok(())
}

#[test]
#[ignore = "requires Node.js 22.15 or newer and Git"]
fn native_git_dependency_in_language_host() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let repo = root.join("repo");
    assert!(
        std::process::Command::new("git")
            .args(["init", "-q", "-b", "main"])
            .arg(&repo)
            .status()?
            .success()
    );
    fs::write(repo.join("sample"), "hello")?;
    let path = repo.join("source.ts");
    fs::write(&path, "")?;
    let ext = root.join("extension");
    fs::create_dir(&ext)?;
    fs::write(ext.join("package.json"),json!({"name":"client","publisher":"fixture","version":"1.0.0","main":"main.cjs","extensionDependencies":["vscode.git","vscode.git-base"],"activationEvents":["onLanguage:typescript"],"contributes":{"commands":[{"command":"fixture.run","title":"Run"}]}}).to_string())?;
    fs::write(
        ext.join("main.cjs"),
        include_str!("../../../tests/fixtures/native-git.cjs"),
    )?;
    let settings = extension_adapter::Settings {
        enabled: vec!["fixture.client".into()],
        ..Default::default()
    };
    let extensions = extension_adapter::discover(&root, &settings);
    let (send, notices) = mpsc::channel();
    let mut servers =
        LanguageServers::new(root.join("profile"), ExtensionLogs::default(), move |n| {
            let _ = send.send(n);
        });
    let text = Rope::from("");
    let buffer = servers
        .attach_extension(
            1,
            &path,
            text.clone(),
            "typescript",
            &extensions[0],
            &settings,
        )
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !buffer.command_available("fixture.run") {
        if let Notice::Failed { error, .. } =
            notices.recv_timeout(deadline.saturating_duration_since(Instant::now()))?
        {
            bail!("{error}")
        }
    }
    buffer
        .execute_command("fixture.run", &text, 0, 0)?
        .recv_blocking()??;
    Ok(())
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn language_host_serves_files_while_a_command_awaits_workspace_fs() -> Result<()> {
    use crate::filesystems::ProviderPath;
    let temp = tempfile::tempdir()?;
    let root = temp.path().canonicalize()?;
    let ext = root.join("extension");
    fs::create_dir(&ext)?;
    fs::write(ext.join("package.json"), json!({
            "name":"fs","publisher":"fixture","version":"1.0.0","main":"main.cjs","extensionDependencies":["fixture.helper"],
            "activationEvents":["onLanguage:typescript"],"contributes":{"commands":[{"command":"fixture.readVfs","title":"Read VFS"}]}
        }).to_string())?;
    let helper = root.join("helper");
    fs::create_dir(&helper)?;
    fs::write(helper.join("package.json"),json!({"publisher":"fixture","name":"helper","version":"1.0.0","main":"main.cjs","engines":{"node":">=22.15"}}).to_string())?;
    fs::write(helper.join("main.cjs"), "exports.activate=()=>process.pid")?;
    fs::write(
        ext.join("main.cjs"),
        concat!(
            "require('node:assert').equal(require('vscode').extensions.getExtension('fixture.helper').exports,process.pid);\n",
            include_str!("../../../tests/fixtures/workspace-fs.cjs")
        ),
    )?;
    let mut settings = extension_adapter::Settings {
        enabled: vec!["fixture.fs".into(), "fixture.helper".into()],
        ..Default::default()
    };
    extension_adapter::adapter::install_fixture(&root, &mut settings)?;
    let extensions = extension_adapter::discover(&root, &settings);
    let path = root.join("source.ts");
    fs::write(&path, "")?;
    let logs = ExtensionLogs::default();
    logs.append("fixture", "hello from the language host");
    let files = Filesystems::new(logs.clone());
    let (send, notices) = mpsc::channel();
    let mut servers = LanguageServers::new(root.join("profile"), logs, move |n| {
        let _ = send.send(n);
    });
    let text = Rope::from("");
    let buffer = servers
        .attach_extension(
            1,
            &path,
            text.clone(),
            "typescript",
            &extensions[0],
            &settings,
        )
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let next = || notices.recv_timeout(deadline.saturating_duration_since(Instant::now()));
    while !buffer.command_available("fixture.readVfs")
        || files.check(&ProviderPath::root("test-mem")).is_err()
    {
        match next()? {
            Notice::Filesystem { endpoint, message } => {
                files.handle_extension_fs(endpoint, message)?;
            }
            Notice::Failed { error, .. } => bail!("{error}"),
            _ => {}
        }
    }
    let reply = buffer.execute_command("fixture.readVfs", &text, 0, 0)?;
    loop {
        if let Notice::Filesystem { endpoint, message } = next()? {
            let waiting = message["op"] == "request" && message["params"]["method"] == "readFile";
            if waiting {
                // The command is parked on its native read. A panel must still
                // be able to call a provider in that very same Node process.
                assert_eq!(
                    files.read_directory(&ProviderPath::root("test-mem"))?.len(),
                    1
                );
            }
            files.handle_extension_fs(endpoint, message)?;
            if waiting {
                break;
            }
        }
    }
    reply.recv_blocking()??;
    let output = files.read_file(
        &ProviderPath::root("test-mem").child("from-log".into()),
        4096,
        &dotdir_core::copy::CancelToken::new(),
    )?;
    assert!(String::from_utf8(output)?.contains("hello from the language host"));
    Ok(())
}
