# Decision on the upstream extension host

**Keep the DotDir adapter as the default.** Keep the upstream host as an opt-in
comparison tool. Changing either production host requires a separate decision.
The [recorded comparison](vscode-compatibility.md#upstream-host-experiment) and
[raw results](../scripts/compatibility/upstream/results.json) cover one small
Node extension. This experiment cannot establish compatibility for other
extensions or for native providers.

## What the experiment showed

All three implementations passed the same eight checks and called the
extension's deactivation hook. The prototype needed extra workbench services to
reach this result. Removing the editor bridge left command registration and
diagnostics intact but broke completion, hint actions and edits. An upstream
host alone would leave DotDir responsible for the behavior of these services.

The adapter used less resident memory and reached the fixture faster in this
sample. Keep it while we gather evidence of an actual API gap that only an
upstream host can fix. Before reconsidering, run several real extensions with
multi-document edits, remote files, trust changes and provider cancellation.
Budget for testing private protocol changes at every upstream upgrade.

## Boundary and limitations

- The [fixture](../scripts/compatibility/upstream/fixture/extension.cjs) is
  `dotdirprobe.behavior` 1.0.0. It uses Node filesystem and crypto APIs, the same
  plaintext document, empty extension settings and a trusted disposable folder
  everywhere. It tests a local command, cancellation notification, diagnostic
  collection round trip, completion lookup, multipart hint command dispatch and
  a workspace edit read back through the document API. The diagnostic check
  does not exercise the Problems UI. Restricted mode is outside this comparison.
- The [adapter harness](../scripts/compatibility/upstream/adapter.mjs) loads
  the production language bundle, replacing only its transport entry point in
  a temporary copy. It invokes activation directly in the extension's context.
  It relays the fixture's single-file text edit through the document change
  handler. Normal DotDir discovery, permissions and signing run separately.
- The [upstream harness](../scripts/compatibility/upstream/upstream.ts)
  instantiates Microsoft's ExtensionHostMain with Node services and a pair of
  RPCProtocol endpoints in the same disposable process. No upstream source
  patches are required. It uses a memory log URI, an empty configuration,
  a workspace and document delta, command activation and an allowlist of
  lifecycle acknowledgements. It implements only the fixture's provider handles,
  completion fields, hint results and single-range edit. Logger, task, storage,
  diagnostic and telemetry acknowledgements are stubs. It has no production
  transport, isolation boundary between RPC peers, persistence or full UI.
  The raw results list observed private RPC methods. In particular, provider
  handles, compact completion fields and document change events must track
  upstream source.
- The reference uses the pinned stock VS Code application with its extension
  test runner, a fresh user data directory and an empty extension directory.
  Its startup includes Electron, the workbench, built-ins and test startup.
  Both standalone hosts run in new Node processes. Each activation interval
  runs from process spawn to the extension's activate function. Caches are
  warmable. RSS is sampled inside the host at the end of the fixture. Local
  command latency is the median of 101 awaited calls. Entry sizes exclude
  dependencies and runtimes, and the prototype is unminified. These numbers
  cannot be compared as installer sizes or end-to-end editor latencies.
- Each standalone host also underwent forced termination during activation
  and a harness-driven restart with the same temporary profile. This verifies
  a clean relaunch, not automatic production recovery. The stock app was
  excluded from fault injection. The harness runs only this trusted fixture.
  A child process with a temporary HOME is not a sandbox.

## Reproduce on Apple Silicon

Use Node 24.24.0, pnpm 11.25.0 and the pinned arm64 VS Code 1.150.0
application (embedded Node 24.22.3). Run from the repository root. The
[runner](../scripts/compatibility/upstream/run.mjs) validates the source archive
SHA-256, app version and commit. It opens disposable VS Code test instances.
Use only a verified official application. Provide its path in `CODE_APP`.

```sh
pnpm --dir extensions/marketplace/vscode-adapter install --frozen-lockfile --ignore-scripts
work=$(mktemp -d)
commit=c1c08d4bc39acf595a956a93846b9cd257d466af
curl -fsSL "https://codeload.github.com/microsoft/vscode/tar.gz/$commit" -o "$work/source.tar.gz"
codesign --verify --deep --strict "$CODE_APP"
node scripts/compatibility/upstream/run.mjs "$work/source.tar.gz" "$CODE_APP" "$work/results.json"
```

Review the results before replacing the recorded JSON and running
`node scripts/compatibility/ledger.mjs --write`. CI checks the recorded
fixture and report alongside live adapter probes. It does not download or
launch VS Code.

The source pin is [Microsoft's MIT-licensed repository](https://github.com/microsoft/vscode/blob/c1c08d4bc39acf595a956a93846b9cd257d466af/LICENSE.txt).
Retain the applicable copyright and license notices if distributing code,
and review third-party notices separately. The experiment distributes no
upstream bundle, product assets or stock application. The reference binary
is obtained separately under its [product license](https://code.visualstudio.com/license).
