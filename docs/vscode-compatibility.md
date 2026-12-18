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
