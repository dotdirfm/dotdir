// Legacy isolated fixtures inject fake services into selected implementation bodies.
// End-to-end tests instead exercise the complete production bundle in both modes.
import { readFileSync, existsSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';

export function read(name) {
  const base = new URL('../extensions/embedded/vscode-adapter/src/', import.meta.url);
  const ts = new URL(name + '.ts', base);
  const source = existsSync(ts)
    ? stripTypeScriptTypes(readFileSync(ts, 'utf8'))
    : readFileSync(new URL(name + '.mjs', base), 'utf8');
  return source.replace(/^import .*?;\s*$/gm, '').replace(/^export \{.*?\};$/gm, '').replace(/^export /gm, '');
}
