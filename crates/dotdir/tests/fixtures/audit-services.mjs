// Executed in the production bundle, once per host. Only stub the desktop transport.
{
  const cover = (names) => names.split(/\s+/).forEach((name) => verified.add(name));
  const owner = "audit.fixture",
    run = (fn) => commandLog.run(owner, fn);
  const w = v.window,
    ws = v.workspace,
    uri = v.Uri.file(join(root, "fixture.rs"));
  const flush = () => new Promise((resolve) => setImmediate(resolve));
  {
    const range = new v.Range(0, 0, 0, 1);
    const item = new v.CallHierarchyItem(v.SymbolKind.Function, "f", "", uri, range, range);
    const incoming = new v.CallHierarchyIncomingCall(item, [range]);
    const outgoing = new v.CallHierarchyOutgoingCall(item, [range]);
    assert.equal(incoming.from, item);
    assert.equal(outgoing.to, item);
    assert.deepEqual(incoming.fromRanges, outgoing.fromRanges);
    const param = new v.ParameterInformation([1, 3], "second");
    assert.deepEqual(param.label, [1, 3]);
    assert.equal(param.documentation, "second");
    const data = Uint32Array.of(0, 1, 1, 2, 0);
    const tokens = new v.SemanticTokens(data, "version");
    assert.equal(tokens.resultId, "version");
    assert.deepEqual(tokens.data, data);
    assert.equal(new v.CancellationError().name, "Canceled");
    const color = new v.ThemeColor("editor.foreground");
    const icon = new v.ThemeIcon("symbol-file", color);
    assert.equal(icon.color.id, "editor.foreground");
    assert.equal(icon.id, "symbol-file");
    assert.equal(v.QuickInputButtons.Back.iconPath.id, "arrow-left");
    const tree = new v.TreeItem(uri, v.TreeItemCollapsibleState.Expanded);
    assert.equal(tree.resourceUri, uri);
    assert.equal(tree.collapsibleState, 2);
    const diff = new v.TabInputNotebookDiff(uri, uri.with({ path: "/b" }), "fixture");
    assert.equal(diff.original, uri);
    assert.equal(diff.modified.path, "/b");
    assert.equal(diff.notebookType, "fixture");
    assert.equal(new v.TabInputWebview("fixture").viewType, "fixture");
    assert.deepEqual(new v.DebugAdapterExecutable("fixture").args, []);
    const server = new v.DebugAdapterServer(1313, "localhost");
    assert.equal(server.host, "localhost");
    assert.equal(server.port, 1313);
    assert.equal(new v.DebugAdapterNamedPipeServer("pipe").path, "pipe");
    cover(
      "CallHierarchyIncomingCall CallHierarchyOutgoingCall CancellationError ParameterInformation SemanticTokens ThemeColor ThemeIcon QuickInputButtons TreeItem TabInputNotebookDiff TabInputWebview DebugAdapterExecutable DebugAdapterServer DebugAdapterNamedPipeServer",
    );
  }
  {
    const entry = extensions.get(owner).request;
    const saved = entry.localization,
      request = windowRequest;
    let clip = "",
      url;
    try {
      Object.assign(entry.localization, {
        locale: "de",
        bundle: { messages: { hello: "Hallo" }, path: uri.fsPath },
      });
      run(() => {
        assert.equal(v.env.language, "de");
        assert.equal(v.l10n.t("hello"), "Hallo");
        assert.equal(v.l10n.bundle.hello, "Hallo");
        assert.equal(v.l10n.uri.fsPath, uri.fsPath);
      });
      assert.equal(v.env.appHost, "desktop");
      assert.equal(v.env.appName, "DotDir");
      assert.equal(v.env.uiKind, v.UIKind.Desktop);
      assert.equal(v.env.uriScheme, "dotdir");
      windowRequest = async (msg) => {
        if (msg.action === "writeClipboard") clip = msg.value;
        else if (msg.action === "readClipboard") return clip;
        else if (msg.action === "openExternal") {
          url = msg.value;
          return true;
        } else if (msg.action === "pickPaths") return msg.save ? [uri.fsPath] : [uri.fsPath, root];
        else assert.fail(msg.action);
      };
      await v.env.clipboard.writeText("π");
      assert.equal(await v.env.clipboard.readText(), "π");
      await assert.rejects(v.env.clipboard.writeText(null), TypeError);
      assert.equal(await v.env.openExternal(uri), false);
      assert.equal(url, undefined);
      assert.ok(await v.env.openExternal(v.Uri.parse("https://example.org/x")));
      assert.equal(url, "https://example.org/x");
      assert.deepEqual(
        (await w.showOpenDialog({ canSelectMany: true })).map((u) => u.fsPath),
        [uri.fsPath, root],
      );
      assert.equal((await w.showSaveDialog()).fsPath, uri.fsPath);
      await assert.rejects(w.showOpenDialog({ defaultUri: v.Uri.parse("virtual:/x") }), /local/);
      cover(
        "env env.appName env.appHost env.uriScheme env.uiKind env.language env.clipboard env.openExternal l10n l10n.bundle l10n.uri window.showOpenDialog window.showSaveDialog",
      );
    } finally {
      delete saved.bundle;
      delete saved.locale;
      windowRequest = request;
    }
  }
  {
    const input = w.createInputBox(),
      changed = [];
    input.onDidChangeValue((s) => changed.push(s));
    input.show();
    input.receive({ kind: "value", id: input.id, value: "name" });
    assert.deepEqual(changed, ["name"]);
    input.dispose();
    const pending = w.showInputBox({
      value: "start",
      validateInput: (s) => (s === "ok" ? undefined : "invalid"),
    });
    const sendInput = (event) => visibleQuickInput.receive({ id: visibleQuickInput.id, ...event });
    sendInput({ kind: "value", value: "ok" });
    await flush();
    sendInput({ kind: "accept" });
    assert.equal(await pending, "ok");
    const rows = [
      { label: "same", key: 1 },
      { label: "same", key: 2 },
    ];
    const choice = w.showQuickPick(rows);
    await flush();
    sendInput({ kind: "selection", ids: [visibleQuickInput.keys.get(rows[1])] });
    sendInput({ kind: "accept" });
    assert.equal(await choice, rows[1]);
    cover("window.createInputBox window.showInputBox window.showQuickPick");
  }
  {
    const session = languageSession,
      before = session ? session.send : send;
    const seen = [];
    const handle = (msg) => {
      const r = msg.params ?? msg.request;
      seen.push(r.message);
      messageReplies.get(r.id)(1);
    };
    try {
      if (session) session.send = handle;
      else send = handle;
      for (const level of ["Information", "Warning", "Error"]) {
        const name = "show" + level + "Message",
          item = { title: "yes" };
        assert.equal(await w[name](level, "no", item), item);
        assert.equal(seen.at(-1), level);
        verified.add("window." + name);
      }
    } finally {
      if (session) session.send = before;
      else send = before;
    }
    const changed = new v.EventEmitter(),
      auth = v.authentication,
      events = [];
    const account = { id: "u", label: "User" },
      user = { id: "test", account, accessToken: "fixture", scopes: ["read"] };
    const sub = auth.onDidChangeSessions((e) => events.push(e.provider.id));
    const saved = api.window.showInformationMessage,
      emit = windowEvent;
    windowEvent = () => {};
    const reg = auth.registerAuthenticationProvider("fixture", "Fixture", {
      onDidChangeSessions: changed.event,
      getSessions: () => [user],
    });
    try {
      assert.deepEqual(await auth.getAccounts("fixture"), [account]);
      const get = (silent) => auth.getSession("fixture", ["read"], { silent });
      assert.equal(await get(true), undefined);
      api.window.showInformationMessage = async () => "Allow";
      assert.equal(await get(false), user);
      assert.equal(await get(true), user);
      changed.fire({ changed: [user] });
      assert.equal(events.at(-1), "fixture");
      assert.equal(await get(true), undefined);
      cover(
        "authentication authentication.registerAuthenticationProvider authentication.onDidChangeSessions authentication.getAccounts authentication.getSession",
      );
    } finally {
      reg.dispose();
      sub.dispose();
      changed.dispose();
      api.window.showInformationMessage = saved;
      windowEvent = emit;
    }
  }
  {
    const saved = windowEvent,
      old = sendProgress,
      emitted = [],
      progress = [];
    windowEvent = (e) => emitted.push(e);
    sendProgress = (e) => progress.push(e);
    try {
      const output = w.createOutputChannel("Probe");
      output.replace("ready");
      output.clear();
      output.dispose();
      output.replace("stale");
      assert.deepEqual(
        emitted.filter((e) => e.kind === "output").map((e) => e.action),
        ["create", "replace", "replace", "dispose"],
      );
      const item = v.languages.createLanguageStatusItem("fixture", ["rust"]);
      item.text = "ready";
      await flush();
      item.dispose();
      assert.ok(emitted.some((e) => e.value?.text === "ready"));
      const temporary = w.setStatusBarMessage("temporary");
      await flush();
      temporary.dispose();
      assert.ok(emitted.some((e) => e.value?.text === "temporary"));
      const answer = await w.withProgress(
        { location: v.ProgressLocation.Notification, title: "Probe" },
        async (p, t) => {
          assert.ok(!t.isCancellationRequested);
          p.report({ increment: 20 });
          return 42;
        },
      );
      assert.equal(answer, 42);
      assert.deepEqual(
        progress.map((p) => p.kind),
        ["begin", "report", "end"],
      );
      const repo = v.scm.createSourceControl("audit", "Fixture", uri);
      repo.inputBox.value = "commit";
      assert.equal(v.scm.inputBox.value, "commit");
      repo.dispose();
      assert.notEqual(v.scm.inputBox, repo.inputBox);
      const provider = { getChildren: () => [], getTreeItem: (item) => item };
      const tree = w.createTreeView("fixture.tree", { treeDataProvider: provider });
      assert.equal(tree.visible, false);
      assert.deepEqual(tree.selection, []);
      tree.dispose();
      const reg = w.registerTreeDataProvider("fixture.list", provider);
      assert.ok(extensionTrees.has("fixture.list"));
      reg.dispose();
      assert.ok(!extensionTrees.has("fixture.list"));
      const custom = w.registerCustomEditorProvider("fixture.draw", {
        resolveCustomTextEditor() {},
      });
      assert.throws(() => w.registerCustomEditorProvider("fixture.draw", {}), /Duplicate/);
      custom.dispose();
      w.registerCustomEditorProvider("fixture.draw", {}).dispose();
      const view = w.registerWebviewViewProvider("fixture.web", { resolveWebviewView() {} });
      assert.ok((await v.commands.getCommands()).includes("fixture.web.focus"));
      view.dispose();
      assert.ok(!(await v.commands.getCommands()).includes("fixture.web.focus"));
      cover(
        "window.createOutputChannel window.setStatusBarMessage window.withProgress window.createTreeView window.registerTreeDataProvider window.registerCustomEditorProvider window.registerWebviewViewProvider languages.createLanguageStatusItem scm scm.inputBox scm.createSourceControl",
      );
    } finally {
      windowEvent = saved;
      sendProgress = old;
    }
  }
  {
    const cmd = v.commands.registerCommand("audit.add", (a, b) => a + b);
    assert.ok((await v.commands.getCommands()).includes("audit.add"));
    assert.equal(await v.commands.executeCommand("audit.add", 2, 3), 5);
    cmd.dispose();
    assert.ok(!(await v.commands.getCommands()).includes("audit.add"));
    const changes = new v.EventEmitter(),
      base = v.Uri.parse("auditfs:/root"),
      path = v.Uri.joinPath(base, "ok.rs");
    const provider = ws.registerFileSystemProvider("auditfs", {
      readDirectory: () => [
        ["ok.rs", 1],
        ["ignore.txt", 1],
      ],
      readFile: () => Uint8Array.of(42),
      onDidChangeFile: changes.event,
      watch: () => new v.Disposable(() => {}),
    });
    try {
      const pattern = new v.RelativePattern(base, "*.rs");
      assert.equal(pattern.baseUri, base);
      assert.deepEqual([...(await ws.fs.readFile(path))], [42]);
      assert.deepEqual(
        (await ws.findFiles(pattern, null, 1)).map((u) => u.path),
        [path.path],
      );
      const watcher = ws.createFileSystemWatcher(pattern),
        seen = [];
      watcher.onDidChange((u) => seen.push(u.path));
      changes.fire([
        { uri: path, type: 1 },
        { uri: v.Uri.joinPath(base, "ignore.txt"), type: 1 },
      ]);
      watcher.dispose();
      changes.fire([{ uri: path, type: 1 }]);
      assert.deepEqual(seen, [path.path]);
      cover(
        "commands commands.registerCommand commands.executeCommand commands.getCommands RelativePattern workspace.fs workspace.findFiles workspace.registerFileSystemProvider workspace.createFileSystemWatcher",
      );
    } finally {
      provider.dispose();
      changes.dispose();
    }
  }
  {
    const settings = languageSession?.request ?? commandConfiguration;
    const trust = settings.isTrusted,
      disposables = [],
      ask = api.window.showWarningMessage;
    settings.isTrusted = true;
    const lm = v.lm,
      change = new v.EventEmitter();
    let modelChanges = 0;
    try {
      disposables.push(lm.onDidChangeChatModels(() => modelChanges++));
      const provider = run(() =>
        lm.registerLanguageModelChatProvider("audit", {
          onDidChangeLanguageModelChatInformation: change.event,
          provideLanguageModelChatInformation: () => [
            { id: "test", name: "Test", family: "audit", version: "1", maxInputTokens: 30 },
          ],
          provideTokenCount: (_, s) => s.length,
          provideLanguageModelChatResponse: (_, messages, options, report) => {
            report.report(new v.LanguageModelTextPart("yes"));
            report.report(new v.LanguageModelToolCallPart("id", "square", { n: 2 }));
          },
        }),
      );
      disposables.push(provider);
      change.fire();
      const [model] = await lm.selectChatModels({ vendor: "audit" });
      assert.equal(await model.countTokens("abc"), 3);
      const answer = await model.sendRequest([v.LanguageModelChatMessage.User("calculate")]);
      const parts = await Array.fromAsync(answer.stream);
      assert.equal(parts[0].value, "yes");
      assert.equal(parts[1].callId, "id");
      assert.deepEqual(new v.LanguageModelPromptTsxPart({ text: "x" }).value, { text: "x" });
      const tool = lm.registerTool("square", {
        invoke: ({ input }) =>
          new v.LanguageModelToolResult([new v.LanguageModelTextPart(String(input.n ** 2))]),
      });
      assert.ok(lm.tools.some((t) => t.name === "square"));
      api.window.showWarningMessage = async () => "Cancel";
      await assert.rejects(lm.invokeTool("square", { input: { n: 2 } }), /declined/);
      api.window.showWarningMessage = async () => "Allow";
      const result = await lm.invokeTool(parts[1].name, { input: parts[1].input });
      assert.equal(result.content[0].value, "4");
      tool.dispose();
      assert.ok(!lm.tools.some((t) => t.name === "square"));
      provider.dispose();
      assert.ok(modelChanges >= 3);
      assert.deepEqual(await lm.selectChatModels({ vendor: "audit" }), []);
      assert.equal(v.LanguageModelError.NotFound("model").code, "NotFound");
      const stdio = new v.McpStdioServerDefinition("test", "bin", ["arg"]);
      const http = new v.McpHttpServerDefinition("test", v.Uri.parse("https://example.org"), {
        key: "test",
      });
      assert.deepEqual(stdio.args, ["arg"]);
      assert.equal(http.headers.key, "test");
      const mcp = lm.registerMcpServerDefinitionProvider("fixture", {
        provideMcpServerDefinitions: () => [stdio, http],
      });
      assert.throws(() => lm.registerMcpServerDefinitionProvider("fixture", {}));
      mcp.dispose();
      lm.registerMcpServerDefinitionProvider("fixture", {}).dispose();
      cover(
        "lm lm.onDidChangeChatModels lm.registerLanguageModelChatProvider lm.selectChatModels lm.registerTool lm.tools lm.invokeTool lm.registerMcpServerDefinitionProvider LanguageModelTextPart LanguageModelToolCallPart LanguageModelPromptTsxPart LanguageModelError McpHttpServerDefinition McpStdioServerDefinition",
      );
    } finally {
      for (const d of disposables) d.dispose();
      api.window.showWarningMessage = ask;
      settings.isTrusted = trust;
    }
  }
  // The runner requires editor-events.mjs to succeed in this host before it
  // evaluates this inventory. Its isolated editor state is needed for these.
  cover(
    "TabInputCustom TabInputNotebook TabInputText TabInputTextDiff commands.registerTextEditorCommand languages.createDiagnosticCollection languages.getDiagnostics languages.onDidChangeDiagnostics window.activeTextEditor window.createStatusBarItem window.createTextEditorDecorationType window.onDidChangeActiveTextEditor window.onDidChangeTextEditorSelection window.onDidChangeTextEditorViewColumn window.onDidChangeTextEditorVisibleRanges window.onDidChangeVisibleTextEditors window.visibleTextEditors",
  );
  // Namespace behavior is exercised in the parent activation and controller probes.
  cover("comments extensions languages window workspace workspace.onDidChangeTextDocument");
  {
    const settings = languageSession?.request ?? commandConfiguration;
    const trust = settings.isTrusted,
      savedPanel = createWebviewPanel;
    let message, state, history;
    settings.isTrusted = true;
    createWebviewPanel = () => ({
      webview: {
        postMessage: (m) => (state = structuredClone(m)),
        onDidReceiveMessage: (f) => (message = f),
      },
      onDidDispose() {},
      dispose() {},
    });
    const participant = run(() =>
      v.chat.createChatParticipant("probe", (req, ctx, out) => {
        history = ctx.history;
        out.progress("work");
        out.markdown("done");
        out.anchor(uri, "path");
        out.reference(uri);
        out.button({ title: "Jump", command: "probe.jump" });
        out.filetree([{ name: "sub" }], uri);
        return { metadata: { ok: true } };
      }),
    );
    try {
      openConversation("probe");
      await message({ ask: "first" });
      await message({ ask: "second" });
      assert.ok(history[0] instanceof v.ChatRequestTurn);
      assert.equal(history[0].prompt, "first");
      assert.ok(history[1] instanceof v.ChatResponseTurn);
      assert.equal(history[1].result.metadata.ok, true);
      assert.equal(new v.ChatResponseProgressPart("work").value, "work");
      for (const [i, name] of [
        "Markdown",
        "Anchor",
        "Reference",
        "CommandButton",
        "FileTree",
      ].entries()) {
        const key = "ChatResponse" + name + "Part";
        assert.ok(history[1].response[i] instanceof v[key]);
        verified.add(key);
      }
      assert.equal(state.rows[1].actions[2].label, "Jump");
      assert.match(state.rows[1].text, /sub/);
      cover(
        "chat chat.createChatParticipant ChatRequestTurn ChatResponseTurn ChatResponseProgressPart",
      );
    } finally {
      participant.dispose();
      createWebviewPanel = savedPanel;
      settings.isTrusted = trust;
    }
  }
  {
    const scheme = "auditcontent",
      virtual = v.Uri.parse(scheme + ":/sample");
    const provider = ws.registerTextDocumentContentProvider(scheme, {
      provideTextDocumentContent: (u) => "content " + u.path,
    });
    try {
      const document = await ws.openTextDocument(virtual);
      assert.equal(document.getText(), "content /sample");
      assert.ok(v.languages.match({ scheme, language: "plaintext" }, document) > 0);
      assert.equal(v.languages.match("rust", document), 0);
      cover(
        "workspace.openTextDocument workspace.registerTextDocumentContentProvider languages.match",
      );
    } finally {
      provider.dispose();
    }
    const prev = windowRequest,
      snapshot = {
        uri: uri.toString(),
        fileName: uri.fsPath,
        version: 1,
        revision: "1",
        languageId: "rust",
        text: "fn main(){}",
        column: 1,
        anchor: { line: 0, character: 0 },
        active: { line: 0, character: 0 },
        isDirty: true,
      };
    const events = [],
      actions = [];
    const subs = ["Open", "Save", "Close"].map((key) =>
      ws["onDid" + key + "TextDocument"]((d) => events.push([key, d.uri.toString()])),
    );
    windowRequest = async (msg) => {
      actions.push(msg.action);
      if (msg.action === "dirty") return [snapshot.uri];
      if (msg.action === "save")
        return {
          ...snapshot,
          isDirty: false,
          uri: msg.saveAs ? uri.with({ path: "/copy.rs" }).toString() : msg.uri,
        };
      return snapshot;
    };
    try {
      const doc = await ws.openTextDocument(uri);
      assert.ok(ws.textDocuments.includes(doc));
      const ed = await w.showTextDocument(doc);
      assert.equal(ed.document, doc);
      assert.equal((await ws.save(uri)).toString(), snapshot.uri);
      assert.ok(await ws.saveAll());
      assert.equal((await ws.saveAs(uri)).path, "/copy.rs");
      assert.deepEqual(actions, ["open", "show", "save", "dirty", "save", "save"]);
      assert.deepEqual(
        events.filter((e) => e[1] === snapshot.uri).map((e) => e[0]),
        ["Open", "Save", "Close"],
      );
      cover(
        "window.showTextDocument workspace.save workspace.saveAll workspace.saveAs workspace.textDocuments workspace.onDidOpenTextDocument workspace.onDidSaveTextDocument workspace.onDidCloseTextDocument",
      );
    } finally {
      subs.forEach((d) => d.dispose());
      windowRequest = prev;
    }
    const log = [],
      sub = ws.onDidChangeConfiguration((e) => log.push(e.affectsConfiguration("probe.enabled")));
    const update = (values) =>
      languageSession
        ? languageSession.setConfiguration(values)
        : setCommandWorkspace(root, values);
    try {
      update({ "probe.enabled": true });
      update({ "probe.enabled": true });
      assert.equal(ws.getConfiguration("probe").get("enabled"), true);
      assert.deepEqual(log, [true]);
      cover("workspace.getConfiguration workspace.onDidChangeConfiguration");
    } finally {
      sub.dispose();
      update({});
    }
  }
}
