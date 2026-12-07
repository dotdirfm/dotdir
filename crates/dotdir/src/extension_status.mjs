// One registry per host. Resolve ownership at creation and dispatch actions
// in that same extension context, even after the active editor changes.
function createStatusService({owner, isOptional, runAs, execute, disposable, emit}) {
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
    const extension = owner();
    let revision = 0;
    let visible = selector !== undefined, disposed = false, queued = false;
    const item = {id, alignment, priority, selector, text: '', severity: 0,
      show() { visible = true; schedule(); },
      hide() { visible = false; schedule(); },
      dispose() {
        if (disposed) return;
        disposed = true;
        statusClicks.delete(handle);
        emit({kind:'status', handle});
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
          extension, optional: isOptional(extension),
          text: String(item.text), tooltip: String(tip?.value ?? tip ?? ''),
          revision: ++revision, icons: tip?.supportThemeIcons === true,
          commands: statusLinkTrust(tip),
          markdown: typeof tip?.value === 'string', alignment, priority,
          repositoryRoot, selector: item.selector, severity: item.severity, busy: !!item.busy, clickable: !!item.command
        } : undefined;
        emit({kind:'status', handle, value});
      });
    }
    statusClicks.set(handle, event => runAs(extension, async () => {
      if (!visible || disposed) return;
      if (event.link != null) {
        const tip = item.tooltip ?? item.detail ?? item.name;
        if (event.revision !== revision || !event.link.startsWith('command:')) return;
        const url = new URL(event.link);
        const id = url.pathname;
        const trust = statusLinkTrust(tip);
        if (!/^[A-Za-z0-9_.-]+$/.test(id) || !(trust === true || trust.includes(id))) return;
        const args = url.search ? JSON.parse(decodeURIComponent(url.search.slice(1))) : [];
        await execute(id, ...(Array.isArray(args) ? args : [args]));
        return;
      }
      const cmd = item.command;
      if (visible && cmd) await execute(cmd.command ?? cmd, ...(cmd.arguments ?? []));
    }));
    return new Proxy(item,{set(obj,key,value){obj[key]=value;schedule();return true;}});
  }
  function createStatusBarItem(id, alignment, priority) {
    if (typeof id !== 'string') { priority = alignment; alignment = id; id = owner(); }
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
      return disposable(()=>{clearTimeout(timer);item.dispose();});
    }
    if (timeout?.then) Promise.resolve(timeout).then(()=>item.dispose(),()=>item.dispose());
    return item;
  }
  return {
    createStatusBarItem, createLanguageStatusItem, makeStatusItem, setStatusBarMessage,
    dispatchStatus: event => statusClicks.get(event.handle)?.(event),
  };
}
