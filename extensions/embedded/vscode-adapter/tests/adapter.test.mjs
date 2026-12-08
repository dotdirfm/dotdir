import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { fileURLToPath } from "node:url";
import test from "node:test";
import { Position, Range, Selection } from "../src/positions.ts";
import { commandLog, EventEmitter } from "../src/events.ts";
import { extensionMementos, receiveExtensionState } from "../src/vscode_memento.ts";

test("positions support both overloads and reversed selections retain their anchor", () => {
  const pos = new Position(3, 5);
  assert.deepEqual(pos.translate({ lineDelta: 1 }), pos.translate(1, 0));
  assert.deepEqual(pos.with({ character: 0 }), pos.with(3, 0));
  const selection = new Selection(3, 5, 1, 2);
  assert.ok(selection.isReversed);
  assert.deepEqual(selection.anchor, pos);
  assert.ok(new Range({ line: 1, character: 2 }, pos).contains(selection));
  assert.throws(() => pos.translate(-5), RangeError);
});

test("events run as the subscriber and disposal stops delivery", () => {
  const emitter = new EventEmitter();
  const owners = [];
  const sub = commandLog.run("subscriber", () =>
    emitter.event(() => owners.push(commandLog.getStore())),
  );
  commandLog.run("publisher", () => emitter.fire());
  sub.dispose();
  emitter.fire();
  assert.deepEqual(owners, ["subscriber"]);
});

test("workspace mementos isolate workspaces and extensions", async () => {
  let workspace = "first";
  const request = async ({ extension, data }) => {
    if (data.action === "snapshot") receiveExtensionState({ extension, entries: [] });
    else receiveExtensionState({ extension, change: data });
  };
  const open = (id) => extensionMementos(request, id, () => workspace);
  const a = await open("a");
  await a.workspaceState.update("key", { value: 1 });
  assert.equal((await open("b")).workspaceState.get("key"), undefined);
  workspace = "second";
  assert.deepEqual(a.workspaceState.keys(), []);
  workspace = "first";
  assert.deepEqual(a.workspaceState.get("key"), { value: 1 });
  await a.workspaceState.update("key", undefined);
  assert.equal(a.workspaceState.get("key", "fallback"), "fallback");
});

for (const event of [
  { kind: "registry", entries: [], retiring: true },
  { kind: "grantTrust", root: "/fixture" },
]) {
  test(
    `command host exits on enveloped ${event.kind} while stdin stays open`,
    { timeout: 5000 },
    async (t) => {
      const child = spawn(
        process.execPath,
        [fileURLToPath(new URL("../dist/adapter.mjs", import.meta.url))],
        {
          env: { ...process.env, DOTDIR_SERVICE_PROTOCOL: "1", DOTDIR_VSCODE_LANGUAGE: "0" },
          stdio: ["pipe", "ignore", "pipe"],
        },
      );
      t.after(() => child.kill());
      let errors = "";
      child.stderr.on("data", (data) => {
        errors += data;
      });
      const exit = once(child, "exit");
      child.stdin.write(`${JSON.stringify({ type: "window", event: { protocol: 1, event } })}\n`);
      assert.equal((await exit)[0], 0, errors);
    },
  );
}

test("pending writes overlay committed changes and roll back on failure", async () => {
  const extension = "fixture.concurrent";
  const deferred = Promise.withResolvers();
  const state = await extensionMementos(
    async ({ data }) => {
      if (data.action === "snapshot") {
        receiveExtensionState({ extension, entries: [["global", "__proto__", null]] });
      } else return deferred.promise;
    },
    extension,
    () => undefined,
  );
  const m = state.globalState;
  assert.equal(m.get("__proto__", "fallback"), null);
  const pending = m.update("key", { value: 1 });
  receiveExtensionState({ extension, change: { scope: "global", key: "key", value: 2 } });
  m.get("key").value = 9;
  assert.equal(m.get("key").value, 1);
  deferred.reject(new Error("disk full"));
  await assert.rejects(pending, /disk full/);
  assert.equal(m.get("key"), 2);
  assert.deepEqual(m.keys(), ["__proto__", "key"]);
});

test("ranges include touching endpoints and preserve unchanged bounds", () => {
  const first = new Range(0, 1, 1, 2);
  const next = new Range(1, 2, 2, 3);
  assert.deepEqual(first.intersection(next), new Range(1, 2, 1, 2));
  assert.equal(first.intersection(new Range(2, 0, 3, 0)), undefined);
  assert.deepEqual(first.union(next), new Range(0, 1, 2, 3));
  assert.ok(first.with({ end: next.end }).isEqual(first.union(next)));
});
