import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { basename } from 'node:path';

const source = readFileSync(new URL('../../../extensions/embedded/vscode-adapter/extension_custom.mjs', import.meta.url), 'utf8');
test('restore a provider backup, preserve it on failed save or cancelled close, clear it on revert', async () => {
  const stored = new Map(),
    events = [],
    errors = [];
  const uri = { fsPath: '/fixture', toString: () => 'file:///fixture' };
  const key = 'dotdir.backup.' + JSON.stringify(['fixture', uri.toString()]);
  stored.set(key, 'restore-me');
  let answer = 'Cancel',
    disposed = 0,
    reverted = 0;
  const env = {
    EventEmitter: class {},
    Disposable: class {},
    CancellationTokenSource: class {
      cancel() {}
      dispose() {}
    },
    commandLog: { getStore: () => 'owner', run: (_, fn) => fn() },
    languageSession: null,
    basename,
    extensions: new Map([
      [
        'owner',
        {
          customContext: {
            globalState: { get: (k) => stored.get(k), update: (k, v) => stored.set(k, v) },
            globalStorageUri: { fsPath: '/unused' },
          },
        },
      ],
    ]),
    api: { window: { showWarningMessage: () => answer, showErrorMessage: (e) => errors.push(e) } },
    windowEvent: (e) => events.push(e),
    createWebviewPanel: () => ({
      reveal() {},
      onDidDispose(fn) {
        this.dispose = fn;
      },
    }),
  };
  const host = Function(
    ...Object.keys(env),
    source + '\nreturn {registerCustomEditorProvider,openCustom,customAction,customViews}',
  )(...Object.values(env));
  host.registerCustomEditorProvider('fixture', {
    openCustomDocument(_, context) {
      assert.equal(context.backupId, 'restore-me');
      return {
        dispose() {
          disposed++;
        },
      };
    },
    resolveCustomEditor() {},
    saveCustomDocument() {
      throw Error('save failed');
    },
    revertCustomDocument() {
      reverted++;
    },
  });
  await host.openCustom('fixture', uri, { oppositeSource: 15 });
  assert.equal(events.at(-1).oppositeSource, 15);
  assert.equal(events.at(-1).dirty, true);
  const { handle } = events.at(-1),
    { doc } = host.customViews.get(handle);
  await host.openCustom('fixture', uri, { oppositeSource: 20 });
  assert.equal(events.at(-1).action, 'reveal');
  assert.equal(events.at(-1).oppositeSource, 20);
  await host.customAction(handle, 'close');
  answer = 'Save';
  await host.customAction(handle, 'close');
  assert.deepEqual(errors, ['save failed']);
  assert.equal(disposed, 0);
  assert.equal(stored.get(key), 'restore-me');
  answer = 'Revert';
  await host.customAction(handle, 'revert');
  assert.equal(reverted, 1);
  assert.equal(stored.get(key), undefined);
  assert.equal(events.at(-1).dirty, false);
  await host.customAction(handle, 'close');
  await doc.pending;
  assert.equal(disposed, 1);
});
