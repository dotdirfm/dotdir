import type { Memento } from 'vscode';
import { DatabaseSync, type StatementSync } from 'node:sqlite';
import { closeSync, mkdirSync, openSync } from 'node:fs';
import { dirname } from 'node:path';

// Global and workspace mementos belong to the same extension host. Open the
// database on first use, including when a host runs independently of the UI.
export function extensionMementos(
  path: string,
  extension: string,
  workspace: () => string | undefined,
) {
  let statements: Record<'get' | 'keys' | 'put' | 'remove', StatementSync> | undefined;
  function storage() {
    if (!statements) {
      mkdirSync(dirname(path), { recursive: true });
      closeSync(openSync(path, 'a', 0o600));
      const db = new DatabaseSync(path);
      db.exec(`PRAGMA busy_timeout=5000;
        CREATE TABLE IF NOT EXISTS extension_state (
          extension TEXT NOT NULL, scope TEXT NOT NULL, key TEXT NOT NULL, value TEXT NOT NULL,
          PRIMARY KEY(extension, scope, key)
        ) WITHOUT ROWID;`);
      statements = {
        get: db.prepare(
          'SELECT value FROM extension_state WHERE extension=? AND scope=? AND key=?',
        ),
        keys: db.prepare(
          'SELECT key FROM extension_state WHERE extension=? AND scope=? ORDER BY key',
        ),
        put: db.prepare(`INSERT INTO extension_state VALUES (?,?,?,?)
          ON CONFLICT(extension,scope,key) DO UPDATE SET value=excluded.value`),
        remove: db.prepare('DELETE FROM extension_state WHERE extension=? AND scope=? AND key=?'),
      };
    }
    return statements;
  }
  function memento(
    resolveScope: () => string,
  ): Memento & { setKeysForSync(keys: readonly string[]): void } {
    return {
      get<T>(key: string, fallback?: T) {
        const row = storage().get.get(extension, resolveScope(), key);
        return row ? JSON.parse(String(row.value)) : fallback;
      },
      keys: () =>
        storage()
          .keys.all(extension, resolveScope())
          .map((row) => String(row.key)),
      async update(key, value) {
        if (value === undefined) storage().remove.run(extension, resolveScope(), key);
        else storage().put.run(extension, resolveScope(), key, JSON.stringify(value));
      },
      setKeysForSync() {},
    };
  }
  return {
    globalState: memento(() => 'global'),
    workspaceState: memento(() => 'workspace:' + (workspace() ?? '')),
  };
}
