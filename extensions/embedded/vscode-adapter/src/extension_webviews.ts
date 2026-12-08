import type * as vscode from 'vscode';
import { randomUUID as panelUUID } from 'node:crypto';

interface WebviewServices {
  childProcess: typeof import('node:child_process');
  createInterface: typeof import('node:readline').createInterface;
  EventEmitter: typeof import('./events.js').EventEmitter;
  commandLog: typeof import('./events.js').commandLog;
  extensions: Map<string, { metadata: { extensionUri: vscode.Uri; packageJSON: any } }>;
  ownerId(): string;
  getApi(): {
    workspace: { isTrusted: boolean; workspaceFolders?: readonly vscode.WorkspaceFolder[] };
    window: { showErrorMessage(message: string): unknown };
    commands: {
      registerCommand(
        name: string,
        handler: (...args: any[]) => unknown,
        receiver?: unknown,
      ): vscode.Disposable;
    };
  };
  Uri: typeof import('./vscode_host.js').Uri;
  windowEvent(event: Record<string, unknown>): void;
  Disposable: typeof import('./events.js').Disposable;
  CancellationTokenSource: typeof import('./vscode_prompts.js').CancellationTokenSource;
  registerOwnedProvider: typeof import('./vscode_host.js').registerOwnedProvider;
  quickIcon: typeof import('./extension_icons.js').quickIcon;
}
export function createWebviewService({
  childProcess,
  createInterface,
  EventEmitter,
  commandLog,
  extensions,
  ownerId,
  getApi,
  Uri,
  windowEvent,
  Disposable,
  CancellationTokenSource,
  registerOwnedProvider,
  quickIcon,
}: WebviewServices) {
  const webviewPanels = new Map();
  async function restorePanel(data: any, activate: () => Promise<unknown>) {
    const { extension, viewType, title, column, state, restore } = data;
    let panel: ReturnType<typeof createWebviewPanel> | undefined;
    try {
      await activate();
      const entry = webviewSerializers.get(viewType);
      if (!entry || entry.owner !== extension) throw Error('No matching serializer');
      await commandLog.run(extension, async () => {
        panel = createWebviewPanel(viewType, title, column, {}, data);
        await entry.provider.deserializeWebviewPanel(panel, state);
      });
    } catch {
      windowEvent({ kind: 'webview', host: restore, action: 'restoreFailed' });
      panel?.dispose();
    }
  }
  const webviewSerializers = new Map();
  const serializerListeners = new Set<() => void>();
  function registerWebviewPanelSerializer(
    viewType: string,
    serializer: vscode.WebviewPanelSerializer,
  ) {
    const registration = registerOwnedProvider(
      webviewSerializers,
      viewType,
      serializer,
      'Webview serializer',
    );
    for (const notify of serializerListeners) notify();
    return new Disposable(() => {
      registration.dispose();
      for (const notify of serializerListeners) notify();
    });
  }
  function createWebviewPanel(
    viewType: string,
    title: string,
    column: any,
    options: Record<string, any> = {},
    restoration?: any,
  ) {
    const custom = options.dotdirCustom;
    const owner = ownerId();
    const root = extensions.get(owner)?.metadata.extensionUri;
    const host = panelUUID().replaceAll('-', '');
    const origin = process.platform === 'win32' ? 'http://dotdir.' + host : 'dotdir://' + host;
    const messages = new EventEmitter(),
      changed = new EventEmitter(),
      closed = new EventEmitter<void>();
    let savedState = restoration?.state;
    let iconPath: vscode.IconPath | undefined;
    let embedded = true;
    let launched = false,
      visible = true;
    let html = '',
      child:
        | import('node:child_process').ChildProcessByStdio<
            import('node:stream').Writable,
            import('node:stream').Readable,
            null
          >
        | undefined,
      disposed = false,
      ready = false,
      active = false,
      queue: any[] = [],
      viewColumn = column?.viewColumn ?? column;
    const sendToTab = (action: string, data: Record<string, any> = {}) =>
      windowEvent({ kind: 'webview', host, action, ...data });
    const write = (data: any) => {
      if (embedded) {
        const { kind, ...body } = data;
        if (launched) sendToTab(kind, body);
      } else if (child?.stdin.writable) child.stdin.write(JSON.stringify(data) + '\n');
    };
    const updateSerializer = () => {
      if (embedded && launched && !disposed && owner)
        sendToTab('serializer', {
          owner,
          serializable: webviewSerializers.get(viewType)?.owner === owner,
          value: savedState,
        });
    };
    serializerListeners.add(updateSerializer);
    function launch() {
      if (disposed || launched) return;
      launched = true;
      const roots = options.localResourceRoots ?? [
        root,
        ...(getApi().workspace.isTrusted
          ? (getApi().workspace.workspaceFolders ?? []).map((f) => f.uri)
          : []),
      ];
      const config = {
        host,
        savedState,
        custom: !!custom,
        title,
        html,
        scripts: !!options.enableScripts,
        roots: roots.filter((r: any) => r?.scheme === 'file').map((r: any) => r.fsPath),
      };
      if (embedded) {
        sendToTab('open', {
          owner,
          restore: restoration?.restore,
          serializable: webviewSerializers.get(viewType)?.owner === owner && !!owner,
          config,
          icon: quickIcon(iconPath),
          viewType,
          column: viewColumn,
          customHandle: custom,
        });
        return;
      }
      const processHandle = (child = childProcess.spawn(
        process.env.DOTDIR_WEBVIEW_EXE!,
        ['--extension-webview'],
        { stdio: ['pipe', 'pipe', 'ignore'], windowsHide: true },
      ));
      processHandle.stdin.on('error', () => {});
      function exit(failed: boolean) {
        if (child !== processHandle || disposed) return;
        if (failed) getApi().window.showErrorMessage('Could not open webview: ' + title);
        panel.dispose();
      }
      processHandle.once('error', () => exit(true));
      processHandle.once('exit', (code: number) => exit(code !== 0));
      createInterface({ input: processHandle.stdout }).on('line', (line: string) => {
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
    function receive(event: any) {
      if (disposed) return;
      if (event.event === 'saveState' && options.enableScripts) {
        savedState = event.value;
        if (embedded) sendToTab('saveState', { value: savedState });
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
      if (event.event === 'requestClose')
        (panel as typeof panel & { requestClose?: () => void }).requestClose?.();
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
      asWebviewUri(uri: vscode.Uri) {
        if (uri.scheme !== 'file') return uri;
        const url = new URL(uri.toString());
        return Uri.parse(origin + '/resource' + url.pathname + url.search + url.hash);
      },
      onDidReceiveMessage: messages.event,
      async postMessage(value: any) {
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
      get iconPath() {
        return iconPath;
      },
      set iconPath(value) {
        if (disposed) return;
        iconPath = value;
        if (embedded && launched) sendToTab('icon', { value: quickIcon(value) });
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
      reveal(column: any, preserveFocus: any) {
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
    webviewPanels.set(host, (event: any) => commandLog.run(owner, () => receive(event)));
    queueMicrotask(launch);
    return panel as typeof panel & { requestClose?: () => void };
  }

  // A contributed sidebar webview gets one reusable panel tab in DotDir.
  function registerWebviewViewProvider(id: string, provider: vscode.WebviewViewProvider) {
    const owner = extensions.get(ownerId());
    const views = Object.values(owner!.metadata.packageJSON.contributes?.views ?? {}).flat();
    const title =
      (views as { id: string; name: string }[]).find((view) => view.id === id)?.name ?? id;
    let panel: ReturnType<typeof createWebviewPanel> | undefined;
    const focus = getApi().commands.registerCommand(id + '.focus', async (options) => {
      if (panel) return panel.reveal(undefined, options?.preserveFocus);
      const current = (panel = createWebviewPanel(id, title, { viewColumn: -1 }, {}));
      const visibility = new EventEmitter<void>();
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
        viewType: id,
        webview: current.webview,
        get title() {
          return current.title;
        },
        set title(value) {
          current.title = value ?? title;
        },
        get visible() {
          return current.visible;
        },
        onDidChangeVisibility: visibility.event,
        onDidDispose: current.onDidDispose,
        show: (preserve: any) => current.reveal(undefined, preserve),
      };
      try {
        await provider.resolveWebviewView(view, { state: undefined }, source.token);
      } catch (error) {
        current.dispose();
        throw error;
      }
    });
    return new Disposable(() => {
      focus.dispose();
      panel?.dispose();
    });
  }

  return {
    webviewPanels,
    webviewSerializers,
    restorePanel,
    createWebviewPanel,
    registerWebviewPanelSerializer,
    registerWebviewViewProvider,
  };
}

export { panelUUID };
