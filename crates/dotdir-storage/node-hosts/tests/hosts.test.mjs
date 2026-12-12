import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const host = (name) => fileURLToPath(new URL(`../dist/${name}.mjs`, import.meta.url));

test("filesystem replies preserve binary bytes, isolate logs and enforce limits", (t) => {
  const dir = mkdtempSync(join(tmpdir(), "dotdir-provider-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const entry = join(dir, "provider.mjs");
  writeFileSync(
    entry,
    `export default {
    readFile() { console.log('provider'); return Uint8Array.of(0,255) },
    readDirectory(address) { return address.segments }
  }`,
  );
  function run(op, limit = 100) {
    const child = spawnSync(process.execPath, [
      "--input-type=module",
      "--eval",
      readFileSync(host("filesystem_host"), "utf8"),
      "--",
      entry,
      op,
      '{"segments":["é"]}',
      String(limit),
    ]);
    assert.equal(child.status, 0, child.stderr.toString());
    return child.stdout;
  }
  assert.deepEqual(run("readFile"), Buffer.from([0, 0, 255]));
  assert.equal(run("readDirectory").toString(), '\0["é"]');
  for (const [reply, pattern] of [
    [run("readFile", 1), /size limit/],
    [run("missing"), /must export/],
  ]) {
    assert.equal(reply[0], 1);
    assert.match(reply.subarray(1).toString(), pattern);
  }
});
