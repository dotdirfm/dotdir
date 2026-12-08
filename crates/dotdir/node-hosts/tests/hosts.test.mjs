import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { readFileSync, mkdtempSync, writeFileSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const host = (name) => fileURLToPath(new URL(`../dist/${name}.mjs`, import.meta.url));

test('filesystem replies preserve binary bytes, isolate logs and enforce limits', (t) => {
  const dir = mkdtempSync(join(tmpdir(), 'dotdir-provider-'));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const entry = join(dir, 'provider.mjs');
  writeFileSync(
    entry,
    `export default {
    readFile() { console.log('provider'); return Uint8Array.of(0,255) },
    readDirectory(address) { return address.segments }
  }`,
  );
  function run(op, limit = 100) {
    const child = spawnSync(process.execPath, [
      '--input-type=module',
      '--eval',
      readFileSync(host('filesystem_host'), 'utf8'),
      '--',
      entry,
      op,
      '{"segments":["é"]}',
      String(limit),
    ]);
    assert.equal(child.status, 0, child.stderr.toString());
    return child.stdout;
  }
  assert.deepEqual(run('readFile'), Buffer.from([0, 0, 255]));
  assert.equal(run('readDirectory').toString(), '\0["é"]');
  for (const [reply, pattern] of [
    [run('readFile', 1), /size limit/],
    [run('missing'), /must export/],
  ]) {
    assert.equal(reply[0], 1);
    assert.match(reply.subarray(1).toString(), pattern);
  }
});

test(
  'archive worker uses the extension SDK and tracks unsaved diagnostics',
  { timeout: 30000 },
  async (t) => {
    const child = spawn(process.execPath, [host('archive_typescript')]);
    t.after(() => child.kill());
    let errors = '';
    child.stderr.on('data', (chunk) => {
      errors += chunk;
    });
    const rootUri = pathToFileURL(join(tmpdir(), 'dotdir-virtual-root')).href;
    const uri = `${rootUri}/file.ts`;
    const send = (message) => {
      const json = JSON.stringify({ jsonrpc: '2.0', ...message });
      child.stdin.write(`Content-Length: ${Buffer.byteLength(json)}\r\n\r\n${json}`);
    };
    send({
      id: 1,
      method: 'initialize',
      params: {
        rootUri,
        initializationOptions: { extensionRoot: fileURLToPath(new URL('../', import.meta.url)) },
      },
    });
    let source = 'const café: number = "bad";';
    let bytes = Buffer.alloc(0);
    for await (const chunk of child.stdout) {
      bytes = Buffer.concat([bytes, chunk]);
      for (;;) {
        const end = bytes.indexOf('\r\n\r\n');
        if (end < 0) break;
        const size = Number(bytes.subarray(0, end).toString().split(':')[1]);
        if (bytes.length < end + 4 + size) break;
        const { id, method, params, result, error } = JSON.parse(
          bytes.subarray(end + 4, end + 4 + size).toString(),
        );
        bytes = bytes.subarray(end + 4 + size);
        assert.ifError(error);
        if (method === 'dotdir/activationFailed') assert.fail(params.message);
        if (method === 'dotdir/archiveFile') {
          const file = params.path === 'file.ts';
          const values = {
            fileExists: file,
            directoryExists: !params.path,
            readFile: file ? source : null,
            realpath: join(fileURLToPath(rootUri), params.path),
            getAccessibleEntries: { files: ['file.ts'], directories: [] },
          };
          send({ id, result: values[params.operation] });
        } else if (id === 1) {
          send({ method: 'textDocument/didOpen', params: { textDocument: { uri, text: source } } });
        } else if (method === 'dotdir/documentReady') {
          send({ id: 2, method: 'textDocument/diagnostic', params: { textDocument: { uri } } });
        } else if (id === 2) {
          assert.ok(
            result.items.some((item) => item.code === 2322),
            JSON.stringify(result),
          );
          source = 'const café: number = 1; café;';
          send({
            method: 'textDocument/didChange',
            params: { textDocument: { uri }, contentChanges: [{ text: source }] },
          });
          send({ id: 3, method: 'textDocument/diagnostic', params: { textDocument: { uri } } });
        } else if (id === 3) {
          assert.deepEqual(result.items, []);
          send({
            id: 4,
            method: 'textDocument/definition',
            params: { textDocument: { uri }, position: { line: 0, character: 25 } },
          });
        } else if (id === 4) {
          assert.equal(result[0].uri, uri);
          assert.equal(result[0].range.start.character, 6);
          send({ id: 5, method: 'shutdown' });
        } else if (id === 5) {
          send({ method: 'exit' });
          return;
        }
      }
    }
    assert.fail(errors || 'Archive worker exited early');
  },
);
