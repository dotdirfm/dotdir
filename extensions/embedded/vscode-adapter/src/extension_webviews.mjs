import { randomUUID as panelUUID } from 'node:crypto';

export function createWebviewService({
  childProcess, createInterface, EventEmitter, commandLog, extensions, ownerId,
  getApi, Uri, windowEvent, Disposable, CancellationTokenSource, registerOwnedProvider, quickIcon,
}) {
  const webviewPanels = new Map();
  async function restorePanel(data,activate){
   const {extension,viewType,title,column,state,restore}=data;
   /** @type {ReturnType<typeof createWebviewPanel> | undefined} */
   let panel;
   try {
     await activate();
     const entry=webviewSerializers.get(viewType);
     if(!entry||entry.owner!==extension)throw Error('No matching serializer');
     await commandLog.run(extension,async()=>{
       panel=createWebviewPanel(viewType,title,column,{},data);
       await entry.provider.deserializeWebviewPanel(panel,state);
     });
   }catch{
     windowEvent({kind:'webview',host:restore,action:'restoreFailed'});
     panel?.dispose();
   }
  }
  const webviewSerializers = new Map();
  const serializerListeners = new Set();
  function registerWebviewPanelSerializer(viewType, serializer) {
    const registration=registerOwnedProvider(webviewSerializers, viewType, serializer, 'Webview serializer');
    for(const notify of serializerListeners)notify();
    return new Disposable(()=>{
      registration.dispose();
      for(const notify of serializerListeners)notify();
    });
  }
  function createWebviewPanel(viewType, title, column, options = {}, restoration) {
    const custom = options.dotdirCustom;
    const owner = ownerId();
    const root = extensions.get(owner)?.metadata.extensionUri;
    const host = panelUUID().replaceAll('-', '');
    const origin = process.platform === 'win32' ? 'http://dotdir.' + host : 'dotdir://' + host;
    const messages = new EventEmitter(),
      changed = new EventEmitter(),
      closed = new EventEmitter();
    let savedState=restoration?.state;
    let iconPath;
    let embedded = true;
    let launched = false,
      visible = true;
    let html = '',
      child,
      disposed = false,
      ready = false,
      active = false,
      queue = [],
      viewColumn = column?.viewColumn ?? column;
    const sendToTab = (action, data = {}) => windowEvent({ kind: 'webview', host, action, ...data });
    const write = (data) => {
      if (embedded) {
        const { kind, ...body } = data;
        if (launched) sendToTab(kind, body);
      } else if (child?.stdin.writable) child.stdin.write(JSON.stringify(data) + '\n');
    };
    const updateSerializer=()=>{
      if(embedded && launched && !disposed && owner)
        sendToTab('serializer',{owner,serializable:webviewSerializers.get(viewType)?.owner===owner,value:savedState});
    };
    serializerListeners.add(updateSerializer);
    function launch() {
      if (disposed || launched) return;
      launched = true;
      const roots = options.localResourceRoots ?? [
        root,
        ...(getApi().workspace.isTrusted ? (getApi().workspace.workspaceFolders ?? []).map((f) => f.uri) : []),
      ];
      const config = {
        host,
        savedState,
        custom: !!custom,
        title,
        html,
        scripts: !!options.enableScripts,
        roots: roots.filter((r) => r?.scheme === 'file').map((r) => r.fsPath),
      };
      if (embedded) {
        sendToTab('open', { owner,restore:restoration?.restore,serializable:webviewSerializers.get(viewType)?.owner===owner && !!owner,config, icon:quickIcon(iconPath), viewType, column: viewColumn, customHandle: custom });
        return;
      }
      const processHandle = (child = childProcess.spawn(
        process.env.DOTDIR_WEBVIEW_EXE,
        ['--extension-webview'],
        { stdio: ['pipe', 'pipe', 'ignore'], windowsHide: true },
      ));
      processHandle.stdin.on('error', () => {});
      function exit(failed) {
        if (child !== processHandle || disposed) return;
        if (failed) getApi().window.showErrorMessage('Could not open webview: ' + title);
        panel.dispose();
      }
      processHandle.once('error', () => exit(true));
      processHandle.once('exit', (code) => exit(code !== 0));
      createInterface({ input: processHandle.stdout }).on('line', (line) => {
        if (disposed || child !== processHandle) return;
        let event;
        try {
          event = JSON.parse(line);
        } catch {
          return;
        }
        receive(event);
      });
      write(config);
    }
    function receive(event) {
      if (disposed) return;
      if(event.event==='saveState' && options.enableScripts){
        savedState=event.value;
        if(embedded)sendToTab('saveState',{value:savedState});
        return;
      }
      if (event.event === 'closed') {
        panel.dispose();
        return;
      }
      if (event.event === 'fallback') {
        embedded = false;
        launched = false;
        launch();
        return;
      }
      if (event.event === 'state') {
        if (active !== event.active || visible !== event.visible || viewColumn !== event.column) {
          active = event.active;
          visible = event.visible;
          viewColumn = event.column;
          changed.fire({ webviewPanel: panel });
        }
        return;
      }
      if (event.event === 'requestClose') panel.requestClose?.();
      if (event.event === 'ready') {
        ready = true;
        for (const item of queue) write(item);
        queue = [];
      }
      if (event.event === 'message' && options.enableScripts) messages.fire(event.value);
      if (event.event === 'focus' && active !== event.active) {
        active = event.active;
        changed.fire({ webviewPanel: panel });
      }
    }
    const webview = {
      cspSource: origin,
      get options() {
        return options;
      },
      set options(value) {
        options = value;
        if (launched) {
          child?.stdin.end();
          launched = false;
          child = undefined;
          ready = false;
          launch();
        }
      },
      get html() {
        return html;
      },
      set html(value) {
        html = value;
        if (launched) {
          ready = false;
          write({ kind: 'html', value });
        }
      },
      asWebviewUri(uri) {
        if (uri.scheme !== 'file') return uri;
        const url = new URL(uri.toString());
        return Uri.parse(origin + '/resource' + url.pathname + url.search + url.hash);
      },
      onDidReceiveMessage: messages.event,
      async postMessage(value) {
        if (disposed || !options.enableScripts) return false;
        const item = { kind: 'post', value: JSON.parse(JSON.stringify(value)) };
        if (ready) write(item);
        else queue.push(item);
        return true;
      },
    };
    const panel = {
      viewType,
      webview,
      options,
      get iconPath() { return iconPath; },
      set iconPath(value) {
        if (disposed) return;
        iconPath = value;
        if (embedded && launched) sendToTab('icon', {value:quickIcon(value)});
      },
      get title() {
        return title;
      },
      set title(value) {
        title = value;
        write({ kind: 'title', value });
      },
      get visible() {
        return visible && !disposed;
      },
      get active() {
        return active;
      },
      get viewColumn() {
        return viewColumn;
      },
      onDidDispose: closed.event,
      onDidChangeViewState: changed.event,
      reveal(column, preserveFocus) {
        if (disposed) return;
        if (!embedded) viewColumn = column ?? viewColumn;
        launch();
        write({ kind: 'reveal', preserveFocus });
      },
      dispose() {
        if (disposed) return;
        disposed = true;
        active = false;
        queue = [];
        serializerListeners.delete(updateSerializer);
        webviewPanels.delete(host);
        if (embedded && launched) sendToTab('dispose');
        child?.stdin.end();
        closed.fire();
        closed.dispose();
        messages.dispose();
        changed.dispose();
      },
    };
    webviewPanels.set(host, (event) => commandLog.run(owner, () => receive(event)));
    queueMicrotask(launch);
    return panel;
  }

  // A contributed sidebar webview gets one reusable panel tab in DotDir.
  function registerWebviewViewProvider(id, provider) {
    const owner = extensions.get(ownerId());
    const views = Object.values(owner.metadata.packageJSON.contributes?.views ?? {}).flat();
    const title = views.find(view => view.id === id)?.name ?? id;
    let panel;
    const focus = getApi().commands.registerCommand(id + '.focus', async options => {
      if (panel) return panel.reveal(undefined, options?.preserveFocus);
      const current = panel = createWebviewPanel(id, title, {viewColumn:-1}, {});
      const visibility = new EventEmitter();
      const source = new CancellationTokenSource();
      let visible = current.visible;
      current.onDidChangeViewState(() => {
        if (visible === current.visible) return;
        visible = current.visible;
        visibility.fire();
      });
      current.onDidDispose(() => {
        if (panel === current) panel = undefined;
        source.cancel();
        source.dispose();
        visibility.dispose();
      });
      const view = {
        viewType:id, webview:current.webview,
        get title() { return current.title; },
        set title(value) { current.title = value ?? title; },
        get visible() { return current.visible; },
        onDidChangeVisibility:visibility.event, onDidDispose:current.onDidDispose,
        show:preserve => current.reveal(undefined, preserve)
      };
      try {
        await provider.resolveWebviewView(view, {state:undefined}, source.token);
      } catch (error) {
        current.dispose();
        throw error;
      }
    });
    return new Disposable(() => { focus.dispose(); panel?.dispose(); });
  }

  return {webviewPanels, webviewSerializers, restorePanel, createWebviewPanel,
    registerWebviewPanelSerializer, registerWebviewViewProvider};
}

export { panelUUID };
