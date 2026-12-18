# Native DotDir

The desktop application is Rust and GPUI Kit. There is no browser shell, Electron,
Tauri, Deno or V8. GPUI Kit supplies native text inputs and its source editor;
the file panes and application chrome are custom GPUI elements.

## Ownership

The window coordinates focus and rendering. Several narrower owners enforce
lifetime rules independently of the UI.

- The foreground transfer manager starts workers lazily, rejects overlap,
  tracks progress and settles only the matching operation ID.
- The document store derives keys from live documents. Tabs, extension
  references and pending saves independently retain documents. The window
  receives released documents for cursor persistence and language cleanup.
- Extension status, output and comment registrations are keyed by weak host
  identity and handle. A disconnected host cannot shadow a live registration.
  The window still owns the visible output editor.
- A save claims a document and a unique ticket. Save participants and
  write completion must present that ticket. Releasing a claim can retire
  an otherwise unreferenced document.
- `terminal::TerminalTabs` owns tab membership, selection and session
  snapshots. Click handlers use IDs so closing a neighbor cannot redirect
  an action. The window applies focus, renders output and persists snapshots.
- `app::panes::Pane` owns the current open generation, staged navigation
  history and preview return target. A load for an existing tab follows its
  ID across panes. A new open is scoped to its requesting pane.
- `workspace::resources::Resources` belongs to one open profile. It owns
  directory watch subscriptions, the native language server pool, the
  workspace edit lease and a weak index of local text revisions. Windows
  retain their own selection, focus, scroll offsets, tabs and controls.
- `app::checkpoints::Schedule` decides when a window needs a recovery
  snapshot. Continuous typing has a one-second deadline. Scrolling and
  placement changes wait for 200 ms of quiet. Releasing a splitter saves
  its final position. One snapshot satisfies simultaneous deadlines.
- `workspace::writer::Writer` coalesces snapshots by window on a dedicated
  database connection. A fence drains older work before a synchronous
  exit checkpoint or removal. Failed writes retry with the newest snapshot.
- `commands::panel::PanelCommand` translates command IDs into typed actions.
  Layout code receives a motion, and the toolbar and dispatcher share the
  same sort definitions.
- `open_vsx::operations::Operations` keeps the active package operation,
  its reply and any rollback state across catalog refreshes. Only a completion
  with the matching ticket and operation kind can settle it.
- `app::trust_schedule::TrustSchedule` remembers requested folders for the
  window session and defers prompts while a dialog is open. It schedules
  usage checks when the focused path changes and once a minute otherwise.
  Settings determine whether the folder is trusted when the prompt is due.
- The five-line binary calls `dotdir::run`. Run desktop unit tests against
  the library with `cargo test --locked -p dotdir --lib --features fast-ui`.
  Surface rendering lives under `src/ui/`. GPUI entities stay on the desktop
  side of the storage, extension-host and LSP client crate boundaries.
  The storage dependency check guards against adding a transitive UI import.
- Extract another crate when its interface can run without window state.
  Terminal presentation and document buffers still depend on GPUI. Splitting
  these by directory alone would propagate those dependencies to consumers.
  Session snapshots and request routing are better candidates for independent
  tests. Keep UI side effects at the points that apply their results.

- `dotdir-core` owns local copy, move, delete, rename, staged replacement and
  filesystem watching. Desktop, storage, API and extension crates inherit one
  path from the root workspace dependencies. Change shared behavior and
  regression tests here. See the [original import and maintenance
  policy](source-reference.md) for its provenance.
- `dotdir` owns panes, directory tab identities, focus, dialogs and documents.
  Filesystem reads, search, transfer and save operations run on worker threads.
  Generation numbers reject stale directory and document-open results.
- Directory tabs retain a stable browser ID and a trail of directory columns.
  Each column owns its cursor, marks, read generation and filesystem-watch ID;
  commands resolve against the active column, not the rightmost preview.
  Replacing a branch removes its watches, and late reads for removed IDs are
  ignored. Changing out of the Columns presentation retains the active directory.
- Pane presentations are persisted independently. Legacy `brief` preferences
  migrate to Brief or Details. Grid and list views render only the visible range;
  horizontal directory columns use GPUI scroll handles and a native GPUI scrollbar.
  Per-tab column motion uses animation-frame callbacks with cubic ease-out;
  repeated navigation retargets from the current offset. Manual input cancels
  motion, and the system Reduce Motion setting bypasses it.
  Vertical file-list scrolling advances both cursor and viewport, retaining
  their relative offset until a boundary is reached. Fractional wheel deltas
  accumulate per directory; icon grids advance whole rows. Brief horizontal
  cursor commands shift the viewport by a full column at its edges. Cursor
  borders are absolute overlays and do not affect row content layout.
- Built-in command metadata includes typed availability rules, distinct from
  shortcut focus contexts. The active pane supplies a capability snapshot used
  by both F1 filtering and the central execution guard. Palette focus does not
  replace its target; execution rechecks current capabilities. Media shortcuts
  bubble through the same dispatcher, including actions reserved by native video
  views. Gallery/decoder changes refresh palette availability without moving focus.
  API v1 extension commands remain global, subject to the shared modal gate.
- Each document retains an editor entity and its saved byte snapshot. Tab changes
  preserve edits and undo history. Saves capture the requested text and update the
  saved snapshot on completion, so edits made during a save remain dirty. Closing
  or quitting checks dirty buffers. An external change detected before a save is
  rejected. The check and write are not an atomic filesystem compare-and-swap.
  Save claims, the saved revision baseline, and edits that race a pending write
  live in `document::SaveState`; completion reconciles the live text against the
  written hash before releasing the document.
- Archive formats implement `ArchiveFormat` and `ArchiveReader` from
  `dotdir-archive-api`. The host supplies a seekable source and owns the VFS,
  limits, extraction, and save transactions. Providers enumerate and stream
  entries, and can offer direct seeks, batch entry changes, and archive creation.
  The creation schema declares the output suffix and choice, text, or masked
  fields. Choices such as TAR compression can supply a different suffix.
  The host renders the fields and lends each selected file's reader to the
  provider. Register native formats in `crates/dotdir/src/archive_extensions.rs`.
  ZIP, 7z, and TAR are enabled by default. The 7z reader streams the member's
  compression block and the TAR reader streams compressed tarballs.
- Archive directory tabs store a format ID, a source location, and a member
  path. The source can itself be an archive entry, so mixed formats can nest.
  Saved ZIP tabs from earlier versions still restore. A seekable virtual file
  exposes stored entries as bounded slices of the source and inflates compressed entries
  into capped memory buffers when random access is required. Recent mounted
  indexes and buffers are cached against local source metadata. Explicit
  extraction streams entries into temporary destination files and publishes
  them on success, using the copy worker's cancellation, progress, and conflict
  dialog. Archive changes copy unchanged ZIP entries as compressed data, rebuild
  nested archives in memory, and atomically replace the outer local ZIP.
  Editor saves and archive mutations share a write lock and check the local
  source before publication. Cross-container moves remove sources only after
  the destination is committed.
- Archive providers ask the host to validate passwords when an operation
  reaches a protected entry or header. The host negotiates on the archive worker and
  shows a masked prompt in the UI. It retains sealed credentials per structured
  archive location and opens them into zeroizing byte buffers only for use.
  Mounts backed by decrypted nested entries are scoped to the operation.
- A native language package declares its server, language associations and
  settings in `contributes.languageService` or `contributes.languageServices`.
  DotDir verifies the signed package and launches each service; only the
  TypeScript server links tsrs and embeds the standard declarations. A package
  can also declare companion services that attach after the primary server and
  contribute diagnostics, completion, hover and inlay hints without competing
  for provider selection. Multiple providers can serve an editor.
  The client sends versioned incremental edits over stdio, converts UTF-16
  positions to Unicode-scalar positions and associates results with revisions.
- Each archive or remote mount gets an isolated synthetic path namespace.
  The helper multiplexes read-only filesystem requests over its LSP pipes.
  DotDir maps results back to structured locations and supplies open buffers
  ahead of stored files. Remote reads run on a cancellable worker per mount.
  No project is extracted.
  See [package size and server measurements](release-size.md#bundled-typescript).
- Each tab has its own stable identity, preview flag and optional source-tab ID,
  separate from its replaceable viewer content. Opposite-pane previews follow
  the source directory's focused file without changing keyboard focus. Preview
  loads have per-tab request versions; stale results are ignored, and keeping
  a pending preview freezes its path while allowing its current load to finish.
  The Keep Preview Tab command and header double-click share the same execution
  path. Promotion clears the preview flag and source binding. File tabs remain
  session-local, as before; directory paths and presentation preferences persist.
  Preview-specific Tab bindings route through Switch Panel, including inside
  the editor, and resolve the stored source tab rather than just the opposite
  pane's active index. Pending previews retain focus when their content arrives.
  Quick edit removes destination previews and rejects their late load results;
  firm tabs are preserved, with a directory fallback if no other tabs remain.
- One operation owns its progress receiver, cancellation token and conflict reply.
  Conflicts block only the operation worker. Cancellation waits for settlement
  before refreshing both panes. Completed filesystem changes are not rolled back.
- Terminal sessions own real PTYs, Alacritty terminal grids, and parser workers.
  Rendering and keyboard input are native. Closing a terminal kills its child.
- Archive providers are signed marketplace workers. Image & Video Viewer
  is compiled into the app. The QuickJS worker starts when a user installs a
  DotDir JavaScript extension in their profile and DotDir loads it. The app only
  receives serializable contributions and UI data from that worker.
- Media viewer entities own their gallery snapshot, file watcher, and image
  source or video player. The gallery uses the same virtual directory listing
  as the file panels. Virtual images decode from bytes. AVKit on macOS and
  libmpv on Windows and Linux read virtual videos through DotDir's seekable
  file interface. Directory enumeration and virtual reads run in the
  background. Playback pauses when a viewer is hidden and stops when it closes.

### Two windows on one project

Opening a writable local text file acquires a revision for its path when
the saved hash and codec agree. An editor publishes text, the saved hash
and dirty state together. Other editors consume each revision once and
restore their own selection and scroll position. A conflicting draft
stays separate. A peer refresh replaces the receiving editor's undo stack.
The index holds weak references, so opening the same path after the last
view closes starts from disk or an explicit recovery draft.

`lsp::shared::NativePool` keys native servers by provider, partition, project,
trust, extension inventory and launch settings. Opening the same URI twice
with matching language and text sends one open event. Routes translate
wire IDs into each window's local IDs. The last view sends the close event.
UI-bound adapter hosts and mounted workspaces retain independent connections.

### Workspace moves

The transfer worker records committed paths separately from proposed edits.
A batch edit applies only after its complete file map commits. Ordered
participants wait for each import update before preparing the next move.
A partial move still reports the files that moved, along with any incomplete
import updates. Cancellation keeps the profile edit lease until the worker
has settled publication or rollback.

## Extension API v1

An extension directory has an `extension.yaml` manifest and a JavaScript module.
Top-level code calls `dotdir.registerCommand(id, title, callback)` or
`dotdir.registerPanel(id, title, callback)`. The callback receives a context
containing the active path, opposite path and selected entry metadata, plus an
event (`null` when opened, `{id: "button-id"}` for panel buttons). Return an object
with `message` and/or `panel`. See `examples/virtual-panel`.

`dotdir.registerVirtualPanel(id, title, {provideRows})` adds an interactive
table command to F1 and F11. Opening it reuses the existing tab or creates one
in the opposite pane. See `examples/virtual-panel` for a working provider.

- `provideRows(context, event)` returns a snapshot or a Promise for one. Context uses
  the current file selection. Event type is `open`, `refresh` or `action`.
  An action carries its `id`. The event includes the focused row ID (or null)
  and selected IDs in display order, falling back to the focused row when
  nothing is marked. Opening starts with an empty selection.
- Supply 1–32 `columns` with a label and optional positive integer width
  weight (default 1). Each of up to 10,000 rows needs a unique stable string
  `id` and one string or number per column in `cells`. Numbers sort numerically.
  IDs are opaque and grant no filesystem access.
- Optional row `icon` takes a Codicon name such as `check` or `folder` and
  appears in the first visible column. Optional `color` uses the active palette
  for `foreground`, `descriptionForeground`, `disabledForeground`, `focusBorder`,
  `textLink.foreground`, `errorForeground`, editor error and warning colors,
  and Git decoration colors. Unknown names fall back to ordinary rows.
- Optional row `actions` (up to 16 unique `{id, label}` entries) populate its
  context menu. The callback receives an action with `context: "row"`, the
  clicked ID as `focused`, and only that ID in `selected`. Marks are preserved.
  DotDir checks that the row and action still exist after live refreshes.
- To link a row to an original file or folder, copy `context.selected[i].fileRef`
  into its optional `fileRef` field. DotDir resolves only references from this
  invocation or the previous snapshot of the same tab during updates. Treat
  tokens as opaque and keep row IDs stable independently. Unknown tokens
  reject the snapshot. F3/F4, F5/F6 and dragging use the original location.
  Multiple rows can reference one file. Transfers include each original once.
  Delete does not delete originals. The provider never receives file contents.
- Optional fields include `description`, up to 16 `actions` with unique IDs
  and labels, and a `defaultAction` ID for Enter and double-click. Return the
  updated table after an action. Refresh preserves marks and focus by ID.
- Set `refreshIntervalMs` on a snapshot to refresh the visible tab automatically
  (250–86,400,000 ms). Omit it to stop. The interval starts when the result
  arrives. Hidden tabs pause polling. Closing a tab discards late results.
  A failed automatic refresh leaves the previous rows visible. Use **Refresh**
  to retry. The **Live selection** example follows the file panel once a second.
- Call `dotdir.refreshVirtualPanel(id)` during a callback to refresh open
  instances in this window after the callback succeeds. Duplicate requests
  coalesce. Notification-driven refreshes cannot trigger further refreshes.
  Closed tabs stay closed. The usual callback time and reply size limits apply.

`dotdir.registerViewer(id, title, {renderer: "media", patterns, priority})` adds
a declarative file viewer. Patterns match basenames without case sensitivity;
the highest priority wins. The desktop owns navigation, file watching and
platform surfaces. The linked [media provider](media-viewer-development.md)
owns raster decoding and the libmpv worker. Both embedded and third-party
registrations use this path. JavaScript receives no file handles or native
player objects.

`dotdir.documents` exposes editor documents to a command. `active()` and
`read(uri)` return a snapshot with text, language, revision, dirty state and
selection. `applyEdits(uri, revision, edits)` applies UTF-16 ranged edits as one
undo transaction after checking the opaque revision, returning the new snapshot
or null when it is stale. `setSelection(uri, range)` moves the selection without
focusing or showing the document. `save(uri, saveAs)` writes through the host
save flow and resolves to the saved snapshot or null. `onDidChange(uri,
callback)` subscribes to
revision changes and returns a disposable; the event carries the URI, opaque
revision, dirty state and selection but no text. `dotdir.context.keys()` reads
the current `when`-clause context snapshot and `dotdir.context.evaluate(when)`
evaluates a clause against it. Calls return Promises and use
the same versioned host-service frames and desktop checks as the VS Code
adapter. Only open documents are readable, read-only documents reject edits,
and the host binds the guest identity. Document events are queued behind a
running command and dropped if a subscriber falls too far behind. The VM still
exposes no process, network or DOM APIs. `dotdir.files` provides bounded UTF-8
workspace reads and trusted writes or mutations, restricted to the command
workspace or available provider mounts.

The semantic panel tree supports column, row, text, button and table nodes.
The host validates depth and dimensions, then renders real GPUI controls. This is
also the intended contract for future WASM panels; `panels.wit` is a draft
transport contract. The WASM panel loader is not implemented in this version.
Canvas rendering and virtual table data requests need future protocol additions.

The VM exposes no process, network, Node or DOM APIs. `dotdir.files` is the
only filesystem surface; it is path-scoped and requires trust for writes.
Extension callbacks can return Promises. Use `await dotdir.sleep(ms)` for a
bounded delay
inside a callback. Calls run in order per extension. While one extension waits,
others can respond. Each call has 10 seconds to finish, including waits, and
250 ms of execution time outside waits. A pending Promise without runnable
jobs or timers fails immediately. The runtime has a 32 MiB VM
memory limit, and a 512 KiB stack limit. Module initialization has a 2 s budget.
These are interpreter controls, not operating-system process isolation.

QuickJS bytecode is generated locally from source and cached in a private
application cache directory. Keys include source, VM binding version, host API,
target OS and architecture. Checksums detect accidental cache corruption.
Bytecode from extension packages is never accepted. Like other native caches,
this cache assumes the user's application cache directory is trusted; the checksum
is not an authenticity check against another process running as the same user.
Build-option or vendored engine changes must bump `CACHE_ABI`.

Install local extensions under the native config directory's `extensions/` folder.
Reload through the Extensions dialog. This API does not claim compatibility with
the original DOM-based viewers.

## VS Code extension host

DotDir reads commands and configuration defaults from unpacked VS Code
extension manifests. F11 enables individual packages. F1 shows commands from
enabled packages when an editable text tab is active. The first command starts
an installed Node.js executable and activates the extension's `main` module.
Node provides module loading and its on-disk compilation cache. The host
supplies a small `vscode` module with commands, configuration reads, and
active-editor document and selection objects.

Rust and Node exchange JSON messages over stdio. Rust owns the live text
buffer and checks each edit against the original document, snapshot version,
and UTF-16 ranges before applying it as one editor undo transaction. The host
receives the updated document after each accepted edit. A stalled command
times out and the next command starts a fresh process.

Command extensions are grouped by compatible Node executable. Each process
owns its message endpoints, configuration responses and save listeners.
Language extensions select a compatible runtime for their workspace process
and use the same API module loader. Declared executable dependencies are
loaded alongside the provider when enabled and allowed by Workspace Trust. DotDir matches a local editor file against enabled
extensions' contributed languages and activation events. The extension's
JavaScript starts its own language server or implements providers directly.
The host exposes workspace and document lifecycle events and forwards
registered diagnostics, hover, completion, and definition through DotDir's
existing LSP client. Red Hat YAML and rust-analyzer exercise
this path with their published JavaScript clients. Enabled Node extensions declaring `*` or
`onStartupFinished` activate after the window opens, subject to Workspace Trust. The same host used for
commands or language features handles eager activation, even with no open editor.
For `workspaceContains`, DotDir looks for the outermost ancestor owning a
marker within the nearest repository. Recursive glob searches run in the
background inside the repository or current folder and are cancelled on navigation. A file
outside those projects opens in a session with an empty workspace when no
contributed marker matches. For extensions without activation markers,
DotDir also recognizes Git roots and falls back to the file's parent directory.

Native extensions can declare root markers for any LSP language ID in
`extension.yaml` using `"runtime": "declarative"`, `"api_version": 1`, and
a `contributes.workspaceRootMarkers` array. Each rule has a `languages` array and a
`files` array of literal file names. The closest matching ancestor wins.
The bundled [JavaScript workspace extension](../extensions/embedded/javascript-workspace/extension.yaml)
supplies the rules for JavaScript, TypeScript, JSX, TSX, and Svelte.

A window keeps each language session alive for 30 seconds after its last
editor closes and the active workspace releases it. Opening another matching file during that interval reuses the
session and cancels shutdown.

## Keyboard shortcut profiles

A declarative native extension can contribute selectable keyboard profiles in
`<config>/extensions/<extension-name>/extension.yaml`. Use `"runtime": "declarative"`
and `"api_version": 1`. Each entry in `contributes.keymaps` has an `id`, a display `label`,
and a list of `bindings`. A binding specifies a `key` and a DotDir `command` ID.
Use `mac` for a macOS override and `context` to change the command's usual
keyboard context. Separate keystrokes with spaces to define a chord. Restart
or reload extensions after changing the manifest, then select the profile in
**Preferences: Keyboard Shortcut Profile…**.

The embedded [IDE Keymaps extension](../extensions/embedded/ide-keymaps/extension.yaml)
shows the complete manifest format. Keymap contributions require no extension host.

## Filesystem extensions

DotDir routes `scheme://…` locations to filesystem providers. The read-only
built-in `ext-logs://` provider lists extensions by ID and exposes their recent
session output as `output.log` files. Provider locations use the same directory
panels, parent navigation, session restore, and preview as local locations.

VS Code extensions can call `workspace.registerFileSystemProvider` from their
Node host. The provider instance stays in that process, so commands, panels,
and editor saves see the same data. A panel opened at `memfs://` lists the
provider's `memfs:/` root. Command extensions can declare
`onFileSystem:memfs` to activate on first access. F4 uses `readFile` and
`writeFile` for writable mounts. Before saving, DotDir rereads the file and
compares its content hash. Providers can signal directory changes through
`onDidChangeFile`. Disposing the registration or stopping the host removes
access to the mount.

To add a read-only DotDir provider, place a package in the native config directory's
`extensions/` folder and choose **F11 → Extension Tools → Reload Extensions**. Give the package
an `extension.yaml` manifest with an explicit Node.js runtime and a list of
lowercase protocols.

```json
{
  "format": 1,
  "id": "example.notes",
  "name": "Example Notes",
  "version": "1.0.0",
  "api_version": 1,
  "runtime": "node",
  "main": "index.mjs",
  "contributes": {"filesystems": ["example-notes"]}
}
```

Export `readDirectory(address)` and `readFile(address, maxBytes)` from the
entry module. Both may be asynchronous. The address includes `uri`, `scheme`,
and decoded `segments`. The root has an empty `segments` array. Use entry
names without separators, and throw an error for missing paths. Directory
entries may include byte `size` and `modifiedMs` as a Unix timestamp in
milliseconds. Return a string or `Uint8Array` from `readFile`.

```js
const contents = 'Hello from a filesystem extension.\n';

export async function readDirectory({ segments }) {
  if (segments.length) throw new Error('Directory does not exist');
  return [{ name: 'readme.txt', size: Buffer.byteLength(contents) }];
}

export async function readFile({ segments }, maxBytes) {
  if (segments.length !== 1 || segments[0] !== 'readme.txt') {
    throw new Error('File does not exist');
  }
  if (Buffer.byteLength(contents) > maxBytes) throw new Error('File is too large');
  return contents;
}
```

Open `example-notes://` with **⌘L** to use the example. Protocols are unique
within DotDir. Each request runs in its own Node.js process with a 30-second
timeout. Providers can use standard Node.js modules and installed dependencies,
and run with the same OS permissions as DotDir. DotDir handles browsing and
preview with a 16 MiB file limit.

## Compatibility boundaries

This port covers the native file-manager shell, core file operations, text/hex/image
viewing, text editing, recursive name/content search, real terminal sessions,
settings/session persistence and local JavaScript commands/panels. The original
website/demo, account/marketplace integration, full FSS styling language, external
WASM filesystem-provider loading and specialized PDF and SQLite surfaces are
separate remaining porting work. Image/video viewing has a native renderer.
AVIF decoding uses macOS APIs. Video uses AVKit on macOS and libmpv on Windows and Linux. ZIP entry previews cover text, images,
video, and hex. Language-server integration covers document sync, diagnostics, completion,
hover, and definition. VS Code workbench features such as task providers,
debugging, and webviews are separate work.

Native text opening is capped at 16 MiB. The hex viewer reads bounded ranges
from seekable files in the background and renders only the visible rows. The
hex editor tracks changes by byte offset and saves changed ranges to local
files. Search retains the first 10,000 matching paths. User keybinding changes apply on restart. Platform-specific
validation in this checkout is on macOS; Windows/Linux backends are dependency
supported but have not been runtime-tested here.

### Bundled language servers

Register a built-in provider with `lsp::Registration` and route matching
documents through `LanguageServers::attach_bundled`. Supply a stable provider
ID, an explicit Restricted Mode policy, a project and a lazy launcher. Use a
separate session partition when initialization options differ within a project
(as for DotDir profile JSON). The shared connection owns lifecycle policy and
idle shutdown. `dotdir-lsp-client` parses the initialize result and
`textDocumentSync` capability; `lsp::documents::DocumentSync` builds the open,
change, save and close notifications from those settings. The application owns
buffer identity, workspace trust, Rope snapshots and virtual-document mapping,
so the same policy can serve any host.

The UI-independent session plumbing lives in `dotdir-lsp-client`: JSON-RPC
envelopes, framing with the 64 MiB bound, the child process and its
reader/writer threads, client/server capability negotiation, and a
pending-request table with per-connection IDs, deadlines and settle-once
semantics. Callers supply typed event constructors and custom
incoming/outgoing hooks; launch policy, workspace identity, document state and
UI scheduling stay with the desktop.

Standard sessions follow the server's `textDocumentSync` capability: full,
incremental or no change delivery; open and close notifications; and save
notifications with text when the server requests it. Servers that omit the
capability keep the client's incremental/open/save defaults. Extension-host
sessions keep the adapter's declared options. Closing a document cancels its
pending requests and drops late replies for closed or edited buffers, so a
result captured at an older revision is never applied. A stopped language
server is replaced on the next attach rather than reused; stopping a session
performs the `shutdown`/`exit` handshake.

Native language services declared by marketplace packages launch their verified
executable from the signed manifest. JSON starts DotDir's embedded Rust language
server in a subprocess. Both use `Protocol::Standard`. The VS Code host uses
`Protocol::ExtensionHost` for its extra messages and per-document capabilities.

### Virtual language documents

The internal Rust API lives in `dotdir_core::projection`. Create a `Snapshot`
for each buffer revision, including undo, and clone it for concurrent requests.
A `Provider` receives the original path and unsaved text. It returns one
`Output` per embedded document, with a stable local ID, language, generated
text and spans pairing identical slices. Generated helpers have no mapping.
These documents exist in memory and do not need files on disk.

Offsets are half-open UTF-8 byte ranges. Convert LSP positions against the
appropriate original or generated text at the protocol boundary. Keep the
validated `Document` with each request and pass the **current** buffer snapshot
when mapping the response. Stale snapshots fail even after undo. A source
range can appear in several generated locations. Reverse mapping requires
one unambiguous contiguous match. Reject an entire multi-edit operation if
any required edit cannot be mapped safely.

The native TypeScript adapter accepts one TSX output per source. A trusted
project shares a separate tsrs session for projected documents. The worker
reprojects after the normal edit debounce or before a query, sends changes
using the negotiated sync kind, and invalidates pending replies whenever the
projection set changes.
Definitions, references, hover, signatures, diagnostics and completion edits
use the original document coordinates. Unmapped edits and unsupported actions
are withheld. The adapter skips files whose adjacent .tsx name is already
occupied. It never writes generated files to disk.

## Filesystem mutation guarantees

Treat publication of one destination as the commit point. A batch can contain
both committed and skipped items. Report only committed moves as moved.

- **Create** claims an absent name exclusively. Local copy and move share
  exclusive rename. A staged copy can also claim a name with a hard link.
  If neither primitive works, fail without overwriting a competing entry.
- **Replace** prepares complete bytes beside the target, checks the expected
  revision again and publishes by rename or the platform replacement API.
  Revision checks detect observed changes. They cannot exclude an unrelated
  writer racing the final system call.
- **Cancel** before publication discards staging. Once publication starts,
  finish the commit or recovery before honoring cancellation on the next item.
- **Move** removes a cross-volume source only after publication. Directory
  moves across volumes record each source revision before copying it and
  recheck the tree before publication and again before cleanup. Cleanup
  checks individual leaves and removes only recorded entries and empty
  directories. Concurrent writes between a final check and unlink remain
  possible. A late cleanup failure can leave a partially removed source
  alongside the complete published or retained copy. Directory
  conflicts and cross-volume overwrites use reversible sibling backups.
  These multi-rename operations can briefly leave a name absent. If cleanup
  or rollback fails, retain recoverable data and report its location.
- **Metadata** depends on intent. A document save follows the existing link,
  preserves ordinary access permissions and refuses multiple hard links.
  A copy follows its explicit link, permission and provenance options.

These are per-entry failure guarantees. They do not provide crash recovery
for a sequence of renames, a consistent snapshot of a changing directory,
or power-loss durability. Archive members commit with their outer container.
Remote providers need their own guarantees. Never infer local atomicity from
a provider exposing a rename operation.

### Remote uploads and local downloads

A remote connection reports its upload publication mechanism. FTP checks
the version before a separate rename, leaving a race. SMB uses a staged
rename with a replace flag. WebDAV uses MOVE with overwrite controls and
destination conditions when an ETag is available. S3 sends conditional
object writes. Server support determines enforcement. A lost response can
leave the remote outcome unknown. Refresh before retrying a failed upload.

Downloads stage locally, apply origin metadata, sync, check cancellation,
then publish against the entry observed before the conflict prompt.

## Extension manifests and distribution

The shared extension API describes an owner, version, executable requirements,
dependencies and contribution groups. An importer reads data without starting
the extension. The desktop still verifies packages and applies policy to each
original extension ID. An adapter cannot lend its own permissions to a guest.

DotDir packages use `extension.yaml` for both bundled and downloadable
contributions. VSIX guests retain `package.json`. The desktop keeps inventory,
policy enforcement, the supported API version and Node process supervision.
It does not ship a fallback VS Code JavaScript host. The manifest embedded in
the adapter test fixture is test-only. Both host modes request a verified
snapshot of the enabled `dotdirfm.vscode-adapter` package (protocol 3).
A clean profile can use native features without installing Node. Running a
VSIX with a JavaScript entry point requires the adapter and compatible Node.

Disabling or removing the adapter prevents new host launches without erasing
guest packages or enablement. To recover offline, install a previously verified
compatible signed adapter archive and enable it again. Keep the matching Node
runtime available. Restart running hosts after rollback. Test the signed
upgrade, offline recovery, rejection and removal with
`python3 -B scripts/test-vscode-adapter.py` using an ephemeral key.

On Apple Silicon the minified 1.0.1 program measured 307,960 bytes. A stripped
Rust probe grew from 342,240 to 655,968 bytes when embedding that payload.
Reproduce by compiling `fn main(){std::hint::black_box(b"");}` using
`rustc -O -C strip=symbols`, then substituting
`include_bytes!("/absolute/path/to/dist/adapter.mjs")` for the empty byte
string. This isolates payload and alignment cost. It does not measure a full
installer or attribute any host supervision code to the savings.

Color theme parsing (JSON, JSONC, TextMate includes and semantic token rules)
lives in `dotdir-vscode-theme`; the desktop maps the parsed data to GPUI
palettes and highlight themes. Localization bundle discovery lives in
`dotdir-vscode-protocol::localization` and is shared by the desktop and
adapter tooling.

### Importer boundary

Importer protocol 1 selects a trusted reader by manifest filename. Inventory
can identify a package without activating it. Full import must return the
same owner and version. The host resolves paths, verifies archive identity
and enforces policy. A nested VSIX manifest takes precedence over a loose
manifest, including when the nested package is broken. Uninstall can still
identify a package with mismatched archive metadata.

Both readers currently ship in the application. Services that still use
VS Code fields receive the original JSON alongside the checked identity.
This keeps localization and activation compatible while services migrate.

### Editor boundaries

`dotdir-editor-core` owns source byte anchors, stable ordering, UTF-16 positions,
reply revisions and edit plans. It depends on Ropey and LSP value types. Run
`cargo test --locked -p dotdir-editor-core` without a display or GPUI. The
desktop and the vendored GPUI display map both depend on this crate.

| Owner | Inputs and responsibilities |
| --- | --- |
| Editor core | Validate positions on a source snapshot. Reject invalid or overlapping edits before constructing one replacement and an offset map. Reject detached or stale hint revisions. |
| GPUI base | Store anchors per view. Supply offsets and owners to the core, retain colors and shaped glyphs locally, and handle wrapping, scrolling, hit testing, focus, selection and painting. |
| Desktop | Own documents and provider sessions. Associate hit targets with the active pane, check trust and writability, call the owning provider and commit an approved plan through the editor's undo history. |

The desktop still owns the async reply lifecycle. A revision check requires the
current tab and item identity as well as the document, editor, buffer and provider
versions. Recheck after lazy resolution. Keep geometry tests with GPUI and
exercise source mapping and invalidation in the headless suite.
