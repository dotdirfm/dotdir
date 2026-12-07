// Both hosts use the same window protocol. Function and command arguments stay
// in their originating process until a user actually invokes the status item.
function windowEvent(event) {
  if (languageSession) languageSession.send({method: 'dotdir/window', params: event});
  else send({type: 'window', event});
}
const statusClicks = new Map();
let nextStatusItem = 0;
function statusLinkTrust(tip) {
  if (typeof tip?.value !== 'string') return [];
  if (tip.isTrusted === true) return true;
  const ids = tip.isTrusted?.enabledCommands;
  return Array.isArray(ids) ? ids.filter(id => typeof id === 'string') : [];
}
function makeStatusItem(id, alignment, priority, selector, repositoryRoot) {
  const handle = ++nextStatusItem;
  const extension = commandLog.getStore() ?? current?.extensionId ?? '';
  let revision = 0;
  let visible = selector !== undefined, disposed = false, queued = false;
  const item = {id, alignment, priority, selector, text: '', severity: 0,
    show() { visible = true; schedule(); },
    hide() { visible = false; schedule(); },
    dispose() {
      if (disposed) return;
      disposed = true;
      statusClicks.delete(handle);
      windowEvent({kind:'status', handle});
    }
  };
  function schedule() {
    if (queued || disposed) return;
    queued = true;
    queueMicrotask(() => {
      queued = false;
      if (disposed) return;
      const tip = item.tooltip ?? item.detail ?? item.name;
      const value = visible && item.text ? {
        extension, optional: !!extensions.get(extension)?.optional,
        text: String(item.text), tooltip: String(tip?.value ?? tip ?? ''),
        revision: ++revision, icons: tip?.supportThemeIcons === true,
        commands: statusLinkTrust(tip),
        markdown: typeof tip?.value === 'string', alignment, priority,
        repositoryRoot, selector: item.selector, severity: item.severity, busy: !!item.busy, clickable: !!item.command
      } : undefined;
      windowEvent({kind:'status', handle, value});
    });
  }
  statusClicks.set(handle, event => commandLog.run(extension, async () => {
    if (!visible || disposed) return;
    if (event.link != null) {
      const tip = item.tooltip ?? item.detail ?? item.name;
      if (event.revision !== revision || !event.link.startsWith('command:')) return;
      const url = new URL(event.link);
      const id = url.pathname;
      const trust = statusLinkTrust(tip);
      if (!/^[A-Za-z0-9_.-]+$/.test(id) || !(trust === true || trust.includes(id))) return;
      const args = url.search ? JSON.parse(decodeURIComponent(url.search.slice(1))) : [];
      await api.commands.executeCommand(id, ...(Array.isArray(args) ? args : [args]));
      return;
    }
    const cmd = item.command;
    if (visible && cmd) await api.commands.executeCommand(cmd.command ?? cmd, ...(cmd.arguments ?? []));
  }));
  return new Proxy(item,{set(obj,key,value){obj[key]=value;schedule();return true;}});
}
function createStatusBarItem(id, alignment, priority) {
  if (typeof id !== 'string') { priority = alignment; alignment = id; id = commandLog.getStore(); }
  return makeStatusItem(id, alignment ?? 1, priority ?? 0);
}
function createLanguageStatusItem(id, selector) { return makeStatusItem(id,2,0,selector); }
function setStatusBarMessage(text, timeout) {
  const item = createStatusBarItem();
  item.text = text;
  item.show();
  if (typeof timeout === 'number') {
    const timer = setTimeout(()=>item.dispose(),timeout);
    timer.unref();
    return new Disposable(()=>{clearTimeout(timer);item.dispose();});
  }
  if (timeout?.then) Promise.resolve(timeout).then(()=>item.dispose(),()=>item.dispose());
  return item;
}
const ColorThemeKind = Object.freeze({Light:1, Dark:2, HighContrast:3, HighContrastLight:4,
  1:'Light',2:'Dark',3:'HighContrast',4:'HighContrastLight'});
const windowChanges = new EventEmitter(), themeChanges = new EventEmitter();
let currentWindowState = Object.freeze({focused:false,active:false});
let currentTheme = Object.freeze({kind:ColorThemeKind.Dark}), currentThemeName;
let signalWindowReady;
const initialWindow = new Promise(resolve => {signalWindowReady = resolve;});
// Keep extension objects in their owning host. Only send display data and opaque handles.
const reviewThreads=new Map();
let nextReview=0;
function createCommentController(id,label){
  const owner=commandLog.getStore(),threads=new Set();
  let disposed=false;
  return {id,label,createCommentThread(uri,range,comments){
    if(disposed)throw Error('Comment controller disposed');
    const handle=++nextReview;
    let queued=false;
    const publish=()=>{
      if(queued)return;
      queued=true;
      queueMicrotask(()=>{
        queued=false;
        if(!threads.has(thread))return;
        const state=thread.state?.resolved??thread.state;
        windowEvent({kind:'review',handle,value:{owner,controller:id,label:thread.label||label,
          uri:uri.toString(),range:thread.range?.toJSON?.()??thread.range,
          context:thread.contextValue,reply:thread.canReply!==false,resolved:state===1,
          expanded:thread.collapsibleState===1,comments:thread.comments.map(c=>({
            author:c.author?.name??'',body:typeof c.body==='string'?c.body:c.body?.value??'',
            markdown:typeof c.body!=='string',context:c.contextValue
          }))}});
      });
    };
    const thread=new Proxy({uri,range,comments,canReply:true,collapsibleState:0,
      dispose(){if(!threads.delete(thread))return;reviewThreads.delete(handle);windowEvent({kind:'review',handle})}
    },{set(target,key,value){target[key]=value;publish();return true}});
    threads.add(thread);reviewThreads.set(handle,{thread,owner});publish();return thread;
  },dispose(){disposed=true;for(const thread of threads)thread.dispose()}};
}
async function reviewAction(event){
  const entry=reviewThreads.get(event.handle);
  if(!entry)return;
  const {thread,owner}=entry;
  if(event.expand!==undefined){thread.collapsibleState=event.expand?1:0;return}
  const comment=thread.comments[event.index];
  if(event.index!==undefined&&!comment)return;
  const arg=event.text!==undefined?{thread,text:event.text}:comment?{thread,comment}:thread;
  try{
    await commandLog.run(owner,()=>executeLocalCommand(event.command,[arg]));
    if(event.text!==undefined)windowEvent({kind:'reviewSent',handle:event.handle,text:event.text});
  }catch(error){commandLog.run(owner,()=>api.window.showErrorMessage(String(error.message??error)))}
}

class TerminalProfile {constructor(options){this.options=options}}
class TerminalLink {constructor(startIndex,length,tooltip){Object.assign(this,{startIndex,length,tooltip})}}
const profiles=new Map(),linkProviders=new Set(),linkHandles=new Map(),profileRequests=new Map();
let linkRequest,linkSerial=0;
function publishTerminalProviders(){
  if(!api.workspace.isTrusted)return;
  const titles=new Map();
  for(const {metadata} of extensions.values()){
    for(const p of metadata.packageJSON.contributes?.terminal?.profiles??[]){
      if(!metadata.isActive||profiles.has(p.id))titles.set(p.id,p.title??p.id);
    }
  }
  for(const id of profiles.keys())if(!titles.has(id))titles.set(id,id);
  terminalEvent('providers',{profiles:[...titles],links:linkProviders.size>0});
}
function registerTerminalProfileProvider(id,provider){
  const entry={provider,owner:commandLog.getStore()};
  profiles.set(id,entry);publishTerminalProviders();
  return new Disposable(()=>{if(profiles.get(id)===entry){profiles.delete(id);profileRequests.get(id)?.cancel();publishTerminalProviders()}});
}
function cancelLinks(){
  linkRequest?.cancel();linkRequest?.dispose();linkRequest=undefined;linkHandles.clear();
}
function registerTerminalLinkProvider(provider){
  const entry={provider,owner:commandLog.getStore()};
  linkProviders.add(entry);cancelLinks();publishTerminalProviders();
  return new Disposable(()=>{linkProviders.delete(entry);cancelLinks();publishTerminalProviders()});
}
async function terminalProviderEvent(e){
  if(!api.workspace.isTrusted)return;
  if(e.action==='profile'){
    const id=e.profile;
    profileRequests.get(id)?.cancel();
    const source=new CancellationTokenSource();profileRequests.set(id,source);
    try{
      if(!profiles.has(id)){
        const record=[...extensions.values()].find(r=>r.metadata.packageJSON.contributes?.terminal?.profiles?.some(p=>p.id===id));
        await record?.metadata.activate();
      }
      const entry=profiles.get(id);
      if(!entry)throw Error('No terminal profile provider for '+id);
      const profile=await commandLog.run(entry.owner,()=>entry.provider.provideTerminalProfile(source.token));
      if(profile&&!source.token.isCancellationRequested&&profiles.get(id)===entry)createTerminal(profile.options).show();
    }catch(err){if(!source.token.isCancellationRequested)api.window.showErrorMessage(String(err))}
    finally{if(profileRequests.get(id)===source)profileRequests.delete(id);source.dispose()}
    return;
  }
  if(e.action==='activate'){
    const h=linkHandles.get(e.handle);
    if(h&&linkProviders.has(h.entry))await commandLog.run(h.entry.owner,()=>h.entry.provider.handleTerminalLink(h.link));
    return;
  }
  cancelLinks();
  const terminal=terminalList.find(t=>t.id===e.id);
  if(!terminal)return;
  const source=linkRequest=new CancellationTokenSource(),token=source.token;
  await Promise.all(e.lines.map(async(line,row)=>{
    if(!line.trim())return;
    for(const entry of linkProviders){
      if(token.isCancellationRequested)return;
      try{
        const links=await commandLog.run(entry.owner,()=>entry.provider.provideTerminalLinks({terminal,line},token));
        if(token.isCancellationRequested||!linkProviders.has(entry))return;
        const items=[];
        for(const link of links??[]){
          const a=link.startIndex,b=a+link.length;
          if(!Number.isInteger(a)||!Number.isInteger(b)||a<0||b<=a||b>line.length)continue;
          const handle=++linkSerial;linkHandles.set(handle,{entry,link});
          items.push({handle,start:Buffer.byteLength(line.slice(0,a)),end:Buffer.byteLength(line.slice(0,b)),tip:link.tooltip??'Open link'});
        }
        if(items.length)terminalEvent('links',{generation:e.generation,row,items});
      }catch(error){if(!token.isCancellationRequested)console.warn(error.message)}
    }
  }));
}

function receiveWindow(event) {
  if(event.kind==='terminalProvider')return terminalProviderEvent(event).catch(err=>console.warn(err.message));
  if(event.kind==='transfer')return receiveTransfer(event);
  if(event.kind==='review')return reviewAction(event);
  if(event.kind==='uriCallback')return deliverCallback(event.extension,event.uri,true);
  if(event.kind==='environment')return updateEnvironment(event.values);
  if(event.kind==='registry')return updateRegistry(event);
  if(event.kind==='folders'||event.kind==='grantTrust')return receiveFolders(event);
  if(event.kind==="timeline")return receiveHistory(event);
  if (event.kind === 'windowState') {
    const {focused,active,themeKind,theme} = event;
    const stateChanged = focused !== currentWindowState.focused || active !== currentWindowState.active;
    const themeChanged = themeKind !== currentTheme.kind || theme !== currentThemeName;
    if (stateChanged) currentWindowState = Object.freeze({focused,active});
    if (themeChanged) currentTheme = Object.freeze({kind:themeKind});
    currentThemeName = theme;
    signalWindowReady();
    if (stateChanged) windowChanges.fire(currentWindowState);
    if (themeChanged) themeChanges.fire(currentTheme);
    return;
  }
  if(event.kind==="fileDecorationPaths") return decorationProviders.get(event.handle)?.paths(event);
  if (event.kind === 'webview') webviewPanels.get(event.host)?.(event.data);
  if(event.kind==='custom'){
    const view=customViews.get(event.handle);
    if(view && event.action==='snapshot'){
      documentFromSnapshot(event.snapshot,view.doc.document);
      publishCustom(view.doc);
    }else void customAction(event.handle,event.action);
  }
  if (event.kind === 'terminals') updateTerminals(event);
  if (event.kind === 'diagnostics') acceptDiagnostics(event);
  if (event.kind === 'editors') updateEditors(event);
  if (event.kind === 'remoteCommands') {
    const vendors = names => [...names].filter(id=>id.startsWith(modelPrefix)).sort().join('\n');
    const previous=vendors(remoteCommands);
    remoteCommands=new Set(event.names);
    if(previous!==vendors(remoteCommands))modelChanges.fire();
  }
  if (event.kind === 'invokeCommand') void invokeRemote(event);
  if (event.kind === 'documentResponse') {
    const request = windowRequests.get(event.id);
    windowRequests.delete(event.id);
    if (event.error) request?.reject(new Error(event.error));
    else request?.resolve(event.value);
  }
  if (event.kind === 'commandResponse') commandResponse(event);
  if (event.kind === 'statusClick') void statusClicks.get(event.handle)?.(event).catch(error => console.error('Status action failed:', error));
}
// Collections remain available for closed files until their owner clears them.
const diagnosticCollections = new Set();
const foreignDiagnostics = new Map();
const diagnosticChanges = new EventEmitter();
const ownDiagnostics = uri => [...diagnosticCollections].flatMap(c=>c.get(uri) ?? []);
function getDiagnostics(uri) {
  if (uri) {
    const key=uri.toString();
    return [...ownDiagnostics(key),...(foreignDiagnostics.get(key) ?? [])];
  }
  const keys=new Set([...foreignDiagnostics.keys(),...[...diagnosticCollections].flatMap(c=>[...c.keys()])]);
  return [...keys].map(key=>[Uri.parse(key),getDiagnostics(key)]).filter(([,items])=>items.length);
}
function acceptDiagnostics({uri,items}) {
  const values=items.map(d=>Object.assign(new api.Diagnostic(new Range(d.range.start,d.range.end),d.message,d.severity),{
    source:d.source,tags:d.tags,code:d.code,relatedInformation:d.relatedInformation?.map(i=>({
      message:i.message,location:{uri:Uri.parse(i.location.uri),range:new Range(i.location.range.start,i.location.range.end)}
    }))
  }));
  if (values.length) foreignDiagnostics.set(uri,values); else foreignDiagnostics.delete(uri);
  diagnosticChanges.fire({uris:[Uri.parse(uri)]});
}
function createDiagnosticCollection(name='') {
  const values=new Map();
  diagnosticCollections.add(values);
  function update(entries) {
    if (!diagnosticCollections.has(values)) return;
    const changed=new Set();
    for (const [uri,items] of entries) {
      const key=uri.toString();
      if (!items) values.delete(key);
      else values.set(key,Object.freeze([...(changed.has(key) ? values.get(key) ?? [] : []),...items]));
      changed.add(key);
    }
    for (const uri of changed) {
      languageSession?.publish(uri);
      const items=ownDiagnostics(uri).map(({range,message,severity,source,code,tags,relatedInformation})=>({
        range,message,severity,source,code:typeof code==='object'?code?.value:code,tags,
        relatedInformation:relatedInformation?.map(i=>({message:i.message,location:{uri:i.location.uri.toString(),range:i.location.range}}))
      }));
      windowEvent({kind:'diagnostics',uri,items});
    }
    if (changed.size) diagnosticChanges.fire({uris:[...changed].map(key=>Uri.parse(key))});
  }
  const clear=()=>update([...values.keys()].map(key=>[key,undefined]));
  return {
    name,set:(uri,items)=>update(Array.isArray(uri)?uri:[[uri,items]]),
    get:uri=>values.get(uri.toString()),has:uri=>values.has(uri.toString()),
    delete:uri=>update([[uri,undefined]]),clear,dispose(){clear();diagnosticCollections.delete(values);},
    *[Symbol.iterator](){for(const [key,items] of values) yield [Uri.parse(key),items];},
    forEach(fn,that){for(const [uri,items] of this) fn.call(that,uri,items,this);}
  };
}

const terminalOpened=new EventEmitter(), terminalClosed=new EventEmitter(), terminalActivated=new EventEmitter();
const pendingTerminals=new Map(), terminalEnvironments=new Map();
let terminalList=[], activeTerminal, nextTerminal=0;
function terminalEvent(action,data={}) {
  if (!api.workspace.isTrusted) throw new Error('Terminals require a trusted workspace');
  windowEvent({kind:'terminal',action,data});
}
const terminalIntegrationChanged=new EventEmitter(),stateChanged=new EventEmitter(),shellStarted=new EventEmitter(),shellEnded=new EventEmitter();
function execution(line,cwd,trusted=false){
  const readers=new Set();
  let done=false;
  const decoder=new TextDecoder();
  return {
    commandLine:{value:line,confidence:trusted?2:1,isTrusted:trusted},cwd,
    async *read(){
      const queue=[];let wake;
      const push=value=>{if(value)queue.push(value);wake?.()};
      readers.add(push);
      try{while(!done||queue.length){
        if(queue.length)yield queue.shift();
        else await new Promise(resolve=>wake=resolve);
      }}finally{readers.delete(push)}
    },
    output(data){const text=decoder.decode(data,{stream:!!data});for(const push of readers)push(text)},
    finish(){done=true;this.output()}
  };
}
function endShell(t,exitCode){
  const execution=t.running;if(!execution)return;
  t.running=undefined;execution.finish();
  shellEnded.fire({terminal:t,shellIntegration:t.shellIntegration,execution,exitCode});
}
function updateShell(t,item){
  if(t.state.isInteractedWith!==!!item.interacted){
    t.state={isInteractedWith:!!item.interacted};stateChanged.fire(t);
  }
  if(item.cwd&&t.shellIntegration?.cwd?.fsPath!==item.cwd){
    const integration=t.shellIntegration??{executeCommand(command,args){
      if(!terminalList.includes(t))throw Error('Terminal closed');
      const quote=s=>"'"+String(s).replaceAll("'","'\\''")+"'";
      const line=args?[command,...args].map(quote).join(' '):command;
      const result=execution(line,this.cwd,true);
      t.queue.push(result);t.sendText(line);return result;
    }};
    integration.cwd=Uri.file(item.cwd);t.shellIntegration=integration;
    terminalIntegrationChanged.fire({terminal:t,shellIntegration:integration});
  }
  for(const e of item.events??[]){
    if(e.line!==undefined){
      endShell(t);
      const run=t.running=t.queue.shift()??execution(e.line,e.cwd?Uri.file(e.cwd):undefined);
      shellStarted.fire({terminal:t,shellIntegration:t.shellIntegration,execution:run});
    }else if(e.data)t.running?.output(Buffer.from(e.data,'base64'));
    else endShell(t,e.code??undefined);
  }
}
function terminalHandle(options,request) {
  let pid;
  const terminal={state:{isInteractedWith:false},queue:[],name:options.name ?? options.shellPath ?? 'Terminal',creationOptions:options,
    processId:new Promise(resolve=>{pid=resolve;}), request,
    show(preserveFocus=false){terminalEvent('show',{id:this.id,request,preserveFocus});},
    hide(){terminalEvent('hide',{id:this.id,request});},
    sendText(text,shouldExecute=true){terminalEvent('send',{id:this.id,request,text,shouldExecute});},
    dispose(){if (!this.exitStatus&&!this.disposing){this.disposing=true;terminalEvent('dispose',{id:this.id,request})}},
    resolvePid:pid};
  return terminal;
}
function stopPty(t){
  if(t.ptyClosed)return;
  t.ptyClosed=true;
  for(const d of t.ptyListeners??[])d.dispose();
  try{t.creationOptions.pty?.close()}catch(error){console.warn(error)}
}
function updatePty(t,item){
  const p=t.creationOptions.pty;
  if(!p||!item.dimensions||t.ptyClosed||t.disposing)return;
  const send=(action,data)=>{if(!t.ptyClosed)terminalEvent(action,{id:t.id,request:t.request,...data})};
  try{
    if(!t.ptyListeners){
      t.ptyListeners=[];
      t.ptyListeners.push(p.onDidWrite(text=>send('ptyWrite',{text})));
      if(p.onDidClose)t.ptyListeners.push(p.onDidClose(code=>{t.ptyCode=code;send('ptyExit',{code:code??0})}));
      if(p.onDidChangeName)t.ptyListeners.push(p.onDidChangeName(name=>send('ptyName',{name})));
      t.dimensions=item.dimensions;
      p.open(t.dimensions);
    }else if(t.dimensions.columns!==item.dimensions.columns||t.dimensions.rows!==item.dimensions.rows){
      t.dimensions=item.dimensions;p.setDimensions?.(t.dimensions);
    }
    for(const text of item.input??[])p.handleInput?.(text);
  }catch(error){console.warn(error);send('ptyExit',{code:1})}
}
function createTerminal(name,shellPath,shellArgs) {
  const options=typeof name==='object'?name:{name,shellPath,shellArgs};
  if(options.pty&&typeof options.pty.open!=='function')throw Error('Invalid pseudoterminal');
  const cwd=options.cwd;
  if (cwd instanceof Uri && cwd.scheme!=='file') throw new Error('A terminal needs a local directory');
  const request=++nextTerminal;
  const terminal=terminalHandle(options,request);
  terminalEvent('create',{request,pty:!!options.pty,name:options.name,shell:options.shellPath,args:options.shellArgs,
    cwd:cwd instanceof Uri?cwd.fsPath:cwd ?? api.workspace.workspaceFolders?.[0]?.uri.fsPath,
    env:options.env,strict:!!options.strictEnv});
  pendingTerminals.set(request,terminal);
  return terminal;
}
function updateTerminals(event) {
  const previous=terminalList, oldActive=activeTerminal;
  terminalList=event.items.map(item=>{
    const t=previous.find(t=>t.id===item.id) ?? pendingTerminals.get(item.request) ?? terminalHandle({name:item.name});
    pendingTerminals.delete(item.request);
    t.id=item.id; t.nativePid=item.pid; t.name=item.name; t.resolvePid(item.pid ?? undefined);
    return t;
  });
  activeTerminal=terminalList.find(t=>t.id===event.active);
  // A short process can exit before its first published terminal snapshot.
  for (const item of event.ended ?? []) {
    const t=pendingTerminals.get(item.request);
    if (!t) continue;
    pendingTerminals.delete(item.request);
    t.id=item.id; t.nativePid=item.pid; t.resolvePid(item.pid);
    previous.push(t); terminalOpened.fire(t);
  }
  const failed=pendingTerminals.get(event.failed);
  if (failed) pendingTerminals.delete(event.failed);
  for (const t of [...previous,...(failed?[failed]:[])]) if (!terminalList.includes(t)) {
    stopPty(t);endShell(t);for(const run of t.queue)run.finish();t.queue=[];t.shellIntegration=undefined;
    t.resolvePid(undefined);
    const ended=event.ended?.find(item=>item.id===t.id);
    t.exitStatus={code:ended?.code,reason:t.disposing?4:ended?2:t===failed?0:3};
    terminalClosed.fire(t);
  }
  for (const t of terminalList) if (!previous.includes(t)) terminalOpened.fire(t);
  terminalList.forEach((t,i)=>{updateShell(t,event.items[i]);updatePty(t,event.items[i])});
  if (activeTerminal!==oldActive) terminalActivated.fire(activeTerminal);
}
function terminalEnvironment(extension) {
  if (terminalEnvironments.has(extension)) return terminalEnvironments.get(extension);
  const values=new Map();
  const sync=()=>windowEvent({kind:'terminal',action:'environment',data:{extension,values:[...values]}});
  const set=(type,key,value,options)=>{values.set(key,{type,value,options});sync();};
  const collection={persistent:false,get:key=>values.get(key),[Symbol.iterator]:()=>values.entries(),
    forEach(fn,that){for(const [key,value] of values) fn.call(that,key,value,this);},
    replace:(...args)=>set(1,...args),append:(...args)=>set(2,...args),prepend:(...args)=>set(3,...args),
    delete(key){values.delete(key);sync();},clear(){values.clear();sync();}};
  terminalEnvironments.set(extension,collection);
  return collection;
}
