# VS Code behavior by scenario

Target 1.150.0. Reproduce with `node scripts/compatibility/ledger.mjs`. The host column identifies the tested transport. The evidence links point to assertions in the production fixture.

Statuses are verified, partial, unsupported, inert, untested. An untested case has no runtime observation.

API | Host | Scenario | Expected | Observed | Status | Evidence | Gap
---|---|---|---|---|---|---|---
languages.registerInlayHintsProvider | command | Resolve twice and invoke a label command with a cyclic argument | Tooltip, edit, one resolver call and original argument | ["type","formatted",1,true] | verified | [hint-action](../crates/dotdir/tests/fixtures/api-audit.mjs#L505) | —
languages.registerInlayHintsProvider | language | Resolve twice and invoke a label command with a cyclic argument | Tooltip, edit, one resolver call and original argument | ["type","formatted",1,true] | verified | [hint-action](../crates/dotdir/tests/fixtures/api-audit.mjs#L505) | —
languages.registerInlayHintsProvider | command | Resolve a cached label after registration disposal | Reject the stale handle | "rejected" | verified | [invalidate](../crates/dotdir/tests/fixtures/api-audit.mjs#L508) | —
languages.registerInlayHintsProvider | language | Resolve a cached label after registration disposal | Reject the stale handle | "rejected" | verified | [invalidate](../crates/dotdir/tests/fixtures/api-audit.mjs#L508) | —
CancellationTokenSource | command | Cancel twice, register a late listener, dispose another | One synchronous notification followed by the late listener | [true,"listener"] | verified | [cancel](../crates/dotdir/tests/fixtures/api-audit.mjs#L192) | —
CancellationTokenSource | language | Cancel twice, register a late listener, dispose another | One synchronous notification followed by the late listener | [true,"listener"] | verified | [cancel](../crates/dotdir/tests/fixtures/api-audit.mjs#L192) | —
workspace.onDidGrantWorkspaceTrust | command | Grant another root, then grant the current root twice | Exactly one notification, already trusted inside callback | [true] | verified | [trust](../crates/dotdir/tests/fixtures/api-audit.mjs#L949) | —
workspace.onDidGrantWorkspaceTrust | language | Grant another root, then grant the current root twice | Exactly one notification, already trusted inside callback | [true] | verified | [trust](../crates/dotdir/tests/fixtures/api-audit.mjs#L949) | —
env.onDidChangeTelemetryEnabled | command | Subscribe to telemetry changes | Subscription remains inert while telemetry is disabled | "placeholder" | inert | [telemetry](../crates/dotdir/tests/fixtures/api-audit.mjs#L2001) | [#27](https://github.com/dotdirfm/dotdir/issues/27)
env.onDidChangeTelemetryEnabled | language | Subscribe to telemetry changes | Subscription remains inert while telemetry is disabled | "placeholder" | inert | [telemetry](../crates/dotdir/tests/fixtures/api-audit.mjs#L2001) | [#27](https://github.com/dotdirfm/dotdir/issues/27)
languages.registerInlayHintsProvider | command | Navigate to a hint after reconnecting to a remote workspace | Resolve against the new remote session | — | untested | — | [#27](https://github.com/dotdirfm/dotdir/issues/27)
languages.registerInlayHintsProvider | language | Navigate to a hint after reconnecting to a remote workspace | Resolve against the new remote session | — | untested | — | [#27](https://github.com/dotdirfm/dotdir/issues/27)

## Upstream host experiment

[Decision and reproduction](upstream-host.md) · [Raw observations](../scripts/compatibility/upstream/results.json) · [Fixture](../scripts/compatibility/upstream/fixture/extension.cjs) · [#630](https://github.com/dotdirfm/dotdir/issues/630)

Recorded medians from 3 fresh processes per host on darwin-arm64. The VS Code reference includes workbench startup. The experiment uses a loopback RPC transport. These times do not predict desktop launch time.

Host | Node | Activation (ms) | RSS (MiB) | Local command (µs) | Entry JS (bytes)
---|---|---:|---:|---:|---:
adapter | 24.24.0 | 51 | 56.7 | 1.083 | 373301
upstream | 24.24.0 | 140 | 118.8 | 14.958 | 4885594
reference | 24.22.3 | 15468 | 192.7 | 37.958 | 2431435

Scenario | Adapter | Upstream with bridge | VS Code | Upstream without editor bridge
---|---|---|---|---
activation | pass | pass | pass | pass
trust | pass | pass | pass | pass
command | pass | pass | pass | pass
cancellation | pass | pass | pass | pass
diagnostic | pass | pass | pass | pass
completion | pass | pass | pass | Missing MainThread command handler
hint | pass | pass | pass | Missing MainThread command handler
edit | pass | pass | pass | wrong result
shutdown | pass | pass | pass | pass
restart | pass | pass | untested | untested

Restart means the harness killed one host during activation and relaunched it with the same disposable profile. The stock application was excluded from this fault test.

## Pinned Open VSX packages

The [macOS lifecycle sample](../scripts/compatibility/lifecycle.jsonl) covers activation, configuration defaults, command discovery and disposal. Only explicitly named commands were executed. See the [reproduction instructions](../scripts/compatibility/README.md).

Package | Version | First run | Restart | Command | Runtime limitation
--- | --- | --- | --- | --- | ---
rust-lang.rust-analyzer | 0.4.3159 | passed | passed | — | server-unavailable
ms-python.python | 2026.14.0 | passed | passed | — | —
ms-pyright.pyright | 1.1.402 | passed | passed | — | —
dbaeumer.vscode-eslint | 3.0.34 | passed | passed | — | —
esbenp.prettier-vscode | 12.4.0 | passed | passed | — | —
eamodio.gitlens | 2026.12.180408 | passed | passed | — | —
usernamehw.errorlens | 3.30.0 | passed | passed | — | —
EditorConfig.EditorConfig | 0.18.2 | passed | passed | — | —
mhutchie.git-graph | 1.30.0 | passed | passed | — | git-unavailable
yzhang.markdown-all-in-one | 3.6.2 | passed | passed | toggleBold | —
redhat.vscode-yaml | 2.1.2026121808 | passed | passed | — | —
