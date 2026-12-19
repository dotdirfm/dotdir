## Real extension lifecycle checks

On macOS with Node 24.24, run `python3 scripts/compatibility/packages.py /tmp/dotdir-packages --download` to populate a private cache from the pinned Open VSX URLs and verify each digest before loading code. Omit `--download` to use the cache offline. Add `--only EditorConfig.EditorConfig` or another exact ID from `packages.json` to reproduce one row.

Each package runs twice against an untrusted synthetic workspace. macOS sandbox-exec limits writes to a disposable profile. Only Node may launch, and child processes inherit the same network and file restrictions. The extension and probe remain read-only. Pyright needs writable JavaScript built-ins, which the Node permission mode locks down.

The probe checks activation, configuration defaults, command registration and disposal, then repeats with the same profile in a new process. Markdown All in One also runs Toggle Bold on a selection of `abc`. The edit must produce `**abc**` and set the selection to 0..7 on version 2. Reproduce the original read-only selections failure with `--only yzhang.markdown-all-in-one` against the previous adapter bundle.

A pass applies to these checks only. Rust Analyzer lacks a platform server in this fixture. Git Graph cannot launch Git inside the sandbox. Both report the missing runtime separately. Coverage, debug variables and notebook UI require separate API and rendering tests. The upstream comparison under `upstream/` uses a separate fixture.

The scheduled workflow publishes JSON Lines and runs separately from pull requests. The macOS arm64 sample is in [lifecycle.jsonl](lifecycle.jsonl). An unavailable result identifies missing fixtures or runtime permissions. Failures in this restricted harness need reproduction in the workbench before attributing them to an API. The scenario ledger remains the source of individual API assertions.
