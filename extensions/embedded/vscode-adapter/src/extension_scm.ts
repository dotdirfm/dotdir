import type * as vscode from 'vscode';
import { EventEmitter, commandLog } from './events.js';
import { makeStatusItem } from './extension_window.js';
import { api } from './vscode_host.js';
import { showInputBox } from './vscode_prompts.js';
import { createTreeView, extensionTrees } from './extension_trees.js';
// Each repository owns its groups, selection and draft, even when multiple
// repositories publish resources with identical relative paths.
const repositories = new Set<any>();
let repositorySerial = 0;
function createSourceControl(id: string, label: string, rootUri: vscode.Uri) {
  const owner = commandLog.getStore();
  const key = 'dotdir.scm.' + ++repositorySerial;
  const groups = new Set<any>(),
    changed = new EventEmitter(),
    selected = new EventEmitter();
  const status = makeStatusItem(key, 1, 0, undefined, rootUri?.fsPath);
  const commandItems: any[] = [];
  let statusBarCommands: any;
  const subscriptions: { dispose(): void }[] = [];
  const progress = new Map();
  let disposed = false,
    count: number | undefined,
    draft = '',
    accept: any,
    action: any,
    view: any;
  const inputBox: vscode.SourceControlInputBox & {
    validateInput?: (text: string, position: number) => Promise<{ message: string } | undefined>;
  } = {
    enabled: true,
    visible: true,
    placeholder: 'Commit message',
    get value() {
      return draft;
    },
    set value(text) {
      draft = String(text);
      refresh();
    },
  };
  const edit: Record<string, any> = {},
    submit: Record<string, any> = {};
  const command = (suffix: string, run: any) => {
    const name = key + '.' + suffix;
    subscriptions.push(api.commands.registerCommand(name, run));
    return { command: name, title: suffix };
  };
  const editCommand = command('message', async () => {
    if (!inputBox.enabled) return;
    const text = await showInputBox({
      title: label,
      value: draft,
      placeHolder: inputBox.placeholder,
      validateInput: async (value) =>
        (await inputBox.validateInput?.(value, value.length))?.message,
    });
    if (text !== undefined) inputBox.value = text;
  });
  const submitCommand = command('accept', async () => {
    const cmd = action?.command ?? accept;
    if (cmd && inputBox.enabled && action?.enabled !== false)
      await api.commands.executeCommand(cmd.command, ...(cmd.arguments ?? []));
  });
  function refresh() {
    if (disposed || !view) return;
    const n = count ?? [...groups].reduce((sum, g) => sum + g.resourceStates.length, 0);
    const busy = [...progress.values()].at(-1);
    status.text = (busy ? '$(sync~spin) ' : '$(source-control) ') + label + ' ' + n;
    status.tooltip = [rootUri?.fsPath, busy].filter(Boolean).join(' · ');
    view.description = busy ?? rootUri?.fsPath;
    changed.fire(undefined);
  }
  const provider = {
    onDidChangeTreeData: changed.event,
    getChildren(group: any) {
      if (group) return group.resourceStates;
      return [
        ...(inputBox.visible ? [edit] : []),
        ...(action?.command || accept ? [submit] : []),
        ...[...groups].filter((g) => !g.hideWhenEmpty || g.resourceStates.length),
      ];
    },
    getTreeItem(row: any) {
      if (row === edit)
        return {
          label: draft || inputBox.placeholder,
          description: 'Edit message',
          command: editCommand,
        };
      if (row === submit)
        return {
          label: action?.command?.title ?? accept?.title ?? 'Commit',
          command: submitCommand,
        };
      if (groups.has(row))
        return {
          id: row.id,
          label: row.label,
          description: String(row.resourceStates.length),
          collapsibleState: 2,
        };
      return {
        resourceUri: row.resourceUri,
        description: row.decorations?.tooltip,
        iconPath: row.decorations?.iconPath,
        command: row.command,
      };
    },
  };
  view = createTreeView(key, { treeDataProvider: provider });
  view.title = label;
  const repo = {
    id,
    label,
    rootUri,
    inputBox,
    get selected() {
      return view.visible;
    },
    onDidChangeSelection: selected.event,
    get statusBarCommands() {
      return statusBarCommands;
    },
    set statusBarCommands(commands) {
      if (disposed) return;
      statusBarCommands = commands;
      const entries = commands ?? [];
      while (commandItems.length > entries.length) commandItems.pop().dispose();
      entries.forEach((entry: any, index: number) => {
        const item = (commandItems[index] ??= makeStatusItem(
          key + '.status.' + index,
          1,
          -1 - index,
          undefined,
          rootUri?.fsPath,
        ));
        item.text = entry.title;
        item.tooltip = entry.tooltip;
        item.command = entry.command ? entry : undefined;
        item.show();
      });
    },
    get count() {
      return count;
    },
    set count(v) {
      count = v;
      refresh();
    },
    get acceptInputCommand() {
      return accept;
    },
    set acceptInputCommand(v) {
      accept = v;
      refresh();
    },
    get actionButton() {
      return action;
    },
    set actionButton(v) {
      action = v;
      refresh();
    },
    createResourceGroup(id: string, label: string) {
      let resources: any[] = [];
      const group = {
        id,
        label,
        hideWhenEmpty: false,
        get resourceStates() {
          return resources;
        },
        set resourceStates(v) {
          resources = v;
          refresh();
        },
        dispose() {
          groups.delete(group);
          refresh();
        },
      };
      groups.add(group);
      refresh();
      return group;
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      repositories.delete(record);
      status.dispose();
      for (const item of commandItems.splice(0)) item.dispose();
      view.dispose();
      groups.clear();
      changed.dispose();
      selected.dispose();
      for (const sub of subscriptions) sub.dispose();
    },
  };
  const record = { repo, owner, progress, refresh };
  repositories.add(record);
  view.onDidChangeVisibility((e: any) => selected.fire(e.visible));
  status.command = command('open', () => extensionTrees.get(key)?.());
  refresh();
  status.show();
  return repo;
}
function repositoryProgress(owner: string, id: number) {
  const targets = [...repositories].filter((r) => r.owner === owner);
  const target =
    targets.find((r) => r.repo.selected) ?? (targets.length === 1 ? targets[0] : undefined);
  if (!target) return;
  return (message: any) => {
    if (message === undefined) target.progress.delete(id);
    else target.progress.set(id, message);
    target.refresh();
  };
}
const scm = {
  createSourceControl,
  get inputBox() {
    return (
      [...repositories].find((r) => r.repo.selected)?.repo.inputBox ??
      [...repositories][0]?.repo.inputBox
    );
  },
};

export { createSourceControl, repositoryProgress, scm };
