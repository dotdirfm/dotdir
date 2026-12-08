import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
const source = ['extension_status', 'extension_window', 'extension_scm']
  .map(name => readFileSync(new URL(`../../../extensions/embedded/vscode-adapter/${name}.mjs`, import.meta.url), 'utf8'))
  .join('\n');
test('repositories isolate drafts, resources, progress and disposal', async () => {
  const events = [],
    views = [],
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
  const [create, progress, clicks] = Function(
    'extensions',
    'api',
    'EventEmitter',
    'commandLog',
    'createTreeView',
    'languageSession',
    'send',
    'showInputBox',
    source + ';return [createSourceControl,repositoryProgress,dispatchStatus]',
  )(
    new Map(),
    api,
    Event,
    { getStore: () => 'fixture', run: (_, fn) => fn() },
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
    null,
    ({ event }) => events.push(event.event),
    async () => 'draft',
  );
  const repos = ['a', 'b'].map((fsPath) => create('git', 'Git', { fsPath }));
  await Promise.resolve();
  assert.deepEqual(events.map(event => event.value.repositoryRoot), ['a', 'b']);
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
  repos[0].statusBarCommands = [
    { title: '$(git-branch) main', command: 'checkout', arguments: ['a'], tooltip: 'Switch branch' },
    { title: '$(sync)', command: 'sync' },
  ];
  await Promise.resolve();
  const [branch, sync] = events.slice(-2);
  assert.equal(branch.value.repositoryRoot, 'a');
  assert.equal(branch.value.tooltip, 'Switch branch');
  assert.equal(branch.value.clickable, true);
  await clicks({handle:branch.handle});
  assert.deepEqual(calls.at(-1), ['checkout', 'a']);
  repos[0].statusBarCommands = [{ title: '$(git-branch) next', command: '' }];
  await Promise.resolve();
  assert.equal(clicks({handle:sync.handle}), undefined);
  assert.equal(events.at(-1).handle, branch.handle);
  assert.equal(events.at(-1).value.clickable, false);
  assert.equal(events.at(-1).value.text, '$(git-branch) next');
  repos[0].dispose();
  assert.equal(clicks({handle:branch.handle}), undefined);
  assert.ok(views[0].closed);
  await commands.get(submit.command)();
  assert.deepEqual(calls.at(-1), ['commit']);
  repos[1].dispose();
  assert.equal(commands.size, 0);
});
