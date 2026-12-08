import { build } from 'esbuild';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('.', import.meta.url));
const check = process.argv.includes('--check');
const debug = process.argv.includes('--debug');
const { outputFiles } = await build({
  absWorkingDir: root,
  entryPoints: ['src/index.ts'],
  outfile: debug ? 'dist/debug.mjs' : 'dist/adapter.mjs',
  platform: 'node',
  target: 'node22',
  format: 'esm',
  bundle: true,
  // The host audit probes live bindings by name. Keep identifiers stable.
  minifySyntax: !debug,
  minifyWhitespace: !debug,
  sourcemap: debug ? 'linked' : 'external',
  sourcesContent: false,
  write: false,
});
if (!check) await mkdir(new URL('dist/', import.meta.url), { recursive: true });
for (const { path, contents } of outputFiles) {
  if (!check) await writeFile(path, contents);
  else if (!path.endsWith('.map') && !(await readFile(path)).equals(Buffer.from(contents))) {
    throw Error('Stale VS Code adapter. Run pnpm build and commit dist/adapter.mjs.');
  }
}
