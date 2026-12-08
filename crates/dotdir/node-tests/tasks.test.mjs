import { AsyncLocalStorage } from 'node:async_hooks';
import test from 'node:test';
import assert from 'node:assert/strict';
import { read } from '../../../scripts/adapter-fixture.mjs';
const terminal = read('extension_window')
  .split(/const terminalOpened\s*=/)[1]
  .split('function terminalEnvironment')[0];
import { EventEmitter } from '../../../extensions/marketplace/vscode-adapter/src/events.ts';
test('task resolution, fast exit, cancellation, disposal and trust', async () => {
  const api = { workspace: { isTrusted: true } },
    messages = [];
  const { tasks, Task, ShellExecution, ProcessExecution, updateTerminals } = Function(
    'api',
    'windowEvent', 'commandLog', 'EventEmitter',
    `

 class Disposable{constructor(dispose){this.dispose=dispose}}
 class Uri{}
 class CancellationTokenSource{dispose(){}}
 const languageSession=null;
 const terminalOpened=${terminal}
 ${read('extension_tasks')}
 return {tasks,Task,ShellExecution,ProcessExecution,updateTerminals}`,
  )(api, (m) => messages.push(m), new AsyncLocalStorage(), EventEmitter);
  const task = (e) => new Task({ type: 'demo' }, 2, 'build', 'fixture', e);
  const sub = tasks.registerTaskProvider('demo', {
    provideTasks: () => [task(new ProcessExecution('tool', ['a b']))],
    resolveTask: () => task(new ShellExecution('echo value')),
  });
  const results = [];
  tasks.onDidEndTaskProcess((e) => results.push(e.exitCode));
  await tasks.executeTask((await tasks.fetchTasks({ type: 'demo' }))[0]);
  assert.deepEqual(messages[0].data.args, ['a b']);
  updateTerminals({ items: [], ended: [{ request: 1, id: 10, pid: 30, code: 7 }] });
  const run = await tasks.executeTask(task());
  updateTerminals({ items: [{ request: 2, id: 11, pid: 31 }] });
  run.terminate();
  assert.equal(messages.at(-1).action, 'dispose');
  updateTerminals({ items: [] });
  assert.deepEqual(results, [7, undefined]);
  assert.equal(tasks.taskExecutions.length, 0);
  sub.dispose();
  assert.deepEqual(await tasks.fetchTasks(), []);
  api.workspace.isTrusted = false;
  await assert.rejects(tasks.executeTask(task()), /trusted/);
});
