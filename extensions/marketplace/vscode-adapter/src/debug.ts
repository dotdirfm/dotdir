import { FrameValues, valuesChanged, type Frame } from "./debug_values";
import type * as vscode from "vscode";
import { randomUUID } from "node:crypto";
import { commandLog, Disposable, EventEmitter, runOwned } from "./events";
import { interactiveServices, windowRequest } from "./extension_commands";
import { api, Uri } from "./vscode_host";
import {
  connect,
  DebugAdapterExecutable,
  DebugAdapterNamedPipeServer,
  DebugAdapterServer,
  DebugAdapterInlineImplementation,
  type Connection,
  type Message,
} from "./debug_transport";

class Breakpoint {
  readonly id = randomUUID();
  readonly enabled: boolean;
  readonly condition?: string;
  readonly hitCondition?: string;
  readonly logMessage?: string;
  constructor(enabled = true, condition?: string, hitCondition?: string, logMessage?: string) {
    this.enabled = enabled;
    this.condition = condition;
    this.hitCondition = hitCondition;
    this.logMessage = logMessage;
  }
}
class SourceBreakpoint extends Breakpoint {
  readonly location: vscode.Location;
  constructor(location: vscode.Location, ...options: ConstructorParameters<typeof Breakpoint>) {
    super(...options);
    this.location = location;
  }
}
class FunctionBreakpoint extends Breakpoint {
  readonly functionName: string;
  constructor(functionName: string, ...options: ConstructorParameters<typeof Breakpoint>) {
    super(...options);
    this.functionName = functionName;
  }
}
class DebugThread {
  readonly session: vscode.DebugSession;
  readonly threadId: number;
  constructor(session: vscode.DebugSession, thread: number) {
    this.session = session;
    this.threadId = thread;
  }
}
class DebugStackFrame extends DebugThread {
  readonly frameId: number;
  constructor(session: vscode.DebugSession, thread: number, id: number) {
    super(session, thread);
    this.frameId = id;
  }
}

type Status = "starting" | "running" | "stopped" | "ended";
type Config = vscode.DebugConfiguration;
type Folder = vscode.WorkspaceFolder | undefined;
type Tracker = vscode.DebugAdapterTracker;
type Registration<T> = { type: string; provider: T; owner?: string };
function register<T>(registry: Set<Registration<T>>, type: string, provider: T) {
  const entry = { type, provider, owner: commandLog.getStore() };
  registry.add(entry);
  return new Disposable(() => registry.delete(entry));
}
const factories = new Set<Registration<vscode.DebugAdapterDescriptorFactory>>();
const configs = new Set<Registration<vscode.DebugConfigurationProvider>>();
const observers = new Set<Registration<vscode.DebugAdapterTrackerFactory>>();
const sessions = new Map<string, Session>();
const breaks = new Set<vscode.Breakpoint>();
const changed = new EventEmitter<vscode.BreakpointsChangeEvent>();
const started = new EventEmitter<vscode.DebugSession>();
const terminated = new EventEmitter<vscode.DebugSession>();
const active = new EventEmitter<vscode.DebugSession | undefined>();
const stack = new EventEmitter<DebugStackFrame | DebugThread | undefined>();
const custom = new EventEmitter<vscode.DebugSessionCustomEvent>();
let current: Session | undefined;
const object = (value: unknown): Message =>
  value && typeof value === "object" ? (value as Message) : {};
const error = (value: unknown) => (value instanceof Error ? value : Error(String(value)));

class Session implements vscode.DebugSession {
  readonly id = randomUUID();
  readonly configuration: Config;
  readonly workspaceFolder: Folder;
  readonly type: string;
  readonly parentSession?: vscode.DebugSession;
  name: string;
  owner: string | undefined;
  status: Status = "starting";
  output = "";
  frames: Frame[] = [];
  private values = new FrameValues();
  private onValues?: Disposable;
  private hover = false;
  async refreshValues() {
    const frame = this.frames[0];
    if (!frame || this.status !== "stopped") return;
    const values = await this.values.load(
      frame,
      (command, args) => this.customRequest(command, args),
      this.hover,
    );
    if (!values || this.frames[0] !== frame) return;
    const changed = !!frame.values?.length || !!values.length || !!frame.variables;
    this.frames = [{ ...frame, values }, ...this.frames.slice(1)];
    if (changed) this.publish();
  }
  selected: DebugThread | DebugStackFrame | undefined;
  trackers: Tracker[] = [];
  connection?: Connection;
  pending = new Map<number, { finish: (body: Message) => void; fail: (e: Error) => void }>();
  seq = 0;
  supportsDone = false;
  supportsFunctions = false;
  configured = false;
  announced = false;
  previous = new Set<string>();
  verified = new Map<vscode.Breakpoint, Message>();
  revision = 0;
  constructor(
    config: Config,
    folder: Folder,
    owner: string | undefined,
    parent?: vscode.DebugSession,
  ) {
    this.configuration = config;
    this.workspaceFolder = folder;
    this.type = config.type;
    this.name = config.name || config.type;
    this.owner = owner;
    this.parentSession = parent;
  }
  snapshot() {
    const session = {
      id: this.id,
      label: this.name,
      status: this.status,
      frames: this.frames.map(({ id, name, path, line, values, variables }) => ({
        variables: interactiveServices ? variables : undefined,
        id,
        name,
        path,
        line,
        values,
      })),
      output: this.output,
    };
    return runOwned(this.owner, () =>
      windowRequest({ kind: "document", action: "debugSession", session }),
    );
  }
  publish() {
    void this.snapshot().catch((e) => this.finish(error(e)));
  }
  append(value: string) {
    this.output = (this.output + value).slice(-16000);
    this.publish();
  }
  track(call: (tracker: Tracker) => void) {
    for (const tracker of this.trackers)
      try {
        call(tracker);
      } catch (e) {
        console.warn("Debug tracker", e);
      }
  }
  send(message: Message) {
    if (!this.connection || !api.workspace.isTrusted || this.status === "ended")
      throw Error("Debug session unavailable");
    this.track((t) => t.onWillReceiveMessage?.(message));
    this.connection.send(message);
  }
  customRequest(command: string, args?: unknown): Promise<Message> {
    const seq = ++this.seq;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(
        () => {
          this.pending.delete(seq);
          reject(Error(`Debug request timed out: ${command}`));
        },
        command === "disconnect" ? 2000 : 30000,
      );
      const clear = () => {
        clearTimeout(timer);
        this.pending.delete(seq);
      };
      this.pending.set(seq, {
        finish: (body) => {
          clear();
          resolve(body);
        },
        fail: (e) => {
          clear();
          reject(e);
        },
      });
      try {
        this.send({ type: "request", seq, command, arguments: args ?? {} });
      } catch (e) {
        clear();
        reject(e);
      }
    });
  }
  async getDebugProtocolBreakpoint(bp: vscode.Breakpoint) {
    return this.verified.get(bp);
  }
  async syncBreakpoints() {
    const files = new Map<string, vscode.SourceBreakpoint[]>();
    const functions: vscode.FunctionBreakpoint[] = [];
    this.verified.clear();
    for (const bp of breaks) {
      if (!bp.enabled) continue;
      if (bp instanceof SourceBreakpoint) {
        const path = bp.location.uri.fsPath;
        if (!files.has(path)) files.set(path, []);
        files.get(path)?.push(bp);
      } else if (bp instanceof FunctionBreakpoint) functions.push(bp);
    }
    const save = (items: vscode.Breakpoint[], reply: Message) => {
      if (Array.isArray(reply.breakpoints))
        reply.breakpoints.forEach((value, i) => {
          if (items[i]) this.verified.set(items[i], object(value));
        });
    };
    for (const path of new Set([...this.previous, ...files.keys()])) {
      const items = files.get(path) ?? [];
      const reply = await this.customRequest("setBreakpoints", {
        source: { path },
        breakpoints: items.map((bp) => ({
          line: bp.location.range.start.line + 1,
          column: bp.location.range.start.character + 1,
          condition: bp.condition,
          hitCondition: bp.hitCondition,
          logMessage: bp.logMessage,
        })),
      });
      save(items, reply);
    }
    this.previous = new Set(files.keys());
    if (this.supportsFunctions)
      save(
        functions,
        await this.customRequest("setFunctionBreakpoints", {
          breakpoints: functions.map((bp) => ({
            name: bp.functionName,
            condition: bp.condition,
            hitCondition: bp.hitCondition,
          })),
        }),
      );
  }
  async configure() {
    if (this.configured) return;
    this.configured = true;
    await this.syncBreakpoints();
    if (this.supportsDone) await this.customRequest("configurationDone");
  }
  async stopped(thread: unknown) {
    const revision = ++this.revision;
    this.status = "stopped";
    this.values.cancel();
    this.frames = [];
    let id = Number(thread);
    if (!Number.isInteger(id)) {
      const { threads } = await this.customRequest("threads");
      id = Number(Array.isArray(threads) ? object(threads[0]).id : undefined);
    }
    if (!Number.isInteger(id) || revision !== this.revision) return;
    this.selected = new DebugThread(this, id);
    const { stackFrames } = await this.customRequest("stackTrace", {
      threadId: id,
      startFrame: 0,
      levels: 100,
    });
    if (revision !== this.revision) return;
    if (Array.isArray(stackFrames))
      this.frames = stackFrames
        .slice(0, 100)
        .map(object)
        .filter((f) => Number.isSafeInteger(f.id))
        .map((f) => ({
          id: Number(f.id),
          name: String(f.name).slice(0, 240),
          path:
            typeof object(f.source).path === "string"
              ? String(object(f.source).path).slice(0, 1000)
              : undefined,
          column: typeof f.column === "number" ? f.column : undefined,
          line: typeof f.line === "number" ? f.line : undefined,
        }));
    if (this.frames.length) this.selected = new DebugStackFrame(this, id, this.frames[0].id);
    if (current === this) stack.fire(this.selected);
    this.publish();
    void this.refreshValues().catch(console.warn);
  }
  running() {
    ++this.revision;
    this.values.cancel();
    this.frames = [];
    this.selected = undefined;
    this.status = "running";
    if (current === this) stack.fire(undefined);
    this.publish();
  }
  private async reverse(msg: Message) {
    if (!api.workspace.isTrusted) throw Error("Debugging requires a trusted workspace");
    const a = object(msg.arguments);
    if (msg.command === "runInTerminal") {
      if (
        a.kind === "external" ||
        a.argsCanBeInterpretedByShell ||
        !Array.isArray(a.args) ||
        !a.args.length ||
        !a.args.every((s) => typeof s === "string" && !s.includes("\0"))
      )
        throw Error("Expected an integrated terminal and literal arguments");
      const [shellPath, ...shellArgs] = a.args as string[];
      const cwd = typeof a.cwd === "string" ? a.cwd : undefined;
      const env: Record<string, string | null> = Object.create(null);
      for (const [key, value] of Object.entries(object(a.env))) {
        if (value !== null && typeof value !== "string") throw Error("Invalid environment");
        env[key] = value;
      }
      const choice = await api.window.showWarningMessage(
        "Run debugger command in the terminal?",
        { modal: true, detail: JSON.stringify([shellPath, ...shellArgs]) },
        "Run",
        "Cancel",
      );
      if (choice !== "Run" || !api.workspace.isTrusted || this.status === "ended")
        throw Error("Launch cancelled");
      const term = api.window.createTerminal({ name: this.name, shellPath, shellArgs, cwd, env });
      term.show(true);
      return { processId: await term.processId };
    }
    if (msg.command === "startDebugging") {
      const config = object(a.configuration);
      if (
        this.parentSession ||
        typeof config.type !== "string" ||
        (a.request !== "launch" && a.request !== "attach")
      )
        throw Error("Invalid child session");
      if (
        !(await startDebugging(
          this.workspaceFolder,
          {
            ...config,
            type: config.type,
            name: String(config.name ?? config.type),
            request: a.request,
          },
          this,
        ))
      )
        throw Error("Cannot start child session");
      return {};
    }
    throw Error("Unsupported reverse request");
  }
  receive(msg: Message) {
    if (this.status === "ended") return;
    this.track((t) => t.onDidSendMessage?.(msg));
    const body = object(msg.body);
    if (msg.type === "response") {
      const waiter = this.pending.get(Number(msg.request_seq));
      if (msg.success === false) waiter?.fail(Error(String(msg.message ?? "Debug request failed")));
      else waiter?.finish(body);
      return;
    }
    if (msg.type === "request") {
      const reply = (fields: Message) => {
        if (this.status !== "ended")
          this.send({
            type: "response",
            seq: ++this.seq,
            request_seq: msg.seq,
            command: msg.command,
            ...fields,
          });
      };
      void runOwned(this.owner, () => this.reverse(msg))
        .then(
          (body) => reply({ success: true, body }),
          (e) => reply({ success: false, message: error(e).message }),
        )
        .catch((e) => this.finish(error(e)));
      return;
    }
    if (msg.type !== "event") return;
    switch (msg.event) {
      case "initialized":
        void this.configure().catch((e) => this.finish(error(e)));
        break;
      case "terminated":
      case "exited":
        this.finish(undefined, Number(body.exitCode) || 0);
        break;
      case "stopped":
        void this.stopped(body.threadId).catch((e) => this.finish(error(e)));
        break;
      case "continued":
        this.running();
        break;
      case "output":
        this.append(String(body.output ?? ""));
        break;
      default:
        custom.fire({ session: this, event: String(msg.event), body });
    }
  }
  async start(descriptor: vscode.DebugAdapterDescriptor) {
    await this.snapshot();
    if (!api.workspace.isTrusted) throw Error("Workspace trust revoked");
    this.track((t) => t.onWillStartSession?.());
    this.connection = connect(
      descriptor,
      (msg) => this.receive(msg),
      (err, code, signal) => this.finish(err, code, signal),
    );
    const caps = await this.customRequest("initialize", {
      clientID: "dotdir",
      adapterID: this.type,
      linesStartAt1: true,
      columnsStartAt1: true,
      pathFormat: "path",
      supportsRunInTerminalRequest: true,
      supportsStartDebuggingRequest: !this.parentSession,
    });
    this.hover = caps.supportsEvaluateForHovers === true;
    this.supportsDone = caps.supportsConfigurationDoneRequest === true;
    this.supportsFunctions = caps.supportsFunctionBreakpoints === true;
    if (this.status === "ended") return false;
    this.onValues = valuesChanged.event(() => void this.refreshValues().catch(console.warn));
    sessions.set(this.id, this);
    current = sessions.get(this.id);
    this.announced = true;
    this.running();
    started.fire(this);
    active.fire(this);
    await this.customRequest(this.configuration.request, this.configuration);
    return sessions.has(this.id);
  }
  async stop() {
    if (this.status === "ended") return;
    try {
      await this.customRequest("disconnect", {
        terminateDebuggee: this.configuration.request === "launch",
      });
    } catch (e) {
      if (sessions.has(this.id)) this.track((t) => t.onError?.(error(e)));
    } finally {
      this.finish();
    }
  }
  finish(err?: Error, code?: number, signal?: string) {
    if (this.status === "ended") return;
    this.status = "ended";
    this.onValues?.dispose();
    ++this.revision;
    this.values.cancel();
    this.frames = [];
    this.selected = undefined;
    if (err) this.track((t) => t.onError?.(err));
    this.track((t) => t.onWillStopSession?.());
    for (const request of this.pending.values()) request.fail(err ?? Error("Debug session ended"));
    try {
      this.connection?.dispose();
    } catch (e) {
      console.warn(e);
    }
    this.track((t) => t.onExit?.(code, signal));
    sessions.delete(this.id);
    void this.snapshot().catch(() => {});
    if (current === this) {
      current = [...sessions.values()].at(-1);
      active.fire(current);
      stack.fire(current?.selected);
    }
    if (this.announced) terminated.fire(this);
  }
}

export async function debugAction(event: { session: string; action: string }) {
  const session = sessions.get(event.session);
  if (!session) return;
  if (event.action === "disconnect") return session.stop();
  if (!session.selected || !["continue", "next", "stepIn", "stepOut"].includes(event.action))
    return;
  const revision = session.revision;
  try {
    await session.customRequest(event.action, { threadId: session.selected.threadId });
    if (session.revision === revision) session.running();
  } catch (e) {
    session.finish(error(e));
  }
}

async function startDebugging(
  folder: Folder,
  launch: Config | string,
  options?: vscode.DebugSessionOptions | vscode.DebugSession,
) {
  if (!api.workspace.isTrusted) return false;
  let config: Config | undefined;
  if (typeof launch === "string") {
    const entries = api.workspace
      .getConfiguration("launch", folder?.uri)
      .get<Config[]>("configurations", []);
    config = entries.find((c) => c.name === launch);
    if (!config)
      for (const item of configs) {
        const values = await runOwned(item.owner, () =>
          item.provider.provideDebugConfigurations?.(folder),
        );
        config = values?.find((c) => c.name === launch);
        if (config) break;
      }
  } else config = launch;
  if (!config?.type) return false;
  let resolved = { ...config };
  const providers = [...configs].filter((p) => p.type === resolved.type || p.type === "*");
  for (const phase of [
    "resolveDebugConfiguration",
    "resolveDebugConfigurationWithSubstitutedVariables",
  ] as const) {
    if (phase === "resolveDebugConfigurationWithSubstitutedVariables") {
      const root = folder?.uri.fsPath;
      if (root)
        resolved = JSON.parse(
          JSON.stringify(resolved, (_k, v) =>
            typeof v === "string" ? v.replaceAll("${workspaceFolder}", () => root) : v,
          ),
        );
    }
    for (const item of providers) {
      if (!item.provider[phase]) continue;
      const next = await runOwned(item.owner, () => item.provider[phase]?.(folder, resolved));
      if (!next) return false;
      resolved = next;
    }
  }
  if (!["launch", "attach"].includes(resolved.request) || !api.workspace.isTrusted) return false;
  const factory = [...factories].find((p) => p.type === resolved.type);
  if (!factory) return false;
  const parent = options && "customRequest" in options ? options : options?.parentSession;
  const session = new Session(resolved, folder, factory.owner, parent);
  try {
    const descriptor = await runOwned(factory.owner, () =>
      factory.provider.createDebugAdapterDescriptor(session, undefined),
    );
    if (!descriptor) return false;
    for (const observer of observers) {
      if (observer.type !== "*" && observer.type !== resolved.type) continue;
      const tracker = await runOwned(observer.owner, () =>
        observer.provider.createDebugAdapterTracker(session),
      );
      if (tracker) session.trackers.push(tracker);
    }
    return await session.start(descriptor);
  } catch (e) {
    session.finish(error(e));
    return false;
  }
}
function change(items: readonly vscode.Breakpoint[], add: boolean) {
  const values = [...new Set(items)].filter((bp) => breaks.has(bp) !== add);
  for (const bp of values)
    if (add) breaks.add(bp);
    else breaks.delete(bp);
  if (!values.length) return;
  changed.fire({ added: add ? values : [], removed: add ? [] : values, changed: [] });
  for (const session of sessions.values())
    if (session.configured) void session.syncBreakpoints().catch((e) => session.finish(error(e)));
}
const debug = {
  get activeDebugSession() {
    return current;
  },
  get activeStackItem() {
    return current?.selected;
  },
  get breakpoints() {
    return [...breaks];
  },
  activeDebugConsole: {
    append(value: string) {
      current?.append(value);
    },
    appendLine(value: string) {
      current?.append(`${value}\n`);
    },
  },
  registerDebugConfigurationProvider: (type: string, p: vscode.DebugConfigurationProvider) =>
    register(configs, type, p),
  registerDebugAdapterDescriptorFactory(type: string, p: vscode.DebugAdapterDescriptorFactory) {
    if ([...factories].some((f) => f.type === type))
      throw Error(`Debug adapter already registered: ${type}`);
    return register(factories, type, p);
  },
  registerDebugAdapterTrackerFactory: (type: string, p: vscode.DebugAdapterTrackerFactory) =>
    register(observers, type, p),
  onDidChangeActiveDebugSession: active.event,
  onDidChangeActiveStackItem: stack.event,
  onDidChangeBreakpoints: changed.event,
  onDidReceiveDebugSessionCustomEvent: custom.event,
  onDidStartDebugSession: started.event,
  onDidTerminateDebugSession: terminated.event,
  addBreakpoints: (items: readonly vscode.Breakpoint[]) => change(items, true),
  removeBreakpoints: (items: readonly vscode.Breakpoint[]) => change(items, false),
  asDebugSourceUri(source: Message, session?: vscode.DebugSession) {
    if (Number(source.sourceReference) > 0)
      return Uri.parse(
        `debug:/${encodeURIComponent(String(source.path ?? source.name ?? "source"))}?session=${encodeURIComponent(session?.id ?? "")}&ref=${Number(source.sourceReference)}`,
      );
    if (typeof source.path === "string") return Uri.file(source.path);
    throw Error("Source requires a path or reference");
  },
  startDebugging,
  async stopDebugging(session?: vscode.DebugSession) {
    if (session) await sessions.get(session.id)?.stop();
    else await Promise.all([...sessions.values()].map((s) => s.stop()));
  },
};
export const debugApi = {
  debug,
  Breakpoint,
  SourceBreakpoint,
  FunctionBreakpoint,
  DebugStackFrame,
  DebugThread,
  DebugAdapterExecutable,
  DebugAdapterInlineImplementation,
  DebugAdapterNamedPipeServer,
  DebugAdapterServer,
  DebugConfigurationProviderTriggerKind: { Initial: 1, Dynamic: 2 },
  DebugConsoleMode: { Separate: 0, MergeWithParent: 1 },
};
