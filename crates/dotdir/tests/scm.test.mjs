import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
const source = readFileSync(new URL('../src/extension_scm.mjs', import.meta.url), 'utf8');
test('repositories isolate drafts, resources, progress and disposal', async () => {
  const views = [],
    commands = new Map(),
    calls = [];
  const api = {
    commands: {
      registerCommand: (id, f) => {
        commands.set(id, f);
        return { dispose: () => commands.delete(id) };
      },
      executeCommand: (...args) => calls.push(args),
    },
  };
  class Event {
    fire() {}
    dispose() {}
  }
  const [create, progress] = Function(
    'api',
    'EventEmitter',
    'commandLog',
    'createTreeView',
    'createStatusBarItem',
    'showInputBox',
    source + ';return [createSourceControl,repositoryProgress]',
  )(
    api,
    Event,
    { getStore: () => 'fixture' },
    (_, options) => {
      const view = {
        ...options,
        onDidChangeVisibility() {},
        dispose() {
          this.closed = true;
        },
      };
      views.push(view);
      return view;
    },
    () => ({ show() {}, dispose() {} }),
    async () => 'draft',
  );
  const repos = ['a', 'b'].map((fsPath) => create('git', 'Git', { fsPath }));
  const groups = repos.map((r) => r.createResourceGroup('changes', 'Changes'));
  groups.forEach(
    (g, i) =>
      (g.resourceStates = [
        { resourceUri: { path: 'same.ts' }, command: { command: 'open', arguments: [i] } },
      ]),
  );
  groups[0].resourceStates = [];
  assert.equal(groups[1].resourceStates.length, 1);
  const provider = views[1].treeDataProvider;
  const cmd = provider.getTreeItem(provider.getChildren(groups[1])[0]).command;
  api.commands.executeCommand(cmd.command, ...cmd.arguments);
  assert.deepEqual(calls, [['open', 1]]);
  repos[1].acceptInputCommand = { command: 'commit' };
  const [edit, submit] = provider.getChildren().map((item) => provider.getTreeItem(item).command);
  await commands.get(edit.command)();
  assert.equal(repos[1].inputBox.value, 'draft');
  assert.equal(repos[0].inputBox.value, '');
  views[1].visible = true;
  const update = progress('fixture', 1);
  update('Fetching');
  assert.equal(views[1].description, 'Fetching');
  update(undefined);
  repos[0].dispose();
  assert.ok(views[0].closed);
  await commands.get(submit.command)();
  assert.deepEqual(calls.at(-1), ['commit']);
  repos[1].dispose();
  assert.equal(commands.size, 0);
});
