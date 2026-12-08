// Local audit. See docs/vscode-api-audit.md for prerequisites and review policy.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import assert from 'node:assert/strict';

const root = fileURLToPath(new URL('../', import.meta.url));
const dir = path.join(root, 'target', 'vscode-audit');
fs.mkdirSync(dir, { recursive: true });
const ts = createRequire(path.join(dir, 'audit.cjs'))(process.env.TYPESCRIPT_PATH || 'typescript');
// Advance only after the review in docs/vscode-api-audit.md.
const reviewed = '1.149.0';
assert.equal(
  fs.readFileSync(path.join(root, 'extensions/embedded/vscode-adapter/vscode-version.txt'), 'utf8').trim(),
  reviewed,
  'Review host compatibility before changing the advertised version',
);
const pins = {
  '1.105.0': '58a555fc1e70f9c881159c59a18ae35fbbcc9a96123d63c321580f111ea13c29',
  '1.149.0': '1100202846278445e33f466d04d98378408da78cb9a4ec0c941ccecba75b769a',
};
async function pinned(tag) {
  const file = path.join(dir, tag + '.d.ts');
  let bytes;
  if (fs.existsSync(file)) bytes = fs.readFileSync(file);
  else {
    const response = await fetch(
      'https://raw.githubusercontent.com/microsoft/vscode/' + tag + '/src/vscode-dts/vscode.d.ts',
    );
    if (!response.ok) throw Error(tag + ' download failed ' + response.status);
    bytes = Buffer.from(await response.arrayBuffer());
  }
  assert.equal(
    createHash('sha256').update(bytes).digest('hex'),
    pins[tag],
    file + ' checksum mismatch',
  );
  fs.writeFileSync(file, bytes);
  return file;
}
function declarations(file) {
  const source = ts.createSourceFile(
    file,
    fs.readFileSync(file, 'utf8'),
    ts.ScriptTarget.Latest,
    true,
  );
  assert.equal(source.parseDiagnostics.length, 0, 'Invalid declarations in ' + file);
  const signatures = new Map(),
    runtime = new Set();
  const printer = ts.createPrinter({ removeComments: true, newLine: ts.NewLineKind.LineFeed });
  function add(key, node) {
    const lines = signatures.get(key) ?? [];
    lines.push(printer.printNode(ts.EmitHint.Unspecified, node, source));
    signatures.set(key, lines);
  }
  function visit(nodes, prefix = '') {
    for (const node of nodes) {
      if (ts.isModuleDeclaration(node)) {
        const name = node.name.text;
        if (name !== 'vscode') runtime.add(prefix + name);
        visit(node.body.statements, name === 'vscode' ? prefix : prefix + name + '.');
      } else if (ts.isVariableStatement(node)) {
        for (const d of node.declarationList.declarations) {
          const key = prefix + d.name.getText(source);
          runtime.add(key);
          add(key, node);
        }
      } else if (node.name) {
        const key = prefix + node.name.getText(source);
        if (
          ts.isClassDeclaration(node) ||
          ts.isEnumDeclaration(node) ||
          ts.isFunctionDeclaration(node)
        )
          runtime.add(key);
        if (node.members) {
          // Include the declaration header (inheritance and type parameters).
          signatures.set(key, [
            printer.printNode(ts.EmitHint.Unspecified, node, source).split('{')[0],
          ]);
          for (const member of node.members)
            add(
              key +
                '.' +
                (member.name?.getText(source) ??
                  (ts.isConstructorDeclaration(member) ? 'constructor' : 'signature')),
              member,
            );
        } else add(key, node);
      }
    }
  }
  visit(source.statements);
  assert(runtime.has('window.createQuickPick'));
  return { signatures, runtime };
}
const before = declarations(await pinned('1.105.0'));
const after = declarations(process.argv[2] ?? (await pinned(reviewed)));
const changes = {};
for (const key of new Set([...before.signatures.keys(), ...after.signatures.keys()])) {
  const a = before.signatures.get(key) ?? [],
    b = after.signatures.get(key) ?? [];
  if (JSON.stringify(a) !== JSON.stringify(b)) changes[key] = { before: a, after: b };
}
if (!process.argv[2]) {
  assert(changes['workspace.registerTimelineProvider']);
  assert(changes['QuickPickItem.resourceUri']);
  assert(changes['WebviewPanel.iconPath']);
}
const write = (name, value) =>
  fs.writeFileSync(path.join(dir, name + '.json'), JSON.stringify(value, null, 2));
write('changes', changes);
const names = [...after.runtime].sort();
write('exports', names);
const run = (cmd, args) =>
  execFileSync(cmd, args, {
    cwd: root,
    stdio: 'inherit',
    env: { ...process.env, DOTDIR_API_AUDIT_DIR: dir },
  });
run(process.execPath, ['--test', 'crates/dotdir/tests/accounts.test.mjs']);
for (const host of ['command', 'language'])
  fs.rmSync(path.join(dir, host + '.json'), { force: true });
run('cargo', [
  'test',
  '--locked',
  '-p',
  'dotdir',
  '--bin',
  'dotdir',
  ...(process.platform === 'darwin' ? ['--features', 'fast-ui'] : []),
  '--',
  '--include-ignored',
  'audit_extension_hosts',
  'engine_requirements_warn',
  'editor_events_in_both_hosts',
]);
const read = (name) => JSON.parse(fs.readFileSync(path.join(dir, name + '.json')));
const command = read('command'),
  language = read('language');
const rows = names.map((k) => [k, command[k], language[k]]);
assert(rows.every((row) => row.every(Boolean)));
fs.writeFileSync(
  path.join(dir, 'hosts.tsv'),
  [['API', 'Command', 'Language'], ...rows].map((row) => row.join('\t')).join('\n') + '\n',
);
console.log(
  Object.keys(changes).length +
    ' changed declarations, ' +
    names.length +
    ' runtime paths. See ' +
    dir,
);

// An exploratory declaration file can have different exports by design.
if (!process.argv[2]) {
  // A reviewed snapshot alone can accidentally bless new placeholders.
  for (const [name, ...hosts] of rows) {
    if (!before.runtime.has(name))
      assert(hosts.every(status => status === 'working (probe)'), 'Probe new runtime API ' + name);
  }
  const baseline = path.join(root, 'docs/vscode-api-hosts.tsv');
  const current = path.join(dir, 'hosts.tsv');
  if (
    fs.readFileSync(baseline, 'utf8').replaceAll('\r\n', '\n') !== fs.readFileSync(current, 'utf8')
  ) {
    throw Error(
      'Host surface changed. Review git diff --no-index docs/vscode-api-hosts.tsv target/vscode-audit/hosts.tsv and update the baseline after verification.',
    );
  }
}
