// Task definitions and provider-owned execution objects stay in their original host.
// DotDir launches the process through its trusted terminal bridge.
class ProcessExecution {
  constructor(process, args = [], options) {
    if (!Array.isArray(args)) {
      options = args;
      args = [];
    }
    Object.assign(this, { process, args, options });
  }
}
class ShellExecution {
  constructor(command, args, options) {
    if (Array.isArray(args)) Object.assign(this, { command, args, options });
    else Object.assign(this, { commandLine: command, options: args });
  }
}
class Task {
  constructor(definition, scope, name, source, execution, problemMatchers = []) {
    if (typeof scope === 'string') {
      problemMatchers = execution ?? [];
      execution = source;
      source = name;
      name = scope;
      scope = 2;
    }
    Object.assign(this, {
      definition,
      scope,
      name,
      source,
      execution,
      problemMatchers: Array.isArray(problemMatchers) ? problemMatchers : [problemMatchers],
      isBackground: false,
      presentationOptions: {},
      runOptions: {},
    });
  }
}
class TaskGroup {
  constructor(id, label) {
    Object.assign(this, { id, label });
  }
  static Build = new TaskGroup('build', 'Build');
  static Test = new TaskGroup('test', 'Test');
  static Clean = new TaskGroup('clean', 'Clean');
  static Rebuild = new TaskGroup('rebuild', 'Rebuild');
}
const taskProviders = new Map(),
  runningTasks = new Map(),
  taskOwners = new WeakMap();
const taskEvents = Object.fromEntries(
  ['StartTask', 'EndTask', 'StartTaskProcess', 'EndTaskProcess'].map((k) => [k, new EventEmitter()]),
);
function taskTrust() {
  if (!api.workspace.isTrusted) throw new Error('Tasks require a trusted workspace');
}
async function withTaskToken(fn) {
  const source = new CancellationTokenSource();
  try {
    return await fn(source.token);
  } finally {
    source.dispose();
  }
}
function taskOptions(task) {
  const e = task.execution,
    o = e?.options ?? {};
  let shellPath, shellArgs;
  if (e instanceof ProcessExecution) {
    shellPath = e.process;
    shellArgs = e.args;
  } else if (e instanceof ShellExecution) {
    const windows = process.platform === 'win32';
    shellPath = o.executable ?? (windows ? 'powershell.exe' : '/bin/sh');
    const powershell = /(^|[\\/])(pwsh|powershell)(\.exe)?$/i.test(shellPath);
    const quoted = (value) => {
      const s = typeof value === 'string' ? value : value.value;
      return powershell ? "'" + s.replaceAll("'", "''") + "'" : "'" + s.replaceAll("'", "'\\''") + "'";
    };
    const line = e.commandLine ?? (powershell ? '& ' : '') + [e.command, ...e.args].map(quoted).join(' ');
    shellArgs = [...(o.shellArgs ?? (powershell ? ['-NoProfile', '-Command'] : ['-c'])), line];
  } else throw new Error('This task needs a process or shell execution');
  if (!shellPath || !shellArgs.every((a) => typeof a === 'string')) throw new Error('Invalid task command');
  return { name: task.name, shellPath, shellArgs, cwd: o.cwd ?? task.scope?.uri, env: o.env };
}
const tasks = {
  ...Object.fromEntries(Object.entries(taskEvents).map(([k, v]) => ['onDid' + k, v.event])),
  get taskExecutions() {
    return [...runningTasks.values()];
  },
  registerTaskProvider(type, provider) {
    const entry = { type, provider };
    taskProviders.set(entry, provider);
    languageSession?.publishCommands();
    return new Disposable(() => {
      taskProviders.delete(entry);
      languageSession?.publishCommands();
    });
  },
  async fetchTasks(filter = {}) {
    taskTrust();
    const result = [];
    for (const [entry, provider] of taskProviders) {
      if (filter.type && filter.type !== entry.type) continue;
      const items = await withTaskToken((token) => provider.provideTasks(token));
      if (!taskProviders.has(entry)) continue;
      for (const task of items ?? []) {
        taskOwners.set(task, entry);
        result.push(task);
      }
    }
    return result;
  },
  async executeTask(task) {
    taskTrust();
    if (!task.execution) {
      const owner = taskOwners.get(task);
      for (const [entry, provider] of taskProviders) {
        if (entry.type !== task.definition.type || (owner && owner !== entry) || !provider.resolveTask)
          continue;
        const resolved = await withTaskToken((token) => provider.resolveTask(task, token));
        if (resolved?.execution && taskProviders.has(entry)) {
          task = resolved;
          break;
        }
      }
    }
    taskTrust();
    const terminal = createTerminal(taskOptions(task));
    const execution = {
      task,
      terminate() {
        if (runningTasks.has(terminal)) terminal.dispose();
      },
    };
    runningTasks.set(terminal, execution);
    taskEvents.StartTask.fire({ execution });
    if (task.presentationOptions?.reveal !== 3) terminal.show(true);
    return execution;
  },
};
terminalOpened.event((terminal) => {
  const execution = runningTasks.get(terminal);
  if (execution && terminal.nativePid != null)
    taskEvents.StartTaskProcess.fire({ execution, processId: terminal.nativePid });
});
terminalClosed.event((terminal) => {
  const execution = runningTasks.get(terminal);
  if (!execution) return;
  runningTasks.delete(terminal);
  if (terminal.nativePid != null)
    taskEvents.EndTaskProcess.fire({ execution, exitCode: terminal.exitStatus?.code });
  taskEvents.EndTask.fire({ execution });
});
async function pickTask(type) {
  const items = await tasks.fetchTasks({ type });
  const choice = await showQuickPick(
    items.map((task) => ({ label: task.name, description: task.source, detail: task.detail, task })),
    { title: 'Run Task' },
  );
  if (choice) await tasks.executeTask(choice.task);
}
