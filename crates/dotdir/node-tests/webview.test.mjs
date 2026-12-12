import { createWebviewService } from '../../../extensions/marketplace/vscode-adapter/src/extension_webviews.ts';
import { quickIcon } from '../../../extensions/marketplace/vscode-adapter/src/extension_icons.ts';
import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import childProcess from 'node:child_process';
import { createInterface } from 'node:readline';
import { randomUUID } from 'node:crypto';
import { once } from 'node:events';
const exe = process.env.DOTDIR_WEBVIEW_EXE;
const env = { ...process.env, DOTDIR_TEST_HIDE_WEBVIEWS: '1' };
test(
  'native script-disabled page rejects scripts and closes on EOF',
  { skip: !exe, timeout: 20000 },
  async (t) => {
    const p = childProcess.spawn(exe, ['--extension-webview'], { env });
    t.after(() => p.kill());
    const lines = createInterface({ input: p.stdout });
    const messages = [];
    lines.on('line', (line) => messages.push(JSON.parse(line)));
    const exit = once(p, 'exit');
    const ready = new Promise((resolve) =>
      lines.on('line', (line) => {
        if (JSON.parse(line).event === 'ready') resolve();
      }),
    );
    p.stdin.write(
      JSON.stringify({
        host: randomUUID().replaceAll('-', ''),
        roots: [],
        scripts: false,
        html: '<script>window.ipc.postMessage(JSON.stringify({event:"message"}))</script>',
      }) + '\n',
    );
    await ready;
    p.stdin.end();
    assert.equal((await exit)[0], 0);
    assert.ok(!messages.some((m) => m.event === 'message'));
  },
);
test(
  'native panel resource, CSP, queued message, HTML replacement and disposal',
  { skip: !exe, timeout: 25000 },
  async (t) => {
    const dir = mkdtempSync(join(tmpdir(), 'panel-'));
    t.after(() => rmSync(dir, { recursive: true, force: true }));
    writeFileSync(
      join(dir, 'local file.js'),
      "const api=acquireVsCodeApi();window.addEventListener('message',e=>api.postMessage(e.data));api.postMessage('loaded')",
    );
    const { create, receive } = panelHost((event) => {
      if (event.action === 'open') queueMicrotask(() => receive(event.host, { event: 'fallback' }));
    }, { spawn: (file, args, options) => childProcess.spawn(file, args, { ...options, env }) });
    const panel = create('fixture', 'DotDir Webview Test', 1, {
      enableScripts: true,
      localResourceRoots: [{ scheme: 'file', fsPath: dir }],
    });
    t.after(() => panel.dispose());
    const w = panel.webview;
    const url = w.asWebviewUri({
      scheme: 'file',
      toString: () => pathToFileURL(join(dir, 'local file.js')).href,
    });
    const seen = [];
    const done = new Promise((resolve) =>
      w.onDidReceiveMessage((v) => {
        seen.push(v);
        if (v === 'pong') w.html = '<script>acquireVsCodeApi().postMessage("updated")</script>';
        if (v === 'updated') resolve();
      }),
    );
    w.html =
      '<meta http-equiv="Content-Security-Policy" content="default-src ' +
      w.cspSource +
      '"><script src="' +
      url +
      '"></script><script>acquireVsCodeApi().postMessage("blocked")</script>';
    panel.reveal();
    await w.postMessage('pong');
    await done;
    assert.deepEqual(seen, ['loaded', 'pong', 'updated']);
    panel.dispose();
    assert.equal(await w.postMessage('late'), false);
  },
);

function panelHost(send, transport, commands) {
  class E {
    handlers = [];
    event = (f) => this.handlers.push(f);
    fire(v) {
      for (const f of this.handlers) f(v);
    }
    dispose() {}
  }
  const service = createWebviewService({
    childProcess: transport, createInterface, EventEmitter: E,
    commandLog: {run: (_, callback) => callback()}, ownerId: () => 1,
    extensions: new Map([[1, {metadata:{packageJSON:{contributes:{views:{sidebar:[{id:'graph', name:'History'}]}}}}}]]),
    getApi: () => ({commands, workspace:{isTrusted:false}, window:{showErrorMessage:console.error}}),
    Uri: {parse: x => x}, windowEvent: send, quickIcon,
    Disposable: class { constructor(dispose) { this.dispose = dispose; } },
    CancellationTokenSource: class { cancel() {} dispose() {} },
    registerOwnedProvider: () => assert.fail('unexpected serializer'),
  });
  return {
    create: service.createWebviewPanel,
    receive: (host,event) => service.webviewPanels.get(host)?.(event),
    register: service.registerWebviewViewProvider,
  };
}

test('embedded tab queues messages, reveals the existing panel and disposes without a helper', async () => {
  const events = [];
  const { create, receive } = panelHost((event) => events.push(event), {
    spawn: () => assert.fail('embedded tabs must not launch a separate window'),
  });
  const panel = create('graph', 'Graph', 1, { enableScripts: true });
  panel.webview.html = '<main>Graph</main>';
  await panel.webview.postMessage('queued');
  assert.deepEqual(events.map(e => e.action), ['open']);
  const { host, config } = events[0];
  assert.equal(config.html, '<main>Graph</main>');
  receive(host, { event: 'ready' });
  assert.equal(events[1].value, 'queued');
  panel.iconPath = {light: {scheme: 'file', fsPath: '/light.svg'}, dark: '/dark.svg'};
  assert.deepEqual(events.at(-1).value, {name: undefined, light: '/light.svg', dark: '/dark.svg'});
  panel.reveal();
  panel.dispose();
  assert.deepEqual(events.map(e => e.action), ['open', 'post', 'icon', 'reveal', 'dispose']);
  assert.ok(events.every(e => e.host === host));
  assert.equal(await panel.webview.postMessage('late'), false);
});

test('sidebar views reuse their tab and resolve again after close', async () => {
  const events = [];
  const commands = new Map();
  const host = panelHost(event => events.push(event), undefined, {
    registerCommand(id, fn) {
      commands.set(id, fn);
      return { dispose: () => commands.delete(id) };
    },
  });
  let resolves = 0;
  const registration = host.register('graph', {
    resolveWebviewView(view) {
      resolves++;
      view.webview.options = { enableScripts: true };
      view.webview.html = '<main>History</main>';
    },
  });
  const focus = commands.get('graph.focus');
  await focus();
  await focus();
  assert.equal(resolves, 1);
  assert.equal(events[0].config.title, 'History');
  assert.equal(events[0].config.scripts, true);
  assert.deepEqual(events.map(e => e.action), ['open', 'reveal']);
  host.receive(events[0].host, { event: 'closed' });
  await focus();
  assert.equal(resolves, 2);
  registration.dispose();
  assert.equal(commands.size, 0);
  assert.equal(events.at(-1).action, 'dispose');
});

test('malformed state frames cannot change panel visibility or column', async () => {
  const events = [];
  const {create, receive} = panelHost(event => events.push(event));
  const panel = create('graph', 'Graph', 1, {});
  await Promise.resolve();
  const {host} = events[0];
  receive(host, null);
  receive(host, {event: 'state', visible: false, active: 'false', column: '2'});
  assert.equal(panel.visible, true);
  assert.equal(panel.viewColumn, 1);
  receive(host, {event: 'state', visible: false, active: false, column: 2});
  assert.equal(panel.visible, false);
  assert.equal(panel.viewColumn, 2);
  panel.dispose();
});
