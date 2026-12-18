# VS Code extension compatibility

DotDir advertises **1.150.0** in both Node hosts. Open VSX → Features → Extension Host compares the manifest's `engines.vscode` range with that target. A mismatch is advisory. A matching range cannot guarantee that every API an extension uses works.

## Behavior by scenario

The [compatibility ledger](vscode-compatibility.md) supplements the generated
[host surface](vscode-api-hosts.tsv) with observed behavior. Run
`node scripts/compatibility/ledger.mjs` with Node 24 and Rust. After reviewing
a change to the [scenarios](../scripts/compatibility/scenarios.json) or fixture,
run the same command with `--write` and commit the report. Both modes exercise
the production bundle. A missing scenario, changed observation, stale API name
or outdated report fails CI. Registration alone cannot verify provider actions.

## What the version means

The 1.150 stable declarations added only `workspace.isAgentManaged` since 1.149. Both hosts report false for all user-opened workspaces, including trusted ones with AI extensions. The audit
retains 1.105 as its historical comparison point. The advertised version
identifies the API revision DotDir targets. It does not imply complete VS Code
parity. Notebook execution and debugging still have known gaps.
Both hosts can register editor providers. Coverage varies by provider. Consult the per-host table below before relying on an API.
Proposed APIs and VS Code workbench commands have separate coverage.

## Adapter development

See the [TypeScript build and test instructions](../extensions/marketplace/vscode-adapter/DEVELOPMENT.md). The adapter and this audit share the reviewed declaration hash in `scripts/vscode-declarations.mjs`.

## Adapter compatibility

Adapter 1.0.1 requires protocol 3, introduced in DotDir 2.13.0. DotDir now manages persistent extension state in Rust. Older desktops reject this override and retain their bundled implementation. The shared service envelope remains version 1. The advertised VS Code API version is unchanged.

Run `python3 scripts/test-vscode-adapter.py` with Node 24, OpenSSL and PyYAML. It signs disposable packages, installs into temporary profiles, checks policy, trust changes, disablement, upgrades, tampering and rollback, and runs both transports against the selected program. The signed upgrade runs with the fallback unavailable. Two concurrent workspaces activate providers in opposite orders, then one restarts. The probe checks the digest and process identities. Marketplace builds repeat the transport test on every target OS.

## Local filesystem mutations

When the desktop advertises `DOTDIR_LOCAL_MUTATIONS=1`, both Node hosts send
local `workspace.fs` mutations to the desktop worker. It requires an active
trusted folder and resolves both paths inside it. Writes follow in-folder
links. Transfers and deletion act on the leaf entry itself. Recursive copies
reject links and special files. Like QuickJS, copies stage the entire tree
before publication, while writes preserve existing regular-file metadata and
reject hard-linked files. A disconnected host or changed scope cancels staged
publication at the next check. A running system call cannot be interrupted.

The service cannot make a cross-device rename atomic. It reports failure.
Watchers still observe filesystem events. Custom providers keep their own
capabilities, errors and file-change notifications. Older desktops use the
previous Node filesystem implementation. Node extensions can also call Node
APIs directly, outside this service.

## Publishing an adapter update

Release a compatible desktop first. Dispatch the Package Marketplace extension workflow on main with provider `vscode-adapter`. Signing requires the stable desktop and new adapter to share a protocol. Once mirrored, run `python3 scripts/verify-published-adapter.py` from the release checkout. It checks registry advertisements, both download suffixes, GitHub artifacts, signed digests and the exact program bytes for each platform.

To exercise the real publisher key, set `DOTDIR_PUBLIC_ADAPTER` to the downloaded package for your platform and run `cargo test --locked -p dotdir --lib install_published_adapter -- --ignored`. This uses a temporary profile. Disabling the marketplace adapter stops VSIX execution until you enable a compatible adapter. Existing VSIX extensions retain their individual enablement and policy settings.

## Run locally

Use Node 24+, npm and the normal DotDir Rust build prerequisites. From the repository root run

```sh
npm install --prefix target/vscode-audit --no-save --ignore-scripts typescript@4.9.5
node scripts/audit-vscode.mjs
```

Alternatively set `TYPESCRIPT_PATH` to an installed TypeScript compiler package. The first run downloads Microsoft's 1.105.0 and 1.150.0 public declarations. For offline use place the original files in `target/vscode-audit/{version}.d.ts`. Both downloads and cached files must match the pinned SHA-256 hashes.

Pass a local declaration file as the first argument to compare another release or Insiders against 1.105. This exploratory run skips the stable snapshot comparison. Rerun without arguments before updating the baseline. Proposed APIs are outside this audit.

## Read the results

- `target/vscode-audit/changes.json` contains before and after TypeScript signatures, including interface members and overloads. The comparison ignores documentation and can miss changes in semantics.
- [Host baseline](vscode-api-hosts.tsv) lists runtime exports and namespace members. The audit also checks every declared enum value and the presence of public static fields, static methods and required instance methods in both hosts. Method presence alone does not establish behavior. The audit loads the real per-extension module in both assembled hosts before starting transport.
- **Missing** means lookup failed. **Placeholder** identifies shared no-op implementations by function identity. **Partial** records manually reviewed gaps in comments and URI dispatch. **Dynamic** means a language proxy returned a registration function. **Unverified** includes other present exports, getters and possible stubs.
- **Working (probe)** applies only to the exercised behavior. Checks cover version agreement, named localization arguments, Quick Pick resource labels, prompts, button placement and toggling, and semantic range refresh and disposal. A separate account fixture checks optional ID token preservation. These checks do not exercise native rendering.

Both hosts expose the same numeric and reverse mappings for `UIKind`, `ExtensionMode`, `IndentAction` and `TextDocumentChangeReason`. An edit reports Undo or Redo only when the editor identifies a history replay. Ordinary edits and combined snapshots with an uncertain origin leave the reason undefined.

Both hosts accept programmatic language configurations. Later registrations override individual fields and disposal restores earlier rules. Numeric token exclusions are normalized only for API registrations. JSON manifests retain string names. When no grammar identifies a string or comment, pairing uses a bounded lexical scan of the preceding 8 KiB. Regex literals are inferred from expression context. Nested interpolation, ambiguous division and longer multiline constructs may be misclassified. Native word selection and single-caret Enter rules use Rust regex syntax, which excludes JavaScript lookaround and backreferences.

Both hosts participate in local create, rename and delete operations. Command listeners receive changes within their workspace and trust scope. When both hosts register for the same extension and root, the language host takes precedence. Call `waitUntil` during dispatch to propose text edits. The transfer worker waits up to 15 seconds and the editor checks content before applying edits after success. Filesystem watcher notifications do not trigger this protocol.

Command-activated formatting, semantic tokens, inlay hints, inline completions, folding, highlights, colors, linked editing, selection ranges, navigation, symbol search, rename, hierarchy, signature help, hover, completion, CodeLens, code action and document link providers run in the process that registered them. The editor sends queries only for visible documents shared with that host. Lazy results and command arguments stay with the registration. Closing the document, disposing the registration or disconnecting the host retires the route.

## Review before raising the target

1. Pin the candidate release and checksum. Review the signature changes and update [the issue tracker](https://github.com/dotdirfm/dotdir/issues/27).
2. Add behavior probes for newly supported paths. Check both hosts and smoke-test representative extensions, including one outside the advertised engine range.
3. Review `git diff --no-index docs/vscode-api-hosts.tsv target/vscode-audit/hosts.tsv`. Explain regressions and copy the new TSV into docs only after review.
4. Update `extensions/marketplace/vscode-adapter/vscode-version.txt` and the audit's reviewed target together. Update this document and engine fixtures, rerun the stable audit and record remaining limitations in the PR.

Run this check locally on host changes. It uses no GitHub Actions minutes.

### Desktop environment

Both extension hosts run locally, including when a panel browses a remote filesystem.
Consequently `env.remoteName` is undefined. DotDir has no portable distribution mode.
Choosing another profile directory does not set `env.isAppPortable`.
`env.appRoot` is the directory containing the DotDir executable.

Windows and hosts in one app process share a session ID. The opaque machine ID
belongs to the DotDir profile and survives restarts in its SQLite state. It uses
no hardware identifiers. The first launch that initializes this identity reports
`isNewAppInstall`, including for existing profiles upgrading to this feature.

F9 user settings `dotdir.shell` and `dotdir.extensionLogLevel` control the default
for new terminals and the threshold for extension log channels. Changes notify
running extensions. Existing shells keep running.

### Portable workspace identity

Both hosts implement the proposed edit session identity provider and preparation
event. Extensions can call `commands.executeCommand('dotdir.workspace.editSessionIdentity', folder.uri)`
to obtain an opaque identity. Pass a previous identity as the second argument
to compare it with the current workspace and an optional cancellation token
as the third argument. Missing providers return undefined. Registrations are
local to the host. DotDir does not upload identities or synchronize edit sessions.

### Language models

Trusted workspaces can select models from registered providers in either host.
Requests run in the provider host. The command transport preserves structured
parts and binary MIME data. Consume responses promptly. Unread requests expire
after one minute of inactivity. Provider metadata changes notify local listeners.
Remote listeners see vendor registration changes and can reselect to refresh.
DotDir supplies no model account or credentials.

### Tools and MCP definitions

Trusted workspaces expose tools registered in the current host. Invocation
requires an explicit confirmation and cancellation propagates to the tool.
Use F1 → MCP to inspect contributed server definitions. Resolution requires
confirmation. Inspection keeps environment variables and HTTP headers out of
the picker. This API does not launch servers or implement an MCP transport.

### Chat participants

In a trusted workspace, search F1 for **Chat with** and the participant name.
Each invocation opens a separate conversation in an embedded tab. History
lives in that tab until it closes. Stop cancels the current turn. Response
references, command buttons and same-participant follow-ups are clickable.
Markdown is displayed as text. There is no attachment picker, cross-participant
handoff or persisted history. Participants that need a model require a registered
provider. A standalone participant can respond without one.

### CodeLens

DotDir displays CodeLens actions after the source text on each
line. These overlays leave line heights, selection and caret positions unchanged.
Long lines can leave too little room for an action. Providers supply the document
list once per revision or refresh. Only visible, unfolded rows are resolved.
Commands retain their original arguments in the provider host. Set
`editor.codeLens` to false to hide the actions.

## Legacy task and progress calls

Both hosts route `workspace.registerTaskProvider` through the same provider
registry as `tasks.registerTaskProvider`. Disposal cancels outstanding requests
and drops late replies. `window.withScmProgress` forwards numeric increments to
source control progress and falls back to window progress when the caller
doesn't own a matching repository.

`TelemetryTrustedValue` wraps its argument in a read-only `value` property.
Telemetry stays disabled. The logger never invokes a supplied sender, including
on disposal. `env.onDidChangeTelemetryEnabled` accepts subscriptions and
deliberately emits no events because the policy is fixed.

## Terminal placement

In a trusted workspace, `TerminalLocation.Panel` uses the bottom terminal strip.
`TerminalLocation.Editor` opens a terminal tab in the current pane.
`ViewColumn.One` uses the left pane, Two through Nine use the right pane,
and Beside uses the opposite pane. With `preserveFocus`, the opposite pane
can display the terminal without taking focus. A terminal in the current
pane opens in the background when preserving focus.

Splitting an editor terminal opens an independent session opposite its parent.
The bottom strip has no side-by-side layout, so a split there adds another
strip tab. Only editor terminals appear in `window.tabGroups`, with stable
`TabInputTerminal` objects. Closing a tab disposes its session. Shell exit
removes its tab after reporting the exit code to the owner.

QuickJS and Rust commands with the `terminal` permission can open the user's
configured shell at the trusted workspace root with the same placement rules.
This command does not allow choosing an executable or sending shell input.

## Test Explorer

Use **F1 → Testing → Show Test Explorer** after an extension has registered
a controller in a trusted workspace. Select a test or suite with its run
profile, run the whole tree, or cancel a running profile. The searchable
list shows per-test state, messages, durations and the last 100 lines of
output. Both adapter hosts use the desktop test controller service.

Coverage appears as a statement count in the output. There is no coverage
overlay, continuous testing scheduler or persisted results history.

## Debug sessions

An extension can register a configuration provider, descriptor factory and
tracker. In a trusted workspace it can launch or attach through
`debug.startDebugging`. The desktop verifies the session before the adapter
connection opens. Inline adapters, child processes, TCP servers and named
pipes use the same request, breakpoint and lifecycle handling.

Open **F1 → Debug → Show Sessions and Call Stack** to inspect stack frames
and recent output. A stopped session supports continuing, stepping and
disconnecting. The initial implementation requires a registered descriptor
factory. It does not interpret arbitrary executable declarations from a
workspace or handle reverse requests such as `runInTerminal`. There is no
variables tree or interactive debug console input yet.

## Notebooks

In a trusted workspace an extension can register a serializer and call
`openNotebookDocument` and `showNotebookDocument`. Use **F1 → Notebooks → Show Cells and Outputs**
to revisit the notebook, edit a cell, run or cancel a code cell, save and close.
The desktop receives a bounded text preview. The provider keeps the original
output bytes and metadata, excludes fields marked transient and checks the
source bytes again before saving. An external change prevents the save.
This check cannot exclude another writer racing the final filesystem call.

The first matching controller is selected by default. This view has no Save As
for untitled notebooks or kernel picker. Mixed file and
cell edit transactions are rejected. The two-host probe covers a two-cell
notebook, binary output, execution, cancellation, stale saves and disposal.

Cell status providers can contribute text and clickable commands. When a loaded
extension declares a matching MIME type and a string renderer entry point,
**Open rendered output** opens the first matching output in an isolated webview
tab. The renderer receives a snapshot up to 1 MiB. Reopen for newer output.
Messages are scoped to the declaring extension, renderer ID and editor.
The fixture runs the output bootstrap with a small DOM substitute and checks
bidirectional messaging, ownership, targeting and cleanup. It does not exercise
the platform webview. Renderer inheritance and streaming are not implemented.

### 1.150 behavior baseline

Both hosts exercise 425 runtime paths. The only inactive event is the
intentional telemetry opt-out. The runner first requires the isolated
editor lifecycle fixture to pass, then runs the activation and service
fixtures against each production bundle. The tests use simulated desktop
messages for user choices, credentials, the clipboard and document writes.
Passing a probe demonstrates the tested behavior, not every overload or
the complete workbench experience of a third-party extension.
