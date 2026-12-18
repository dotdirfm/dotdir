// Appended to each actual host immediately before its transport starts.
{
  const assert = (await import('node:assert/strict')).default;
  const fs = await import('node:fs');
  const { dirname, join } = await import('node:path');
  const root = dirname(process.argv[1]);
  // Collect evidence after assertions in the production host fixture.
  function evidence(id, result) {
    if (process.env.DOTDIR_LEDGER) fs.appendFileSync(process.env.DOTDIR_LEDGER,
      JSON.stringify({host:process.env.AUDIT_HOST, id, result})+'\n');
  }
  installPackages([{ extension: 'audit.fixture', root, localization: { packageJson: {} } }]);
  const requireFixture = (await import('node:module')).createRequire(import.meta.url);
  const v = commandLog.run('audit.fixture', () => requireFixture('vscode'));
  {
    const saved = windowRequest, requests = [];
    try {
      windowRequest = async request => { requests.push(request); };
      const names = await v.commands.getCommands();
      for (const [command, action, query] of [
        ['workbench.extensions.search', 'search', '@id:example.python'],
        ['extension.open', 'open', 'example.python'],
        ['workbench.extensions.installExtension', 'install', 'example.python']
      ]) {
        assert.ok(names.includes(command));
        await commandLog.run('audit.fixture', () => v.commands.executeCommand(command, query));
        assert.deepEqual(requests.pop(), {kind:'marketplace', action, query, owner:'audit.fixture'});
      }
      const install = 'workbench.extensions.installExtension';
      await assert.rejects(v.commands.executeCommand(install, v.Uri.file('/tmp/test.vsix')));
      await assert.rejects(v.commands.executeCommand(install, '../bad'));
      await assert.rejects(v.commands.executeCommand(install, 'example.python', {installPreReleaseVersion:true}));
      assert.equal(requests.length, 0);
      windowRequest = async () => { throw Error('cancelled'); };
      await assert.rejects(v.commands.executeCommand(install, 'example.python'), /cancelled/);
    } finally { windowRequest = saved; }
  }
  assert.deepEqual(v.debug.breakpoints,[]);
  for(const event of ['onDidChangeActiveDebugSession','onDidChangeBreakpoints',
    'onDidReceiveDebugSessionCustomEvent','onDidStartDebugSession','onDidTerminateDebugSession']){
    v.debug[event](()=>assert.fail('unexpected debug event')).dispose();
  }
  assert.equal(await v.debug.startDebugging(undefined,{}),false);
  assert.equal(
    new v.SnippetString().appendText('$}').appendPlaceholder(n => n.appendTabstop())
      .appendChoice(['a,b', '|']).appendVariable('TM_FILENAME', 'x').appendTabstop(0).value,
    '\\$\\}${1:$2}${3|a\\,b,\\||}${TM_FILENAME:x}$0',
  );
  assert.equal(v.version, process.env.EXPECTED_VERSION);
  assert.equal(
    v.l10n.t('{name} {count} {flag}', { name: 'ok', count: 2, flag: false }),
    'ok 2 false',
  );
  let state;
  transmitQuickInput = (request) => {
    state = request.state;
  };
  const picker = v.window.createQuickPick();
  picker.prompt = 'Choose a file';
  picker.items = [{ resourceUri: v.Uri.parse('file:///demo/example.ts') }];
  const locations = ['Title', 'Inline', 'Input'].map((k) => v.QuickInputButtonLocation[k]);
  assert.deepEqual(locations, [1, 2, 3]);
  picker.buttons = locations.map((location) => ({
    location,
    iconPath: new v.ThemeIcon('check'),
    toggle: { checked: false },
  }));
  picker.show();
  assert.equal(state.prompt, picker.prompt);
  assert.equal(state.rows[0].label, 'example.ts');
  assert.equal(state.rows[0].description, '/demo');
  assert.deepEqual(
    state.buttons.map((b) => b.location),
    locations,
  );
  visibleQuickInput.receive({
    id: visibleQuickInput.id,
    kind: 'button',
    button: state.buttons[0].id,
  });
  await Promise.resolve();
  assert.equal(state.buttons[0].toggled, true);
  picker.dispose();
  const verified = new Set(['version', 'l10n.t', 'window.createQuickPick', 'QuickInputButtonLocation']);
  {
    const file = v.Uri.file(join(root, 'test ?# %.ts'));
    assert.equal(v.Uri.parse(file.toString()).fsPath, file.fsPath);
    assert.throws(() => v.Uri.parse('no scheme', true));
    assert.equal(v.Uri.parse('https://example.test/a?x=1&y=2').with({fragment:'test'}).toString(),
      'https://example.test/a?x=1&y=2#test');
    assert.equal(v.Uri.parse('/a%20b').path, '/a b');
    const remote = file.with({scheme:'preview', authority:'sample', query:'a=b&lang=ts', fragment:'summary'});
    assert.equal(remote.scheme, 'preview');
    assert.equal(remote.authority, 'sample');
    assert.equal(remote.path, file.path);
    assert.ok(remote.toString(true).endsWith('/test %3F%23 %.ts?a=b&lang=ts#summary'));
    assert.equal(remote.with({scheme:'file',authority:null,query:null,fragment:null}).fsPath, file.fsPath);
    assert.equal(v.Uri.joinPath(remote, '..', 'two.ts').query, 'a=b&lang=ts');
    assert.equal(file.scheme, 'file');
    verified.add('Uri');

    const pos = new v.Position(1, 0), range = new v.Range(1,0,1,6);
    const location = new v.Location(file, pos);
    assert.ok(location.range.isEmpty && location.range.start.isEqual(pos));
    const symbol = new v.SymbolInformation('type', v.SymbolKind.Class, range, file, 'parent');
    assert.ok(symbol.location.range.isEqual(range) && symbol.location.uri === file);
    const docSymbol = new v.DocumentSymbol('type','detail',v.SymbolKind.Class,range,location.range);
    assert.ok(docSymbol.range.contains(docSymbol.selectionRange));
    assert.deepEqual(docSymbol.children, []);
    const diagnostic = new v.Diagnostic(range, 'unknown');
    assert.equal(diagnostic.severity, v.DiagnosticSeverity.Error);
    const info = new v.DiagnosticRelatedInformation(location, 'definition');
    diagnostic.relatedInformation = [info];
    assert.equal(diagnostic.relatedInformation[0].location.uri, file);
    const kind = v.CodeActionKind.RefactorMove.append('toFile');
    assert.ok(v.CodeActionKind.Refactor.contains(kind) && !v.CodeActionKind.QuickFix.intersects(kind));
    const action = new v.CodeAction('move', kind);
    assert.equal(action.kind.value, 'refactor.move.toFile');
    const hintPart = new v.InlayHintLabelPart('text');
    const hint = new v.InlayHint(pos,[hintPart],v.InlayHintKind.Type);
    assert.equal(hint.label[0].value, 'text');
    assert.equal(hint.position, pos);
    const md = new v.MarkdownString().appendText('*note*').appendMarkdown(' **bold**').appendCodeblock('x','ts');
    assert.ok(md.value.includes('\\*note\\* **bold**') && md.value.includes('```ts\nx'));
    assert.deepEqual(new v.Hover(md).contents, [md]);
    assert.deepEqual(new v.Hover([md,'value'],range).contents, [md,'value']);
    assert.equal(new v.DocumentLink(range,remote).target,remote);
    const item = new v.CompletionItem({label:'move',detail:'here'},v.CompletionItemKind.Method);
    const list = new v.CompletionList([item],true);
    assert.equal(list.items[0].label.detail,'here');
    assert.ok(list.isIncomplete && !new v.CompletionList().isIncomplete);
    const signature = new v.SignatureInformation('f(x)',md);
    const help = new v.SignatureHelp();
    help.signatures.push(signature);
    assert.equal(help.signatures[help.activeSignature].documentation,md);
    assert.equal(help.activeParameter,0);
    for(const key of ['FileNotFound','FileExists','FileNotADirectory','FileIsADirectory','NoPermissions','Unavailable']) {
      const error = v.FileSystemError[key](file);
      assert.ok(error instanceof Error && error instanceof v.FileSystemError);
      assert.equal(error.code,key);
    }
    for (const key of ['Build','Test','Clean','Rebuild']) assert.equal(v.TaskGroup[key].id,key.toLowerCase());
    for (const name of ['Location','SymbolInformation','DocumentSymbol','Diagnostic','DiagnosticRelatedInformation',
        'CodeActionKind','CodeAction','InlayHint','InlayHintLabelPart','MarkdownString','Hover','DocumentLink',
        'CompletionItem','CompletionList','SignatureInformation','SignatureHelp','FileSystemError','TaskGroup']) verified.add(name);
  }
  {
    let count = 0;
    const self = new v.Disposable(() => {
      count++;
      self.dispose();
    });
    const detached = self.dispose;
    detached();
    const group = v.Disposable.from(
      self,
      new v.Disposable(() => { throw Error('cleanup'); }),
      new v.Disposable(() => count++),
    );
    assert.throws(() => group.dispose(), /cleanup/);
    group.dispose();
    assert.equal(count, 2);
    verified.add('Disposable');

    const emitter = new v.EventEmitter();
    const events = [], subscriptions = [];
    const receiver = {name: 'listener'};
    commandLog.run('audit.fixture', () => emitter.event(function(value) {
      events.push([this.name, value, commandLog.getStore()]);
      emitter.event(next => events.push(next));
    }, receiver, subscriptions));
    commandLog.run('other.fixture', () => emitter.fire(1));
    subscriptions.pop().dispose();
    emitter.fire(2);
    emitter.dispose();
    emitter.event(() => events.push('late'));
    emitter.fire(3);
    assert.deepEqual(events, [['listener', 1, 'audit.fixture'], 2]);
    verified.add('EventEmitter');

    const source = new v.CancellationTokenSource();
    const seen = [];
    source.token.onCancellationRequested(() => seen.push(source.token.isCancellationRequested));
    source.cancel();
    source.cancel();
    source.token.onCancellationRequested(function() { seen.push(this.name); }, receiver);
    source.token.onCancellationRequested(() => seen.push('disposed'), null, subscriptions);
    subscriptions.pop().dispose();
    assert.deepEqual(seen, [true]);
    await new Promise(resolve => setTimeout(resolve, 5));
    assert.deepEqual(seen, [true, 'listener']);
    evidence('cancel', seen);
    source.dispose();
    verified.add('CancellationTokenSource');

    const first = new v.Position(1, 3), last = first.translate({lineDelta: 2, characterDelta: -1});
    assert.ok(last.isEqual(first.with(3, 2)) && last.isAfter(first) && first.isBeforeOrEqual(last));
    assert.throws(() => first.translate(-2));
    const selection = new v.Selection(last, first);
    assert.ok(selection.isReversed && selection.active.isEqual(first) && selection.anchor.isEqual(last));
    const other = new v.Range(2, 0, 4, 1);
    assert.ok(selection.contains(first) && selection.union(other).isEqual(new v.Range(1, 3, 4, 1)));
    assert.ok(selection.intersection(other).isEqual(new v.Range(2, 0, 3, 2)));
    assert.equal(selection.intersection(new v.Range(4, 0, 5, 0)), undefined);
    for (const name of ['Position', 'Range', 'Selection']) verified.add(name);
  }
  {
    for (const [name, members, first] of [
      ['UIKind',['Desktop','Web'],1],
      ['ExtensionMode',['Production','Development','Test'],1],
      ['IndentAction',['None','Indent','IndentOutdent','Outdent'],0],
      ['TextDocumentChangeReason',['Undo','Redo'],1],
    ]) {
      members.forEach((member,i)=>{
        assert.equal(v[name][member],first+i);
        assert.equal(v[name][first+i],member);
      });
      verified.add(name);
    }
    const dir=fs.mkdtempSync(join((await import('node:os')).tmpdir(),'dotdir-activation-'));
    const uri=v.Uri.file(join(dir,'probe.txt')).toString();
    let loaded;
    try {
      fs.writeFileSync(join(dir,'entry.cjs'),`
        const vscode=require('vscode');
        exports.activate=context=>{
          const reasons=[];
          context.subscriptions.push(vscode.workspace.onDidChangeTextDocument(e=>reasons.push(e.reason)));
          return {mode:context.extensionMode,ui:vscode.env.uiKind,reasons};
        };
      `);
      const context=extensionStorageContext(dir,'audit.fixture',()=>undefined);
      const originalRequest=windowRequest;
      windowRequest=async event=>{assert.equal(event.kind,'storage');assert.equal(event.data.action,'snapshot');};
      try {loaded=await commandLog.run('audit.fixture',()=>loadExtension({
        request:{root:dir,main:'entry.cjs',extension:'audit.fixture'},
        metadata:{extensionUri:v.Uri.file(dir)},context
      }));
      } finally {windowRequest=originalRequest;}
      assert.equal(loaded.exports.mode,v.ExtensionMode.Production);
      assert.equal(loaded.exports.ui,v.UIKind.Desktop);
      const snapshot={uri,fileName:'probe.txt',languageId:'plaintext',version:1,revision:'1',text:'a'};
      const document=documentFromSnapshot(snapshot);
      languageSession?.documents.set(uri,document);
      for(const [version,text,action] of [[2,'ab'],[3,'a','undo'],[4,'ab','redo'],[5,'abc','unknown']]){
        if(languageSession) await languageSession.handle('textDocument/didChange',{
          textDocument:{uri,version},contentChanges:[{text}],dotdirHistory:action
        });
        else documentFromSnapshot({...snapshot,version,text,revision:String(version),
          history:{from:String(version-1),action}},document);
      }
      assert.deepEqual(loaded.exports.reasons,[undefined,1,2,undefined]);
      if(!languageSession){
        documentFromSnapshot({...snapshot,version:7,revision:'7',text:'combined',
          history:{from:'6',action:'undo'}},document);
        assert.equal(loaded.exports.reasons.at(-1),undefined);
      }
      process.stderr.write((languageSession?'Language':'Command')+' host activation passed. Desktop, Production, edit, Undo, Redo, unknown reason verified.\n');
    } finally {
      languageSession?.documents.delete(uri);
      await loaded?.deactivate();
      fs.rmSync(dir,{recursive:true,force:true});
    }
  }
  {
    const data = v.LanguageModelDataPart;
    const bytes = Uint8Array.of(0, 255);
    const parts = [data.image(bytes, 'image/png'), data.text('hé'), data.json({ok:true})];
    assert(parts.every(part => part instanceof data));
    assert.deepEqual(parts.map(part => part.mimeType), ['image/png','text/plain','application/json']);
    assert.deepEqual(parts[0].data, bytes);
    assert.equal(new TextDecoder().decode(parts[1].data), 'hé');
    assert.deepEqual(JSON.parse(new TextDecoder().decode(parts[2].data)), {ok:true});
    assert.deepEqual(v.LanguageModelChatMessage.User(parts).content, parts);
    assert.deepEqual(v.LanguageModelChatMessage.Assistant(parts).content, parts);
    assert.deepEqual(new v.LanguageModelToolResult(parts).content, parts);
    assert.deepEqual(new v.LanguageModelToolResultPart('call',parts).content, parts);
    for (const name of ['LanguageModelDataPart','LanguageModelChatMessage','LanguageModelToolResult','LanguageModelToolResultPart'])
      verified.add(name);
  }
  {
    const old = windowEvent,
      events = [],
      calls = [],
      changed = new v.EventEmitter();
    windowEvent = (e) => events.push(e);
    const uri = v.Uri.file(join(root, 'file.txt'));
    const resource = new v.TimelineItem(uri, 5);
    assert.equal(resource.resourceUri, uri);
    let pending;
    const file = v.workspace.registerTimelineProvider('one', 'One', ['file'], {
      onDidChangeTimeline: changed.event,
      provideTimeline(u, options, token) {
        calls.push(options);
        if (calls.length === 3) {
          pending = token;
          return new Promise(() => {});
        }
        return {
          items: [new v.TimelineItem(options.cursor ?? 'first', 10)],
          cursor: options.cursor ? undefined : 'next',
        };
      },
    });
    const other = v.workspace.registerTimelineProvider('other', 'Other', 'git', {
      provideTimeline() {
        throw Error('wrong scheme');
      },
    });
    const workspace = v.workspace.registerWorkspaceTimelineProvider('workspace', 'Workspace', {
      provideWorkspaceTimeline() {
        return { items: [resource] };
      },
    });
    receiveWindow({
      kind: 'timeline',
      action: 'open',
      view: 5,
      uri: uri.toString(),
      workspace: false,
    });
    await Promise.resolve();
    assert.equal(events.length, 2);
    const page = events.at(-1);
    assert.equal(page.more, true);
    receiveWindow({ ...page, action: 'more' });
    await Promise.resolve();
    assert.deepEqual(
      events.at(-1).items.map((i) => i.label),
      ['first', 'next'],
    );
    changed.fire(v.Uri.file(join(root, 'other.txt')));
    assert.equal(calls.length, 2);
    changed.fire([uri]);
    assert.equal(calls[2].triggerKind, v.TimelineTriggerKind.Automatic);
    receiveWindow({ kind: 'timeline', action: 'open', view: 6, workspace: true });
    assert(pending.isCancellationRequested);
    await Promise.resolve();
    assert.equal(events.at(-1).items[0].label, 'file.txt');
    workspace.dispose();
    assert(events.at(-1).remove);
    file.dispose();
    other.dispose();
    receiveWindow({ kind: 'timeline', action: 'close', view: 6 });
    windowEvent = old;
    for (const key of [
      'TimelineItem',
      'TimelineTriggerKind',
      'workspace.registerTimelineProvider',
      'workspace.registerWorkspaceTimelineProvider',
    ])
      verified.add(key);
  }
  const savedRequest = windowRequest;
  const snapshot = {
    uri: v.Uri.file(join(root, 'language.txt')).toString(),
    fileName: join(root, 'language.txt'),
    version: 2,
    text: 'const unsaved = 1;',
    isDirty: true,
    languageId: 'plaintext',
  };
  windowRequest = async ({ action, language }) => {
    if (action === 'languages') return ['plaintext', 'typescript'];
    assert.equal(action, 'setLanguage');
    if (language !== 'typescript') throw new Error('Unknown language');
    return { ...snapshot, languageId: language };
  };
  assert.deepEqual(await v.languages.getLanguages(), ['plaintext', 'typescript']);
  const doc = documentFromSnapshot(snapshot);
  {
    const s=languageSession, saved=s?.send, previous=liveEditors, original=windowEvent;
    const uri=doc.uri.toString(),before=documentRevisions.get(doc),events=[],regs=[];
    const register=(language,rules)=>{
      const reg=commandLog.run('audit.fixture',()=>v.languages.setLanguageConfiguration(language,rules));
      regs.push(reg);
      return reg;
    };
    const current=()=>s?events.at(-1).params.languageConfiguration:
      Object.assign({},...events.filter(e=>e.kind==='editorRegistrations').at(-1).docs.map(r=>r.providers.languageConfiguration));
    try {
      windowEvent=e=>events.push(e);
      liveEditors={visible:[{document:doc}]};
      documentRevisions.set(doc,'42:1');
      if(s){s.send=e=>events.push(e);s.documents.set(uri,doc);}
      const t=v.SyntaxTokenType;
      assert.deepEqual([t.Other,t.Comment,t.String,t.RegEx],[0,1,2,3]);
      const first=register(doc.languageId,{
        comments:{lineComment:'//'},brackets:[['[',']']],wordPattern:/const unsaved/g,
        autoClosingPairs:[{open:'[',close:']',notIn:[t.Comment,t.String,t.RegEx]}],
        indentationRules:{increaseIndentPattern:/begin$/i,decreaseIndentPattern:/^end/i},
        onEnterRules:[{beforeText:/begin$/,action:{indentAction:v.IndentAction.Indent}}]
      });
      register('unmatched',{comments:{lineComment:'!'}});
      const override=register(doc.languageId,{comments:{lineComment:'#'}});
      assert.equal(current().comments.lineComment,'#');
      override.dispose();
      assert.equal(current().comments.lineComment,'//');
      assert.deepEqual(current().autoClosingPairs[0].notIn,['comment','string','regex']);
      assert.deepEqual(current().brackets,[['[',']']]);
      assert.equal(current().indentationRules.increaseIndentPattern,'(?i)begin$');
      assert.equal(current().onEnterRules[0].beforeText,'begin$');
      assert.equal(doc.getText(doc.getWordRangeAtPosition(new v.Position(0,2))),'const unsaved');
      const language=doc.languageId;
      try {
        doc.languageId='unmatched';
        if(s)s.publishEditorProviders();else publishCommandProviders();
        assert.equal(current().comments.lineComment,'!');
      } finally {
        doc.languageId=language;
        if(s)s.publishEditorProviders();else publishCommandProviders();
      }
      assert.equal(current().comments.lineComment,'//');
      first.dispose();
      assert.equal(current()?.comments,undefined);
      assert.equal(doc.getText(doc.getWordRangeAtPosition(new v.Position(0,2))),'const');
      verified.add('SyntaxTokenType');verified.add('languages.setLanguageConfiguration');
    } finally {
      for(const r of regs)r.dispose();
      if(s){s.documents.delete(uri);s.send=saved;}
      documentRevisions.set(doc,before);liveEditors=previous;windowEvent=original;
    }
  }

  // Drive the same provider callbacks through both production transports.
  {
    const s=languageSession, saved=s?.send, previous=liveEditors, original=windowEvent;
    const uri=doc.uri.toString(), revision='42:1', before=documentRevisions.get(doc);
    const events=[], regs=[], range=new v.Range(0,0,0,5), position=range.start;
    const location=new v.Location(doc.uri,range);
    let serial=0;
    function register(kind,provider,...args) {
      const name='register'+kind+'Provider';
      regs.push(commandLog.run('audit.fixture',()=>kind==='WorkspaceSymbol'
        ? v.languages[name](provider) : v.languages[name](doc.languageId,provider,...args)));
      verified.add('languages.'+name);
      const handle=nextProvider;
      return async (method,extra={})=>{
        const params={textDocument:{uri},position,...extra};
        if(s)return s.handle(method,params,new CancellationTokenSource().token);
        const id='provider-'+(++serial);
        await receiveWindow({kind:'editorRequest',id,handle,uri,revision,method,params});
        const reply=events.find(e=>e.id===id);
        assert.ok(reply,method);
        assert.ifError(reply.error);
        return reply.result;
      };
    }
    try {
      windowEvent=e=>events.push(e);
      liveEditors={visible:[{document:doc,selection:{active:position},setDecorations(){}}]};
      documentRevisions.set(doc,revision);
      if(s){s.send=()=>{};s.documents.set(uri,doc);}
      for(const kind of ['Definition','Implementation','Declaration','TypeDefinition','Reference']){
        const action=kind==='Reference'?'References':kind;
        const query=register(kind,{['provide'+action](d){assert.equal(d.getText(),snapshot.text);return [location];}});
        assert.equal((await query('textDocument/'+action[0].toLowerCase()+action.slice(1)))[0].uri,uri);
      }
      const edit=v.TextEdit.replace(range,'formatted');
      for(const [kind,method,provide] of [
        ['DocumentFormattingEdit','formatting','provideDocumentFormattingEdits'],
        ['DocumentRangeFormattingEdit','rangeFormatting','provideDocumentRangeFormattingEdits'],
        ['OnTypeFormattingEdit','onTypeFormatting','provideOnTypeFormattingEdits']
      ]){
        const query=register(kind,{[provide](d){assert.equal(d.getText(),snapshot.text);return [edit];}},';');
        const result=await query('textDocument/'+method,{range:method==='rangeFormatting'?range:undefined,ch:';',options:{}});
        assert.equal(result[0].newText,'formatted');
      }
      const linked=register('LinkedEditingRange',{provideLinkedEditingRanges:()=>new v.LinkedEditingRanges([range,range],/abc/)});
      assert.equal((await linked('textDocument/linkedEditingRange')).ranges.length,2);
      const selection=register('SelectionRange',{provideSelectionRanges:()=>[new v.SelectionRange(range)]});
      assert.equal((await selection('dotdir/selectionRanges'))[0].end.character,5);
      const hints=register('InlayHints',{provideInlayHints:()=>[new v.InlayHint(position,'hint')]});
      assert.equal((await hints('textDocument/inlayHint',{range}))[0].label,'hint');
      {
        let resolved=0,received;
        const opaque={uri:doc.uri};
        opaque.self=opaque;
        regs.push(v.commands.registerCommand('audit.hint',arg=>{received=arg;}));
        const rich=register('InlayHints',{
          provideInlayHints(){
            const part=new v.InlayHintLabelPart('型');
            part.location=location;
            return [new v.InlayHint(position,[part])];
          },
          resolveInlayHint(h){
            resolved++;
            h.label[0].tooltip=new v.MarkdownString('type');
            h.label[0].command={title:'Inspect',command:'audit.hint',arguments:[opaque]};
            h.textEdits=[edit];
            return h;
          }
        });
        const raw=(await rich('textDocument/inlayHint',{range})).find(h=>Array.isArray(h.label));
        assert.equal(raw.label[0].location.uri,uri);
        const result=JSON.parse(JSON.stringify(await rich('inlayHint/resolve',raw)));
        assert.equal(result.label[0].tooltip,'type');
        assert.equal(result.textEdits[0].newText,'formatted');
        assert.equal(result.label[0].command.command,'audit.hint');
        await rich('inlayHint/resolve',raw);
        assert.equal(resolved,1);
        if(s) await s.runHint(doc,raw.data.dotdirHint,0);
        else await rich('dotdir/executeCommand',{command:'dotdir.runHint',anchor:position,active:position,hint:{id:raw.data.dotdirHint,part:0}});
        assert.equal(received,opaque);
        evidence('hint-action', [result.label[0].tooltip,result.textEdits[0].newText,resolved,received===opaque]);
        regs.pop().dispose();
        await assert.rejects(rich('inlayHint/resolve',raw),s ? /Stale inlay hint/ : /Editor registration expired/);
        evidence('invalidate', 'rejected');
      }
      const inline=register('InlineCompletionItem',{provideInlineCompletionItems:()=>[new v.InlineCompletionItem('suggested')]});
      assert.equal((await inline('textDocument/inlineCompletion',{context:{triggerKind:1}}))[0].insertText,'suggested');
      for(const mode of ['full','range']){
        const legend=new v.SemanticTokensLegend(['variable']);
        let resolved=false;
        const build=()=>{const b=new v.SemanticTokensBuilder(legend);b.push(0,0,5,0,0);return b.build('first');};
        const query=mode==='full'?register('DocumentSemanticTokens',{
          provideDocumentSemanticTokens:build,
          provideDocumentSemanticTokensEdits(d,id){assert.equal(id,'first');resolved=true;return build();}
        },legend):register('DocumentRangeSemanticTokens',{provideDocumentRangeSemanticTokens:build},legend);
        const session=s??commandProviders.get(nextProvider).session;
        const params={range,generation:session.semanticGeneration,version:s?doc.version:987};
        assert.deepEqual((await query('dotdir/semanticTokens',params)).data,[0,0,5,0,0]);
        if(mode==='full'){await query('dotdir/semanticTokens',params);assert.ok(resolved);}
        regs.pop().dispose();
      }
      const marks=[],changes=[];
      const editor=liveEditors.visible[0];
      editor.setDecorations=(_,ranges)=>marks.push(ranges);
      editor.edit=fn=>fn({replace:(_,text)=>changes.push(text)});
      register('DocumentHighlight',{provideDocumentHighlights:()=>[new v.DocumentHighlight(range)]});
      register('FoldingRange',{provideFoldingRanges:()=>[new v.FoldingRange(0,2)]});
      const colors=register('Color',{provideDocumentColors:()=>[new v.ColorInformation(range,new v.Color(1,0,0,1))],
        provideColorPresentations:()=>[new v.ColorPresentation('red')]});
      await new Promise(resolve=>setTimeout(resolve,130));
      assert.ok(marks.some(items=>items[0]===range));
      assert.ok(events.some(e=>e.kind==='folds'&&e.ranges[0]?.[1]===2));
      const pick=showQuickPick;
      try{
        showQuickPick=async choices=>choices[0];
        if(s)await chooseColor(editor,{});
        else await colors('dotdir/executeCommand',{command:'dotdir.colorPresentation',active:position});
        assert.deepEqual(changes,['red']);
      }finally{showQuickPick=pick;}
      for(const name of ['DocumentHighlight','FoldingRange','SelectionRange','LinkedEditingRanges','SemanticTokensLegend','SemanticTokensBuilder'])verified.add(name);
      const hover=register('Hover',{provideHover(){return {contents:['details']};}});
      assert.equal((await hover('textDocument/hover')).contents.value,'details');
      const rename=register('Rename',{prepareRename:()=>range,provideRenameEdits(d,p,name){
        const edit=new v.WorkspaceEdit();edit.replace(d.uri,range,name);return edit;
      }});
      assert.equal(await rename('textDocument/prepareRename'),'const');
      assert.equal((await rename('dotdir/renameSymbol',{newName:'let'}))[0].edits[0].newText,'let');
      const symbols=register('DocumentSymbol',{provideDocumentSymbols:()=>[{name:'local',range}]});
      assert.equal((await symbols('dotdir/documentSymbols'))[0].name,'local');
      const opaque={name:'remote',location:{uri:doc.uri}};
      const workspace=register('WorkspaceSymbol',{provideWorkspaceSymbols:()=>[opaque],resolveWorkspaceSymbol(item){
        assert.equal(item,opaque);return {location};
      }});
      const [row]=await workspace('dotdir/workspaceSymbols',{textDocument:undefined,query:'remote'});
      assert.equal((await workspace('dotdir/resolveWorkspaceSymbol',{id:row.resolve})).uri,uri);
      const signature=register('SignatureHelp',{provideSignatureHelp:()=>({signatures:[{label:'run()'}]})},'(');
      assert.equal((await signature('textDocument/signatureHelp')).label,'run()');
      for(const [kind,direction,expand] of [['CallHierarchy','incoming-calls','CallHierarchyIncomingCalls'],['TypeHierarchy','supertypes','TypeHierarchySupertypes']]){
        const item=new v[kind+'Item'](1,'local','',doc.uri,range,range);
        let expanded=false;
        const query=register(kind,{['prepare'+kind]:()=>[item],['provide'+expand](original){assert.equal(original,item);expanded=true;return [];}});
        const pick=showQuickPick;
        try {
          showQuickPick=async rows=>rows[0];
          if(s)s.commandRequest={};
          const result=await query('dotdir/executeCommand',{command:'dotdir.hierarchy.'+direction,anchor:position,active:position});
          assert.ok(expanded);
          assert.equal(result.location.uri,uri);
          verified.add(kind+'Item');
        } finally {showQuickPick=pick;if(s)s.commandRequest=undefined;}
      }
    } finally {
      for(const reg of regs)reg.dispose();
      if(s){s.documents.delete(uri);s.send=saved;}
      documentRevisions.set(doc,before);liveEditors=previous;windowEvent=original;
    }
  }

  {
    const owner='audit.fixture', saved=windowEvent, replies=[], subscriptions=[];
    const closed=join(root,'closed-participant.txt');
    await (await import('node:fs/promises')).writeFile(closed,'closed');
    await new Promise(resolve=>setTimeout(resolve,5));
    const uri=doc.uri.toString(), next=v.Uri.file(closed).toString();
    windowEvent=e=>replies.push(e);
    const send=async(method,files,id)=>{
      if (!languageSession) {
        await receiveWindow({kind:'fileOperation',owner,id,method:'dotdir/'+method,files});
        return replies.find(e=>e.id===id && e.kind==='fileEdits')?.files;
      }
      const previous = languageSession.documents;
      languageSession.documents = new Map([[uri, doc]]);
      try {
        return await messageContext.run({command: 1}, () =>
          languageSession.handle(`dotdir/${method}`, {files}));
      } finally {
        languageSession.documents = previous;
      }
    };
    try {
      for(const kind of ['Create','Rename','Delete']){
        const files=kind==='Rename'?[{oldUri:uri,newUri:next},{oldUri:next,newUri:uri}]:[uri,next];
        const seen=[];
        let late;
        for(const phase of ['Will','Did']){
          const name='on'+phase+kind+'Files';
          commandLog.run(owner,()=>v.workspace[name](event=>{
            seen.push(event.files.map(f=>f.oldUri?{oldUri:f.oldUri.toString(),newUri:f.newUri.toString()}:f.toString()));
            if(phase==='Will'){
              late=event.waitUntil;
              event.waitUntil((async()=>{
                await new Promise(resolve=>setTimeout(resolve,2));
                const edit=new v.WorkspaceEdit();
                for(const target of [doc.uri,v.Uri.file(closed)])edit.insert(target,new v.Position(0,0),'prefix');
                return edit;
              })());
            }
          },undefined,subscriptions));
          verified.add('workspace.'+name);
        }
        const edits=await send('prepare'+kind,files,kind);
        assert.deepEqual(seen,[files]);
        assert.throws(()=>late(null),/dispatch/);
        assert.deepEqual(edits.map(e=>e.uri),[uri,next]);
        assert.deepEqual(edits[0].digest,[...createHash('sha256').update(snapshot.text).digest()]);
        await send('did'+kind+(kind==='Rename'?'Files':''),files);
        assert.deepEqual(seen,[files,files]);
        for(const s of subscriptions.splice(0))s.dispose();
        assert.deepEqual(await send('prepare'+kind,files,'disposed'+kind),[]);
        assert.equal(commandFileInterest.size,0);
      }
    } finally {for(const s of subscriptions)s.dispose();windowEvent=saved;}
  }

  if (languageSession) {
    const session = languageSession, uri = doc.uri.toString(), saved = session.send;
    const previous = liveEditors, original = windowEvent, regs = [];
    const position = {line:0, character:0}, range = {start:position, end:position};
    const params = {textDocument:{uri}, position, range, version:doc.version};
    const request = (method, extra=params) => session.handle(method, extra);
    try {
      session.send = () => {};
      windowEvent = () => {};
      session.documents.set(uri, doc);
      liveEditors = {visible:[{document:doc,selection:{active:new v.Position(0,0)},setDecorations(){}}]};
      let resolved = 0;
      const provider = {
        provideCompletionItems(d) { assert.equal(d, doc); return [new v.CompletionItem('example')]; },
        resolveCompletionItem(item) { resolved++; item.detail = 'detail'; return item; },
      };
      const registration = v.languages.registerCompletionItemProvider(doc.languageId, provider);
      regs.push(registration);
      const list = await request('textDocument/completion');
      assert.equal(list.items[0].label,'example');
      assert.equal((await request('completionItem/resolve',list.items[0])).detail,'detail');
      const pending = await request('textDocument/completion');
      registration.dispose();
      regs.push(v.languages.registerCompletionItemProvider(doc.languageId, provider));
      assert.equal(await request('completionItem/resolve',pending.items[0]),null);
      assert.equal(resolved,1);
      regs.pop().dispose();
      let finish;
      const slow = v.languages.registerCompletionItemProvider(doc.languageId,{
        provideCompletionItems() { return new Promise(resolve=>{finish=resolve}); }
      });
      regs.push(slow);
      const delayed = request('textDocument/completion');
      await new Promise(resolve=>setImmediate(resolve));
      slow.dispose();
      finish([new v.CompletionItem('stale')]);
      assert.equal(await delayed, undefined);
      const actions = v.languages.registerCodeActionsProvider(doc.languageId, {
        provideCodeActions:()=>[{title:'Fix', command:{command:'fixture.invalid',title:'Fix'}}],
      });
      regs.push(actions);
      const [action] = await request('textDocument/codeAction');
      assert.equal(action.title,'Fix');
      actions.dispose();
      await assert.rejects(session.performCodeAction(action.data,{}),/expired/);
      const links = v.languages.registerDocumentLinkProvider(doc.languageId, {
        provideDocumentLinks:()=>[new v.DocumentLink(new v.Range(0,0,0,1),v.Uri.file('/linked'))],
      });
      regs.push(links);
      await new Promise(resolve=>setTimeout(resolve,200));
      const [link]=await request('textDocument/definition');
      assert.equal(link.targetUri,v.Uri.file('/linked').toString());
      links.dispose();
      assert.equal(await request('textDocument/definition'),undefined);
      for(const name of ['CompletionItem','CodeActions','DocumentLink'])verified.add('languages.register'+name+'Provider');
    } finally {
      for (const reg of regs) reg.dispose();
      liveEditors = previous;
      session.documents.delete(uri);
      session.send = saved;
      windowEvent = original;
    }
  }
  if (!languageSession) {
    const original=windowEvent,previous=liveEditors,events=[],regs=[];
    const uri=doc.uri.toString(),revision='42:1',textDocument={uri};
    const position={line:0,character:0},range={start:position,end:position};
    const register=(kind,provider,selector=doc.languageId)=>{
      const name='register'+kind+'Provider';
      regs.push(commandLog.run('audit.fixture',()=>v.languages[name](selector,provider)));
      return nextProvider;
    };
    let serial=0;
    async function query(handle,method,params={}) {
      const id=String(++serial);
      await receiveWindow({kind:'editorRequest',id,handle,uri,revision,method,params:{textDocument,position,...params}});
      const reply=events.find(e=>e.id===id);
      assert.ok(reply);
      if(reply.error)throw Error(reply.error);
      return reply.result;
    }
    const before=documentRevisions.get(doc);
    try {
      windowEvent=e=>events.push(e);
      liveEditors={visible:[{document:doc,selection:{active:new v.Position(0,0)},setDecorations(){}}]};
      documentRevisions.set(doc,revision);
      const completion=register('CompletionItem',{
        provideCompletionItems(d){assert.equal(d,doc);return [new v.CompletionItem('example')]},
        resolveCompletionItem(item){item.detail='resolved';return item}
      });
      register('CompletionItem',{},'never-match');
      const list=await query(completion,'textDocument/completion');
      assert.equal(list.items[0].label,'example');
      assert.equal((await query(completion,'completionItem/resolve',list.items[0])).detail,'resolved');
      let runs=0;
      regs.push(v.commands.registerCommand('fixture.providerRun',()=>{runs++}));
      const command={title:'Run',command:'fixture.providerRun'};
      const lens=register('CodeLens',{provideCodeLenses:()=>[new v.CodeLens(new v.Range(0,0,0,0),command)]});
      const generation=commandProviders.get(lens).session.lensGeneration;
      const [action]=await query(lens,'dotdir/visibleLenses',{generation,version:981,rows:[0]});
      assert.equal(action.version,981);
      await query(lens,'dotdir/executeCommand',{command:'dotdir.runLens',lens:action});
      const actions=register('CodeActions',{provideCodeActions:()=>[{title:'Fix',command}]});
      const [fix]=await query(actions,'textDocument/codeAction',{range});
      await query(actions,'dotdir/performCodeAction',{action:fix.data});
      assert.equal(runs,2);
      const links=register('DocumentLink',{provideDocumentLinks:()=>[new v.DocumentLink(new v.Range(0,0,0,1),v.Uri.file('/linked'))]});
      await new Promise(resolve=>setTimeout(resolve,200));
      const [link]=await query(links,'textDocument/definition');
      assert.equal(link.targetUri,v.Uri.file('/linked').toString());
      const rows=events.filter(e=>e.kind==='editorRegistrations').at(-1).docs;
      assert.deepEqual(rows.map(r=>r.handle),[completion,lens,actions,links]);
      for(const name of ['CompletionItem','CodeLens','CodeActions','DocumentLink'])verified.add('languages.register'+name+'Provider');
      let cancelled=false;
      const slow=register('CompletionItem',{provideCompletionItems(d,p,token){
        return new Promise(resolve=>token.onCancellationRequested(()=>{cancelled=true;resolve([])}));
      }});
      const waiting=receiveWindow({kind:'editorRequest',id:'cancel',handle:slow,uri,revision,
        method:'textDocument/completion',params:{textDocument,position}});
      await new Promise(resolve=>setImmediate(resolve));
      await receiveWindow({kind:'editorRequest',id:'cancel',cancel:true});
      await waiting;
      assert.ok(cancelled);
      assert.ok(!events.some(e=>e.id==='cancel'));
      documentRevisions.set(doc,'42:2');
      await assert.rejects(query(completion,'textDocument/completion'),/expired/);
    } finally {
      for(const reg of regs)reg.dispose();
      documentRevisions.set(doc,before);
      liveEditors=previous;
      windowEvent=original;
    }
    assert.equal(commandProviders.size,0);
    assert.deepEqual(events.filter(e=>e.kind==='editorRegistrations').at(-1).docs,[]);
  }
  const lifecycle = [];
  const close = v.workspace.onDidCloseTextDocument((d) => lifecycle.push('close ' + d.languageId));
  const open = v.workspace.onDidOpenTextDocument((d) => lifecycle.push('open ' + d.languageId));
  await assert.rejects(v.languages.setTextDocumentLanguage(doc, 'invalid'));
  const switched = await v.languages.setTextDocumentLanguage(doc, 'typescript');
  await v.languages.setTextDocumentLanguage(switched, 'typescript');
  assert.equal(switched.getText(), snapshot.text);
  assert.equal(switched.isDirty, true);
  assert.deepEqual(lifecycle, ['close plaintext', 'open typescript']);
  close.dispose();
  open.dispose();
  windowRequest = savedRequest;
  const literal = new v.SnippetString('hello');
  const insertion = v.SnippetTextEdit.insert(new v.Position(0,0), literal);
  assert.equal(insertion.snippet,literal);
  assert.deepEqual(insertion.range.start,insertion.range.end);
  verified.add('SnippetString');
  verified.add('SnippetTextEdit');
  verified.add('languages.getLanguages');
  verified.add('languages.setTextDocumentLanguage');
  const states = [],
    themes = [];
  const focusListener = v.window.onDidChangeWindowState((s) => states.push(s));
  const themeListener = v.window.onDidChangeActiveColorTheme((t) => themes.push(t.kind));
  function update(focused, active, themeKind, theme) {
    receiveWindow({ kind: 'windowState', focused, active, themeKind, theme });
    assert.deepEqual(v.window.state, { focused, active });
    assert.equal(v.window.activeColorTheme.kind, themeKind);
  }
  update(true, true, v.ColorThemeKind.Light, 'light');
  update(true, true, 1, 'light');
  update(true, false, 2, 'dark');
  update(false, false, 2, 'other dark');
  focusListener.dispose();
  themeListener.dispose();
  update(true, true, 4, 'hc-light');
  assert.deepEqual(states, [
    { focused: true, active: true },
    { focused: true, active: false },
    { focused: false, active: false },
  ]);
  assert.deepEqual(themes, [1, 2, 2]);
  for (const key of [
    'ColorThemeKind',
    'window.state',
    'window.activeColorTheme',
    'window.onDidChangeWindowState',
    'window.onDidChangeActiveColorTheme',
  ])
    verified.add(key);
  const originalWindowEvent = windowEvent;
  const messages = [];
  windowEvent = (event) => messages.push(event);
  const changes = new v.EventEmitter();
  const a = join(root, 'a', 'same.ts'),
    b = join(root, 'b', 'same.ts');
  const calls = [];
  let resolveLate, token;
  const first = v.window.registerFileDecorationProvider({
    onDidChangeFileDecorations: changes.event,
    provideFileDecoration(uri, cancellation) {
      calls.push(uri.fsPath);
      if (uri.fsPath === b) {
        token = cancellation;
        return new Promise((resolve) => {
          resolveLate = resolve;
        });
      }
      return Object.assign(
        new v.FileDecoration('A', 'First', new v.ThemeColor('errorForeground')),
        { propagate: true },
      );
    },
  });
  const second = v.window.registerFileDecorationProvider({
    provideFileDecoration: () => new v.FileDecoration('B'),
  });
  const flush = () => new Promise((resolve) => setImmediate(resolve));
  const show = (index, paths) =>
    receiveWindow({ ...messages[index], kind: 'fileDecorationPaths', paths });
  show(0, [a, b]);
  show(1, [a]);
  await flush();
  assert.deepEqual(calls, [a, b]);
  assert.equal(messages[2].items[0].color, 'errorForeground');
  assert.equal(messages[2].items[0].propagate, true);
  assert.equal(messages[3].items[0].badge, 'B');
  show(0, [a]);
  assert.ok(token.isCancellationRequested);
  resolveLate(new v.FileDecoration('stale'));
  changes.fire([v.Uri.file(b)]);
  assert.equal(calls.length, 2);
  changes.fire(v.Uri.file(a));
  changes.fire(undefined);
  assert.deepEqual(calls, [a, b, a, a]);
  await flush();
  assert.deepEqual(
    messages.at(-1).items.map((i) => i.path),
    [a],
  );
  first.dispose();
  second.dispose();
  changes.fire(undefined);
  assert.equal(calls.length, 4);
  assert.equal(messages.at(-1).action, 'remove');
  windowEvent = originalWindowEvent;
  verified.add('FileDecoration');
  verified.add('window.registerFileDecorationProvider');
  if (languageSession) {
    const event = new v.EventEmitter();
    const key = 'languages.registerDocumentRangeSemanticTokensProvider';
    const registration = v.languages.registerDocumentRangeSemanticTokensProvider(
      'typescript',
      { onDidChangeSemanticTokens: event.event },
      { tokenTypes: [], tokenModifiers: [] },
    );
    const generation = languageSession.semanticGeneration;
    event.fire();
    assert.equal(languageSession.semanticGeneration, generation + 1);
    registration.dispose();
    const disposed = languageSession.semanticGeneration;
    event.fire();
    assert.equal(languageSession.semanticGeneration, disposed);
    verified.add(key);
  }
  {
    const a = fs.realpathSync(root),
      b = fs.realpathSync(dirname(a));
    const initial = { uri: v.Uri.file(a), name: basename(a), index: 0 };
    if (languageSession) {
      languageSession.folders = [initial];
      languageSession.request = { isTrusted: false };
    } else {
      workspaceDirectory = a;
      commandConfiguration.isTrusted = false;
    }
    const events = [];
    const listeners = [];
    v.workspace.onDidChangeWorkspaceFolders(
      ({ added, removed }) => events.push([v.workspace.name, added.length, removed.length]),
      null,
      listeners,
    );
    v.workspace.onDidGrantWorkspaceTrust(() => events.push(v.workspace.isTrusted), null, listeners);
    windowRequest = async (e) => ({ ...e, kind: 'folders', grants: [b] });
    assert.equal(v.workspace.workspaceFile, undefined);
    assert.equal(v.workspace.rootPath, a);
    assert.equal(v.workspace.name, initial.name);
    assert.equal(v.workspace.updateWorkspaceFolders(1, 0, initial), false);
    assert.equal(v.workspace.updateWorkspaceFolders(1, 0, { uri: v.Uri.file(b) }), true);
    assert.equal(v.workspace.updateWorkspaceFolders(0, 1), false);
    await Promise.resolve();
    assert.equal(v.workspace.getWorkspaceFolder(v.Uri.file(join(a, 'file'))).index, 0);
    assert.equal(v.workspace.workspaceFolders[1].index, 1);
    receiveWindow({ kind: 'grantTrust', root: b });
    assert.equal(v.workspace.isTrusted, false);
    assert.equal(v.workspace.isAgentManaged, false);
    receiveWindow({ kind: 'grantTrust', root: a });
    receiveWindow({ kind: 'grantTrust', root: a });
    assert.equal(v.workspace.isTrusted, true);
    assert.equal(v.workspace.isAgentManaged, false);
    verified.add('workspace.isTrusted');
    assert.equal(v.workspace.asRelativePath(v.Uri.file(join(a,'file')),false),'file');
    verified.add('workspace.asRelativePath');
    const pickFolder=showQuickPick;
    try{showQuickPick=async rows=>rows[1];assert.equal((await v.window.showWorkspaceFolderPick()).uri.fsPath,b);}
    finally{showQuickPick=pickFolder;}
    verified.add('window.showWorkspaceFolderPick');
    verified.add('workspace.isAgentManaged');
    assert.equal(v.workspace.updateWorkspaceFolders(1, 1), true);
    await Promise.resolve();
    for (const listener of listeners) listener.dispose();
    receiveWindow({ kind: 'folders', root: a, folders: [], grants: [] });
    assert.equal(v.workspace.workspaceFolders, undefined);
    assert.deepEqual(events, [['Untitled (Workspace)', 1, 0], true, [initial.name, 0, 1]]);
    evidence('trust', events.filter(x=>typeof x==='boolean'));
    windowRequest = savedRequest;
    for (const name of [
      'name',
      'workspaceFile',
      'workspaceFolders',
      'rootPath',
      'getWorkspaceFolder',
      'updateWorkspaceFolders',
      'onDidChangeWorkspaceFolders',
      'onDidGrantWorkspaceTrust',
    ])
      verified.add('workspace.' + name);
  }

  {
    assert.equal(v.TextEditorCursorStyle.BlockOutline,5);
    assert.equal(v.TextEditorLineNumbersStyle.On,1);
    assert.equal(v.TextEditorRevealType.AtTop,3);
    const calls=[];
    windowRequest=async request=>calls.push(request);
    const point={line:0,character:0};
    const editor=managedEditor(doc,{anchor:point,active:point,column:1,options:{tabSize:2}});
    assert.equal(editor.options.tabSize,2);
    editor.options.tabSize=4;
    editor.revealRange(new v.Range(2,0,2,0),v.TextEditorRevealType.AtTop);
    assert.deepEqual(calls.map(c=>c.action),['options','reveal']);
    assert.equal(calls[0].values.tabSize,4);
    assert.equal(calls[1].alignment,3);
    let count=0;
    const listener=v.window.onDidChangeTextEditorOptions(()=>count++);
    editorEvents.options.fire({textEditor:editor,options:editor.options});
    listener.dispose();
    assert.equal(count,1);
    windowRequest=savedRequest;
  }
  verified.add('TextEditorCursorStyle');
  verified.add('TextEditorLineNumbersStyle');
  verified.add('TextEditorRevealType');
  verified.add('window.onDidChangeTextEditorOptions');
  {
    const item=new v.InlineCompletionItem(new v.SnippetString('hello'),new v.Range(0,0,0,0));
    const list=new v.InlineCompletionList([item]);
    assert.equal(list.items[0],item);
    assert.equal(v.InlineCompletionTriggerKind.Automatic,1);
    if(languageSession){
      const s=languageSession,send=s.send,uri=doc.uri.toString();
      s.send=()=>{};
      s.documents.set(uri,doc);
      const registration=v.languages.registerInlineCompletionItemProvider(doc.languageId,{
        provideInlineCompletionItems(d,p,c){assert.equal(c.triggerKind,v.InlineCompletionTriggerKind.Invoke);return list}
      });
      const request=token=>s.handle('textDocument/inlineCompletion',{textDocument:{uri},position:{line:0,character:0},context:{triggerKind:1}},token);
      assert.equal((await request({}))[0].insertTextFormat,2);
      assert.deepEqual(await request({isCancellationRequested:true}),[]);
      registration.dispose();
      assert.deepEqual(await request({}),[]);
      s.documents.delete(uri);
      s.send=send;
      verified.add('languages.registerInlineCompletionItemProvider');
    }
  }
  verified.add('InlineCompletionItem');
  verified.add('InlineCompletionList');
  verified.add('InlineCompletionTriggerKind');
  {
    if(languageSession){
      const s=languageSession,send=s.send,uri=doc.uri.toString();
      s.send=()=>{};
      s.documents.set(uri,doc);
      const range=new v.Range(0,0,0,1),targetUri=v.Uri.parse('generated:/types');
      const other=v.languages.registerDeclarationProvider('unmatched',{provideDeclaration(){throw Error('wrong selector')}});
      const reg=v.languages.registerDeclarationProvider(doc.languageId,{async provideDeclaration(d,p,t){
        assert.equal(d,doc);
        await Promise.resolve();
        return [new v.Location(d.uri,range),{targetUri,targetRange:range,targetSelectionRange:range}];
      }});
      const request=token=>s.handle('textDocument/declaration',{textDocument:{uri},position:range.start},token);
      assert.deepEqual((await request({})).map(x=>x.uri),[uri,targetUri.toString()]);
      const token={},pending=request(token);
      token.isCancellationRequested=true;
      assert.deepEqual(await pending,[]);
      reg.dispose();other.dispose();
      assert.deepEqual(await request({}),[]);
      s.documents.delete(uri);s.send=send;
      verified.add('languages.registerDeclarationProvider');
    }
  }
  {
    const color=new v.Color(1,0,0,1),range=new v.Range(0,0,0,1);
    const info=new v.ColorInformation(range,color),format=new v.ColorPresentation('red');
    assert.equal(info.color.red,1);
    assert.equal(format.label,'red');
    if(languageSession){
      const s=languageSession,send=s.send,pick=showQuickPick;
      s.send=()=>{};
      const edits=[],editor={document:doc,selection:{active:range.start},edit:fn=>fn({replace:(r,t)=>edits.push(t)})};
      format.additionalTextEdits=[{range,newText:'extra'}];
      const reg=v.languages.registerColorProvider(doc.languageId,{
        provideDocumentColors:()=>[info],provideColorPresentations:()=>[format]
      });
      try{
        showQuickPick=async items=>items[0];
        await chooseColor(editor,{});
        assert.deepEqual(edits,['red','extra']);
        await chooseColor(editor,{isCancellationRequested:true});
        showQuickPick=async items=>{reg.dispose();return items[0]};
        await chooseColor(editor,{});
        assert.equal(edits.length,2);
        verified.add('languages.registerColorProvider');
      }finally{showQuickPick=pick;s.send=send}
    }
  }
  verified.add('Color');
  verified.add('ColorInformation');
  verified.add('ColorPresentation');
  {
    const make = line => new v.CodeLens(new v.Range(line,0,line,0));
    assert.equal(make(0).isResolved,false);
    verified.add('CodeLens');
    if (languageSession) {
      const s=languageSession, send=s.send, uri=doc.uri.toString(), change=new v.EventEmitter();
      s.send=()=>{}; s.documents.set(uri,doc);
      let calls=0, received;
      const resolved=[], opaque={}; opaque.self=opaque;
      const command=v.commands.registerCommand('fixture.clickLens',(...args)=>{received=args});
      const reg=v.languages.registerCodeLensProvider(doc.languageId,{
        onDidChangeCodeLenses:change.event,
        provideCodeLenses(){calls++;return [make(2),make(300)]},
        resolveCodeLens(lens){
          resolved.push(lens.range.start.line);
          lens.command={title:'Inspect',command:'fixture.clickLens',arguments:[opaque,42]};
          assert(lens.isResolved);
          return lens;
        }
      });
      const request=(start,token={})=>s.handle('dotdir/visibleLenses',{
        textDocument:{uri},version:doc.version,generation:s.lensGeneration,rows:[start,start+2,start+5]
      },token);
      const [first]=await request(0);
      assert.equal(first.title,'Inspect');
      assert.deepEqual(resolved,[2]);
      await s.runLens(doc,JSON.parse(JSON.stringify(first)));
      assert.equal(received[0],opaque); assert.equal(received[1],42);
      await request(295);await request(0);
      assert.deepEqual(resolved,[2,300]);assert.equal(calls,1);
      change.fire();
      await assert.rejects(s.runLens(doc,first));
      const [fresh]=await request(0);assert.equal(calls,2);
      reg.dispose();
      await assert.rejects(s.runLens(doc,fresh));
      assert.deepEqual(await request(0),[]);
      command.dispose();change.dispose();s.documents.delete(uri);s.send=send;
      verified.add('languages.registerCodeLensProvider');
    }
  }
  {
    const edit=new v.SemanticTokensEdit(3,1,Uint32Array.of(1));
    const delta=new v.SemanticTokensEdits([edit,new v.SemanticTokensEdit(8,1,[1])],'second');
    assert.equal(delta.edits[0].start,3);
    if(languageSession){
      const s=languageSession,send=s.send,uri=doc.uri.toString(),event=new v.EventEmitter();
      s.send=()=>{};s.documents.set(uri,doc);
      let full=0,reply=delta;
      const legend={tokenTypes:['class','function'],tokenModifiers:[]};
      const base=[0,0,1,0,0,0,2,1,0,0],expected=[0,0,1,1,0,0,2,1,1,0];
      const register=()=>v.languages.registerDocumentSemanticTokensProvider(doc.languageId,{
        onDidChangeSemanticTokens:event.event,
        provideDocumentSemanticTokens(){full++;return new v.SemanticTokens(base,'first')},
        provideDocumentSemanticTokensEdits(d,id){assert(['first','second'].includes(id));return reply}
      },legend);
      let reg=register();
      const request=(token={})=>s.handle('dotdir/semanticTokens',{textDocument:{uri},version:doc.version,generation:s.semanticGeneration},token);
      assert.deepEqual((await request()).data,base);
      assert.deepEqual((await request()).data,expected);
      assert.equal(full,1);
      reply={edits:[{start:99,deleteCount:0}]};
      assert.deepEqual((await request()).data,base);
      assert.equal(full,2);
      const token={},cancelled=request(token);token.isCancellationRequested=true;
      assert.equal(await cancelled,null);
      const stale=request();event.fire();
      assert.equal(await stale,null);
      await request();assert.equal(full,3);
      reg.dispose();reg=register();await request();assert.equal(full,4);
      reg.dispose();s.documents.delete(uri);s.send=send;
    }
  }
  verified.add('SemanticTokensEdit');
  verified.add('SemanticTokensEdits');
  {
    const changes=[],listen=v.extensions.onDidChange(()=>{
      const item=v.extensions.getExtension('Test.Second');
      assert.equal(v.extensions.all.find(x=>x.id==='test.second'),item);
      changes.push(item?.packageJSON.version);
    });
    const entry={id:'test.second',root,packageJSON:{version:'1'}};
    for(const entries of [[],[entry],[entry],[],[entry],[]])receiveWindow({kind:'registry',entries});
    assert.deepEqual(changes,['1',undefined,'1',undefined]);
    listen.dispose();

    // A language host can receive its registry before installing the local package.
    const late={...entry,root:join(root,'late')};
    receiveWindow({kind:'registry',entries:[late]});
    installPackages([{extension:late.id,root:late.root,localization:{packageJson:late.packageJSON}}]);
    const local=extensions.get(late.id);
    try {
      assert.equal(v.extensions.getExtension('Test.Second'),local.metadata);
      assert.ok(v.extensions.all.includes(local.metadata));
      for(const replacement of [entry,{...late,packageJSON:{version:'2'}}]){
        receiveWindow({kind:'registry',entries:[replacement]});
        assert.notEqual(v.extensions.getExtension(late.id),local.metadata);
      }
      receiveWindow({kind:'registry',entries:[]});
      assert.equal(v.extensions.getExtension(late.id),undefined);
    } finally {
      apiModules.delete(local.apiUrl);
      extensions.delete(late.id);
      registry=registryKey=undefined;
    }
  }
  verified.add('extensions.all');
  verified.add('extensions.getExtension');
  verified.add('extensions.onDidChange');
  {
    const old=windowEvent,events=[];
    windowEvent=e=>events.push(e);
    try{
      const panel=v.window.createWebviewPanel('audit','Icons',1);
      const light=v.Uri.file(join(root,'light.svg')),dark=v.Uri.file(join(root,'dark.svg'));
      panel.iconPath={light,dark};
      panel.reveal();
      assert.equal(events[0].icon.dark,dark.fsPath);
      assert.equal(events[0].icon.light,light.fsPath);
      panel.iconPath=light;
      assert.equal(events.at(-1).value.dark,light.fsPath);
      panel.iconPath=new v.ThemeIcon('star');
      assert.equal(events.at(-1).value.name,'star');
      panel.iconPath=undefined;
      assert.equal(events.at(-1).value,undefined);
      panel.dispose();
      panel.iconPath=light;
      assert.equal(events.at(-1).action,'dispose');
      assert.equal(events.filter(e=>e.action==='open').length,1);
    }finally{windowEvent=old}
  }
  verified.add('window.createWebviewPanel');
  {
    assert.equal(v.env.isAppPortable,false);
    assert.equal(v.env.remoteName,undefined);
    assert(v.env.appRoot && v.env.sessionId && v.env.machineId);
    assert.equal(typeof v.env.isNewAppInstall,'boolean');
    const changes=[],a=v.env.onDidChangeShell(()=>changes.push(v.env.shell)),b=v.env.onDidChangeLogLevel(n=>changes.push(n));
    for(let i=0;i<2;i++)receiveWindow({kind:'environment',values:{'dotdir.shell':'example-shell','dotdir.extensionLogLevel':'error'}});
    assert.deepEqual(changes,['example-shell',v.LogLevel.Error]);
    assert.equal(v.env.logLevel,v.LogLevel.Error);
    a.dispose();b.dispose();updateEnvironment();
  }
  verified.add('env.isAppPortable');
  verified.add('env.remoteName');
  verified.add('env.appRoot');
  verified.add('env.sessionId');
  verified.add('env.machineId');
  verified.add('env.isNewAppInstall');
  verified.add('env.shell');
  verified.add('env.logLevel');
  verified.add('env.onDidChangeShell');
  verified.add('env.onDidChangeLogLevel');
  {
    const saved=windowRequest;
    try{
      const uri=v.Uri.file(join(root,'encoded.txt'));
      windowRequest=async e=>{
        assert.equal(e.action,'transcode');
        assert.equal(e.uri,uri.toString());
        return e.content;
      };
      assert.deepEqual([...await v.workspace.encode('w6k=',{uri})],[195,169]);
      assert.equal(await v.workspace.decode(Uint8Array.of(195,169),{uri}),'w6k=');
    }finally{windowRequest=saved}
  }
  verified.add('workspace.encode');
  verified.add('workspace.decode');
  {
    const saved=windowRequest, seen=[];
    const registration=commandLog.run('audit.fixture',()=>v.window.registerUriHandler({handleUri:u=>seen.push(u.toString())}));
    try {
      windowRequest=async e=>{assert.equal(e.extension,'audit.fixture');return '42.token'};
      const raw='dotdir://audit.fixture/a%2Fb?x=a%26b#frag';
      const link=await v.env.asExternalUri(v.Uri.parse(raw));
      assert.equal(link.toString(),raw.replace('#','&_dotdirRoute=42.token#'));
      assert.equal(await deliverCallback('unknown.owner',raw),false);
      await receiveWindow({kind:'uriCallback',extension:'audit.fixture',uri:raw});
      registration.dispose();
      assert.equal(await deliverCallback('audit.fixture',raw),false);
      assert.deepEqual(seen,[raw]);
    } finally {registration.dispose();windowRequest=saved}
  }
  verified.add('env.asExternalUri');
  verified.add('window.registerUriHandler');
  {
    const saved=windowEvent,events=[],panels=[];
    windowEvent=e=>events.push(e);
    const registration=commandLog.run('audit.fixture',()=>v.window.registerWebviewPanelSerializer('review',{
      async deserializeWebviewPanel(panel,state){
        panels.push(panel);
        if(state.fail)throw Error('fixture');
        panel.webview.html=state.text;
      }
    }));
    try{
      const restore=(restore,state)=>restorePanel({extension:'audit.fixture',viewType:'review',title:restore,column:2,restore,state},async()=>{});
      await restore('left',{text:'a'});
      await restore('right',{text:'b'});
      assert.deepEqual(events.filter(e=>e.action==='open').map(e=>[e.restore,e.config.savedState.text,e.column]),[['left','a',2],['right','b',2]]);
      await restore('broken',{fail:true});
      registration.dispose();
      await restore('missing',{});
      assert.deepEqual(events.filter(e=>e.action==='restoreFailed').map(e=>e.host),['broken','missing']);
    }finally{registration.dispose();for(const p of panels)p.dispose();windowEvent=saved}
  }
  verified.add('window.registerWebviewPanelSerializer');
  {
    const saved=windowEvent,execute=executeLocalCommand,events=[],calls=[];
    windowEvent=e=>events.push(e);
    executeLocalCommand=async(id,[arg])=>calls.push([commandLog.getStore(),id,arg]);
    const ctrl=commandLog.run('audit.fixture',()=>v.comments.createCommentController('review','Review'));
    try{
      const make=name=>ctrl.createCommentThread(v.Uri.file(join(root,name)),new v.Range(0,0,0,3),[{author:{name},body:new v.MarkdownString('**review**')}]);
      const a=make('a'),b=make('b');
      await Promise.resolve();
      const [left,right]=events;
      assert.notEqual(left.value.uri,right.value.uri);
      assert.equal(left.value.comments[0].markdown,true);
      await receiveWindow({kind:'review',handle:left.handle,command:'reply',text:'OK'});
      await receiveWindow({kind:'review',handle:right.handle,command:'resolve'});
      assert.equal(calls[0][0],'audit.fixture');assert.equal(calls[0][2].thread,a);assert.equal(calls[1][2],b);
      b.state=1;await Promise.resolve();assert.equal(events.at(-1).value.resolved,true);
      b.state=0;await Promise.resolve();assert.equal(events.at(-1).value.resolved,false);
      b.dispose();await reviewAction({handle:right.handle,command:'resolve'});assert.equal(calls.length,2);
    }finally{ctrl.dispose();windowEvent=saved;executeLocalCommand=execute}
  }
  verified.add('comments.createCommentController');
  {
    const prior=liveEditors,register=api.commands.registerCommand;
    try{
      api.commands.registerCommand=(_,fn)=>fn;
      const owner={};
      const invoke=v.commands.registerDiffInformationCommand('audit.diff',function(rows,x){assert.equal(this,owner);return [rows,x]},owner);
      liveEditors={};
      assert.equal(await invoke(),undefined);
      const info={changes:[],isStale:false};
      liveEditors.active={document:{},diffInformation:[info]};
      assert.deepEqual(await invoke('unchanged'),[[],'unchanged']);
      const range=(startLineNumber,endLineNumberExclusive)=>({startLineNumber,endLineNumberExclusive});
      info.changes=[{original:range(1,1),modified:range(1,3)},{original:range(4,5),modified:range(6,6)}];
      assert.deepEqual((await invoke())[0].map(r=>Object.values(r)),[[0,0,1,2],[4,4,5,0]]);
      info.isStale=true;const pending=invoke();liveEditors={};editorEvents.active.fire(undefined);assert.equal(await pending,undefined);
    }finally{liveEditors=prior;api.commands.registerCommand=register}
  }
  {
    const old=windowEvent,prior=liveEditors,events=[],regs=[];
    windowEvent=e=>events.push(e);
    liveEditors={visible:[{document:switched}]};
    const kind=v.DocumentDropOrPasteEditKind.Text.append('test');
    assert.ok(kind.intersects(v.DocumentDropOrPasteEditKind.Text));
    assert.equal(v.DocumentPasteTriggerKind.Automatic,0);
    const point={line:0,character:0},base={uri:switched.uri.toString(),text:'hello',ranges:[{start:point,end:point}]};
    let cancelled=false,additional;
    try{
      for(const title of ['One','Two'])regs.push(commandLog.run('audit.fixture',()=>v.languages.registerDocumentPasteEditProvider('*',{
        prepareDocumentPaste(d,r,data){assert.ok(data instanceof v.DataTransfer);data.set('X/Test',new v.DataTransferItem('prepared'))},
        async provideDocumentPasteEdits(d,r,data,c,token){
          token.onCancellationRequested(()=>cancelled=true);
          return new v.DocumentPasteEdit(await data.get('x/test').asString(),title,kind);
        },
        resolveDocumentPasteEdit(edit){additional=edit.additionalEdit=new v.WorkspaceEdit();edit.additionalEdit.insert(switched.uri,new v.Position(0,2),'extra');return edit}
      },{pasteMimeTypes:['x/*']})));
      await receiveTransfer({...base,id:'plain',mode:'paste'});assert.equal(events.at(-1).offers.length,0);
      await receiveTransfer({...base,id:'copy',mode:'copy'});
      await receiveTransfer({...base,id:'plain',mode:'cancel'});
      await receiveTransfer({...base,id:'plain',mode:'paste',copy:'stale'});
      assert.equal(events.at(-1).offers.length,0);
      await receiveTransfer({...base,id:'paste',mode:'paste',copy:'copy'});
      assert.equal(events.at(-1).offers.length,2);
      await receiveTransfer({id:'paste',mode:'resolve',index:1});
      assert.deepEqual(events.at(-1).files[0].edits.map(e=>e.newText),['extra','prepared']);
      assert.equal(additional.get(switched.uri).length,1);
      await receiveTransfer({id:'paste',mode:'cancel'});assert.ok(cancelled);
      regs.push(commandLog.run('audit.fixture',()=>v.languages.registerDocumentDropEditProvider('*',{
        provideDocumentDropEdits(d,p,data){const file=[...data].map(x=>x[1].asFile()).find(Boolean);return new v.DocumentDropEdit(file.name,file.name,kind)}
      },{dropMimeTypes:['files']})));
      await receiveTransfer({...base,id:'file',mode:'drop',paths:[join(root,'drop.txt')]});
      assert.equal(events.at(-1).offers[0].title,'drop.txt');
    }finally{
      for(const id of ['file','plain','paste'])await receiveTransfer({id,mode:'cancel'});
      for(const r of regs)r.dispose();liveEditors=prior;windowEvent=old;
    }
  }
  verified.add('DataTransfer');
  verified.add('DataTransferItem');
  verified.add('DocumentDropEdit');
  verified.add('DocumentDropOrPasteEditKind');
  verified.add('DocumentPasteEdit');
  verified.add('DocumentPasteTriggerKind');
  verified.add('languages.registerDocumentDropEditProvider');
  verified.add('languages.registerDocumentPasteEditProvider');
  {
    const order=[],reads=[];
    const subs=[v.window.onDidChangeTerminalState(t=>order.push(t.state.isInteractedWith)),
      v.window.onDidChangeTerminalShellIntegration(()=>order.push('ready')),
      v.window.onDidStartTerminalShellExecution(({execution})=>{
        order.push('start');reads.push((async()=>{let s='';for await(const chunk of execution.read())s+=chunk;return s})());
      }),v.window.onDidEndTerminalShellExecution(e=>order.push(e.exitCode))];
    assert.equal(v.TerminalShellExecutionCommandLineConfidence.High,2);
    const item={id:765,name:'test',cwd:'/tmp',interacted:true};
    updateTerminals({items:[{...item,events:[{line:'one'},{data:'YQ=='},{code:0},{line:'two'},{data:'Yg=='},{code:1},{line:'sleep'}]}]});
    updateTerminals({items:[]});
    assert.deepEqual(order,[true,'ready','start',0,'start',1,'start',undefined]);
    assert.deepEqual(await Promise.all(reads),['a','b','']);
    for(const sub of subs)sub.dispose();
  }
  verified.add('TerminalShellExecutionCommandLineConfidence');
  verified.add('window.onDidChangeTerminalShellIntegration');
  verified.add('window.onDidChangeTerminalState');
  verified.add('window.onDidEndTerminalShellExecution');
  verified.add('window.onDidStartTerminalShellExecution');
  {
    const saved=windowEvent,events=[],calls=[];
    windowEvent=e=>events.push(e);
    const p=v.window.registerTerminalProfileProvider('audit.test',{provideTerminalProfile(){calls.push('profile');return undefined}});
    const l=v.window.registerTerminalLinkProvider({
      provideTerminalLinks({line},token){
        if(line==='slow')return new Promise(resolve=>token.onCancellationRequested(()=>{calls.push('cancel');resolve([])}));
        return [new v.TerminalLink(2,2,'tip')];
      },handleTerminalLink(link){calls.push(link.tooltip)}
    });
    try{
      assert.equal(new v.TerminalProfile({name:'test'}).options.name,'test');
      await terminalProviderEvent({action:'profile',profile:'audit.test'});
      updateTerminals({items:[{id:766,name:'test'}]});
      const slow=terminalProviderEvent({action:'lines',id:766,lines:['slow']});
      await terminalProviderEvent({action:'lines',id:766,lines:['😀42']});await slow;
      const item=events.find(e=>e.action==='links').data.items[0];
      assert.equal(item.start,4);
      await terminalProviderEvent({action:'activate',handle:item.handle});
      l.dispose();p.dispose();
      await terminalProviderEvent({action:'activate',handle:item.handle});
      assert.deepEqual(calls,['profile','cancel','tip']);
    }finally{updateTerminals({items:[]});windowEvent=saved}
  }
  verified.add('TerminalLink');
  verified.add('TerminalProfile');
  verified.add('window.registerTerminalLinkProvider');
  verified.add('window.registerTerminalProfileProvider');
  {
    const saved=windowEvent,events=[],calls=[],subs=[];
    windowEvent=e=>events.push(e);
    const task=new v.Task({type:'probe',nested:['${pathSeparator}']},v.TaskScope.Workspace,'test','probe',new v.CustomExecution(async def=>{
      assert.equal(def.type,'probe');assert.deepEqual(def.nested,[sep]);
      const write=new v.EventEmitter(),close=new v.EventEmitter();
      return {onDidWrite:write.event,onDidClose:close.event,
        open(d){calls.push(d.columns);write.fire('hello')},
        setDimensions(d){calls.push(d.rows)},handleInput(s){calls.push(s);close.fire(7)},
        close(){calls.push('close');write.dispose();close.dispose()}};
    }));
    subs.push(v.tasks.onDidStartTask(()=>calls.push('start')),v.tasks.onDidEndTask(()=>calls.push('end')),
      v.tasks.onDidStartTaskProcess(()=>calls.push('unexpected process')));
    const open=async id=>{
      const run=await v.tasks.executeTask(task);
      const request=events.filter(e=>e.action==='create').at(-1).data.request;
      return {run,item:{id,request,name:'test',dimensions:{columns:80,rows:24}}};
    };
    try{
      const a=await open(771),b=await open(772);
      updateTerminals({items:[a.item,b.item]});
      a.run.terminate();assert.equal(events.at(-1).action,'dispose');
      updateTerminals({items:[b.item]});assert.deepEqual(v.tasks.taskExecutions,[b.run]);
      updateTerminals({items:[{...b.item,dimensions:{columns:90,rows:30},input:['x']}]});
      assert.equal(events.at(-1).data.code,7);
      updateTerminals({items:[],ended:[{...b.item,code:7}]});
      const c=await open(773);updateTerminals({items:[c.item]});updateTerminals({items:[]});
      assert.equal(v.tasks.taskExecutions.length,0);
      assert.deepEqual(calls,['start','start',80,80,'close','end',30,'x','close','end','start',80,'close','end']);
      assert.equal(events.filter(e=>e.action==='ptyWrite').length,3);
    }finally{for(const s of subs)s.dispose();windowEvent=saved}
  }
  {
    const data = { safe: 'fixture' };
    const wrapped = new v.TelemetryTrustedValue(data);
    assert.equal(wrapped.value, data);
    assert.equal(v.env.isTelemetryEnabled, false);
    const calls = [];
    const logger = v.env.createTelemetryLogger({
      sendEventData() { calls.push('event'); },
      sendErrorData() { calls.push('error'); },
      flush() { calls.push('flush'); }
    });
    const subscriptions=[];
    const listener = v.env.onDidChangeTelemetryEnabled(() => calls.push('enabled'),null,subscriptions);
    const loggerListener = logger.onDidChangeEnableStates(() => calls.push('state'),null,subscriptions);
    assert.deepEqual(subscriptions,[listener,loggerListener]);
    loggerListener.dispose();
    logger.logUsage('ignored', { wrapped });
    logger.logError(new Error('ignored'));
    logger.dispose();
    listener.dispose();
    assert.deepEqual(calls, []);
    for (const name of ['TelemetryTrustedValue','env.createTelemetryLogger','env.isTelemetryEnabled'])
      verified.add(name);
  }
  {
    const previous = sendProgress, events = [];
    try {
      sendProgress = request => events.push(request);
      const result = await v.window.withScmProgress(async progress => {
        assert.equal(commandLog.getStore(), 'audit.fixture');
        progress.report(15);
        progress.report(40);
        return 42;
      });
      assert.equal(result, 42);
      assert.deepEqual(events.map(e => e.kind), ['begin','report','report','end']);
      assert.deepEqual(events.slice(1,3).map(e => e.percent), [15,55]);
      assert.equal(events[0].notification, false);
      const failure = new Error('test failure');
      await assert.rejects(v.window.withScmProgress(async () => { throw failure; }), e => e === failure);
      assert.deepEqual(events.slice(4).map(e => e.kind), ['begin','end']);
      assert.equal(progressTasks.size, 0);
    } finally { sendProgress = previous; }
    verified.add('window.withScmProgress');
  }
  for (const scope of ['workspace', 'tasks']) {
    const filter = {type:'legacy-audit'};
    let cancelled = false;
    const sub = v[scope].registerTaskProvider(filter.type, {
      provideTasks(token) {
        assert.equal(commandLog.getStore(), 'audit.fixture');
        return new Promise(resolve => token.onCancellationRequested(() => {
          cancelled = true;
          resolve([{}]);
        }));
      }
    });
    const pending = v.tasks.fetchTasks(filter);
    sub.dispose();
    sub.dispose();
    assert.deepEqual(await pending, []);
    assert.equal(cancelled, true);
    assert.deepEqual(await v.tasks.fetchTasks(filter), []);
    const broken = v[scope].registerTaskProvider(filter.type, {
      provideTasks() { throw Error('discovery failed'); }
    });
    await assert.rejects(v.tasks.fetchTasks(filter), /discovery failed/);
    broken.dispose();
    verified.add(scope + '.registerTaskProvider');
  }
  {
    const saved=windowEvent, sent=[], lifecycle=[], subs=[];
    windowEvent=e=>sent.push(e);
    const settings=languageSession?.request ?? commandConfiguration;
    const trust=settings.isTrusted;
    settings.isTrusted=true;
    try {
      const tasks=v.tasks;
      const task=new v.Task({type:'audit'},v.TaskScope.Workspace,'build','audit',
        new v.ProcessExecution('audit-tool',['two words'],{env:{VALUE:'ok'}}),'matcher');
      const provider=tasks.registerTaskProvider('audit',{provideTasks:()=>[task]});
      subs.push(provider,tasks.onDidStartTask(e=>lifecycle.push(['start',e.execution])),
        tasks.onDidStartTaskProcess(e=>lifecycle.push(['process',e.processId])),
        tasks.onDidEndTaskProcess(e=>lifecycle.push(['exit',e.exitCode])),
        tasks.onDidEndTask(e=>lifecycle.push(['end',e.execution])));
      const [found]=await tasks.fetchTasks({type:'audit'});
      assert.equal(found,task);
      assert.deepEqual(found.problemMatchers,['matcher']);
      const requestTask=windowRequest;
      try {
        windowRequest=async msg=>{
          assert.equal(msg.action,'pickTask');
          assert.deepEqual(msg.tasks.map(t=>[t.id,t.label,t.description]),[['0','build','audit']]);
          return null;
        };
        await pickTask('audit');
        assert.equal(tasks.taskExecutions.length,0);
        windowRequest=async msg=>msg.tasks[0].id;
        await pickTask('audit');
      } finally {windowRequest=requestTask;}
      const [execution]=tasks.taskExecutions;
      assert.equal(execution.task,found);
      assert.deepEqual(tasks.taskExecutions,[execution]);
      const {request,shell,args,env}=sent.find(e=>e.action==='create').data;
      assert.equal(shell,'audit-tool');
      assert.deepEqual(args,['two words']);
      assert.deepEqual(env,{VALUE:'ok'});
      updateTerminals({items:[],ended:[{request,id:876,pid:654,code:4}]});
      assert.deepEqual(lifecycle,[['start',execution],['process',654],['exit',4],['end',execution]]);
      assert.equal(tasks.taskExecutions.length,0);
      provider.dispose();
      await assert.rejects(tasks.executeTask(found),/disposed/);
      const shellTask=new v.Task({type:'probe'},'shell','fixture',new v.ShellExecution('echo test'));
      const shellRun=await tasks.executeTask(shellTask);
      const create=sent.filter(e=>e.action==='create').at(-1).data;
      assert.equal(create.args.at(-1),'echo test');
      updateTerminals({items:[],failed:create.request});
      assert.deepEqual(lifecycle.slice(4),[['start',shellRun],['end',shellRun]]);
      let finish,closed=0;
      const slow=new v.Task({type:'slow'},'slow','fixture',new v.CustomExecution(
        () => new Promise(resolve=>{finish=resolve})));
      const registration=tasks.registerTaskProvider('slow',{provideTasks:()=>[slow]});
      subs.push(registration);
      const [pending]=await tasks.fetchTasks({type:'slow'});
      const running=tasks.executeTask(pending);
      registration.dispose();
      finish({open(){},close(){closed++}});
      await assert.rejects(running,/disposed/);
      assert.equal(closed,1);
      settings.isTrusted=false;
      await assert.rejects(tasks.executeTask(shellTask),/trusted/);
      assert.equal(sent.filter(e=>e.action==='create').length,2);
      assert.deepEqual(tasks.taskExecutions,[]);
      for(const path of ['Task','ProcessExecution','ShellExecution','tasks','tasks.fetchTasks','tasks.executeTask',
            'tasks.taskExecutions','tasks.onDidStartTask','tasks.onDidEndTask','tasks.onDidStartTaskProcess',
            'tasks.onDidEndTaskProcess'])verified.add(path);
    } finally {for(const sub of subs)sub.dispose();settings.isTrusted=trust;windowEvent=saved;}
  }
  {
    const saved = windowEvent, events = [];
    windowEvent = event => events.push(event);
    try {
      const opened=[], closed=[], active=[];
      const listeners=[v.window.onDidOpenTerminal(t=>opened.push(t)),v.window.onDidCloseTerminal(t=>closed.push(t)),
        v.window.onDidChangeActiveTerminal(t=>active.push(t))];
      assert.equal(v.TerminalLocation.Panel, 1);
      assert.equal(v.TerminalLocation.Editor, 2);
      const panel = v.window.createTerminal({name:'panel',location:v.TerminalLocation.Panel});
      const editor = v.window.createTerminal({name:'editor',location:{viewColumn:2,preserveFocus:true}});
      const split = v.window.createTerminal({name:'split',location:{parentTerminal:editor}});
      const creates = events.filter(e=>e.action==='create').map(e=>e.data);
      assert.equal(creates[0].placement, undefined);
      assert.deepEqual(creates[1].placement, {location:'editor',column:2,preserveFocus:true});
      assert.equal(creates[2].parent.request, creates[1].request);
      const items=creates.map(({name,request},i)=>({id:710+i,name,request}));
      updateTerminals({items,active:710});
      assert.equal(v.window.activeTerminal, panel);
      const tab = {id:711,label:'editor',active:true,preview:false,dirty:false,terminal:true};
      updateEditors({panes:[[],[tab]],active:1});
      const input = v.window.tabGroups.activeTabGroup.activeTab.input;
      assert.ok(input instanceof v.TabInputTerminal);
      assert.equal(v.window.tabGroups.all.flatMap(g=>g.tabs).length,1);
      updateEditors({panes:[[],[{...tab,label:'renamed'}]],active:1});
      assert.equal(v.window.tabGroups.activeTabGroup.activeTab.input,input);
      editor.show(true);
      assert.equal(events.at(-1).data.preserveFocus,true);
      updateTerminals({items,active:711});
      assert.equal(v.window.activeTerminal,editor);
      editor.dispose();
      editor.dispose();
      assert.equal(events.filter(e=>e.action==='dispose').length,1);
      updateEditors({panes:[[],[]],active:0});
      updateTerminals({items:[items[0],items[2]],active:710});
      assert.ok(editor.exitStatus);
      assert.equal(panel.exitStatus,undefined);
      assert.equal(split.exitStatus,undefined);
      assert.throws(()=>v.window.createTerminal({location:{parentTerminal:editor}}));
      updateTerminals({items:[]});
      assert.equal(v.window.terminals.length,0);
      for(const listener of listeners)listener.dispose();
      assert.deepEqual(opened,[panel,editor,split]);
      assert.deepEqual(closed,[editor,panel,split]);
      assert.deepEqual(active,[panel,editor,panel,undefined]);
      for(const name of ['TerminalLocation','TabInputTerminal','window.createTerminal',
        'window.activeTerminal','window.terminals','window.tabGroups','window.onDidOpenTerminal',
        'window.onDidCloseTerminal','window.onDidChangeActiveTerminal'])verified.add(name);
    } finally { windowEvent=saved; }
  }
  {
    const saved=windowEvent, snapshots=[];
    const settings=languageSession?.request ?? commandConfiguration;
    const trust=settings.isTrusted;
    settings.isTrusted=true;
    windowEvent=event=>{
      if(event.action!=='publishTests')return saved(event);
      snapshots.push(event.controller);
      receiveWindow({kind:'documentResponse',id:event.id,value:false});
    };
    const controller=v.tests.createTestController('audit','Fixture tests');
    const coverageUri=v.Uri.file('/demo');
    const tick=()=>new Promise(resolve=>setImmediate(resolve));
    try{
      const group=controller.createTestItem('suite','Suite');
      const [a,b,c]=['pass','fail','skip'].map(id=>controller.createTestItem(id,id));
      group.children.replace([a,b,c]);controller.items.add(group);
      const tag=new v.TestTag('fast');a.tags=[tag];
      const profile=controller.createRunProfile('Run',v.TestRunProfileKind.Run,async request=>{
        assert.ok(request instanceof v.TestRunRequest);
        assert.equal(request.include[0],group);
        const run=controller.createTestRun(request);
        run.started(a);run.passed(a,42);
        const failure=v.TestMessage.diff('mismatch','yes','no');
        failure.stackTrace=[new v.TestMessageStackFrame('test')];
        assert.equal(failure.stackTrace[0].label,'test');
        run.failed(b,failure);run.skipped(c);run.appendOutput('fixture output');
        const coverage=v.FileCoverage.fromDetails(coverageUri,[
          new v.StatementCoverage(1,new v.Position(0,0),[new v.BranchCoverage(false)]),
          new v.DeclarationCoverage('demo',1,new v.Position(0,0))]);
        assert.ok(coverage.statementCoverage instanceof v.TestCoverageCount);
        assert.equal(coverage.statementCoverage.covered,1);
        assert.equal(coverage.branchCoverage.covered,0);
        assert.equal(coverage.declarationCoverage.total,1);
        run.addCoverage(coverage);run.end();
      });
      let cancelled=false;
      controller.createRunProfile('Slow',1,(request,token)=>{
        const run=controller.createTestRun(request);
        run.started(a);
        return new Promise(resolve=>token.onCancellationRequested(()=>{cancelled=true;run.end();resolve();}));
      });
      await tick();
      const tree=snapshots.at(-1), root=tree.items[0].id;
      assert.equal(tree.items[1].parent,root);
      assert.deepEqual(tree.items[1].tags,['fast']);
      const action={kind:'testAction',type:'testRun',controller:tree.id,profile:tree.profiles[0].id,item:root,run:11};
      await receiveWindow(action);await tick();
      assert.deepEqual(snapshots.at(-1).items.slice(1).map(i=>i.state),['passed','failed','skipped']);
      assert.match(snapshots.at(-1).output,/fixture output/);
      assert.match(snapshots.at(-1).items[2].message,/mismatch/);
      assert.deepEqual(snapshots.at(-1).coverage,[{path:coverageUri.path,covered:1,total:1}]);
      const slow=receiveWindow({...action,profile:tree.profiles[1].id,run:12});await tick();
      await receiveWindow({...action,type:'cancel',run:11});assert.equal(cancelled,false);
      await receiveWindow({...action,type:'cancel',run:12});await slow;await tick();
      assert.equal(cancelled,true);assert.equal(snapshots.at(-1).items[1].state,'cancelled');
      let watchToken;
      const watch=controller.createRunProfile('Watch',1,(request,token)=>{
        assert.ok(request.continuous);watchToken=token;
        const run=controller.createTestRun(request);run.passed(a);run.end();
      },false,undefined,true);
      await tick();
      const watchProfile=snapshots.at(-1).profiles.find(p=>p.id.startsWith('watch:'));
      await receiveWindow({...action,profile:watchProfile.id,run:13});await tick();
      assert.equal(snapshots.at(-1).running,true);
      await receiveWindow({...action,type:'cancel',run:13});await tick();
      assert.ok(watchToken.isCancellationRequested);assert.equal(snapshots.at(-1).running,false);
      watch.dispose();
      group.children.delete('skip');profile.dispose();await tick();
      assert.equal(snapshots.at(-1).items.length,3);assert.equal(snapshots.at(-1).profiles.length,1);
      controller.dispose();await tick();assert.equal(snapshots.at(-1).disposed,true);
      for(const path of ['tests','tests.createTestController','TestRunProfileKind','TestMessage','TestMessageStackFrame','TestTag','TestRunRequest','TestCoverageCount','FileCoverage','StatementCoverage','BranchCoverage','DeclarationCoverage'])verified.add(path);
    }finally{controller.dispose();await tick();windowEvent=saved;settings.isTrusted=trust;}
  }
  {
    const saved=windowEvent, snapshots=[], registrations=[], lifecycle=[], requests=[];
    const settings=languageSession?.request ?? commandConfiguration;
    const trust=settings.isTrusted;
    windowEvent=event=>{
      if(event.action!=='debugSession')return saved(event);
      snapshots.push(event.session);
      receiveWindow({kind:'documentResponse',id:event.id,value:null});
    };
    const d=v.debug;
    const debugUri=v.Uri.file('/demo.ts').toString();
    const debugDoc=documentFromSnapshot({uri:debugUri,fileName:'/demo.ts',version:1,languageId:'typescript',revision:'debug',text:'a\nb\nvalue'});
    languageSession?.documents.set(debugUri,debugDoc);
    const changedValues=new v.EventEmitter();
    let pendingToken;
    const range=new v.Range(2,0,2,5);
    registrations.push(v.languages.registerInlineValuesProvider('typescript',{
      onDidChangeInlineValues:changedValues.event,
      provideInlineValues(doc,view,ctx,token){
        assert.equal(ctx.frameId,7);assert.equal(doc.getText(range),'value');
        pendingToken=token;
        return [new v.InlineValueText(range,'current'),new v.InlineValueVariableLookup(range,'VALUE',false),new v.InlineValueEvaluatableExpression(range,'value+1')];
      }
    }));
    registrations.push(v.languages.registerEvaluatableExpressionProvider('typescript',{provideEvaluatableExpression(){return new v.EvaluatableExpression(range)}}));
    const bp=new v.SourceBreakpoint(new v.Location(v.Uri.file('/demo.ts'),new v.Position(2,0)));
    const fn=new v.FunctionBreakpoint('main');
    const config={name:'Demo',type:'fixture',request:'launch'};
    const tick=()=>new Promise(resolve=>setImmediate(resolve));
    let created=0,disposed=0,tracked=0,fail=false;
    const add=reg=>registrations.push(reg);
    try{
      for(const name of ['onDidChangeBreakpoints','onDidStartDebugSession','onDidTerminateDebugSession','onDidChangeActiveDebugSession','onDidChangeActiveStackItem','onDidReceiveDebugSessionCustomEvent'])
        add(d[name](e=>lifecycle.push([name,e])));
      assert.ok(bp instanceof v.Breakpoint);
      d.addBreakpoints([bp,fn]);assert.equal(d.breakpoints.length,2);
      add(d.registerDebugConfigurationProvider('fixture',{
        resolveDebugConfiguration(folder,c){return {...c,resolved:true}},
        resolveDebugConfigurationWithSubstitutedVariables(folder,c){return {...c,second:true}}
      }));
      add(d.registerDebugAdapterTrackerFactory('*',{createDebugAdapterTracker(){return {onWillReceiveMessage(){tracked++},onExit(){tracked++}}}}));
      add(d.registerDebugAdapterDescriptorFactory('fixture',{
        createDebugAdapterDescriptor(session){
          assert.ok(session.configuration.resolved && session.configuration.second);
          created++;
          const output=new v.EventEmitter();
          return new v.DebugAdapterInlineImplementation({
            onDidSendMessage:output.event,
            handleMessage(m){
              requests.push(m);
              if(m.type==='response')return;
              const body=m.command==='initialize'?{supportsConfigurationDoneRequest:true,supportsFunctionBreakpoints:true,supportsEvaluateForHovers:true}:
                m.command==='scopes'?{scopes:[{variablesReference:11}]}:
                m.command==='variables'?{variables:[{name:'value',value:'4'}]}:
                m.command==='evaluate'?{result:m.arguments.expression==='value'?'4':'5'}:
                m.command==='setBreakpoints'?{breakpoints:[{verified:true}]}:
                m.command==='stackTrace'?{stackFrames:[{id:7,name:'main',source:{path:'/demo.ts'},line:3}]}:{};
              output.fire({type:'response',request_seq:m.seq,success:!fail,body});
              if(m.command==='launch')output.fire({type:'event',event:'initialized'});
              if(m.command==='configurationDone'){
                output.fire({type:'request',command:'runInTerminal',seq:876,arguments:{argsCanBeInterpretedByShell:true,args:['unsafe']}});

                output.fire({type:'event',event:'stopped',body:{reason:'breakpoint',threadId:1}});
                output.fire({type:'event',event:'fixture',body:{ok:true}});
              }
            },
            dispose(){disposed++;output.dispose()}
          });
        }
      }));
      settings.isTrusted=false;
      assert.equal(await d.startDebugging(undefined,config),false);
      assert.equal(created,0);
      settings.isTrusted=true;
      assert.equal(await d.startDebugging(undefined,config),true);
      await tick();
      const session=d.activeDebugSession;
      assert.equal(session.name,'Demo');
      assert.equal(requests.find(m=>m.command==='setBreakpoints').arguments.breakpoints[0].line,3);
      assert.equal(requests.find(m=>m.command==='setFunctionBreakpoints').arguments.breakpoints[0].name,'main');
      assert.equal((await session.getDebugProtocolBreakpoint(bp)).verified,true);
      assert.ok(d.activeStackItem instanceof v.DebugStackFrame);
      assert.ok(d.activeStackItem instanceof v.DebugThread);
      assert.equal(d.activeStackItem.frameId,7);
      assert.equal(requests.find(m=>m.request_seq===876).success,false);
      assert.equal(snapshots.at(-1).frames[0].name,'main');
      assert.deepEqual(snapshots.at(-1).frames[0].values?.map(i=>i.text),['value = 4','current','VALUE = 4','value+1 = 5']);
      assert.deepEqual(snapshots.at(-1).frames[0].variables,['value = 4']);
      const first=pendingToken;changedValues.fire();await tick();
      assert.ok(first.isCancellationRequested);assert.notEqual(first,pendingToken);
      for(const path of ['InlineValueText','InlineValueVariableLookup','InlineValueEvaluatableExpression','EvaluatableExpression','languages.registerInlineValuesProvider','languages.registerEvaluatableExpressionProvider'])verified.add(path);
      assert.equal(d.asDebugSourceUri({path:'/demo.ts'}).scheme,'file');
      d.activeDebugConsole.appendLine('console line');
      assert.match(snapshots.at(-1).output,/console line/);
      await receiveWindow({kind:'debugAction',session:session.id,action:'continue'});
      assert.equal(d.activeStackItem,undefined);assert.ok(pendingToken.isCancellationRequested);
      await d.stopDebugging(session);
      assert.equal(d.activeDebugSession,undefined);
      assert.equal(snapshots.at(-1).status,'ended');
      assert.equal(disposed,1);assert.ok(tracked>=6);
      assert.equal(new Set(lifecycle.map(e=>e[0])).size,6);
      fail=true;assert.equal(await d.startDebugging(undefined,config),false);
      assert.equal(d.activeDebugSession,undefined);assert.equal(disposed,2);
      d.removeBreakpoints([bp,fn]);assert.equal(d.breakpoints.length,0);
      for(const name of ['Breakpoint','SourceBreakpoint','FunctionBreakpoint','DebugAdapterInlineImplementation','DebugStackFrame','DebugThread','debug'])verified.add(name);
      for(const name of ['activeDebugConsole','activeDebugSession','activeStackItem','addBreakpoints','asDebugSourceUri','breakpoints','registerDebugConfigurationProvider','registerDebugAdapterDescriptorFactory','registerDebugAdapterTrackerFactory','removeBreakpoints','startDebugging','stopDebugging',...lifecycle.map(e=>e[0])])verified.add('debug.'+name);
    }finally{
      languageSession?.documents.delete(debugUri);changedValues.dispose();
      await d.stopDebugging();
      d.removeBreakpoints([bp,fn]);
      for(const reg of registrations)reg.dispose();
      windowEvent=saved;settings.isTrusted=trust;
    }
  }
  {
    const saved=windowEvent, snapshots=[], registrations=[], events=[];
    const settings=languageSession?.request ?? commandConfiguration;
    const trust=settings.isTrusted, w=v.workspace, fs=w.fs, read=fs.readFile, write=fs.writeFile;
    const uri=v.Uri.file('/fixture.ddbook'), initial=Buffer.from('["old","2+2"]');
    let bytes=initial, pending=false, cancelled=false;
    const owner='fixture.render', renderer='fixture.image', web=[],messages=[];
    const definition={id:renderer,mimeTypes:['image/png'],requiresMessaging:'always',entrypoint:'./renderer.js'};
    const pkg={version:'1',contributes:{notebookRenderer:[definition]}};
    installPackages([{extension:owner,root,localization:{packageJson:pkg}}]);
    const rendererPkg=extensions.get(owner);
    const tick=()=>new Promise(resolve=>setImmediate(resolve));
    const action=(book,action,index=1)=>receiveWindow({kind:'notebookAction',action,index,version:book.version,notebook:book.uri.toString()});
    try{
      fs.readFile=async()=>Buffer.from(bytes);
      fs.writeFile=async(_,value)=>{bytes=Buffer.from(value)};
      windowEvent=event=>{
        if(event.kind==='webview'){web.push(event);return}
        if(event.action!=='notebook')return saved(event);
        snapshots.push(event.notebook);
        receiveWindow({kind:'documentResponse',id:event.id,value:null});
      };
      for(const name of ['onDidOpenNotebookDocument','onDidChangeNotebookDocument','onWillSaveNotebookDocument','onDidSaveNotebookDocument','onDidCloseNotebookDocument'])
        registrations.push(w[name](()=>events.push(name)));
      registrations.push(w.registerNotebookSerializer('ddbook',{
        deserializeNotebook(content){
          const [a,b]=JSON.parse(Buffer.from(content).toString());
          const note=new v.NotebookCellData(v.NotebookCellKind.Markup,a,'markdown');
          note.metadata={id:123};
          note.outputs=[new v.NotebookCellOutput([new v.NotebookCellOutputItem(Uint8Array.of(0,255),'image/png')])];
          const data=new v.NotebookData([note,new v.NotebookCellData(v.NotebookCellKind.Code,b,'js')]);
          data.metadata={author:'tester'};return data;
        },
        serializeNotebook(data){return Buffer.from(JSON.stringify(data))}
      }));
      registrations.push(v.notebooks.createNotebookController('calc','ddbook','Calculate',async([cell],doc,controller)=>{
        const run=controller.createNotebookCellExecution(cell);
        run.start(1);
        if(pending){run.token.onCancellationRequested(()=>{cancelled=true});return}
        await run.replaceOutput(new v.NotebookCellOutput([v.NotebookCellOutputItem.text('4')],{result:true}));
        run.end(true,2);
      }));
      settings.isTrusted=false;
      await assert.rejects(w.openNotebookDocument(uri),/trusted/);
      settings.isTrusted=true;
      assert.throws(()=>commandLog.run('another.extension',()=>api.notebooks.createRendererMessaging(renderer)),/not declared/);
      const channel=commandLog.run(owner,()=>api.notebooks.createRendererMessaging(renderer));
      registrations.push(channel.onDidReceiveMessage(event=>messages.push(event)));
      assert.equal(await channel.postMessage('before'),false);
      const update=new v.EventEmitter();
      let label='Ready',clicked=0;
      registrations.push(v.commands.registerCommand('fixture.click',()=>clicked++));
      registrations.push(v.notebooks.registerNotebookCellStatusBarItemProvider('ddbook',{
        onDidChangeCellStatusBarItems:update.event,
        provideCellStatusBarItems(cell){
          const item=new v.NotebookCellStatusBarItem(label+cell.index,v.NotebookCellStatusBarAlignment.Left);
          item.command='fixture.click';return item;
        }
      }));
      const book=await w.openNotebookDocument(uri);
      assert.equal(book.cellCount,2);assert.ok(w.notebookDocuments.includes(book));
      const transitions=[];
      for(const name of ['ActiveNotebookEditor','VisibleNotebookEditors','NotebookEditorSelection','NotebookEditorVisibleRanges']){
        registrations.push(v.window['onDidChange'+name](value=>transitions.push([name,value])));
      }
      const ed=await v.window.showNotebookDocument(book);
      const second=new v.NotebookRange(1,2);
      ed.selection=second; ed.revealRange(second);
      assert.equal(transitions.find(t=>t[0]==='ActiveNotebookEditor')[1],ed);
      assert.ok(transitions.find(t=>t[0]==='VisibleNotebookEditors')[1].includes(ed));
      assert.equal(transitions.find(t=>t[0]==='NotebookEditorSelection')[1].selections[0],second);
      assert.equal(transitions.find(t=>t[0]==='NotebookEditorVisibleRanges')[1].visibleRanges[0],second);
      for(const [name] of transitions)verified.add('window.onDidChange'+name);
      verified.add('NotebookRange');verified.add('notebooks');
      await tick();
      assert.equal(snapshots.at(-1).cells[0].status[0].text,'Ready0');
      label='Run';update.fire();await tick();
      const status=snapshots.at(-1).cells[0].status[0];
      assert.equal(status.text,'Run0');
      await action(book,'status:'+status.action,0);assert.equal(clicked,1);
      assert.ok(snapshots.at(-1).cells[0].renderable);
      await action(book,'render',0);
      const view=web.find(e=>e.action==='open');
      assert.ok(view.config.scripts);assert.deepEqual(view.config.roots,[root]);
      const send=data=>receiveWindow({kind:'webview',host:view.host,data});
      send({event:'ready'});
      assert.equal(await channel.postMessage('test',ed),true);
      assert.equal(web.at(-1).value,'test');
      // Run the actual output bootstrap with a tiny renderer and a fake DOM.
      const source=view.config.html.match(/<script [^>]+>([\s\S]*?)<\/script>/)[1];
      const target={},listeners={},AsyncFunction=(async()=>{}).constructor;
      const script=new AsyncFunction('acquireVsCodeApi','document','addEventListener','loadRenderer',source.replace('import(p.url)','loadRenderer(p.url)'));
      await script(()=>({postMessage:value=>send({event:'message',value})}),{getElementById:()=>target},
        (type,callback)=>{listeners[type]=callback},async url=>{
          assert.match(url,/renderer\.js$/);
          return {activate(context){context.onDidReceiveMessage(m=>context.postMessage(m.length+38));return {
            renderOutputItem(item,element){element.textContent=item.mime+':'+item.data()[1]}
          }}};
        });
      assert.equal(target.textContent,'image/png:255');
      listeners.message({data:web.at(-1).value});
      assert.equal(messages[0].editor,ed);assert.equal(messages[0].message,42);
      assert.equal(await channel.postMessage(0,{}),false);
      const oldOutputs=book.cellAt(0).outputs;
      book.cellAt(0).outputs=[new v.NotebookCellOutput([new v.NotebookCellOutputItem(Uint8Array.of(0,23),'image/png')])];
      await book.publish();await tick();
      const refresh=web.findLast(e=>e.value?.outputUpdate);
      await listeners.message({data:refresh.value});
      assert.equal(target.textContent,'image/png:23');
      assert.equal(messages.length,1);
      book.cellAt(0).outputs=oldOutputs;
      await book.publish();
      assert.equal(v.window.activeNotebookEditor,ed);assert.ok(v.window.visibleNotebookEditors.includes(ed));
      const edit=new v.WorkspaceEdit();
      edit.replace(book.cellAt(0).document.uri,new v.Range(0,0,0,3),'new');
      assert.ok(await w.applyEdit(edit));
      const meta=new v.WorkspaceEdit();
      meta.set(book.uri,[v.NotebookEdit.updateCellMetadata(1,{id:456})]);
      assert.ok(await w.applyEdit(meta));verified.add('workspace.applyEdit');assert.ok(book.isDirty);
      await action(book,'run');
      assert.equal(snapshots.at(-1).cells[1].output,'4');
      pending=true;await action(book,'run');
      assert.ok(snapshots.at(-1).cells[1].running);
      await action(book,'cancel');assert.ok(cancelled);assert.ok(!snapshots.at(-1).cells[1].running);
      bytes=Buffer.from('externally changed');
      assert.equal(await book.save(),false);assert.equal(bytes.toString(),'externally changed');
      bytes=initial;assert.ok(await book.save());assert.ok(!book.isDirty);
      const data=JSON.parse(bytes.toString());
      assert.equal(data.metadata.author,'tester');
      assert.equal(data.cells[0].value,'new');assert.equal(data.cells[0].metadata.id,123);
      assert.deepEqual(Object.values(data.cells[0].outputs[0].items[0].data),[0,255]);
      assert.equal(data.cells[1].metadata.id,456);assert.equal(data.cells[1].outputs[0].metadata.result,true);
      await action(book,'close');
      assert.equal(await channel.postMessage('after'),false);
      assert.equal(web.at(-1).action,'dispose');
      for(const path of ['NotebookCellStatusBarItem','NotebookCellStatusBarAlignment','notebooks.registerNotebookCellStatusBarItemProvider','notebooks.createRendererMessaging'])verified.add(path);
      assert.ok(book.isClosed);assert.ok(snapshots.at(-1).closed);assert.ok(!w.notebookDocuments.includes(book));
      assert.equal(events.at(-1),'onDidCloseNotebookDocument');
      for(const key of new Set(events))verified.add('workspace.'+key);
      for(const key of ['NotebookCellData','NotebookCellKind','NotebookCellOutput','NotebookCellOutputItem','NotebookData','NotebookEdit','notebooks.createNotebookController','workspace.registerNotebookSerializer','workspace.openNotebookDocument','workspace.notebookDocuments','window.activeNotebookEditor','window.visibleNotebookEditors','window.showNotebookDocument'])verified.add(key);
    }finally{
      for(const reg of registrations)reg.dispose();
      apiModules.delete(rendererPkg.apiUrl);extensions.delete(owner);
      fs.readFile=read;fs.writeFile=write;windowEvent=saved;settings.isTrusted=trust;
    }
  }
  {
    const uri=v.Uri.file('/fixture-lines.ts'), key=uri.toString();
    const doc=documentFromSnapshot({uri:key,languageId:'typescript',text:'a\r\nb\nc🔎',version:1,revision:'initial'});
    const replacement=v.TextEdit.replace(new v.Range(1,0,1,1),'x\ny');
    const edit=new v.WorkspaceEdit();
    edit.set(uri,[replacement,v.TextEdit.setEndOfLine(v.EndOfLine.CRLF)]);
    const [file]=await workspaceFiles(edit,new Map([[key,doc]]),{started:Date.now(),versions:new Map([[key,1]])});
    assert.equal(file.edits.length,1);assert.equal(file.edits[0].newText,'a\r\nx\r\ny\r\nc🔎');
    assert.equal(file.edits[0].range.end.character,3);
    const fromBuilder=collectEditorEdits(doc,b=>{
      b.insert(new v.Position(0,1),'!');
      b.setEndOfLine(v.EndOfLine.LF);
    });
    assert.equal(fromBuilder[0].text,'a!\nb\nc🔎');
    const listener=v.workspace.onWillSaveTextDocument(e=>e.waitUntil(Promise.resolve([v.TextEdit.setEndOfLine(v.EndOfLine.LF)])));
    try {
      const batches=await collectSaveEdits(doc);
      assert.equal(batches.at(-1)[0].newText,'a\nb\nc🔎');
      assert.equal(doc.getText(),'a\r\nb\nc🔎');
    } finally {listener.dispose()}
    assert.throws(()=>collectEditorEdits(doc,b=>b.setEndOfLine(42)),/Invalid line ending/);
    verified.add('TextEdit');verified.add('WorkspaceEdit');verified.add('workspace.onWillSaveTextDocument');
  }
  verified.add('CustomExecution');
  // Additional host probes
  function classify(path) {
    let owner,
      value = v;
    for (const part of path.split('.')) {
      owner = value;
      if (owner == null || (!(part in owner) && typeof owner[part] !== 'function'))
        return 'missing';
      const descriptor = Object.getOwnPropertyDescriptor(owner, part);
      if (descriptor?.get && !verified.has(path)) return 'unverified';
      value = owner[part];
    }
    if (value === inactiveEvent) return 'placeholder';
    if (verified.has(path)) return 'working (probe)';
    if (owner === v.languages && !Object.hasOwn(api.languages, path.split('.')[1]))
      return 'dynamic (unverified)';
    return 'unverified';
  }
  assert.equal(classify('workspace.__absentFixture'), 'missing');
  evidence('telemetry', classify('env.onDidChangeTelemetryEnabled'));
  v.__noopFixture = inactiveEvent;
  assert.equal(classify('__noopFixture'), 'placeholder');
  delete v.__noopFixture;
  const dir = process.env.DOTDIR_API_AUDIT_DIR;
  if (dir) {
    const names = JSON.parse(fs.readFileSync(join(dir, 'exports.json')));
    const contracts = join(dir,'contracts.json');
    if(fs.existsSync(contracts)){
      const {enums,statics,methods={},fields={}}=JSON.parse(fs.readFileSync(contracts));
      const mismatches=[];
      for(const [name,members] of Object.entries(enums)){
        const value=name.split('.').reduce((owner,key)=>owner?.[key],v);
        for(const [key,expected] of Object.entries(members))
          if(value?.[key]!==expected)mismatches.push([name,key,expected,value?.[key]]);
        if(!mismatches.some(([n])=>n===name))verified.add(name);
      }
      for(const [name,methods] of Object.entries(statics))
        for(const key of methods)if(typeof v[name]?.[key]!=='function')mismatches.push([name,key,'function']);
      for(const [name,keys] of Object.entries(fields))
        for(const key of keys)if(v[name]?.[key]===undefined)mismatches.push([name,key,'static field']);
      for(const [name,keys] of Object.entries(methods))
        for(const key of keys)if(typeof v[name]?.prototype?.[key]!=='function')mismatches.push([name,key,'method']);
      fs.writeFileSync(join(dir,process.env.AUDIT_HOST+'.mismatches.json'),JSON.stringify(mismatches));
    }
    const rows = Object.fromEntries(names.map((name) => [name, classify(name)]));
    fs.writeFileSync(join(dir, process.env.AUDIT_HOST + '.json'), JSON.stringify(rows, null, 2));
  }
}
