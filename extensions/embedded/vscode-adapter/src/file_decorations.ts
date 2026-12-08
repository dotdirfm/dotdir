import type * as vscode from 'vscode';
import { Disposable, commandLog } from './events.js';
import { windowEvent } from './extension_window.js';
import { CancellationTokenSource } from './vscode_prompts.js';
import { Uri, languageSession, workspaceDirectory } from './vscode_host.js';
import { sep } from 'node:path';
class FileDecoration {
  declare badge: string;
  declare tooltip: string;
  declare color: vscode.ThemeColor;

  constructor(badge: string, tooltip: string, color: vscode.ThemeColor) {
    Object.assign(this, { badge, tooltip, color });
  }
}
const decorationProviders = new Map();
let nextFileDecoration = 0;
function registerFileDecorationProvider(provider: vscode.FileDecorationProvider) {
  const handle = ++nextFileDecoration,
    owner = commandLog.getStore();
  let visible = new Set<string>(),
    scheduled = false,
    generation = 0;
  const pending = new Map(),
    results = new Map();
  function emit(action: string, data: Record<string, unknown> = {}) {
    windowEvent({ kind: 'fileDecorations', handle, action, generation, ...data });
  }
  function publish() {
    if (scheduled) return;
    scheduled = true;
    setImmediate(() => {
      scheduled = false;
      if (decorationProviders.has(handle)) emit('update', { items: [...results.values()] });
    });
  }
  function cancel(path: string) {
    const source = pending.get(path);
    pending.delete(path);
    source?.cancel();
    source?.dispose();
  }
  async function request(path: string) {
    cancel(path);
    const source = new CancellationTokenSource();
    pending.set(path, source);
    let value;
    try {
      value = await commandLog.run(owner!, () =>
        provider.provideFileDecoration(Uri.file(path), source.token),
      );
    } catch (error) {
      if (!source.token.isCancellationRequested) console.warn(String(error));
    }
    if (pending.get(path) !== source) return;
    pending.delete(path);
    source.dispose();
    results.delete(path);
    if (value && (visible.has(path) || (value.propagate && hasVisibleParent(path))))
      results.set(path, {
        path,
        badge: typeof value.badge === 'string' ? value.badge : undefined,
        tooltip: typeof value.tooltip === 'string' ? value.tooltip : undefined,
        color: value.color?.id,
        propagate: !!value.propagate,
      });
    publish();
  }
  function clear() {
    visible.clear();
    for (const path of pending.keys()) cancel(path);
    results.clear();
  }
  function register() {
    clear();
    generation++;
    emit('register', {
      roots: languageSession
        ? languageSession.folders.map((f) => f.uri.fsPath)
        : workspaceDirectory
          ? [workspaceDirectory]
          : [],
    });
  }
  function hasVisibleParent(path: string) {
    for (const parent of visible) {
      const prefix = parent.endsWith(sep) ? parent : parent + sep;
      if (path.startsWith(prefix)) return true;
    }
    return false;
  }
  function paths(event: { generation: number; paths: string[] }) {
    if (event.generation !== generation) return;
    const previous = visible;
    visible = new Set(event.paths);
    for (const path of pending.keys()) if (!visible.has(path)) cancel(path);
    for (const [path, item] of results)
      if (!visible.has(path) && !(item.propagate && hasVisibleParent(path))) results.delete(path);
    for (const path of visible) if (!previous.has(path)) void request(path);
    publish();
  }
  const subscription = provider.onDidChangeFileDecorations?.((uris) => {
    const changed =
      uris == null
        ? new Set([...visible, ...results.keys()])
        : new Set(
            ([] as vscode.Uri[])
              .concat(uris)
              .filter((u) => u.scheme === 'file')
              .map((u) => u.fsPath),
          );
    for (const path of changed) if (visible.has(path) || hasVisibleParent(path)) void request(path);
  });
  const registration = new Disposable(() => {
    if (!decorationProviders.delete(handle)) return;
    subscription?.dispose();
    clear();
    emit('remove');
  });
  decorationProviders.set(handle, { paths, register, owner, registration });
  register();
  return registration;
}

export { FileDecoration, decorationProviders, registerFileDecorationProvider };
