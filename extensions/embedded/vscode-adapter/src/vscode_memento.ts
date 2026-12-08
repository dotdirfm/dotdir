import type { Memento } from "vscode";

type Change = { scope: string; key: string; value?: unknown };
type Event = { extension: string } & (
  | { entries: [string, string, unknown][] }
  | { change: Change }
);
type Request = (message: {
  kind: "storage";
  extension: string;
  data: { action: "snapshot" } | ({ action: "update" } & Change);
}) => Promise<unknown>;

const stores = new Map<string, ReturnType<typeof createStore>>();
function createStore() {
  const values = new Map<string, Map<string, unknown>>();
  const pending = new Set<Change>();
  function apply({ scope, key, value }: Change) {
    let entries = values.get(scope);
    if (!entries) values.set(scope, (entries = new Map()));
    if (value === undefined) entries.delete(key);
    else entries.set(key, value);
  }
  function read(scope: string) {
    if (!pending.size) return values.get(scope) ?? new Map<string, unknown>();
    const entries = new Map(values.get(scope));
    for (const change of pending) {
      if (change.scope !== scope) continue;
      if (change.value === undefined) entries.delete(change.key);
      else entries.set(change.key, change.value);
    }
    return entries;
  }
  return { values, pending, apply, read };
}

// The desktop sends snapshots and committed deltas in commit order, before
// acknowledging a request. Pending writes remain visible until settled.
export function receiveExtensionState(event: Event) {
  const store = stores.get(event.extension);
  if (!store) return;
  if ("entries" in event) {
    store.values.clear();
    for (const [scope, key, value] of event.entries) store.apply({ scope, key, value });
  } else store.apply(event.change);
}

export async function extensionMementos(
  request: Request,
  extension: string,
  workspace: () => string | undefined,
) {
  const store = stores.get(extension) ?? createStore();
  stores.set(extension, store);
  await request({ kind: "storage", extension, data: { action: "snapshot" } });
  function memento(
    scope: () => string,
  ): Memento & { setKeysForSync(keys: readonly string[]): void } {
    return {
      get<T>(key: string, fallback?: T) {
        const value = store.read(scope()).get(key);
        return value === undefined ? fallback : (structuredClone(value) as T);
      },
      keys: () => [...store.read(scope()).keys()].sort(),
      async update(key, value) {
        const change = {
          scope: scope(),
          key,
          value: value === undefined ? undefined : JSON.parse(JSON.stringify(value)),
        };
        store.pending.add(change);
        try {
          await request({ kind: "storage", extension, data: { action: "update", ...change } });
        } finally {
          store.pending.delete(change);
        }
      },
      setKeysForSync() {},
    };
  }
  return {
    globalState: memento(() => "global"),
    workspaceState: memento(() => `workspace:${workspace() ?? ""}`),
  };
}
