import type * as vscode from 'vscode';
import { api, languageSession } from './vscode_host.js';
import { EventEmitter } from './events.js';
import { CancellationTokenSource } from './vscode_prompts.js';
// A tree is owned by its extension host. Only display rows and opaque picker
// handles cross the process boundary, so provider objects retain their identity.
const extensionTrees = new Map();
class TreeItem {
  declare resourceUri: vscode.Uri;
  declare label: string | vscode.TreeItemLabel;
  declare collapsibleState: vscode.TreeItemCollapsibleState;

  constructor(value: string | vscode.TreeItemLabel | vscode.Uri, collapsibleState = 0) {
    if (typeof value === 'object' && 'scheme' in value) this.resourceUri = value;
    else this.label = value;
    this.collapsibleState = collapsibleState;
  }
}
type TreeRow<T> = {
  key: unknown;
  element: T;
  item: vscode.TreeItem;
  label: string;
  description?: string;
  resourceUri?: vscode.Uri;
  iconPath?: vscode.IconPath;
  branch: boolean;
  open: boolean;
};
type RevealOptions = { select?: boolean; focus?: boolean; expand?: boolean | number };
function createTreeView<T>(
  id: string,
  {
    treeDataProvider: provider,
    canSelectMany = false,
  }: { treeDataProvider: vscode.TreeDataProvider<T>; canSelectMany?: boolean },
) {
  if (extensionTrees.has(id)) throw new Error(`View already registered: ${id}`);
  const picker = api.window.createQuickPick();
  const byItem = new WeakMap<vscode.QuickPickItem, TreeRow<T>>();
  picker.canSelectMany = canSelectMany;
  picker.matchOnDescription = true;
  const events = Object.fromEntries(
    [
      'ExpandElement',
      'CollapseElement',
      'ChangeSelection',
      'ChangeVisibility',
      'ChangeCheckboxState',
    ].map((k) => [k, new EventEmitter()]),
  );
  const expanded = new Map<unknown, boolean>();
  let generation = 0,
    disposed = false,
    visible = false,
    selection: T[] = [],
    title = id,
    description = '';
  let message: string | { value: string } = '';
  const key = (element: T, item: vscode.TreeItem) => item.id ?? element;
  function select(rows: readonly TreeRow<T>[]) {
    const next = rows.map((r) => r.element);
    if (selection.length === next.length && selection.every((e, i) => e === next[i])) return;
    selection = next;
    events.ChangeSelection.fire({ selection });
  }
  function toggle(row: Pick<TreeRow<T>, 'key' | 'element'>, open: boolean) {
    expanded.set(row.key, open);
    events[open ? 'ExpandElement' : 'CollapseElement'].fire({ element: row.element });
  }
  async function refresh(
    target?: unknown,
    options: RevealOptions & { parents?: Set<unknown> } = {},
  ) {
    if (!visible || disposed) return;
    const pass = ++generation;
    picker.busy = true;
    const rows: TreeRow<T>[] = [];
    async function visit(parent: T | undefined, depth: number, extra: number) {
      for (const element of (await provider.getChildren(parent)) ?? []) {
        if (generation !== pass) return;
        const item = await provider.getTreeItem(element);
        if (!item) continue;
        const k = key(element, item);
        const branch = !!item.collapsibleState;
        const forced = options.parents?.has(k) || (k === target && options.expand);
        if (branch && (forced || extra > 0) && !expanded.get(k)) toggle({ key: k, element }, true);
        const open = branch && (expanded.get(k) ?? item.collapsibleState === 2);
        const label =
          (typeof item.label === 'string' ? item.label : item.label?.label) ??
          item.resourceUri?.path.split('/').pop() ??
          '';
        rows.push({
          element,
          key: k,
          item,
          branch,
          open,
          iconPath: typeof item.iconPath === 'string' ? api.Uri.file(item.iconPath) : item.iconPath,
          resourceUri: item.resourceUri,
          label: '  '.repeat(depth) + (branch ? (open ? '▾ ' : '▸ ') : '  ') + label,
          description: typeof item.description === 'string' ? item.description : undefined,
        });
        if (open)
          await visit(element, depth + 1, k === target ? Number(options.expand) - 1 : extra - 1);
      }
    }
    try {
      await visit(undefined, 0, 0);
      if (generation !== pass) return;
      picker.keys?.clear();
      for (const row of rows) byItem.set(row, row);
      picker.items = rows;
      const selected = rows.filter((r) => selection.includes(r.element));
      const found = rows.find((r) => r.key === target);
      if (found) picker.activeItems = [found];
      picker.selectedItems = found && options.select !== false ? [found] : selected;
      selectItems(picker.selectedItems);
    } finally {
      if (generation === pass) picker.busy = false;
    }
  }
  const report = (error: unknown) =>
    api.window.showErrorMessage(error instanceof Error ? error.message : String(error));
  function heading() {
    picker.title = [title, description].filter(Boolean).join(' · ');
    picker.placeholder = typeof message === 'string' ? message : message?.value;
  }
  function show() {
    if (disposed) throw new Error(`View disposed: ${id}`);
    if (!visible) {
      visible = true;
      heading();
      picker.show();
      events.ChangeVisibility.fire({ visible });
    }
  }
  picker.onDidHide(() => {
    generation++;
    visible = false;
    events.ChangeVisibility.fire({ visible });
  });
  function selectItems(items: vscode.QuickPickItem[]) {
    select(items.flatMap((item) => byItem.get(item) ?? []));
  }
  picker.onDidChangeSelection(selectItems);
  picker.onDidAccept(async () => {
    const row = byItem.get(picker.selectedItems[0] ?? picker.activeItems[0]);
    if (!row) return;
    try {
      select([row]);
      if (row.branch) {
        toggle(row, !row.open);
        await refresh(row.key);
      } else {
        const item =
          (await provider.resolveTreeItem?.(
            row.item,
            row.element,
            new CancellationTokenSource().token,
          )) ?? row.item;
        if (item.command)
          await api.commands.executeCommand(
            item.command.command,
            ...(item.command.arguments ?? []),
          );
        else if (item.resourceUri)
          await api.commands.executeCommand('vscode.open', item.resourceUri);
        if (item.command || item.resourceUri) picker.hide();
      }
    } catch (error) {
      report(error);
    }
  });
  const change = provider.onDidChangeTreeData?.(() => refresh().catch(report));
  const view = {
    onDidExpandElement: events.ExpandElement.event,
    onDidCollapseElement: events.CollapseElement.event,
    onDidChangeSelection: events.ChangeSelection.event,
    onDidChangeVisibility:
      /** @type {import('vscode').TreeView<unknown>['onDidChangeVisibility']} */ events
        .ChangeVisibility.event,
    onDidChangeCheckboxState: events.ChangeCheckboxState.event,
    get visible() {
      return visible;
    },
    get selection() {
      return selection;
    },
    get title() {
      return title;
    },
    set title(v) {
      title = v;
      heading();
    },
    get description() {
      return description;
    },
    set description(v) {
      description = v;
      heading();
    },
    get message() {
      return message;
    },
    set message(v) {
      message = v;
      heading();
    },
    async reveal(element: T, options: RevealOptions = {}) {
      show();
      const parents = new Set();
      for (
        let p = await provider.getParent?.(element);
        p != null;
        p = await provider.getParent?.(p)
      ) {
        const k = key(p, await provider.getTreeItem(p));
        if (parents.has(k)) throw new Error('Circular tree parent');
        parents.add(k);
      }
      await refresh(key(element, await provider.getTreeItem(element)), { ...options, parents });
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      generation++;
      change?.dispose();
      picker.dispose();
      for (const e of Object.values(events)) e.dispose();
      extensionTrees.delete(id);
      languageSession?.publishCommands();
    },
  };
  extensionTrees.set(id, async () => {
    const hidden = new Promise<void>((resolve) => {
      const sub = picker.onDidHide(() => {
        sub.dispose();
        resolve();
      });
    });
    show();
    try {
      await refresh();
      await hidden;
    } finally {
      picker.hide();
    }
  });
  languageSession?.publishCommands();
  return view;
}

export { TreeItem, createTreeView, extensionTrees };
