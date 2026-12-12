# Guest command services

Generated from the desktop service protocol. The Rust column lists methods on dotdir_provider_api::Guest. QuickJS names are relative to dotdir. See the [package guide](extension-packages.md) for permissions and examples.

| Permission | QuickJS | Rust | Wire reply | Lifetime and cancellation |
|---|---|---|---|---|
| `notebooks` | `notebooks.publish` | `notebook` | NotebookAction | Call / session end |
| `debugging` | `debug.session` | `debug_session` | OptionalString | Call / session end |
| `testing` | `tests.publish` | `publish_tests` | Bool | Call / session end |
| `documentsRead` | `documents.read` | `snapshot` | OptionalSnapshot | Call / session end |
| `documentsWrite` | `documents.applyEdits` | `edit` | OptionalSnapshot | Call / session end |
| `documentsWrite` | `documents.setSelection` | `set_selection` | Snapshot | Call / session end |
| `documentsWrite` | `documents.save` | `save` | OptionalSnapshot | Call / session end |
| `documentsRead` | `documents.onDidChange` | QuickJS only | OptionalString | Dispose or session end |
| `context` | `context.keys` | `context_keys` | ContextKeys | Call / session end |
| `context` | `context.evaluate` | `evaluate_when` | Bool | Call / session end |
| `filesystemRead` | `files.readText` | `read_text` | String | Call / session end |
| `filesystemRead` | `files.readFile` | `read_file` | Base64 | Call / session end |
| `filesystemWrite` | `files.writeText` | `write_text` | Unit | Call / session end |
| `filesystemWrite` | `files.writeFile` | `write_file` | Unit | Call / session end |
| `filesystemRead` | `files.stat` | `stat` | Metadata | Call / session end |
| `filesystemRead` | `files.readDirectory` | `read_directory` | Directory | Call / session end |
| `filesystemWrite` | `files.createDirectory` | `create_directory` | Unit | Call / session end |
| `filesystemWrite` | `files.delete` | `delete` | Unit | Call / session end |
| `filesystemWrite` | `files.rename` | `rename` | Unit | Call / session end |
| `filesystemWrite` | `files.copy` | `copy` | Unit | Call / session end |
| `terminal` | `window.openTerminal` | `open_terminal` | Unit | Call / session end |
| `status` | `window.status` | `status` | Unit | Call / session end |
| `notifications` | `window.notify` | `notify` | Unit | Call / session end |
| `progress` | `window.withProgress` | `progress` | Unit | Cancellation token or session end |
| storage | Command context state and secrets | storage | State | Session |

Use documents.active() or snapshot(None) for the active editor. Rust binary reads and writes use base64. Only persistent QuickJS guests can subscribe to future changes.

### Notebook providers

Request the `notebooks` service in a trusted workspace. Publish a snapshot with
a stable per-provider ID, label and monotonically increasing version using
`dotdir.notebooks.publish`, Rust `Guest::notebook` or the Wasm `notebook` action.
Use `show: true` to open the cell chooser. Keep publishing while interactive
to poll for edit, run, cancel, save and close actions. Check the returned version
before applying any action. Keep serialization and execution in the provider.
Send plain text output previews, keep the full outputs locally and publish
`closed: true` after closing. The desktop accepts up to 4096 cells and 3 MiB
of combined text and output per notebook.
