// Both hosts use the same window protocol. Function and command arguments stay
// in their originating process until a user actually invokes the status item.
function windowEvent(event) {
  if (languageSession) languageSession.send({method: 'dotdir/window', params: event});
  else send({type: 'window', event});
}
const statusClicks = new Map();
let nextStatusItem = 0;
function makeStatusItem(id, alignment, priority, selector) {
  const handle = ++nextStatusItem;
  const extension = commandLog.getStore() ?? current?.extensionId ?? '';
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
        text: String(item.text), tooltip: String(tip?.value ?? tip ?? ''), alignment, priority,
        selector: item.selector, severity: item.severity, busy: !!item.busy, clickable: !!item.command
      } : undefined;
      windowEvent({kind:'status', handle, value});
    });
  }
  statusClicks.set(handle, () => commandLog.run(extension, async () => {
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
function receiveWindow(event) {
  if (event.kind === 'diagnostics') acceptDiagnostics(event);
  if (event.kind === 'editors') updateEditors(event);
  if (event.kind === 'remoteCommands') remoteCommands = new Set(event.names);
  if (event.kind === 'invokeCommand') void invokeRemote(event);
  if (event.kind === 'documentResponse') {
    const request = windowRequests.get(event.id);
    windowRequests.delete(event.id);
    if (event.error) request?.reject(new Error(event.error));
    else request?.resolve(event.value);
  }
  if (event.kind === 'commandResponse') commandResponse(event);
  if (event.kind === 'statusClick') void statusClicks.get(event.handle)?.();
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
