// Legacy isolated fixtures inject fake services into selected implementation bodies.
// End-to-end tests instead exercise the complete production bundle in both modes.
import { readFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';

export function read(name) {
  const base = new URL('../extensions/marketplace/vscode-adapter/src/', import.meta.url);
  const ts = new URL(name + '.ts', base);
  const source = stripTypeScriptTypes(readFileSync(ts, 'utf8'));
  return source
    .replace(/^import [^;]*;\s*$/gm, '')
    .replace(/^export\s*\{[^}]*\};\s*$/gm, '')
    .replace(/^export /gm, '');
}
