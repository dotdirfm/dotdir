import type * as vscode from 'vscode';
import { Disposable, commandLog } from './events.js';
import { windowEvent } from './extension_window.js';
import { CancellationTokenSource } from './vscode_prompts.js';
import { Uri, api } from './vscode_host.js';
import { basename } from 'node:path';
import { quickIcon } from './extension_icons.js';
// Keep provider instances, opaque cursors and command arguments in their owning host.
class TimelineItem {
  declare label?: string;
  declare resourceUri?: vscode.Uri;
  declare timestamp: number;

  constructor(resource: string | vscode.Uri, timestamp: number) {
    if (typeof resource === 'string') this.label = resource;
    else this.resourceUri = resource;
    this.timestamp = timestamp;
  }
}
const TimelineTriggerKind = Object.freeze({ Invoke: 1, Automatic: 2, 1: 'Invoke', 2: 'Automatic' });
type Source = {
  id: string;
  label: string;
  owner: string | undefined;
  schemes: readonly string[];
  items: Map<number, vscode.TimelineItem>;
  cursor?: string;
  pending?: CancellationTokenSource;
} & (
  | { workspace: true; provider: vscode.WorkspaceTimelineProvider }
  | { workspace: false; provider: vscode.TimelineProvider }
);
type HistoryEvent = { view: number } & (
  | { action: 'open'; workspace: boolean; uri?: string | null }
  | { action: 'close' }
  | { action: 'more'; handle: number }
  | { action: 'run'; handle: number; key: number; command?: string }
);
const histories = new Map<number, Source>();
let historyHandle = 0,
  historyItem = 0,
  historyView: { id: number; workspace: boolean; uri?: vscode.Uri } | undefined;
function withOwner<T>(owner: string | undefined, callback: () => T): T {
  return owner === undefined ? commandLog.exit(callback) : commandLog.run(owner, callback);
}
function registerTimeline(
  id: string,
  label: string,
  schemes: string | readonly string[],
  registration: vscode.WorkspaceTimelineProvider | vscode.TimelineProvider,
) {
  const handle = ++historyHandle;
  const owner = commandLog.getStore();
  const source: Source = {
    id,
    label,
    owner,
    schemes: typeof schemes === 'string' ? [schemes] : schemes,
    items: new Map(),
    ...('provideWorkspaceTimeline' in registration
      ? { workspace: true, provider: registration }
      : { workspace: false, provider: registration }),
  };
  histories.set(handle, source);
  const change = source.workspace
    ? source.provider.onDidChangeWorkspaceTimeline
    : source.provider.onDidChangeTimeline;
  const listener = change?.((uris: vscode.Uri | vscode.Uri[] | void) => {
    if (
      !historyView ||
      (!source.workspace &&
        uris != null &&
        !([] as vscode.Uri[])
          .concat(uris)
          .some((u) => u.toString() === historyView?.uri?.toString()))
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
function cancelHistory(source: Source) {
  const pending = source.pending;
  source.pending = undefined;
  pending?.cancel();
  pending?.dispose();
}
async function readHistory(handle: number, more: boolean, triggerKind: vscode.TimelineTriggerKind) {
  const source = histories.get(handle),
    view = historyView;
  if (!source || !view || source.workspace !== view.workspace) return;
  if (!source.workspace && !source.schemes.some((s: string) => s === '*' || s === view.uri?.scheme))
    return;
  if (more && (source.pending || source.cursor == null)) return;
  cancelHistory(source);
  const token = new CancellationTokenSource();
  source.pending = token;
  const publish = (data: Record<string, unknown>) =>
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
    const page = await withOwner(source.owner, () =>
      source.workspace
        ? source.provider.provideWorkspaceTimeline(options, token.token)
        : view.uri
          ? source.provider.provideTimeline(view.uri, options, token.token)
          : undefined,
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
        tooltip: typeof item.tooltip === 'string' ? item.tooltip : item.tooltip?.value,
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
function receiveHistory(event: HistoryEvent) {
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
  if (!historyView || event.view !== historyView.id) return;
  if (event.action === 'more')
    return void readHistory(event.handle, true, TimelineTriggerKind.Invoke);
  const source = histories.get(event.handle),
    item = source?.items.get(event.key);
  if (!source || !item) return;
  const command = event.command ?? item.command?.command;
  if (!command) return;
  const args = event.command ? [item, historyView.uri, source.id] : (item.command?.arguments ?? []);
  void withOwner(source.owner, async () => {
    try {
      await api.commands.executeCommand(command, ...args);
    } catch (error) {
      await api.window.showErrorMessage(String(error));
    }
  });
}

export { TimelineItem, TimelineTriggerKind, receiveHistory, registerTimeline };
