import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
const source = readFileSync(new URL('../../../extensions/embedded/vscode-adapter/extension_trees.mjs', import.meta.url), 'utf8');
class Event {
  listeners = new Set();
  event = (f) => {
    this.listeners.add(f);
    return { dispose: () => this.listeners.delete(f) };
  };
  fire(v) {
    for (const f of this.listeners) f(v);
  }
  dispose() {
    this.listeners.clear();
  }
}
test('lazy expansion, refresh, reveal, original arguments, visibility and disposal', async () => {
  const accept = new Event(),
    hide = new Event(),
    change = new Event(),
    calls = [];
  const picker = {
    show() {},
    hide: () => hide.fire(),
    dispose: () => hide.fire(),
    onDidHide: hide.event,
    onDidAccept: accept.event,
    onDidChangeSelection: new Event().event,
  };
  const api = {
    window: { createQuickPick: () => picker, showErrorMessage: assert.fail },
    commands: { executeCommand: (...args) => calls.push(args) },
  };
  const create = Function(
    'api',
    'EventEmitter',
    'languageSession',
    source + ';return createTreeView',
  )(api, Event, null);
  const parent = {},
    child = {};
  let name = 'one',
    loads = 0;
  const view = create('fixture', {
    treeDataProvider: {
      onDidChangeTreeData: change.event,
      getParent: (e) => (e === child ? parent : null),
      getChildren: (e) => {
        if (e) loads++;
        return e ? [child] : [parent];
      },
      getTreeItem: (e) =>
        e === parent
          ? { label: 'parent', collapsibleState: 1 }
          : { label: name, command: { command: 'run', arguments: [child] } },
    },
  });
  const visible = [];
  view.onDidChangeVisibility((e) => visible.push(e.visible));
  await view.reveal(parent);
  assert.equal(loads, 0);
  accept.fire();
  await new Promise(setImmediate);
  assert.equal(picker.items.length, 2);
  name = 'two';
  change.fire(child);
  await new Promise(setImmediate);
  assert.match(picker.items[1].label, /two/);
  await view.reveal(child);
  assert.equal(view.selection[0], child);
  accept.fire();
  await new Promise(setImmediate);
  assert.equal(calls[0][1], child);
  assert.deepEqual(visible, [true, false]);
  view.dispose();
  assert.equal(change.listeners.size, 0);
});
