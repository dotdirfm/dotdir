import { randomUUID as panelUUID } from 'node:crypto';
const webviewPanels = new Set();
function createWebviewPanel(viewType, title, column, options = {}) {
  const custom = options.dotdirCustom;
  const owner = commandLog.getStore() ?? current?.extensionId;
  const root = extensions.get(owner)?.metadata.extensionUri;
  const host = panelUUID().replaceAll('-', '');
  const origin = process.platform === 'win32' ? 'http://dotdir.' + host : 'dotdir://' + host;
  const messages = new EventEmitter(),
    changed = new EventEmitter(),
    closed = new EventEmitter();
  let html = '',
    child,
    disposed = false,
    ready = false,
    active = false,
    queue = [],
    viewColumn = column?.viewColumn ?? column;
  const write = (data) => child?.stdin.writable && child.stdin.write(JSON.stringify(data) + '\n');
  function launch() {
    if (disposed || child) return;
    const roots = options.localResourceRoots ?? [
      root,
      ...(api.workspace.isTrusted ? (api.workspace.workspaceFolders ?? []).map((f) => f.uri) : []),
    ];
    const processHandle = (child = childProcess.spawn(
      process.env.DOTDIR_WEBVIEW_EXE,
      ['--extension-webview'],
      { stdio: ['pipe', 'pipe', 'ignore'], windowsHide: true },
    ));
    processHandle.stdin.on('error', () => {});
    function exit(failed) {
      if (child !== processHandle || disposed) return;
      if (failed) api.window.showErrorMessage('Could not open webview: ' + title);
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
    });
    write({
      host,
      custom,
      title,
      html,
      scripts: !!options.enableScripts,
      roots: roots.filter((r) => r?.scheme === 'file').map((r) => r.fsPath),
    });
  }
  const webview = {
    cspSource: origin,
    get options() {
      return options;
    },
    set options(value) {
      options = value;
      if (child) {
        child.stdin.end();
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
      if (child) {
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
    get title() {
      return title;
    },
    set title(value) {
      title = value;
      write({ kind: 'title', value });
    },
    get visible() {
      return !disposed;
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
      viewColumn = column ?? viewColumn;
      launch();
      write({ kind: 'reveal', preserveFocus });
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      active = false;
      queue = [];
      webviewPanels.delete(panel);
      child?.stdin.end();
      closed.fire();
      closed.dispose();
      messages.dispose();
      changed.dispose();
    },
  };
  webviewPanels.add(panel);
  queueMicrotask(launch);
  return panel;
}
