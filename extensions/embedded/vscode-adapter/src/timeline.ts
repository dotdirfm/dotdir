import type * as vscode from 'vscode';
import { Disposable, commandLog } from './events.js';
import { windowEvent } from './extension_window.js';
import { CancellationTokenSource } from './vscode_prompts.js';
import { Uri, api } from './vscode_host.js';
import { basename } from 'node:path';
import { quickIcon } from './extension_icons.js';
// Keep provider instances, opaque cursors and command arguments in their owning host.
class TimelineItem {
  declare label: string;
  declare resourceUri: vscode.Uri;
  declare timestamp: number;

  constructor(resource: string, timestamp: number) {
    if (typeof resource === 'string') this.label = resource;
    else this.resourceUri = resource;
    this.timestamp = timestamp;
  }
}
const TimelineTriggerKind = Object.freeze({ Invoke: 1, Automatic: 2, 1: 'Invoke', 2: 'Automatic' });
const histories = new Map();
let historyHandle = 0,
  historyItem = 0,
  historyView: any;
function registerTimeline(
  id: string,
  label: string,
  schemes: any,
  provider: any,
  workspace: boolean,
) {
  const handle = ++historyHandle;
  const source = {
    id,
    label,
    schemes: [].concat(schemes),
    provider,
    workspace,
    owner: commandLog.getStore(),
    items: new Map(),
  };
  histories.set(handle, source);
  const change = workspace ? provider.onDidChangeWorkspaceTimeline : provider.onDidChangeTimeline;
  const listener = change?.((uris: vscode.Uri[]) => {
    if (
      !historyView ||
      (!workspace &&
        uris != null &&
        !([] as vscode.Uri[])
          .concat(uris)
          .some((u) => u.toString() === historyView.uri?.toString()))
    )
      return;
    void readHistory(handle, false, TimelineTriggerKind.Automatic);
  });
  if (historyView) void readHistory(handle, false, TimelineTriggerKind.Automatic);
  return new Disposable(() => {
    if (!histories.delete(handle)) return;
    listener?.dispose();
    cancelHistory(source);
    if (historyView) windowEvent({ kind: 'timeline', view: historyView.id, handle, remove: true });
  });
}
function cancelHistory(source: any) {
  const pending = source.pending;
  source.pending = undefined;
  pending?.cancel();
  pending?.dispose();
}
async function readHistory(handle: number, more: boolean, triggerKind: number) {
  const source = histories.get(handle),
    view = historyView;
  if (!source || !view || source.workspace !== view.workspace) return;
  if (!source.workspace && !source.schemes.some((s: string) => s === '*' || s === view.uri?.scheme))
    return;
  if (more && (source.pending || source.cursor == null)) return;
  cancelHistory(source);
  const token = new CancellationTokenSource();
  source.pending = token;
  const publish = (data: any) =>
    windowEvent({
      kind: 'timeline',
      view: view.id,
      handle,
      label: source.label,
      source: source.id,
      ...data,
    });
  publish({ busy: true });
  try {
    const options = { limit: 50, triggerKind, cursor: more ? source.cursor : undefined };
    const page = await commandLog.run(source.owner, () =>
      source.workspace
        ? source.provider.provideWorkspaceTimeline(options, token.token)
        : source.provider.provideTimeline(view.uri, options, token.token),
    );
    if (source.pending !== token) return;
    if (!more) source.items.clear();
    source.cursor = page?.cursor;
    for (const item of page?.items ?? []) {
      const key = ++historyItem;
      if (item.id != null)
        for (const [old, previous] of source.items)
          if (previous.id === item.id) source.items.delete(old);
      source.items.set(key, item);
    }
    publish({
      more: source.cursor != null,
      items: [...source.items].map(([key, item]) => ({
        key,
        label: item.label ?? basename(item.resourceUri?.path ?? ''),
        timestamp: item.timestamp,
        description: item.description,
        tooltip: item.tooltip?.value ?? item.tooltip,
        icon: quickIcon(item.iconPath),
        context: item.contextValue,
        action: !!item.command,
      })),
    });
  } catch (error) {
    if (source.pending === token) publish({ error: String(error) });
  } finally {
    if (source.pending === token) source.pending = undefined;
    token.dispose();
  }
}
function receiveHistory(event: any) {
  if (event.action === 'open' || event.action === 'close') {
    if (event.action === 'close' && historyView?.id !== event.view) return;
    historyView = undefined;
    for (const source of histories.values()) {
      cancelHistory(source);
      source.items.clear();
      source.cursor = undefined;
    }
    if (event.action === 'open') {
      historyView = {
        id: event.view,
        workspace: event.workspace,
        uri: event.uri ? Uri.parse(event.uri) : undefined,
      };
      for (const handle of histories.keys())
        void readHistory(handle, false, TimelineTriggerKind.Invoke);
    }
    return;
  }
  if (event.view !== historyView?.id) return;
  if (event.action === 'more')
    return void readHistory(event.handle, true, TimelineTriggerKind.Invoke);
  const source = histories.get(event.handle),
    item = source?.items.get(event.key);
  if (!item) return;
  const command = event.command ?? item.command?.command;
  if (!command) return;
  const args = event.command ? [item, historyView.uri, source.id] : (item.command.arguments ?? []);
  void commandLog.run(source.owner, async () => {
    try {
      await api.commands.executeCommand(command, ...args);
    } catch (error) {
      await api.window.showErrorMessage(String(error));
    }
  });
}

export { TimelineItem, TimelineTriggerKind, receiveHistory, registerTimeline };
