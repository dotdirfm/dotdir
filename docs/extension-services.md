# Extension host services

The command and language hosts exchange window events through the same versioned
frame. The command transport carries it in `window.event`. The language transport
carries it in the JSON-RPC parameters of `dotdir/window`. Both directions require
the exact protocol version. This version is independent of package manifest and
importer versions.

```json
{
  "protocol": 1,
  "event": {
    "kind": "document",
    "owner": "example.tools",
    "id": 17,
    "action": "edit",
    "uri": "file:///project/example.ts",
    "revision": "42",
    "edits": [
      {
        "start": { "line": 0, "character": 0 },
        "end": { "line": 0, "character": 3 },
        "text": "let"
      }
    ]
  }
}
```

The document request schema lives in `dotdir_extension_api::services`.
Treat the revision as opaque and return the value supplied by the editor.
Workspace text edits carry a SHA-256 digest of the expected contents. The desktop
checks the revision or digest and validates ranges before applying edits.

Snapshot, selection, revision-checked edit and save requests use the neutral
`dotdir_extension_api::services::document::Service` contract. The desktop
implements it against the live editor buffer, and the shared dispatch decides
which verbs are pure document operations. Edit and save replies are deferred
until the editor settles its dirty state or the write completes. Requests that
move tabs, open documents, focus the window or show dialogs stay with the
desktop host. Revision checks and undo guarantees remain host-side regardless
of the transport.

Request IDs and registration handles belong to the connection that issued them.
A document response carries the same ID and either a value or an error. Dropping
the host invalidates its weak reply endpoints. Reusing an ID in another host
does not transfer ownership.

This is an incremental extraction. Window events still include desktop-specific
types. Language requests and process startup retain
their existing transports. Passing the version check alone grants no permissions.

## Connection authority

The desktop records the host role, initial workspace trust and approved package
IDs at launch. Catalog updates may narrow those claims. A language host may
gain another ID when the desktop approves an optional dependency and its
dependencies. Trust changes retire the connection. Standard language servers
cannot call private extension services. Archive bridges retain scoped file
reads and lifecycle notifications.

This check isolates connections. Extensions sharing one Node process can still
access that process's resources. The host roster alone cannot authenticate a
particular JavaScript caller within that process.

## Filesystem calls

Both filesystem transports use the same version envelope as window events.
A call can finish with a result, a provider error, cancellation, timeout or
disconnect. Cancellation stops waiting and tells the adapter to skip remaining
work between provider calls. A provider operation already in progress may
still complete. Late replies are ignored. Dropping a watch sends its matching
unwatch while the originating connection is alive.

## Provider capabilities and ownership

The shared API exposes document requests, filesystem controls, language provider
capabilities, progress reports, output actions, marketplace actions and terminal
operations. The desktop negotiates standard LSP capabilities separately.
Terminal actions still carry operation-specific JSON data. Existing language RPC
and progress cancellation IDs retain their original transport.

Document requests identify the calling extension. The desktop checks membership
in the connection grant and current enablement. Event subscriptions retain the
subscriber's identity across callbacks. Garbage collection can release a lease
without a caller because the desktop also checks the issuing connection.

During migration some aggregate events (such as consolidated diagnostics) still
belong to a host. An adapter must enforce the identity of callbacks within its
own process. Use separate processes for mutually untrusted executable code.

## Settings, state and credentials

Use `contributes.configuration` in a marketplace manifest for preferences that
people should be able to inspect or change in F9. Use private state for things
like the last selected view or a dismissed hint. Store tokens in the OS
credential store. Private state and settings are ordinary, unencrypted data.

### QuickJS

A command receives the effective values of its declared settings in
`context.configuration`, keyed by the full setting ID. This snapshot respects
workspace overrides and restricted settings. Edit these preferences in F9.

```js
dotdir.registerCommand('example.next', 'Next view', context => {
  const count = context.workspaceState.get('visits', 0) + 1;
  context.workspaceState.update('visits', count);
  return { message: 'Visits in this workspace: ' + count };
});
```

- `globalState` is shared across workspaces. `workspaceState` follows the
  workspace at invocation. With no workspace it uses a separate empty scope.
- Both expose synchronous `get(key, fallback?)`, `keys()` and `update(key, value)`.
  Values must be JSON. Passing `undefined` removes a key. JSON null is a value.
- `secrets.get(key)`, `secrets.store(key, string)` and `secrets.delete(key)`
  use the platform credential store. Missing credentials return null.
- `storagePaths()` creates and returns global and workspace directory paths.
  The workspace path can be null. Paths grant no additional filesystem access.
- The host binds the package identity. Unpackaged local scripts have a separate
  namespace derived from their canonical directory.

#### QuickJS documents

A command can read the active editor or another open document and apply
revision-checked edits:

```js
dotdir.registerCommand('example.upper', 'Insert banner', async () => {
  const doc = await dotdir.documents.active();
  if (!doc) return { message: 'No active document' };
  const updated = await dotdir.documents.applyEdits(doc.uri, doc.revision, [
    {
      start: { line: 0, character: 0 },
      end: { line: 0, character: 0 },
      text: '// banner\n'
    }
  ]);
  return { message: updated ? 'Inserted' : 'Document changed; retry' };
});
```

- `active()` returns a snapshot or null. `read(uri)` returns an open document
  and rejects when it is not open. A snapshot carries `uri`, `languageId`,
  `text`, `revision`, `isDirty`, and the selection as UTF-16 `anchor` and
  `active` positions.
- `applyEdits(uri, revision, edits)` checks the revision before applying all
  edits as one undo transaction. A stale revision resolves to null.
- `setSelection(uri, range)` moves the selection without focusing or showing
  the document. The updated snapshot is returned.
- `save(uri, saveAs)` writes through the host's save flow. It resolves to the
  saved snapshot, or null when the save is rejected, cancelled or fails.
  `saveAs: true` opens the host destination picker.
- `onDidChange(uri, callback)` subscribes to revision changes of one open
  document and returns a disposable. `uri: null` resolves to the active
  document when the subscription reaches the host. Subscriptions created at
  module scope activate with the extension's first command.
  The callback receives `{ uri, revision, isDirty, selection }` with UTF-16
  `anchor` and `active` positions; it receives no text, so call `read(uri)`
  when the buffer is needed. Calling `dispose()` stops the subscription.
  The host drops subscriptions when the document closes or the extension
  reloads, and queues events while a command is running.
- Calls return Promises. They use the same versioned host-service frame and
  desktop revision checks as the VS Code adapter, but the QuickJS guest runs on
  a worker thread, so editor work is scheduled on the UI thread.
- The host binds the guest identity. Only loaded extensions can call these
  services, reads are limited to open documents, and read-only documents
  reject edits. Filesystem access is separate under `dotdir.files`.
- Document change events are debounced, may be dropped if a callback falls
  more than 64 events behind, and callback failures are isolated from other
  subscribers.

#### QuickJS context keys

`dotdir.context.keys()` resolves to the current `when`-clause context snapshot:
editor, workspace, platform and configuration keys. `dotdir.context.evaluate(when)`
evaluates a clause against the same snapshot. Malformed clauses evaluate to
false, matching the desktop's command availability rules. Both calls return
Promises and use the neutral `dotdir_extension_api::services::context`
contract.

### Localization

`dotdir-vscode-protocol::localization` resolves `package.nls*.json` manifest
messages and extension `l10n/bundle.l10n*.json` bundles. Candidate locales fall
back from region to language, bundle paths stay inside the package root, and
the same reader feeds the desktop and the adapter declaration tooling.

#### QuickJS filesystem

`dotdir.files` exposes bounded UTF-8 workspace access:

```js
const text = await dotdir.files.readText('file:///project/notes.txt', 64 * 1024);
await dotdir.files.writeText('file:///project/notes.txt', text + '\n');
await dotdir.files.createDirectory('file:///project/archive');
await dotdir.files.copy('file:///project/notes.txt', 'file:///project/archive/notes.txt');
await dotdir.files.rename('file:///project/archive/notes.txt', 'file:///project/archive/old.txt', {overwrite: true});
await dotdir.files.delete('file:///project/archive/old.txt', {recursive: true});
const info = await dotdir.files.stat('file:///project/notes.txt');
const entries = await dotdir.files.readDirectory('file:///project');
```

- `file:` paths must resolve inside the canonical command workspace. Symlinks
  that escape it are rejected.
- Writes and mutations require a trusted workspace. Local writes create missing
  parent directories. Transfers between local and provider files are rejected.
- Copying a directory copies its tree; symbolic links inside the tree are
  rejected. Deleting a non-empty directory requires `{recursive: true}`.
  Trash is unavailable through this API.
- Mounted provider URIs use the same filesystem service as the VS Code
  adapter; provider availability and writable checks still apply. Password
  prompts are never shown from a guest call.
- Reads default to 1 MiB and are capped at 4 MiB.
- `readText`/`writeText` are UTF-8 only. `readFile(uri, limit?)` resolves to a
  `Uint8Array` and `writeFile(uri, data)` accepts one; both use the same size
  limits and encode bytes as base64 on the host-service wire.
- `stat` metadata uses the VS Code file types (`1` file, `2` directory, `64`
  symbolic link) with size and millisecond timestamps. Calls are asynchronous
  and use the neutral `dotdir_extension_api::services::filesystem` contract.

### Native provider request streams

The Git and Processes worker transports support a nested
`dotdir_provider_api::callback(input, output, workspace, request)` call while
handling a request. Use the same buffered streams for the entire exchange.
The desktop binds the verified provider ID. Supply the workspace root or None.
This protocol is specific to synchronous framed workers. Other transports
such as archive and language servers need their own integration.

| Request action | Fields | Result |
| --- | --- | --- |
| `get` | scope, key | Empty array if absent, otherwise a single JSON value in an array |
| `keys` | scope | Sorted keys |
| `update` | scope, key, optional value | Null after commit. Omit value to delete |
| `paths` | None | Global and workspace paths |
| `secret` | operation (get, store or delete), key, value for store | Credential, null or deletion result |

Scope is `global` or `workspace`. A zero-length frame introduces the nested
request. Ordinary replies keep their existing wire format.

### VS Code adapter

Adapter protocol 3 uses the same desktop service. Before activation, the host
loads an extension's state into memory for synchronous Memento reads. Updates
are visible immediately and resolve after SQLite commits. Failed writes reject
and reveal the last committed value. The desktop broadcasts commits to other
subscribed hosts in the same application process. Separate desktop processes
read the latest snapshot on activation.

Existing profiles retain their extension_state rows and hashed vscode-storage
directories. No migration is required. Settings still use the configuration
API, and secrets stay out of SQLite. Settings Sync is unavailable.

## Command window services

Declare `permissions: [status, progress, notifications]` in `extension.yaml`.
Each status handle belongs to one guest. Dispose it when the operation
finishes. Progress reports use an absolute percentage from 0 to 100. Use
`null` for indeterminate work. Cancellation is cooperative.

```js
dotdir.registerCommand('demo.check', 'Check project', async () => {
  const item = await dotdir.window.status('Checking', 'Project checks')
  try {
    await dotdir.window.withProgress({title: 'Check project', cancellable: true},
      async (progress, token) => {
        for (let i = 0; i < 10; i++) {
          if (token.isCancellationRequested) return
          await dotdir.sleep(100)
          await progress.report((i + 1) * 10, 'Checking files')
        }
        await item.update('Done')
        await dotdir.window.notify('Checks finished', 'info')
      })
  } finally {
    await item.dispose()
  }
})
```

## Signed native commands

Add `commands` to `native.capabilities` and declare commands in the signed
manifest. Registration happens at discovery and requires no process startup.

```yaml
permissions: [documentsRead, status, progress]
contributes:
  guestCommands:
    - id: demo.summary
      title: Summarize active file
```

DotDir starts one worker for an invocation with `--dotdir-v1` and
`DOTDIR_SERVICE=commands`. Read a length-prefixed JSON object containing
`protocol` (1), `command`, `context` and `event` using `dotdir_provider_api::recv`.
Write a Rust `Result` containing the command reply or an error string with
`send`. One guest can run one command at a time. Commands have 60 seconds
to finish and each host call has a 10-second deadline. Keep stdout for frames.

During execution the worker can request document or window services using
the same versioned event envelope as QuickJS. Nested calls use the zero-length
frame marker and a request object. The desktop supplies the owner and storage
scope. Poll cancellation by progress ID. A command worker cannot subscribe to
future document changes. Dispose status handles and end progress before exit.

### Host environment

DotDir windows are opened by the user. Installing an AI tool or trusting a
project does not make the workspace agent-managed. Telemetry is disabled.
These are read-only facts from `services::context::ENVIRONMENT`, independent of
extension-supplied context keys.

- QuickJS exposes `dotdir.environment.isAgentManaged` and `isTelemetryEnabled`.
- Rust exposes `dotdir_provider_api::guest::IS_AGENT_MANAGED` and
  `IS_TELEMETRY_ENABLED` for packages built with this SDK.
- The VS Code adapter maps the same values to `workspace.isAgentManaged` and
  `env.isTelemetryEnabled`.
- Worker-side Wasm guests may receive the same JSON via
  [the environment callback](wasm-extensions.md#environment).
