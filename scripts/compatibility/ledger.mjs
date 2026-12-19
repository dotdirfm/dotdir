import { createHash } from "node:crypto";
// Scenario metadata is reviewed separately from the generated API inventory.
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { reviewed } from "../vscode-declarations.mjs";

process.chdir(fileURLToPath(new URL("../../", import.meta.url)));
const read = (file) => fs.readFileSync(file, "utf8").replaceAll("\r\n", "\n");
const cases = JSON.parse(read("scripts/compatibility/scenarios.json"));
const surface = new Set(
  read("docs/vscode-api-hosts.tsv")
    .trim()
    .split("\n")
    .slice(1)
    .map((l) => l.split("\t")[0]),
);
const statuses = ["verified", "partial", "unsupported", "inert", "untested"];
const fixture = "crates/dotdir/tests/fixtures/api-audit.mjs";
const lines = read(fixture).split("\n");
const out = [
  "# VS Code behavior by scenario",
  "",
  "Target " +
    reviewed +
    ". Reproduce with `node scripts/compatibility/ledger.mjs`. " +
    "The host column identifies the tested transport. The evidence links point to assertions in the production fixture.",
  "",
  "Statuses are " + statuses.join(", ") + ". An untested case has no runtime observation.",
  "",
  "API | Host | Scenario | Expected | Observed | Status | Evidence | Gap",
  "---|---|---|---|---|---|---|---",
];

function runHosts() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "dotdir-ledger-"));
  const file = path.join(dir, "observations.jsonl");
  const exe = path.join(dir, process.platform === "win32" ? "hosts.exe" : "hosts");
  try {
    execFileSync("rustc", ["--edition=2024", "--test", "scripts/test-vscode-hosts.rs", "-o", exe]);
    execFileSync(exe, [], {
      env: { ...process.env, DOTDIR_LEDGER: file },
      stdio: "inherit",
      timeout: 120000,
    });
    return read(file)
      .trim()
      .split("\n")
      .map((line) => JSON.parse(line));
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

function check(row, host, results) {
  const key = host + "/" + row.id;
  const matches = results.filter((r) => r.host === host && r.id === row.id);
  assert.equal(
    matches.length,
    row.status === "untested" ? 0 : 1,
    "Missing or duplicate evidence for " + key,
  );
  const actual = matches.length ? matches[0].result : null;
  if (row.status !== "untested") assert(actual !== undefined && actual !== null);
  assert.deepEqual(actual, row.observed, "Changed behavior for " + key);
  return actual;
}

const observations = runHosts();
assert.equal(new Set(cases.map((c) => c.id)).size, cases.length);
for (const r of observations)
  assert(
    cases.some((c) => c.id === r.id),
    "Orphan fixture " + r.id,
  );
for (const row of cases) {
  assert(surface.has(row.api), "Unknown API " + row.api);
  assert(statuses.includes(row.status) && row.expected && row.scenario);
  if (row.status !== "verified") assert(Number.isInteger(row.issue) && row.issue > 0);
  const line = lines.findIndex((l) => l.includes("evidence('" + row.id + "'")) + 1;
  assert.equal(Boolean(line), row.status !== "untested", "Stale test reference " + row.id);
  for (const host of ["command", "language"]) {
    const actual = check(row, host, observations);
    const issue = row.issue
      ? "[#" + row.issue + "](https://github.com/dotdirfm/dotdir/issues/" + row.issue + ")"
      : "—";
    out.push(
      [
        row.api,
        host,
        row.scenario,
        row.expected,
        actual === null ? "—" : JSON.stringify(actual),
        row.status,
        line ? "[" + row.id + "](../" + fixture + "#L" + line + ")" : "—",
        issue,
      ].join(" | "),
    );
  }
}
// Replay the command-host failure seen before 1.0.6 and ensure a missing test also fails.
const hint = cases.find((c) => c.id === "hint-action");
assert.throws(
  () =>
    check(hint, "command", [{ id: hint.id, host: "command", result: "Missing command context" }]),
  /Changed behavior/,
);
assert.throws(() => check(hint, "language", []), /Missing or duplicate/);
// Historical measurements are recorded explicitly. CI verifies their provenance
// and rendering without starting Electron or downloading the upstream source.
const lab = "scripts/compatibility/upstream/";
const sample = JSON.parse(read(lab + "results.json"));
assert.equal(sample.version, reviewed);
assert.equal(
  sample.fixture,
  createHash("sha256")
    .update(read(lab + "fixture/extension.cjs"))
    .digest("hex"),
  "Rerun the comparison after changing its fixture",
);
const hosts = ["adapter", "upstream", "reference"];
out.push(
  "",
  "## Upstream host experiment",
  "",
  "[Decision and reproduction](upstream-host.md) · [Raw observations](../" +
    lab +
    "results.json) · [Fixture](../" +
    lab +
    "fixture/extension.cjs) · [#630](https://github.com/dotdirfm/dotdir/issues/630)",
  "",
  "Recorded medians from " +
    sample.sampleCount +
    " fresh processes per host on " +
    sample.platform +
    ". The VS Code reference includes workbench startup. The experiment uses a loopback RPC transport. These times do not predict desktop launch time.",
  "",
  "Host | Node | Activation (ms) | RSS (MiB) | Local command (µs) | Entry JS (bytes)",
  "---|---|---:|---:|---:|---:",
);
for (const name of hosts) {
  const h = sample.hosts[name];
  out.push([name, h.node, h.startMs, (h.rss / 1048576).toFixed(1), h.pingUs, h.bytes].join(" | "));
}
out.push(
  "",
  "Scenario | Adapter | Upstream with bridge | VS Code | Upstream without editor bridge",
  "---|---|---|---|---",
);
for (const key of Object.keys(sample.hosts.adapter.results)) {
  const values = hosts.map((name) => sample.hosts[name].results[key] ?? "untested");
  out.push([key, ...values, sample.withoutEditorBridge[key] ?? "untested"].join(" | "));
}
out.push(
  "",
  "Restart means the harness killed one host during activation and relaunched it with the same disposable profile. The stock application was excluded from this fault test.",
);
const pins = JSON.parse(read("scripts/compatibility/packages.json"));
const evidence = read("scripts/compatibility/lifecycle.jsonl").trim().split("\n").map(JSON.parse);
assert.deepEqual(evidence.map(({ id, version }) => [id, version]), pins.map(({ id, version }) => [id, version]));
out.push(
  "",
  "## Pinned Open VSX packages",
  "",
  "The [macOS lifecycle sample](../scripts/compatibility/lifecycle.jsonl) covers activation, configuration defaults, command discovery and disposal. Only explicitly named commands were executed. See the [reproduction instructions](../scripts/compatibility/README.md).",
  "",
  "Package | Version | First run | Restart | Command | Runtime limitation",
  "--- | --- | --- | --- | --- | ---",
);
for (const row of evidence) {
  const { id, version, first, restart, status } = row;
  for (const run of [first, restart]) {
    assert.ok(["unavailable", "failed", "passed"].includes(run?.status ?? status));
    if (run?.status === "passed") {
      assert.equal(run.active, true);
      if (id === "yzhang.markdown-all-in-one") {
        assert.equal(run.command, "toggleBold");
        assert.equal(run.selection, "0..7");
      }
    }
  }
  out.push([id, version, first?.status ?? status, restart?.status ?? status,
    first?.command ?? "—", first?.runtime ?? restart?.runtime ?? row.reason ?? "—"].join(" | "));
}
const report = "docs/vscode-compatibility.md";
const generated = out.join("\n") + "\n";
if (process.argv.includes("--write")) fs.writeFileSync(report, generated);
assert.equal(read(report), generated, "Stale report. Review and regenerate with --write");
console.log(observations.length + " host observations verified");
