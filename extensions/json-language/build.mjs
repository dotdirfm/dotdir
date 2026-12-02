import { build } from 'esbuild';
import { readFile, writeFile } from 'node:fs/promises';

// Rust embeds the bundle so a normal DotDir build never needs npm.
const result = await build({
  entryPoints: ['server.mjs'], bundle: true, platform: 'node', target: 'node22',
  supported: { 'template-literal': false }, format: 'esm', mainFields: ['module', 'main'], minify: true,
  banner: { js: "import {createRequire} from 'node:module'; const require=createRequire(import.meta.url);" },
  legalComments: 'inline', metafile: true, write: false
});
const packages = new Set(Object.keys(result.metafile.inputs)
  .map(path => /^node_modules\/((?:@[^/]+\/)?[^/]+)\//.exec(path)?.[1]).filter(Boolean));
const notices = [];
for (const name of [...packages].sort()) {
  const dir = 'node_modules/' + name;
  let license;
  for (const file of ['LICENSE.md', 'License.txt', 'LICENSE']) {
    license = await readFile(dir + '/' + file, 'utf8').catch(() => undefined);
    if (license) break;
  }
  // @vscode/l10n declares MIT and omits the license file from its npm package.
  if (!license && name === '@vscode/l10n') license = await readFile('node_modules/vscode-json-languageservice/LICENSE.md', 'utf8');
  if (!license) throw new Error('Missing license for ' + name);
  notices.push(name + '\n' + license);
  const thirdParty = await readFile(dir + '/thirdpartynotices.txt', 'utf8').catch(() => undefined);
  if (thirdParty) notices.push(thirdParty);
}
await writeFile('server.bundle.mjs', '/*!\n' + notices.join('\n').split(/\r?\n/).map(line => line.trimEnd()).join('\n').replaceAll('*/', '* /') + '\n*/\n' + result.outputFiles[0].text);
