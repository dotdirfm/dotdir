# DotDir package format 1

A bundled or installed extension describes itself in `extension.yaml`. The host
determines where it came from. Keep the ID stable across releases so settings,
permissions and disabled state continue to refer to the same owner.

```yaml
format: 1
api_version: 1
id: example.tools
name: Tools
version: 1.2.0
runtime: quickjs
main: src/main.js
dependencies:
  example.base: ^1.0.0
contributes: {}
```

Use string keys and quote ambiguous strings such as `"on"` and `"off"`.
The Python packaging scripts require PyYAML (`python3 -m pip install PyYAML`).
VS Code extensions continue to use `package.json`.

Use a lowercase publisher and name. Dependencies map IDs to semver ranges.
Declarative packages omit `main`. QuickJS uses a relative script path.
Native providers declare `native` with protocol, capabilities and per-platform
executable hashes. The host verifies the publisher and selected executable
before launch. Packages cannot request a linked Rust implementation or declare
themselves bundled.

## Input rules

DotDir requires a format 1 YAML declaration with explicit runtime, version and
publisher-qualified ID. Put service fields under `contributes`. Remove any
`extension.json`, `package.json` or `package.sig` from the DotDir archive.
Build a fresh signed package when changing a native declaration. VSIX packages
use their own `package.json` and cannot declare DotDir executables.
Local shell hooks require renewed approval when the script or manifest changes.

## Build and install

From the repository root, package a directory containing a format 1 manifest.
List additional assets explicitly. The packager includes the QuickJS entry automatically.

```sh
python3 scripts/dotdir_package.py extensions/embedded/shell-bash integration.bash --out dist
python3 scripts/dotdir_package.py /path/to/tools README.md --out dist
```

Install the resulting archive through the local package installer. The runtime declaration keeps QuickJS entry points separate from Node. The installer resolves declared dependencies. F11 controls script
enablement by ID across upgrades. Managed profiles that restrict packages
currently keep QuickJS disabled. Shell scripts still require separate approval.
Packaged shell hooks currently need to be self-contained.

Offline versions can coexist. Installing an older version leaves the newest
eligible version active. Remove newer versions to downgrade. A damaged portable
manifest is excluded during discovery, allowing an intact earlier version to
be selected. Dependency or activation errors after selection are reported
separately. The registry currently accepts stable releases from dotdirfm only.

## Optional native services

Install and enable **Git**, **Remote Connections** and **Processes** separately
in F11. Each package ships its own platform executable. DotDir verifies the
package signature, platform hash and installation policy before launch. The
desktop retains the panels, settings, credential references and trust prompts.
Removing a provider leaves saved connection profiles and settings intact.

For local builds use `cargo dist extension-debug git` (or `remote` or
`processes`). This stages the executable and license notices. Use the normal
native package signing procedure before installation. Debug builds enforce
the same package checks.

## Bundled providers and conflicts

Every embedded extension has a format 1 source manifest. Native source manifests
declare their protocol and capabilities. Packaging supplies platform hashes.
The installed manifest reader rejects native declarations without hashes.
F11 lists available built-ins separately from updatable packages and shows their
contributions offline. Compile-time feature flags still control availability.

ISO and DMG run as separate native executables. Both are signed Marketplace
packages. Use `cargo dist extension iso` or `cargo dist extension dmg` to build
a worker. On macOS, `python3 scripts/test-archive-marketplace.py` tests both
with temporary signing keys and an isolated profile.

The host supplies bounded reads over the source, including nested images.
ISO returns seekable member ranges. DMG streams extracted data through the
worker and still requires an external 7-Zip executable. ZIP, TAR and 7-Zip are independent marketplace workers.

Restoring an older session maps
DMG members saved with the historical `iso` key to `dmg`. Install both providers before restoring nested images that use both formats.

The bundled shell hooks demonstrate independent replacement. A local hook with
the same ID must have a compatible API, a version at least as recent as the
bundled copy, and matching approval. Equal versions allow an explicitly approved
local customization. Removing it or changing its bytes restores the bundled
hook. Other built-in services retain their existing contribution precedence.

For new native packages, discovery checks the publisher signature and platform
before version selection. Launch checks the executable hash again. If the
executable itself is damaged, launch fails closed. Reinstall the package or
remove the damaged version before retrying.

## Commands, shortcuts and menus

A packaged QuickJS extension can describe a registered command in
`contributes`. Use the same ID in `dotdir.registerCommand` in the script.

```json
{
  "commands": [
    { "command": "inspect", "title": "Inspect File", "enablement": "isWorkspaceTrusted" }
  ],
  "keybindings": [
    { "command": "inspect", "key": "ctrl+i", "mac": "cmd+i", "when": "editorTextFocus" }
  ],
  "menus": {
    "explorer/context": [
      { "command": "inspect", "when": "!explorerResourceIsFolder" }
    ]
  }
}
```

DotDir resolves the callback in the declaring extension. A menu or binding
with arguments passes them in the callback's second parameter as
`{ type: "command", arguments: ... }`. Commands without arguments keep their
existing invocation. Use `package.nls.json` and locale variants for translated
titles. Enablement controls the UI and dispatch. Workspace security checks
remain the host's responsibility.

## VS Code Compatibility and runtime consent

F11 keeps each VSIX under its own publisher, name, version and settings.
Choose **Install with runtime** for an executable VSIX to authorize setup in
one action. DotDir checks required packages and Node version ranges, reuses
an enabled signed adapter or the bundled copy, and prefers an installed
compatible runtime. If necessary it can install the signed adapter from
the configured marketplace and Node from the configured distribution mirror.
A disabled adapter update stays disabled. Workspace Trust and managed
installation rules continue to apply.

**Install** keeps runtime downloads separate. For disconnected machines,
install dependencies first, open the signed adapter package if needed and
use Manage Node.js Runtimes to select an existing executable or offline
distribution. Passive contributions need no Node installation. If setup
fails before publication, separately installed prerequisites may remain.

### Existing profiles and recovery

Open an installed executable extension in F11 and select **VS Code
Compatibility** to manage its adapter. **Bundled** means the desktop
supplies the program. **Installed** means an enabled signed package supplies
it. **Setup required** means neither is available. Declarative settings,
themes and grammars can still be discovered without starting Node.

The desktop executable includes the adapter and its manifest. Disable a
downloaded update to return to the embedded version. Switching keeps VSIX
files, settings and enablement intact. Node is still required to run JavaScript.

The [adapter packaging guide](vscode-api-audit.md#publishing-an-adapter-update)
covers signing, service compatibility and the release sequence.


## Language packages

The desktop ships the parsing engines and filename associations. Install
`dotdirfm.textmate` for broad language support. Each entry in
`contributes.grammars` names a language, scope and relative grammar path.
Set `fallback: true` for defaults that an individual grammar extension may
override. DotDir reads fallback metadata together and parses rules on demand.
There is no separate runtime catalog or index file.

For incremental parsing, declare IDs and aliases in `contributes.languages`
and a `treeSitterGrammars` entry per parser. Each names its language, parser,
highlights query and optional injections, locals and injected languages.
See `extensions/marketplace/tree-sitter/extension.yaml`. The product signature
covers the manifest and its platform library and query digests. The library
exports `dotdir_grammar_v2` accepting a NUL-terminated parser name and returning
a static Tree-sitter language pointer or null. Only product-signed libraries
can run in process. Open trees retain their parser tables until exit.

Build locally with `python3 scripts/package-textmate.py --out dist` and
`cargo dist extension tree-sitter`. After releasing a compatible desktop,
dispatch **Package Marketplace extension** on main separately for `textmate`
and `tree-sitter`. This publishes through the signed registry workflow.
The mirror requires three platform entries even for identical grammar data.

### Installed archive workers

A signed native package can declare protocol 1, capability `archive`, and
`contributes.archiveFormat` with a stable `sessionId`, filename `suffixes`
(without leading dots), and `writable: false`. Use the shared archive worker
protocol for listing, reading and seeking. Set `workerVersion: 2` inside
`archiveFormat` for password challenges and streamed writes. Declare `creation`
for the creation dialog and set `writable: true` only for workers that can
rewrite existing archives. TAR demonstrates creation without rewriting.
The host owns source streams, prompts, cancellation and staged publication.
Passwords travel over private pipes and never appear in command arguments. The host checks approval, enablement, platform and binary integrity.
Session IDs and suffixes must be unique. Longer compound suffixes win.

### Source control

Signed native workers declare the `sourceControl` capability and a repository marker.

```yaml
contributes:
  dotdirSourceControl:
    version: 2
    label: Example
    marker: .example
    capabilities: [diff, staging, commit, branches, remotes, stash, history]
```

Version 1 uses the one-shot working-copy protocol in `dotdir-vcs-api` and
advertises actions in the status response. Version 2 uses the repository
messages in `dotdir-vcs-api/src/repository.rs` over the framed native worker
protocol. Status is required. Declare only supported operations. A worker that also serves VS Code Git requests can separately declare
`contributes.adapterApis` with `vscode.git: 1`. Source control works without this bridge. Version 2 also
recognizes regular marker files for linked worktrees. Neither version follows
marker symlinks. The host checks package approval and signatures before launch.
Read-only repository discovery and status must work without running workspace
hooks, filters or commands in Restricted Mode.

### Bundled file-reference panels

[Temporary Panel](../extensions/embedded/temporary-panel) is a linked Rust
provider. Its manifest contributes a virtual panel and its
[ReferencePanel implementation](../extensions/embedded/temporary-panel/src/lib.rs)
supplies a VirtualPanel schema, actions and collection edits. It uses the
same grid as directories and process listings. Multiple tabs can hold
independent collections.

For each add, restore or removal, DotDir issues handles for the original
locations. Equal locations receive the same handle within the edit. The
provider returns handles and display cells. DotDir checks the handles,
uniqueness and column count before replacing any rows. Paths in display cells
are labels. Open, edit and transfer operations use the original location.

The extension owns naming, duplicate handling, confirmation and the choice
between a named record and an inline session snapshot. The host supplies
SQLite storage and synchronizes open windows. This interface is for linked
providers only. Marketplace workers continue to use the protocol below.

### Native virtual panels

A signed native provider can register a file-style panel in F1 and both
location menus. Its command is `panel:<extension ID>`. Each pane can have
one such tab per provider. The host saves the extension ID and panel title,
then asks the enabled provider for fresh rows on restore.

```yaml
native:
  protocol: 1
  capabilities: [panel]
contributes:
  virtualPanel:
    title: Build jobs
```

Use the [shared panel types](../crates/dotdir-provider-api/src/panel.rs)
with the standard framed native worker transport. Keep reading requests until
EOF. DotDir runs a worker per visible tab so a provider can compute changes
between snapshots. Hiding or closing the tab, disabling the provider, or
reloading extensions ends the session. A transport failure retires the
worker. DotDir never automatically repeats a failed action.

* A `refresh` request includes the desktop PID in `host`. Return a
  `Reply::Snapshot`. An optional `refreshIntervalMs` of 250 to 86400000
  schedules another refresh after the snapshot arrives.
* Define 1–32 columns with positive relative widths and at least one visible
  column. Use `hidden: true` for initially hidden columns. Each row has a
  stable string ID and one cell per column. Cells accept strings, numbers
  or an object such as `{"text":"12 MiB","value":12582912}` for numeric sorting.
  The first cell labels the item in Brief and Large Icons. Details uses the
  full schema. Set `parentId` to another row ID to enable tree grouping.
* Set `singleSelection` for focused-item operations. Row actions appear
  in the context menu. Bind `command` to `open`, `view`, `trash` or
  `delete-permanently` for the usual file panel shortcuts. Both delete
  bindings require a nonempty `confirmation` message. DotDir checks the
  generation, tab, focused ID and action again when the user confirms.
* An `action` request supplies the action ID, focused ID and selected IDs.
  Revalidate the target in the worker immediately before changing anything.
  Return a replacement snapshot, `Reply::Refresh`, a read-only text
  `Reply::Preview` or `Reply::Reveal` with an absolute local path for the
  opposite pane. Actions cannot turn display strings into file references.

### Remote services

A `filesystem` worker supplies `remoteProtocols`, mapping
supported schemes to connection descriptors:

```json
{
  "remoteProtocols": {
    "example": {
      "label": "Example Storage",
      "fields": [
        {"id": "endpoint", "label": "Server URL", "required": true, "schemes": ["https"]},
        {"id": "user", "label": "Username"},
        {"id": "password", "label": "Password", "secret": true}
      ]
    }
  }
}
```

The desktop renders these fields in the connection editor and stores their
values generically. At most one field can be marked `secret`; its value goes to
the system credential store. Different workers can serve different schemes.
For duplicate registrations the first enabled, eligible package in ID order
wins. The host checks policy and verifies the executable before starting it.

### Native language services

A signed native protocol 1 package can contribute an LSP server without adding
language-specific code to the desktop. DotDir reads
`contributes.languageService` and launches the package executable with
`--dotdir-v1 serve`. The contribution declares the language IDs and file
associations the server owns, the setting that selects it, the configuration
prefixes it consumes (`settings.prefixes` and `settings.editor`), optional URI
aliases for servers that infer project membership from suffixes, and
`standardLibraries` commands for read-only declaration files. A
`providerSetting` value such as `editor.typescriptProvider` uses the same
`auto`/`native`/`external`/`disabled` modes for every native language service.
An optional `executableSetting` names a setting whose value is passed to the
native package as `DOTDIR_NATIVE_EXECUTABLE`; wrappers can use it to locate an
external server such as rust-analyzer.
The extension's `contributes.languages` and `contributes.configuration` entries
provide file associations and the setting schema.

A package that serves several entrypoints can use
`contributes.languageServices`, an array of the same contribution objects.
Each entry must use a distinct `serve` command; DotDir runs each as a separate
session. `settings.stripPrefix` removes one namespace from the settings object
before forwarding it, which adapts native settings such as `yaml.schemas` to a
server that expects `schemas` at the root. An `options` object is forwarded as
the LSP `initializationOptions`.

A service with `role: companion` is attached after the primary server for a
document instead of competing for primary selection. Companion services are
launched only in trusted workspaces and can target a whole language or a
specific filename through `contributes.languages.filenames`. DotDir merges
diagnostics, completion, hover and inlay hints from the primary and companion
servers. This is the native equivalent of a companion VS Code extension, so a
package can add dependency hints or version completion on top of a base
language server.

A projected service also advertises `projectedDocuments`, `standardLibraries`
and `readOnlyWorkspace`. Its `describe` response must match the installed
package ID, version and protocol. Component converters remain separate
packages and depend on the projected service by package ID. Enable one eligible
service at a time in F11. If multiple services qualify, DotDir asks you to
disable the others. Each package keeps its own preference. The TypeScript identity is reserved for a signed provider.

### Native provider roles

List each service once in `native.capabilities` (protocol 1). The list must
match the contributed services exactly. One signed executable may implement
multiple roles, for example `[panel, viewer]`. Each launcher verifies the role
against the installed package before starting its protocol. A role describes
what the package provides. Host access is authorized separately.

Archive and filesystem providers stream data. Language providers use LSP.
Tree-sitter loads a library and requires a dedicated package. The projected
document server also requires a dedicated entry point and both projection
options described above.

### Host permissions

Declare the host services a guest uses at the top level, separately from
`contributes` and `native.capabilities`. An omitted list grants no access.

```yaml
permissions: [documentsRead, documentsWrite, status, storage]
```

The desktop associates the request with its loaded owner and generation.
Document edits, selection changes, saves and filesystem writes require a
trusted workspace. Read operations use `documentsRead` or `filesystemRead`.
Filesystem changes require `filesystemWrite`. Context expressions require
`context`. Persistent state, storage paths and secrets require `storage`.
Reconfiguration revokes the old endpoints. Permissions cover calls to DotDir
services. A signed executable still has the operating system access of the
user who launches it.

### Test Explorer

In a trusted workspace, declare the `testing` permission. A discovery command
can publish a tree to **F1 → Testing → Show Test Explorer**. Give each
profile a command declared by the same extension. For example, a QuickJS
command can publish this controller.

```js
await dotdir.tests.publish({
  id: "unit", label: "Unit tests",
  profiles: [{id: "run", label: "Run", command: "example.run"}],
  items: [
    {id: "math", label: "Math"},
    {id: "math/add", parent: "math", label: "Add"}
  ]
})
```

The selected command receives a `testRun` event with the controller ID,
profile ID, selected item (null for all), and a unique `run` number.
Publish complete snapshots with that same number, `running: true`, item
states and optional messages and output. A true reply requests cooperative
cancellation. Publish a final snapshot with `running: false`. Use
`{id: "unit", disposed: true}` to remove the controller. Parents precede
children and IDs must be unique within the controller. Results live in
the current window and workspace.

The Rust method is `Guest::publish_tests`. Wasm command workers use the
same `publishTests` action with a `controller` field. See the
[command worker protocol](wasm-extensions.md#command-workers).

### Build a command package

The [TypeScript example](../extensions/sdk/insert.ts) and
[Rust example](../crates/dotdir-provider-api/examples/insert.rs) insert a greeting
at the start of the active editor. Both check its revision, show progress and
remember the last edited URI. Run the example in a trusted scratch workspace.

For QuickJS, put the following in `build/insert/extension.yaml` and compile a
plain script with TypeScript. The declarations are for type checking only.

```yaml
format: 1
api_version: 1
runtime: quickjs
name: Insert greeting
id: example.insert
version: 1.0.0
main: insert.js
permissions: [documentsRead, documentsWrite, status, progress, storage]
```

```sh
tsc --strict --target es2022 --module none --outDir build/insert extensions/sdk/insert.ts
python3 scripts/dotdir_package.py build/insert --out dist
```

For a signed native package, build the executable with
`cargo build -p dotdir-provider-api --example insert`. Use the same permissions,
set `runtime: native`, remove `main`, and declare the entry in
[guestCommands](extension-services.md#signed-native-commands) using
`example.insert`. The first-party packaging script expects a matching
`dotdirfm.<provider>` manifest, Cargo version and README under
`extensions/marketplace/<provider>`. Supply a platform directory such as
`darwin-arm64` with the executable named `dotdir-<provider>` (add .exe on
Windows), THIRD-PARTY-NOTICES.txt and RUST-STD-NOTICES.html. Run
`python3 scripts/package-native-extension.py --provider <provider> --key <private-key> <platform-directory>`.
The desktop must trust the signing key. Keep private keys outside the package.

See the [service reference](guest-services.md). Run
`cargo run -p dotdir-extension-api --example generate_sdk` after contract changes.
Add `-- --check` to verify the generated files without writing them.

### Debug sessions

A command with the `debugging` permission can publish a session in a trusted
workspace. Use `dotdir.debug.session(snapshot)` in QuickJS,
`guest.debug_session(snapshot)` in Rust, or the `debugSession` service
with a `session` property in a Wasm worker. The extension owns the debugger.
DotDir displays the session in **F1 → Debug → Show Sessions and Call Stack**.

Each snapshot has a stable `id`, a `label`, and a `status` of `starting`,
`running`, `stopped` or `ended`. Include recent `output` and, while stopped,
`frames` with integer IDs, names, source paths and one-based lines. Poll
while paused. Each response is either null or a pending `continue`, `next`,
`stepIn`, `stepOut` or `disconnect` action. A native command keeps the
worker alive for the session. Publish `ended` on exit.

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

### Debug values

While stopped, any debugger can include up to 128 inline values on stack
frames in its session snapshot. Give the frame a local path. Each value carries
a one-based line, the matching source line without its line ending, and a
single line of text. Values appear in the stack view and alongside matching
editor lines. Clear frames on resume. Source mismatches suppress the label.

The VS Code adapter queries matching providers for the top frame of an open
document. It requests up to 100 lines before the stop and limits output to
32 labels. It evaluates expressions only for adapters supporting hover
evaluation. Variable lookup uses non-expensive scopes.

Cell snapshots can include a bounded list of status items with text and an
optional provider-local action ID. Selecting an action returns `status:<id>`
and the cell index. A cell with `renderable: true` also offers `render`.
The provider decides how to present the output after the user requests it.

### Task discovery

Declare a command such as **Tasks → Run Build Task** in your package. Discover
tasks for the current trusted workspace when that command runs. With the
`tasks` permission, pass up to 2,048 unique IDs and labels to
`await dotdir.tasks.pick([{id:"build",label:"Build"}])`, Rust
`guest.pick_task(json!([{"id":"build","label":"Build"}]))?`, or Wasm
`{"service":{"action":"pickTask","tasks":[{"id":"build","label":"Build"}]}}`.
Optional description and detail are searchable. Look up the returned ID in
your original list. Null indicates cancellation, an empty list, another
active dialog or a workspace change. The desktop never interprets a task
label as shell input. Running a terminal requires separate permission.

### Interactive sessions

Test controllers can expose a continuous run as a separate profile with a
unique ID. Keep publishing running snapshots until cancellation, even
between batches. The optional `coverage` list contains up to 512 file rows
with `path`, `covered` and `total` statement counts. The explorer displays
these separately from test output. Stopped debug frames accept a list of
`variables` strings for the session view, separate from source annotations.
Keep the combined list within 128 single-line strings of 1,024 bytes each.
These fields work through the same guest calls in QuickJS, Wasm and Rust.

The VS Code adapter maps continuous profiles to Watch actions. It lists
non-expensive top-frame variables and asks before launching a debugger's
literal argument list in an integrated terminal. External terminals and
shell-interpreted arguments are unsupported. Notebook output views update
in place when the same renderer handles replacement bytes. Removing the
cell or switching to an incompatible output closes its view.
