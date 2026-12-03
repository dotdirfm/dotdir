import test from 'node:test';
import assert from 'node:assert/strict';
import { mkdtempSync, writeFileSync, rmSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL, fileURLToPath } from 'node:url';
import childProcess from 'node:child_process';
import { createInterface } from 'node:readline';
import { randomUUID } from 'node:crypto';
import { once } from 'node:events';
const exe = process.env.DOTDIR_WEBVIEW_EXE;
test(
  'native script-disabled page rejects scripts and closes on EOF',
  { skip: !exe, timeout: 20000 },
  async (t) => {
    const p = childProcess.spawn(exe, ['--extension-webview']);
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
    class E {
      handlers = [];
      event = (f) => this.handlers.push(f);
      fire(v) {
        for (const f of this.handlers) f(v);
      }
      dispose() {}
    }
    const code = readFileSync(new URL('../src/extension_webviews.mjs', import.meta.url), 'utf8').replace(
      /^import .*$/m,
      '',
    );
    const { create, receive } = Function(
      'panelUUID',
      'childProcess',
      'createInterface',
      'EventEmitter',
      'commandLog',
      'extensions',
      'api',
      'Uri',
      'windowEvent',
      code + ';return {create:createWebviewPanel, receive:(host,event)=>webviewPanels.get(host)?.(event)}',
    )(
      randomUUID,
      childProcess,
      createInterface,
      E,
      { getStore: () => 1, run: (_, callback) => callback() },
      new Map(),
      { workspace: { isTrusted: false }, window: { showErrorMessage: console.error } },
      { parse: (x) => x },
      (event) => {
        if (event.action === 'open') queueMicrotask(() => receive(event.host, { event: 'fallback' }));
      },
    );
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
