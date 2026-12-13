import { basename, relative, sep } from "node:path";
import type * as vscode from "vscode";
import { Disposable, EventEmitter, commandLog, runOwned } from "./events";
import { createTerminal, terminalClosed, terminalOpened } from "./extension_window";
import { api, languageSession } from "./vscode_host";
import { interactiveServices, windowRequest } from "./extension_commands";
import { CancellationTokenSource, showQuickPick } from "./vscode_prompts";

// Task definitions and provider-owned execution objects stay in their original host.
// DotDir launches the process through its trusted terminal bridge.
// Resolve common non-interactive task variables without running commands or
// mutating the definition retained by the provider for subsequent executions.
function customDefinition(task: vscode.Task) {
  const folder =
    (task.scope as vscode.WorkspaceFolder)?.uri?.fsPath ??
    api.workspace.workspaceFolders?.[0]?.uri.fsPath;
  const editor = api.window.activeTextEditor;
  const file = editor?.document.uri.fsPath;
  const paths = process.getBuiltinModule("node:path");
  const vars: Record<string, string | number | undefined> = {
    workspaceFolder: folder,
    workspaceFolderBasename: folder && basename(folder),
    cwd: folder ?? process.cwd(),
    pathSeparator: sep,
    "/": sep,
    userHome: process.env.HOME ?? process.env.USERPROFILE,
    file,
    fileBasename: file && basename(file),
    fileDirname: file && paths.dirname(file),
    fileExtname: file && paths.extname(file),
    fileBasenameNoExtension: file && basename(file, paths.extname(file)),
    relativeFile: file && folder && relative(folder, file),
    lineNumber: editor?.selection && editor.selection.active.line + 1,
  };
  function expand(value: unknown): unknown {
    if (Array.isArray(value)) return value.map(expand);
    if (value && typeof value === "object")
      return Object.fromEntries(Object.entries(value).map(([k, v]) => [k, expand(v)]));
    if (typeof value !== "string") return value;
    return value.replace(/\$\{([^}]+)\}/g, (literal, key) => {
      if (key === "selectedText") return editor?.document.getText(editor.selection) ?? literal;
      if (key.startsWith("env:")) return process.env[key.slice(4)] ?? "";
      if (key.startsWith("config:"))
        return (
          api.workspace
            .getConfiguration(undefined, (task.scope as vscode.WorkspaceFolder)?.uri)
            .get(key.slice(7)) ?? literal
        );
      if (key.startsWith("workspaceFolder:"))
        return (
          api.workspace.workspaceFolders?.find((f) => f.name === key.slice(16))?.uri.fsPath ??
          literal
        );
      if (key.startsWith("command:") || key.startsWith("input:"))
        throw Error(`Interactive task variable unavailable: ${key}`);
      return Object.hasOwn(vars, key) ? String(vars[key] ?? literal) : literal;
    });
  }
  const definition = expand(task.definition);
  if (
    !definition ||
    typeof definition !== "object" ||
    !("type" in definition) ||
    typeof definition.type !== "string"
  )
    throw Error("Invalid task definition");
  return { ...definition, type: definition.type };
}
class CustomExecution {
  declare callback: ConstructorParameters<typeof vscode.CustomExecution>[0];

  constructor(callback: ConstructorParameters<typeof vscode.CustomExecution>[0]) {
    this.callback = callback;
  }
}
class ProcessExecution {
  declare process: string;
  declare args: string[];
  declare options: vscode.ProcessExecutionOptions;

  constructor(
    process: string,
    args: string[] | vscode.ProcessExecutionOptions = [],
    options: vscode.ProcessExecutionOptions = {},
  ) {
    if (!Array.isArray(args)) {
      options = args;
      args = [];
    }
    this.process = process;
    this.args = args;
    this.options = options;
  }
}
class ShellExecution {
  declare command: string | vscode.ShellQuotedString | undefined;
  declare args: Array<string | vscode.ShellQuotedString> | undefined;
  declare options: vscode.ShellExecutionOptions;
  declare commandLine: string | undefined;

  constructor(
    command: string | vscode.ShellQuotedString,
    args: Array<string | vscode.ShellQuotedString>,
    options: vscode.ShellExecutionOptions,
  ) {
    if (Array.isArray(args)) {
      this.command = command;
      this.args = args;
      this.options = options;
    } else {
      this.commandLine = command as string;
      this.options = args;
    }
  }
}
class Task {
  declare definition: vscode.TaskDefinition;
  declare scope:
    | vscode.TaskScope.Global
    | vscode.TaskScope.Workspace
    | vscode.WorkspaceFolder
    | undefined;
  declare name: string;
  declare source: string;
  declare execution?: vscode.ProcessExecution | vscode.ShellExecution | vscode.CustomExecution;
  declare problemMatchers: string[];
  declare isBackground: boolean;
  declare presentationOptions: vscode.TaskPresentationOptions;
  declare runOptions: vscode.RunOptions;

  constructor(
    definition: vscode.TaskDefinition,
    ...args:
      | [
          scope: NonNullable<Task["scope"]>,
          name: string,
          source: string,
          execution?: Task["execution"],
          problemMatchers?: string | string[],
        ]
      | [
          name: string,
          source: string,
          execution?: Task["execution"],
          problemMatchers?: string | string[],
        ]
  ) {
    // The legacy overload omits scope and defaults to the workspace.
    const [scope, name, source, execution, problemMatchers = []] =
      typeof args[0] === "string" ? [2, ...args] : args;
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
  declare id: string;
  declare label: string;

  constructor(id: string, label: string) {
    Object.assign(this, { id, label });
  }
  static Build = new TaskGroup("build", "Build");
  static Test = new TaskGroup("test", "Test");
  static Clean = new TaskGroup("clean", "Clean");
  static Rebuild = new TaskGroup("rebuild", "Rebuild");
}
interface TaskRegistration {
  type: string;
  owner?: string;
  pending: Set<CancellationTokenSource>;
}
const taskProviders = new Map<TaskRegistration, vscode.TaskProvider>(),
  runningTasks = new Map(),
  taskOwners = new WeakMap<vscode.Task, TaskRegistration>();
const taskEvents = Object.fromEntries(
  ["StartTask", "EndTask", "StartTaskProcess", "EndTaskProcess"].map((k) => [
    k,
    new EventEmitter(),
  ]),
);
function taskTrust() {
  if (!api.workspace.isTrusted) throw new Error("Tasks require a trusted workspace");
}
async function withTaskToken<T>(
  entry: TaskRegistration,
  fn: (token: vscode.CancellationToken) => T,
) {
  const source = new CancellationTokenSource();
  entry.pending.add(source);
  try {
    return await runOwned(entry.owner, () => fn(source.token));
  } finally {
    entry.pending.delete(source);
    source.dispose();
  }
}
function taskOptions(task: vscode.Task) {
  const e = task.execution,
    o: vscode.ShellExecutionOptions = (e && "options" in e ? e.options : undefined) ?? {};
  let shellPath, shellArgs;
  if (e instanceof ProcessExecution) {
    shellPath = e.process;
    shellArgs = e.args;
  } else if (e instanceof ShellExecution) {
    const windows = process.platform === "win32";
    shellPath = o.executable ?? (windows ? "powershell.exe" : "/bin/sh");
    const powershell = /(^|[\\/])(pwsh|powershell)(\.exe)?$/i.test(shellPath);
    const quoted = (value: string | vscode.ShellQuotedString) => {
      const s = typeof value === "string" ? value : value.value;
      return powershell ? `'${s.replaceAll("'", "''")}'` : `'${s.replaceAll("'", "'\\''")}'`;
    };
    const line =
      e.commandLine ??
      (powershell ? "& " : "") + [e.command!, ...(e.args ?? [])].map(quoted).join(" ");
    shellArgs = [...(o.shellArgs ?? (powershell ? ["-NoProfile", "-Command"] : ["-c"])), line];
  } else throw new Error("This task needs a process or shell execution");
  if (!shellPath || !shellArgs.every((a) => typeof a === "string"))
    throw new Error("Invalid task command");
  return {
    name: task.name,
    shellPath,
    shellArgs,
    cwd: o.cwd ?? (task.scope as vscode.WorkspaceFolder)?.uri,
    env: o.env,
  };
}
const tasks = {
  ...Object.fromEntries(Object.entries(taskEvents).map(([k, v]) => [`onDid${k}`, v.event])),
  get taskExecutions() {
    return [...runningTasks.values()];
  },
  registerTaskProvider(type: string, provider: vscode.TaskProvider) {
    const entry: TaskRegistration = { type, owner: commandLog.getStore(), pending: new Set() };
    taskProviders.set(entry, provider);
    languageSession?.publishCommands();
    return new Disposable(() => {
      if (!taskProviders.delete(entry)) return;
      for (const token of entry.pending) token.cancel();
      languageSession?.publishCommands();
    });
  },
  async fetchTasks(filter: vscode.TaskFilter = {}) {
    taskTrust();
    const result = [];
    for (const [entry, provider] of taskProviders) {
      if (filter.type && filter.type !== entry.type) continue;
      const items = await withTaskToken(entry, (token: vscode.CancellationToken) =>
        provider.provideTasks(token),
      );
      if (!taskProviders.has(entry)) continue;
      for (const task of items ?? []) {
        taskOwners.set(task, entry);
        result.push(task);
      }
    }
    return result;
  },
  async executeTask(task: vscode.Task) {
    let owner = taskOwners.get(task);
    const checkLive = () => {
      taskTrust();
      if (owner && !taskProviders.has(owner)) throw Error("Task provider disposed");
    };
    checkLive();
    if (!task.execution) {
      for (const [entry, provider] of taskProviders) {
        if (
          entry.type !== task.definition.type ||
          (owner && owner !== entry) ||
          !provider.resolveTask
        )
          continue;
        const resolved = await withTaskToken(entry, (token: vscode.CancellationToken) =>
          provider.resolveTask!(task, token),
        );
        if (resolved?.execution) {
          owner = entry;
          taskOwners.set(resolved, entry);
          task = resolved;
          break;
        }
      }
    }
    checkLive();
    let options;
    if (task.execution instanceof CustomExecution) {
      const pty = await task.execution.callback(customDefinition(task));
      try {
        checkLive();
        options = { name: task.name, pty, cwd: (task.scope as vscode.WorkspaceFolder)?.uri };
      } catch (error) {
        pty?.close();
        throw error;
      }
    } else options = taskOptions(task);
    let terminal;
    try {
      terminal = createTerminal(options);
    } catch (error) {
      if ("pty" in options) options.pty?.close();
      throw error;
    }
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
async function pickTask(type: string) {
  const items = await tasks.fetchTasks({ type });
  if (!items.length) return;
  if (!interactiveServices) {
    const row = await showQuickPick(
      items.map((task) => ({
        label: task.name,
        description: task.source,
        detail: task.detail,
        task,
      })),
      { title: "Run Task" },
    );
    if (row) await tasks.executeTask(row.task);
    return;
  }
  const id = await windowRequest<string | null>({
    kind: "document",
    action: "pickTask",
    tasks: items.map((task, i) => ({
      id: String(i),
      label: task.name,
      description: task.source,
      detail: task.detail,
    })),
  });
  const task = id == null ? undefined : items[Number(id)];
  if (task) await tasks.executeTask(task);
}

export {
  CustomExecution,
  pickTask,
  ProcessExecution,
  ShellExecution,
  Task,
  TaskGroup,
  taskProviders,
  tasks,
};
