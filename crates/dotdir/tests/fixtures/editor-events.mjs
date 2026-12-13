const check = (await import('node:assert/strict')).default;
const w = api.window;
const counts = {};
const subscriptions = ['Selection','VisibleRanges','ViewColumn'].map(name =>
  w['onDidChangeTextEditor'+name](({textEditor}) => {
    check(w.visibleTextEditors.includes(textEditor));
    counts[name] = (counts[name] ?? 0)+1;
  }));
// vscode-languageclient checks these constructors even for directory tabs.
updateEditors({active:0,panes:[[{id:9,label:'folder'},{id:10,uri:api.Uri.file('/drawing').toString(),viewType:'fixture.draw'}],[]]});
const [folder,drawing]=w.tabGroups.all[0].tabs;
check(!(folder.input instanceof api.TabInputTextDiff));
check(!(folder.input instanceof api.TabInputCustom));
check(!(folder.input instanceof api.TabInputNotebook));
const notebook=new api.TabInputNotebook(drawing.input.uri,'fixture.notebook');
check.equal(notebook.uri,drawing.input.uri);
check.equal(notebook.notebookType,'fixture.notebook');
check(drawing.input instanceof api.TabInputCustom);
check.equal(drawing.input.viewType,'fixture.draw');
const diff=new api.TabInputTextDiff(drawing.input.uri,api.Uri.file('/modified'));
check.equal(diff.original,drawing.input.uri);
check.equal(diff.modified.fsPath,resolve('/modified'));
updateEditors({active:0,panes:[[],[]]});
const closed = [];
w.tabGroups.onDidChangeTabs(e => closed.push(...e.closed));
const point = character => ({line:0,character});
function item(id) {
  const uri = api.Uri.file('/test'+id+'.ts').toString();
  const selection = {anchor:point(0),active:point(2)};
  return {id,active:true,label:'test'+id,uri,selections:[selection],ranges:[{start:point(0),end:point(3)}],
    snapshot:{uri,fileName:'test'+id,version:1,revision:'1',text:'😀x',...selection}};
}
const a=item(1), b=item(2);
check.throws(() => receiveServiceFrame({kind:'editors'}), /Unsupported host service protocol/);
check.throws(() => receiveServiceFrame({protocol:2,event:{kind:'editors'}}), /Unsupported host service protocol/);
const show=(active,...panes)=>receiveServiceFrame({protocol:1,event:{kind:'editors',active,panes}});
const activeChanges=[],visibleChanges=[];
const activeSub=w.onDidChangeActiveTextEditor(e=>activeChanges.push(e));
const visibleSub=w.onDidChangeVisibleTextEditors(list=>visibleChanges.push([...list]));
show(0,[a],[b]);
const editor=w.activeTextEditor;
check.equal(activeChanges.at(-1),editor);
check.equal(visibleChanges.at(-1).length,2);
check.equal(editor.selection.active.character,2);
check.equal(w.visibleTextEditors.length,2);
check(w.tabGroups.activeTabGroup.activeTab.input instanceof api.TabInputText);
const messages=[];
const originalWindowEvent=windowEvent;
windowEvent=e=>messages.push(e);
const type=w.createTextEditorDecorationType({dark:{color:'#fff'},light:{color:'#000'}});
editor.setDecorations(type,[{range:new api.Range(0,0,0,2),hoverMessage:{value:'emoji'}}]);
w.visibleTextEditors[1].setDecorations(type,[new api.Range(0,2,0,3)]);
editor.setDecorations(type,[]);
type.dispose();
type.dispose();
editor.setDecorations(type,[]);
check.equal(messages.length,4);
check.equal(messages[0].data.ranges[0].hover,'emoji');
check.equal(messages[0].uri,a.uri);
check.equal(messages[1].uri,b.uri);
check.deepEqual(messages[2].data.ranges,[]);
check.equal(messages[3].uri,undefined);
windowEvent=originalWindowEvent;
delete a.snapshot;
delete b.snapshot;
a.selections=[{anchor:point(3),active:point(2)}];
a.ranges=[{start:point(2),end:point(3)}];
show(1,[a],[b]);
check.equal(w.activeTextEditor.viewColumn,2);
check.equal(editor.selection.anchor.character,3);
show(1,[a],[b]);
show(1,[],[a]);
check.equal(w.activeTextEditor,editor);
check.equal(editor.viewColumn,2);
check.deepEqual(counts,{Selection:3,VisibleRanges:3,ViewColumn:1});
check.equal(closed[0].label,b.label);
subscriptions.forEach(s=>s.dispose());
a.selections=[{anchor:point(0),active:point(0)}];
show(1,[],[a]);
check.equal(counts.Selection,3);
show(0,[],[]);
check.equal(w.activeTextEditor,undefined);
check.equal(w.visibleTextEditors.length,0);
check.equal(activeChanges.at(-1),undefined);
check.deepEqual(visibleChanges.at(-1),[]);
activeSub.dispose();visibleSub.dispose();

if (languageSession) {
  const events=[];
  windowEvent=e=>events.push(e);
  languageSession.send=()=>{};
  const tab=item(3), doc=new TextDocument({...tab.snapshot,uri:Uri.parse(tab.uri),languageId:'typescript'});
  languageSession.documents.set(tab.uri,doc);
  const range=new api.Range(0,0,0,3);
  let resolved=0,release;
  const delayed=new Promise(done=>{release=done;});
  api.languages.registerDocumentLinkProvider('typescript',{
    provideDocumentLinks:()=>[new api.DocumentLink(range)],
    resolveDocumentLink:link=>{resolved++;link.target=Uri.parse('https://example.org/');return link;}
  });
  api.languages.registerFoldingRangeProvider('typescript',{provideFoldingRanges:()=>[new api.FoldingRange(1,4)]});
  api.languages.registerSelectionRangeProvider('typescript',{provideSelectionRanges:()=>[
    new api.SelectionRange(new api.Range(0,0,0,2),new api.SelectionRange(range))]});
  api.languages.registerDocumentHighlightProvider('typescript',{provideDocumentHighlights:async(d,p,t)=>{
    if (p.character===2) {await delayed;check(t.isCancellationRequested);}
    return [new api.DocumentHighlight(new api.Range(0,0,0,p.character))];
  }});
  show(0,[tab],[]);
  const wait=()=>new Promise(done=>setTimeout(done,150));
  await wait();
  check(events.some(e=>e.kind==='folds' && e.ranges[0]?.[1]===4));
  check.equal(resolved,0);
  const params={textDocument:{uri:tab.uri},position:point(1)};
  const token=new CancellationTokenSource().token;
  const links=await languageSession.handle('textDocument/definition',params,token);
  check.equal(links[0].targetUri,'https://example.org/');
  check.equal(resolved,1);
  const chain=await languageSession.handle('dotdir/selectionRanges',params,token);
  check.deepEqual(chain.map(r=>r.end.character),[2,3]);
  doc.update('😀xy',2);
  tab.selections=[{anchor:point(3),active:point(3)}];
  delete tab.snapshot;
  show(0,[tab],[]);
  release();
  await wait();
  const hits=events.filter(e=>e.data?.style.backgroundColor && e.data.ranges.length);
  check.deepEqual(hits.map(e=>e.data.ranges[0].range.end.character),[3]);
}

{
  const uri=api.Uri.file('/closed.ts');
  const a=api.languages.createDiagnosticCollection('one'), b=api.languages.createDiagnosticCollection('two');
  const changes=[];
  const subscription=api.languages.onDidChangeDiagnostics(({uris})=>changes.push(uris.map(u=>u.path)));
  const error=new api.Diagnostic(new api.Range(0,0,0,1),'error',0);
  error.source='one';
  const warning=new api.Diagnostic(error.range,'warning',1);
  warning.source='two';
  windowEvent=()=>{};
  a.set(uri,[error]);
  b.set([[uri,[warning]]]);
  check.deepEqual(api.languages.getDiagnostics(uri).map(d=>[d.source,d.severity]),[['one',0],['two',1]]);
  check.equal(api.languages.getDiagnostics().length,1);
  a.clear();
  check.deepEqual(api.languages.getDiagnostics(uri),[warning]);
  b.set(uri,[error]);
  b.delete(uri);
  b.set(uri,[warning]);
  b.dispose();
  check.deepEqual(api.languages.getDiagnostics(),[]);
  check.deepEqual(changes,Array(7).fill([uri.path]));
  receiveWindow({kind:'diagnostics',uri:uri.toString(),items:[warning]});
  check(api.languages.getDiagnostics(uri)[0].range instanceof api.Range);
  subscription.dispose();
  receiveWindow({kind:'diagnostics',uri:uri.toString(),items:[]});
  check.equal(changes.length,8);
}

{
  const sent=[],events=[];
  windowEvent=e=>sent.push(e);
  const config=languageSession ? (languageSession.request ??= {}) : commandConfiguration;
  config.isTrusted=false;
  check.throws(()=>w.createTerminal('blocked'),/trusted/);
  config.isTrusted=true;
  w.onDidOpenTerminal(t=>events.push('open '+t.name));
  w.onDidChangeActiveTerminal(t=>events.push(t?.name));
  w.onDidCloseTerminal(t=>events.push('close '+t.name));
  terminalEnvironment('fixture').append('TEST','ok');
  const one=w.createTerminal({name:'one',cwd:'/one'}), two=w.createTerminal({name:'two',cwd:'/two'});
  const items=[one,two].map((t,i)=>({id:i+1,request:t.request,name:t.name,pid:i+100}));
  const update=(items,active)=>receiveWindow({kind:'terminals',items,active});
  update(items,1);
  check.equal(await one.processId,100);
  check.equal(w.activeTerminal,one);
  check.deepEqual(w.terminals,[one,two]);
  two.show();two.sendText('echo ok');update(items,2);
  one.dispose();update(items.slice(1),2);
  two.hide();update([],undefined);
  check.deepEqual(events,['open one','open two','one','two','close one','close two',undefined]);
  check.deepEqual(sent.map(e=>e.action),['environment','create','create','show','send','dispose','hide']);
}

{
  let clipboard='';
  const opened=[];
  windowEvent=e=>{
    let value=null;
    if(e.action==='writeClipboard') clipboard=e.value;
    else if(e.action==='readClipboard') value=clipboard;
    else if(e.action==='openExternal') { opened.push(e.value); value=opened.length===1; }
    else throw Error(e.action);
    queueMicrotask(()=>receiveWindow({kind:'documentResponse',id:e.id,value}));
  };
  const env=api.env, local=api.Uri.parse('http://localhost:8080/path?q=1#part');
  check.equal(await env.clipboard.writeText('Привет 🌍'),undefined);
  check.equal(await env.clipboard.readText(),'Привет 🌍');
  check.equal(await env.asExternalUri(local),local);
  check.equal(await env.openExternal(local),true);
  check.equal(await env.openExternal(local),false);
  const unsupported=api.Uri.parse('command:example');
  check.equal(await env.openExternal(unsupported),false);
  await check.rejects(env.asExternalUri(unsupported));
  check.deepEqual(opened,[local.toString(),local.toString()]);
  windowEvent=originalWindowEvent;
}

{
  const uri=api.Uri.file('/folder/пример 1.ts').toString();
  const editor=desktopCommandArguments([{$dotdirMenuUri:uri,selection:null}]);
  check.equal(editor.length,1);
  check(editor[0] instanceof api.Uri);
  const [clicked,selected]=desktopCommandArguments([{$dotdirMenuUri:uri,selection:[api.Uri.file('/other.rs').toString(),uri]}]);
  check.equal(clicked.toString(),uri);
  check.equal(selected[1].toString(),uri);
  check(selected.every(item=>item instanceof api.Uri));
  check.deepEqual(desktopCommandArguments([{ordinary:true}]),[{ordinary:true}]);
}

// Neo Git Graph reads the legacy path and subscribes to workspace and document
// events during activation, before creating its webview.
{
  const base=(await import('node:path')).dirname(fileURLToPath(import.meta.url));
  let root;
  const context=extensionStorageContext(base,'fixture.graph',()=>root);
  check.equal(context.globalStoragePath,context.globalStorageUri.fsPath);
  check.equal(context.logPath,context.logUri.fsPath);
  check(existsSync(context.logPath));
  check.equal(context.storageUri,undefined);
  root=resolve(base,'one');
  const first=context.storagePath;
  check.equal(first,context.storageUri.fsPath);
  root=resolve(base,'two');
  check.notEqual(first,context.storagePath);
  if (!languageSession) {
    const changes=[];
    api.workspace.onDidChangeWorkspaceFolders(e=>changes.push(e));
    setCommandWorkspace(root,{});
    setCommandWorkspace(root,{});
    setCommandWorkspace(undefined,{});
    check.equal(changes.length,2);
    check.equal(changes[0].added[0].uri.fsPath,root);
    check.equal(changes[1].removed[0].uri.fsPath,root);
    show(0,[],[]);
    const opened=[],closedDocs=[];
    api.workspace.onDidOpenTextDocument(d=>opened.push(d));
    api.workspace.onDidCloseTextDocument(d=>closedDocs.push(d));
    const tab=item(40),duplicate={...tab,id:41};
    show(0,[tab],[duplicate]);
    show(1,[],[duplicate]);
    check.equal(opened.length,1);
    check.equal(closedDocs.length,0);
    show(0,[],[]);
    check.deepEqual(closedDocs,opened);
    check(closedDocs[0].isClosed);
    const registration=api.workspace.registerTextDocumentContentProvider('graph',{
      provideTextDocumentContent:uri=>'revision '+uri.path
    });
    const doc=await api.workspace.openTextDocument(api.Uri.parse('graph:/file'));
    check.equal(doc.getText(),'revision /file');
    registration.dispose();
  }
}

// A provider such as Git Graph keeps its panel and calls reveal after the user
// switches tabs. Both hosts must route that call back to the original tab.
{
  const events=[];
  windowEvent=event=>events.push(event);
  const panel=createWebviewPanel('fixture.graph','Graph',1,{enableScripts:true});
  panel.iconPath={id:'git-branch'};
  panel.webview.html='<main>History</main>';
  await Promise.resolve();
  const {host,config}=events[0];
  check.equal(config.html,panel.webview.html);
  check.equal(events[0].icon.name,"git-branch");
  const receive=data=>receiveWindow({kind:'webview',host,data});
  receive({event:'state',column:2,visible:false,active:false});
  check.equal(panel.visible,false);
  panel.reveal(1);
  check.deepEqual(events.map(e=>[e.action,e.host]),[['open',host],['reveal',host]]);
  receive({event:'state',column:2,visible:true,active:true});
  check.equal(panel.active,true);
  check.equal(panel.viewColumn,2);
  let disposals=0;
  panel.onDidDispose(()=>disposals++);
  receive({event:'closed'});
  panel.reveal();
  check.equal(disposals,1);
  check.equal(webviewPanels.has(host),false);
  windowEvent=originalWindowEvent;
}

// Exercise the actual status wiring in both hosts.
{
  const owner = 'fixture.optional-status';
  const events = [];
  const previous = windowEvent;
  extensions.set(owner, {optional:true});
  windowEvent = event => events.push(event);
  try {
    const item = commandLog.run(owner, () => api.window.createStatusBarItem('fixture'));
    item.text = 'ready';
    item.show();
    await Promise.resolve();
    check.equal(events.at(-1).value.extension, owner);
    check.equal(events.at(-1).value.optional, true);
    const handle = events.at(-1).handle;
    item.dispose();
    check.equal(dispatchStatus({handle}), undefined);
  } finally {
    extensions.delete(owner);
    windowEvent = previous;
  }
}

// Cancellation during the pre-save revision check must prevent the later write.
{
  const previous = filesystemSend, replies = [];
  filesystemSend = message => replies.push(message);
  let release, writes = 0;
  const provider = registerFileSystemProvider('canceltest', {
    readFile: () => new Promise(resolve => { release = resolve; }),
    writeFile: () => { writes++; },
  });
  try {
    const params = {method:'saveDocument', uri:'canceltest:/a', data:'Yg==',
      digest:createHash('sha256').update('a').digest('hex')};
    const pending = receiveFilesystem({op:'call',id:12,params});
    await receiveFilesystem({op:'cancel',id:12});
    release(Buffer.from('a'));
    await pending;
    check.equal(writes, 0);
    check.equal(replies.some(m => m.id === 12), false);
    const failed = receiveFilesystem({op:'call',id:13,params});
    release(Buffer.from('changed'));
    await failed;
    check.match(replies.at(-1).error, /file changed/);
    check.equal(pendingFileCalls.size, 0);
  } finally {
    provider.dispose();
    filesystemSend = previous;
  }
}

// A listener can outlive activation and run in a different extension's turn.
{
  const previous = windowEvent, emitter = new EventEmitter();
  let request;
  windowEvent = e => {
    request = e;
    receiveWindow({kind:'documentResponse', id:e.id, value:[]});
  };
  try {
    commandLog.run('subscriber.tools', () => emitter.event(() => getLanguages()));
    commandLog.run('publisher.tools', () => emitter.fire());
    check.equal(request.owner, 'subscriber.tools');
  } finally {
    emitter.dispose();
    windowEvent = previous;
  }
}

{
  const doc = new TextDocument({ fileName: '/example.txt', languageId: 'plaintext', text: 'ab\nc', version: 1 });
  check.deepEqual(doc.validatePosition({line: -1, character: 2}), new Position(0, 0));
  check.deepEqual(doc.validateRange(new Range(0, 7, 9, 0)), new Range(0, 2, 1, 1));
  check.equal(doc.getText(), 'ab\nc');
}

// Both hosts must preserve extension object identity semantics across the wire,
// and reject malformed tags before invoking an extension callback.
{
  const input = {
    type: 'range', value: [1, 2], bytes: Uint8Array.of(0, 255),
    location: new Range(1, 2, 3, 4), uri: api.Uri.file('/fixture.ts'),
  };
  const decoded = unpack(JSON.parse(JSON.stringify(pack(input))));
  check.deepEqual(decoded.value, input.value);
  check.deepEqual(decoded.bytes, input.bytes);
  check(decoded.location.isEqual(input.location));
  check.equal(decoded.uri.toString(), input.uri.toString());
  for (const bad of [
    { type: 'range', value: [1, 2] },
    { type: 'position', value: [0, '1'] },
    { type: 'object', value: [['key']] },
    { type: 'workspaceEdit', value: null },
  ]) check.throws(() => unpack(bad), /Invalid extension command result/);
}

{
  const previous = filesystemSend, replies = [];
  filesystemSend = message => replies.push(message);
  let mutations = 0;
  const provider = registerFileSystemProvider('readonlytest', {
    readFile: () => Uint8Array.of(1, 2),
    writeFile: () => mutations++,
    privateMethod: () => mutations++,
  }, { isReadonly: true });
  const call = params => receiveFilesystem({
    op: 'call', id: 33, params: { uri: 'readonlytest:/a', ...params },
  });
  try {
    await call({ method: 'privateMethod' });
    check.match(replies.at(-1).error, /Unknown filesystem operation/);
    await call({ method: 'writeFile', data: 'YQ==' });
    check.equal(replies.at(-1).code, 'NoPermissions');
    check.equal(mutations, 0);
    await call({ method: 'readFile', limit: 1 });
    check.match(replies.at(-1).error, /read limit/);
    await call({ method: 'readFile', limit: 2 });
    check.equal(replies.at(-1).value, 'AQI=');
  } finally {
    provider.dispose();
    filesystemSend = previous;
  }
}

{
show(0,[item(210)],[]);
const editor=w.activeTextEditor;
const savedEdit=editor.edit;
let invoked;
editor.edit=async fn=>{fn({insert:(_,value)=>invoked=value});return true};
installPackages([{extension:'fixture.editor',root:process.cwd(),localization:{packageJson:{}}}]);
const textCommand=commandLog.run('fixture.editor',()=>api.commands.registerTextEditorCommand('fixture.edit',(e,b,s)=>{
  check.equal(e,editor);b.insert(e.selection.active,s);
}));
await api.commands.executeCommand('fixture.edit','edit');
check.equal(invoked,'edit');
textCommand.dispose();editor.edit=savedEdit;
}
