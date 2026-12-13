// Local audit. See docs/vscode-api-audit.md for prerequisites and review policy.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';
import { pinned, reviewed } from './vscode-declarations.mjs';
import { execFileSync } from 'node:child_process';
import assert from 'node:assert/strict';

const root = fileURLToPath(new URL('../', import.meta.url));
const dir = path.join(root, 'target', 'vscode-audit');
fs.mkdirSync(dir, { recursive: true });
const ts = createRequire(path.join(dir, 'audit.cjs'))(process.env.TYPESCRIPT_PATH || 'typescript');
function declarations(file) {
  const program = ts.createProgram([file], { noLib: true, noResolve: true });
  const source = program.getSourceFile(file);
  const checker = program.getTypeChecker();
  const enums = {}, statics = {}, fields = {}, methodsByType = {};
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
        if (ts.isEnumDeclaration(node)) {
          enums[key] = {};
          for (const member of node.members) {
            const value = checker.getConstantValue(member);
            assert.notEqual(value, undefined, `Unresolved enum constant in ${key}`);
            enums[key][member.name.text] = value;
          }
        }
        if (ts.isClassDeclaration(node)) {
          const methods = new Set(), instance = new Set();
          for (const member of node.members) {
            if (member.questionToken || !member.name?.text) continue;
            const modifiers = ts.getCombinedModifierFlags(member);
            if (modifiers & (ts.ModifierFlags.Private | ts.ModifierFlags.Protected)) continue;
            if (ts.isPropertyDeclaration(member) && modifiers & ts.ModifierFlags.Static) {
              (fields[key] ??= []).push(member.name.text);
            }
            if (!ts.isMethodDeclaration(member)) continue;
            const target = modifiers & ts.ModifierFlags.Static ? methods : instance;
            target.add(member.name.text);
          }
          if (methods.size) statics[key] = [...methods];
          if (instance.size) methodsByType[key] = [...instance];
        }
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
  return { signatures, runtime, enums, statics, fields, methodsByType };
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
write('contracts', {enums: after.enums, statics: after.statics, fields: after.fields, methods: after.methodsByType});
const run = (cmd, args, stdio = 'inherit') =>
  execFileSync(cmd, args, {
    cwd: root,
    stdio,
    encoding: 'utf8',
    env: { ...process.env, DOTDIR_API_AUDIT_DIR: dir },
  });
run(process.execPath, ['--test', 'crates/dotdir/node-tests/accounts.test.mjs']);
for (const host of ['command', 'language'])
  fs.rmSync(path.join(dir, host + '.json'), { force: true });
const hostTests = path.join(dir, process.platform === 'win32' ? 'hosts.exe' : 'hosts');
run('rustc', ['--edition=2024', '--test', 'scripts/test-vscode-hosts.rs', '-o', hostTests]);
run(hostTests, []);
const engine = run('cargo', [
  'test',
  '--locked',
  '-p',
  'dotdir',
  '--lib',
  ...(process.platform === 'darwin' ? ['--features', 'fast-ui'] : []),
  'engine_requirements_warn_without_blocking',
  '--', '--format', 'pretty',
], ['ignore', 'pipe', 'inherit']);
process.stdout.write(engine);
assert.match(engine, /^test result: ok\. 1 passed;/m, 'Expected one passing engine check');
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
  for (const name of ['command', 'language']) {
    assert.deepEqual(read(name + '.mismatches'), [], name + ' enum values and class members');
  }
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
