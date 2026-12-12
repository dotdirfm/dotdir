# Guest command services

Generated from the desktop service protocol. The Rust column lists methods on dotdir_provider_api::Guest. QuickJS names are relative to dotdir. See the [package guide](extension-packages.md) for permissions and examples.

| Permission | QuickJS | Rust |
|---|---|---|
| `documentsRead` | `documents.read` | `snapshot` |
| `documentsWrite` | `documents.applyEdits` | `edit` |
| `documentsWrite` | `documents.setSelection` | `set_selection` |
| `documentsWrite` | `documents.save` | `save` |
| `documentsRead` | `documents.onDidChange` | One-shot only |
| `context` | `context.keys` | `context_keys` |
| `context` | `context.evaluate` | `evaluate_when` |
| `filesystemRead` | `files.readText` | `read_text` |
| `filesystemRead` | `files.readFile` | `read_file` |
| `filesystemWrite` | `files.writeText` | `write_text` |
| `filesystemWrite` | `files.writeFile` | `write_file` |
| `filesystemRead` | `files.stat` | `stat` |
| `filesystemRead` | `files.readDirectory` | `read_directory` |
| `filesystemWrite` | `files.createDirectory` | `create_directory` |
| `filesystemWrite` | `files.delete` | `delete` |
| `filesystemWrite` | `files.rename` | `rename` |
| `filesystemWrite` | `files.copy` | `copy` |
| `status` | `window.status` | `status` |
| `notifications` | `window.notify` | `notify` |
| `progress` | `window.withProgress` | `progress` |
| storage | Command context state and secrets | storage |

Use documents.active() or snapshot(None) for the active editor. Rust binary reads and writes use base64. Only persistent QuickJS guests can subscribe to future changes.
