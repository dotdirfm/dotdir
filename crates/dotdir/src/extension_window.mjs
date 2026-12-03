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
