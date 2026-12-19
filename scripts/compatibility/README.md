## Real extension lifecycle checks

On macOS with Node 24.24, run `python3 scripts/compatibility/packages.py /tmp/dotdir-packages --download` to populate a private cache from the pinned Open VSX URLs and verify each digest before loading code. Omit `--download` to use the cache offline. Add `--only EditorConfig.EditorConfig` or another exact ID from `packages.json` to reproduce one row.

Each package runs twice in its own temporary profile with a synthetic untrusted workspace and no network or child process access. The adapter probe requests activation, counts visible contributed commands, calls deactivation and repeats in a fresh process using the same profile. A pass covers only those steps. It does not prove that the commands work, that UI is rendered correctly or that external language servers run. The upstream host comparison under `upstream/` remains a separate fixture.

The scheduled workflow publishes JSON Lines and runs separately from pull requests. The initial macOS arm64 sample is in [lifecycle.jsonl](lifecycle.jsonl). An unavailable result identifies missing fixtures or runtime permissions. Failures in this restricted harness need reproduction in the workbench before attributing them to an API. The scenario ledger remains the source of individual API assertions.
