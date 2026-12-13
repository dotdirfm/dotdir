import type * as vscode from "vscode";
import { commandLog, runOwned, EventEmitter } from "./events";
import { interactiveServices, windowRequest } from "./extension_commands";
import { CancellationTokenSource } from "./vscode_prompts";
import { api } from "./vscode_host";

class TestTag {
  readonly id: string;
  constructor(id: string) {
    this.id = id;
  }
}
class TestRunRequest {
  readonly include: readonly vscode.TestItem[] | undefined;
  readonly exclude: readonly vscode.TestItem[] | undefined;
  readonly profile: vscode.TestRunProfile | undefined;
  readonly continuous: boolean;
  readonly preserveFocus: boolean;
  constructor(
    include?: readonly vscode.TestItem[],
    exclude?: readonly vscode.TestItem[],
    profile?: vscode.TestRunProfile,
    continuous = false,
    preserveFocus = true,
  ) {
    this.include = include;
    this.exclude = exclude;
    this.profile = profile;
    this.continuous = continuous;
    this.preserveFocus = preserveFocus;
  }
}
class TestMessageStackFrame {
  label: string;
  uri?: vscode.Uri;
  position?: vscode.Position;
  constructor(label: string, uri?: vscode.Uri, position?: vscode.Position) {
    this.label = label;
    this.uri = uri;
    this.position = position;
  }
}
class TestMessage {
  message: string | vscode.MarkdownString;
  constructor(message: string | vscode.MarkdownString) {
    this.message = message;
  }
  static diff(message: string | vscode.MarkdownString, expected: string, actual: string) {
    return Object.assign(new TestMessage(message), {
      expectedOutput: expected,
      actualOutput: actual,
    });
  }
}
class TestCoverageCount {
  covered: number;
  total: number;
  constructor(covered: number, total: number) {
    this.covered = covered;
    this.total = total;
  }
}
class StatementCoverage {
  executed: number | boolean;
  location: vscode.Position | vscode.Range;
  branches: vscode.BranchCoverage[];
  constructor(
    executed: number | boolean,
    location: vscode.Position | vscode.Range,
    branches: vscode.BranchCoverage[] = [],
  ) {
    this.executed = executed;
    this.location = location;
    this.branches = branches;
  }
}
class BranchCoverage {
  executed: number | boolean;
  location?: vscode.Position | vscode.Range;
  label?: string;
  constructor(
    executed: number | boolean,
    location?: vscode.Position | vscode.Range,
    label?: string,
  ) {
    this.executed = executed;
    this.location = location;
    this.label = label;
  }
}
class DeclarationCoverage {
  name: string;
  executed: number | boolean;
  location: vscode.Position | vscode.Range;
  constructor(name: string, executed: number | boolean, location: vscode.Position | vscode.Range) {
    this.name = name;
    this.executed = executed;
    this.location = location;
  }
}
class FileCoverage {
  readonly uri: vscode.Uri;
  statementCoverage: vscode.TestCoverageCount;
  branchCoverage?: vscode.TestCoverageCount;
  declarationCoverage?: vscode.TestCoverageCount;
  includesTests?: vscode.TestItem[];
  constructor(
    uri: vscode.Uri,
    statementCoverage: vscode.TestCoverageCount,
    branchCoverage?: vscode.TestCoverageCount,
    declarationCoverage?: vscode.TestCoverageCount,
    includesTests?: vscode.TestItem[],
  ) {
    this.uri = uri;
    this.statementCoverage = statementCoverage;
    this.branchCoverage = branchCoverage;
    this.declarationCoverage = declarationCoverage;
    this.includesTests = includesTests;
  }
  static fromDetails(uri: vscode.Uri, details: readonly vscode.FileCoverageDetail[]) {
    const count = (items: readonly { executed: number | boolean }[]) =>
      new TestCoverageCount(items.filter((x) => x.executed).length, items.length);
    const statements = details.filter((d): d is vscode.StatementCoverage => !("name" in d));
    const branches = statements.flatMap((s) => s.branches ?? []);
    const declarations = details.filter((d) => "name" in d);
    return new FileCoverage(
      uri,
      count(statements),
      branches.length ? count(branches) : undefined,
      declarations.length ? count(declarations) : undefined,
    );
  }
}
type Item = vscode.TestItem;
type TestAction = {
  controller: string;
  type: "cancel" | "testRun";
  profile: string;
  item?: string;
  run: number;
};
type Status = { state: string; message: string };
const controllers = new Map<string, (event: TestAction) => Promise<void>>();
export async function testAction(event: TestAction) {
  await controllers.get(event.controller)?.(event);
}
let serial = 0;

function collection(
  parent: Item | undefined,
  owned: WeakSet<Item>,
  changed: () => void,
): vscode.TestItemCollection {
  const items = new Map<string, Item>();
  return {
    get size() {
      return items.size;
    },
    get: (id) => items.get(id),
    forEach(callback, thisArg) {
      items.forEach((item) => callback.call(thisArg, item, this));
    },
    [Symbol.iterator]: () => items.entries(),
    add(item) {
      if (!owned.has(item)) throw Error("Test item belongs to another controller");
      for (let p = parent; p; p = p.parent) if (p === item) throw Error("Circular test tree");
      if (item.parent && item.parent !== parent) item.parent.children.delete(item.id);
      this.delete(item.id);
      Object.defineProperty(item, "parent", { value: parent, configurable: true });
      items.set(item.id, item);
      changed();
    },
    delete(id) {
      const item = items.get(id);
      if (item) {
        Object.defineProperty(item, "parent", { value: undefined, configurable: true });
        items.delete(id);
        changed();
      }
    },
    replace(next) {
      for (const id of items.keys()) this.delete(id);
      for (const item of next) this.add(item);
    },
  };
}

function createTestController(id: string, label: string): vscode.TestController {
  const owner = commandLog.getStore();
  const key = String(++serial);
  const owned = new WeakSet<Item>();
  const profiles = new Map<string, vscode.TestRunProfile>();
  const coverage = new Map<string, { path: string; covered: number; total: number }>();
  let watching: vscode.TestRunProfile | undefined;
  const states = new WeakMap<Item, Status>();
  const active = new Map<vscode.TestRun, CancellationTokenSource>();
  const nodes = new Map<string, Item>();
  let pending = false,
    disposed = false,
    output = "",
    run: number | undefined,
    source: CancellationTokenSource | undefined;
  let resolve: vscode.TestController["resolveHandler"];
  const publish = () => {
    if (disposed || pending) return;
    pending = true;
    queueMicrotask(() => {
      pending = false;
      if (!api.workspace.isTrusted) return;
      const items: {
        id: string;
        parent?: string;
        label: string;
        state?: string;
        tags: string[];
        message?: string;
      }[] = [];
      nodes.clear();
      function visit(children: vscode.TestItemCollection, path: string[]) {
        for (const [id, item] of children) {
          const next = [...path, id],
            handle = JSON.stringify(next);
          nodes.set(handle, item);
          items.push({
            id: handle,
            parent: path.length ? JSON.stringify(path) : undefined,
            label: item.label,
            tags: item.tags.map((t) => t.id),
            ...states.get(item),
          });
          visit(item.children, next);
        }
      }
      if (!disposed) visit(controller.items, []);
      const snapshot = {
        id: key,
        label: controller.label,
        items,
        disposed,
        run,
        output,
        running: !!source || active.size > 0,
        coverage: interactiveServices ? [...coverage.values()] : undefined,
        profiles: [...profiles].flatMap(([id, p]) => {
          const profile = { id, label: p.label, tag: p.tag?.id };
          return p.supportsContinuousRun
            ? [profile, { ...profile, id: `watch:${id}`, label: `Watch · ${p.label}` }]
            : [profile];
        }),
      };
      const current = source;
      void runOwned(owner, () =>
        windowRequest<boolean>({ kind: "document", action: "publishTests", controller: snapshot }),
      )
        .then((cancel) => {
          if (cancel && current === source) current?.cancel();
        })
        .catch((error) => console.warn("Test Explorer:", error.message));
    });
  };
  const controller: vscode.TestController = {
    id,
    label,
    items: collection(undefined, owned, publish),
    refreshHandler: undefined,
    get resolveHandler() {
      return resolve;
    },
    set resolveHandler(handler) {
      resolve = handler;
      if (handler)
        queueMicrotask(() => {
          if (!disposed && handler === resolve && api.workspace.isTrusted)
            void Promise.resolve()
              .then(() => handler(undefined))
              .catch((e) => console.warn(e));
        });
    },
    createTestItem(id, label, uri) {
      const item: Item = {
        id,
        label,
        uri,
        parent: undefined,
        range: undefined,
        error: undefined,
        tags: [],
        canResolveChildren: false,
        busy: false,
        get children() {
          return children;
        },
      };
      const children = collection(item, owned, publish);
      owned.add(item);
      return item;
    },
    createRunProfile(
      label,
      kind,
      runHandler,
      isDefault = false,
      tag,
      supportsContinuousRun = false,
    ) {
      const key = String(++serial);
      const defaults = new EventEmitter<boolean>();
      const profile: vscode.TestRunProfile = {
        label,
        kind,
        tag,
        runHandler,
        supportsContinuousRun,
        configureHandler: undefined,
        get isDefault() {
          return isDefault;
        },
        set isDefault(value) {
          if (value !== isDefault) {
            isDefault = value;
            defaults.fire(value);
            publish();
          }
        },
        onDidChangeDefault: defaults.event,
        dispose() {
          if (watching === profile) {
            watching = undefined;
            source?.cancel();
            for (const [t, token] of active) if (token === source) t.end();
            source?.dispose();
            source = undefined;
          }
          profiles.delete(key);
          defaults.dispose();
          publish();
        },
      };
      profiles.set(key, profile);
      publish();
      return profile;
    },
    invalidateTestResults(items) {
      for (const item of items === undefined
        ? nodes.values()
        : Array.isArray(items)
          ? items
          : [items])
        states.delete(item);
      publish();
    },
    createTestRun(_request, name, persist = true) {
      if (disposed) throw Error("Controller disposed");
      const cancelled = source ?? new CancellationTokenSource();
      const closed = new EventEmitter<void>();
      const set = (
        item: Item,
        state: string,
        msg?: vscode.TestMessage | readonly vscode.TestMessage[],
        duration?: number,
      ) => {
        if (!active.has(task) || !owned.has(item)) return;
        const lines = (msg ? (Array.isArray(msg) ? msg : [msg]) : []).map((m: vscode.TestMessage) =>
          typeof m.message === "string" ? m.message : m.message.value,
        );
        if (duration !== undefined) lines.push(`${String(duration)} ms`);
        states.set(item, { state, message: lines.join("\n").slice(0, 2000) });
        publish();
      };
      const task: vscode.TestRun = {
        name,
        isPersisted: persist,
        token: cancelled.token,
        onDidDispose: closed.event,
        enqueued: (i) => set(i, "queued"),
        started: (i) => set(i, "running"),
        passed: (i, d) => set(i, "passed", undefined, d),
        skipped: (i) => set(i, "skipped"),
        failed: (i, m, d) => set(i, "failed", m, d),
        errored: (i, m, d) => set(i, "errored", m, d),
        appendOutput(text) {
          if (active.has(task)) {
            output = (output + text).slice(-16000);
            publish();
          }
        },
        addCoverage(file) {
          if (!active.has(task)) return;
          const c = file.statementCoverage;
          const path = file.uri.path;
          if (
            path &&
            path.length <= 1024 &&
            !/[\r\n\t]/.test(path) &&
            (coverage.size < 512 || coverage.has(path))
          )
            coverage.set(path, { path, covered: c.covered, total: c.total });
          task.appendOutput(`${file.uri.path} ${c.covered}/${c.total} statements\n`);
        },
        end() {
          if (!active.delete(task)) return;
          if (cancelled.token.isCancellationRequested)
            for (const item of nodes.values()) {
              const state = states.get(item)?.state;
              if (state === "running" || state === "queued")
                states.set(item, { state: "cancelled", message: "" });
            }
          if (cancelled !== source && ![...active.values()].includes(cancelled))
            cancelled.dispose();
          closed.fire();
          closed.dispose();
          publish();
        },
      };
      active.set(task, cancelled);
      publish();
      return task;
    },
    dispose() {
      if (disposed) return;
      controllers.delete(key);
      trusted.dispose();
      source?.cancel();
      for (const [t, token] of active) {
        token.cancel();
        t.end();
      }
      for (const p of profiles.values()) p.dispose();
      controller.items.replace([]);
      publish();
      disposed = true;
    },
  };
  const trusted = api.workspace.onDidGrantWorkspaceTrust(() => {
    publish();
    if (resolve)
      void Promise.resolve()
        .then(() => resolve?.(undefined))
        .catch((e) => console.warn(e));
  });
  controllers.set(key, async (event) =>
    runOwned(owner, async () => {
      if (!api.workspace.isTrusted || disposed) return;
      if (event.type === "cancel") {
        if (event.run === run) {
          watching = undefined;
          source?.cancel();
          for (const [t, token] of active) {
            token.cancel();
            t.end();
          }
          source?.dispose();
          source = undefined;
          publish();
        }
        return;
      }
      const continuous = event.profile.startsWith("watch:");
      const profile = profiles.get(continuous ? event.profile.slice(6) : event.profile);
      if (continuous && !profile?.supportsContinuousRun) return;
      const item = event.item ? nodes.get(event.item) : undefined;
      if (!profile || source || active.size || (event.item && !item)) return;
      run = event.run;
      coverage.clear();
      watching = continuous ? profile : undefined;
      output = "";
      source = new CancellationTokenSource();
      const current = source;
      const request = new TestRunRequest(item ? [item] : undefined, undefined, profile, continuous);
      try {
        if (item?.canResolveChildren) await resolve?.(item);
        if (!current.token.isCancellationRequested)
          await profile.runHandler(request, current.token);
      } catch (e) {
        if (source === current) {
          watching = undefined;
          output = String(e).slice(0, 16000);
          for (const [t, token] of active) if (token === current) t.end();
          if (item) states.set(item, { state: "errored", message: output.slice(0, 2000) });
        }
      } finally {
        if (source === current) {
          if (!watching) {
            source = undefined;
            if (![...active.values()].includes(current)) current.dispose();
          }
          publish();
        }
      }
    }),
  );
  publish();
  return controller;
}
export const testingApi = {
  tests: { createTestController },
  TestRunProfileKind: { Run: 1, Debug: 2, Coverage: 3 },
  TestTag,
  TestRunRequest,
  TestMessage,
  TestMessageStackFrame,
  TestCoverageCount,
  FileCoverage,
  StatementCoverage,
  BranchCoverage,
  DeclarationCoverage,
};
