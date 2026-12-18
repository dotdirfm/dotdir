// Isolated macOS reference comparison. Never load user extensions or profile data.
import fs from "node:fs";
import os from "node:os";
import { join, resolve } from "node:path";
import { createHash } from "node:crypto";
import { spawn, execFileSync } from "node:child_process";
import { setTimeout as sleep } from "node:timers/promises";
import assert from "node:assert/strict";
import { reviewed } from "../../vscode-declarations.mjs";
const sha = "c1c08d4bc39acf595a956a93846b9cd257d466af";
const [archive, app, output] = process.argv.slice(2).map((x) => resolve(x));
assert(output, 'run.mjs vscode-source.tar.gz "Visual Studio Code.app" results.json');
assert.equal(process.versions.node, "24.24.0");
assert.equal(reviewed, "1.150.0");
const hash = (p) => createHash("sha256").update(fs.readFileSync(p)).digest("hex");
assert.equal(hash(archive), "1133b3afd1e3f31f27bb1695245e8ade825cac787ca9d16aa107f7959d733e6a");
const read = (p) => JSON.parse(fs.readFileSync(p));
const product = join(app, "Contents/Resources/app");
assert.equal(read(join(product, "product.json")).commit, sha);
assert.equal(read(join(product, "package.json")).version, reviewed);
const here = import.meta.dirname;
const tmp = fs.realpathSync(fs.mkdtempSync(join("/tmp", "dotdir-hosts-")));
const fixture = join(here, "fixture");
const adapter = resolve(here, "../../../extensions/marketplace/vscode-adapter/dist/adapter.mjs");
const upstream = join(tmp, "upstream.mjs");
const driver = join(tmp, "adapter.mjs");
const modes = ["adapter", "upstream", "reference"];
const sampleCount = 3;
const combined = {
  version: reviewed,
  commit: sha,
  fixture: hash(join(fixture, "extension.cjs")),
  platform: os.platform() + "-" + os.arch(),
  sampleCount,
  hosts: {},
};
function prepare() {
  const src = join(tmp, "source");
  fs.mkdirSync(src);
  execFileSync("tar", ["xzf", archive, "--strip-components=1", "-C", src]);
  for (const file of ["package.json", "pnpm-lock.yaml"])
    fs.copyFileSync(join(here, file), join(tmp, file));
  execFileSync("pnpm", ["install", "--frozen-lockfile", "--ignore-scripts"], {
    cwd: tmp,
    stdio: "inherit",
  });
  execFileSync(process.execPath, [join(here, "build.mjs"), src, tmp], { cwd: here });
  const program = fs.readFileSync(adapter, "utf8"),
    entry = "startTransport();\n";
  assert(program.endsWith(entry));
  fs.writeFileSync(
    driver,
    program.slice(0, -entry.length) + fs.readFileSync(join(here, "adapter.mjs"), "utf8"),
  );
}
async function launch(mode, profile, crash = false) {
  const ws = join(profile, "workspace"),
    marker = join(ws, "pause"),
    life = join(ws, "lifecycle");
  fs.mkdirSync(ws, { recursive: true });
  fs.writeFileSync(join(ws, "fixture.txt"), "abc\n");
  if (crash) fs.writeFileSync(marker, "");
  const env = { HOME: profile, PATH: process.env.PATH, TMPDIR: profile, LANG: "en_US.UTF-8" };
  let bin = process.execPath,
    args = [mode === "adapter" ? driver : upstream, profile, fixture];
  if (mode === "adapter")
    Object.assign(env, {
      DOTDIR_SERVICE_PROTOCOL: "1",
      DOTDIR_INTERACTIVE_SERVICES: "1",
      DOTDIR_VSCODE_LANGUAGE: "1",
    });
  if (mode === "bare") env.OMIT_EDITOR_BRIDGE = "1";
  if (mode === "reference") {
    bin = join(app, "Contents/MacOS/Code");
    const user = join(profile, "user"),
      extensions = join(profile, "extensions");
    fs.mkdirSync(join(user, "User"), { recursive: true });
    fs.mkdirSync(extensions);
    fs.writeFileSync(
      join(user, "User/settings.json"),
      JSON.stringify({
        "telemetry.telemetryLevel": "off",
        "update.mode": "none",
        "extensions.autoUpdate": false,
      }),
    );
    args = [
      "--disable-extensions",
      "--disable-workspace-trust",
      "--skip-welcome",
      "--skip-release-notes",
      "--disable-updates",
      "--disable-telemetry",
      "--user-data-dir=" + user,
      "--extensions-dir=" + extensions,
      "--extensionDevelopmentPath=" + fixture,
      "--extensionTestsPath=" + join(here, "reference.cjs"),
      ws,
    ];
  }
  const start = Date.now();
  const child = spawn(bin, args, {
    env,
    cwd: ws,
    stdio: ["ignore", "ignore", "pipe"],
    timeout: 60000,
    killSignal: "SIGKILL",
  });
  let err = "";
  child.stderr.on("data", (b) => {
    err = (err + b).slice(-1500);
  });
  const ended = new Promise((res, rej) => {
    child.once("exit", (code, signal) => res({ code, signal }));
    child.once("error", rej);
  });
  if (crash) {
    while (!fs.existsSync(life) && child.exitCode === null && !child.signalCode) await sleep(10);
    child.kill("SIGKILL");
    assert.equal((await ended).signal, "SIGKILL");
    assert.equal(fs.readFileSync(life, "utf8"), "activate\n");
    fs.unlinkSync(marker);
    return;
  }
  const { code } = await ended;
  assert.equal(code, 0, mode + " " + err);
  const result = read(join(ws, "observed.json"));
  result.startMs = result.activatedAt - start;
  delete result.activatedAt;
  result.results.shutdown = fs.readFileSync(life, "utf8").endsWith("activate\ndeactivate\n")
    ? "pass"
    : "missing deactivate";
  return result;
}
try {
  prepare();
  const samples = Object.fromEntries(modes.map((mode) => [mode, []]));
  for (let i = 0; i < sampleCount; i++)
    for (const mode of modes) {
      console.log(mode, i + 1);
      samples[mode].push(await launch(mode, join(tmp, mode + i)));
    }
  const sizes = {
    adapter,
    upstream,
    reference: join(product, "out/vs/workbench/api/node/extensionHostProcess.js"),
  };
  for (const mode of modes) {
    const list = samples[mode],
      first = list[0];
    for (const test of list) assert.deepEqual(test.results, first.results);
    const median = (field) =>
      list.map((s) => s[field]).sort((a, b) => a - b)[Math.floor(list.length / 2)];
    const record = (combined.hosts[mode] = {
      node: first.node,
      bytes: fs.statSync(sizes[mode]).size,
      startMs: median("startMs"),
      rss: median("rss"),
      pingUs: median("pingUs"),
      results: { ...first.results },
    });
    if (mode !== "reference") {
      const dir = join(tmp, mode + "-restart");
      await launch(mode, dir, true);
      const again = await launch(mode, dir);
      assert.deepEqual(again.results, first.results);
      record.results.restart = "pass";
    }
  }
  combined.withoutEditorBridge = (await launch("bare", join(tmp, "bare"))).results;
  combined.calls = fs.readFileSync(join(tmp, "upstream0/calls"), "utf8").trim().split("\n");
  fs.writeFileSync(output, JSON.stringify(combined, null, 2) + "\n");
  console.log(output);
} finally {
  fs.rmSync(tmp, { recursive: true, force: true });
}
