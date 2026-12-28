# WebAssembly extensions

## Signed components

Use a component for an extension command or to configure an installed language server.
A single worker runs two separately versioned interfaces.

- `dotdir@1.0.0` implements the [DotDir WIT interface](../crates/dotdir-wasm/tests/example/wit/extension.wit). The [example](../crates/dotdir-wasm/tests/example/src/lib.rs) reads a declared setting and returns a command message. Its language action returns a server name, arguments and optional JSON initialization options.
- `zed@0.7.0` supports the 0.7.0 API marker and a subset of Zed's extension WIT. It calls `init-extension`, then either a slash command or the language server command and initialization options. The worker exposes one worktree ID, the declared server name and server-scoped LSP settings. Runtime 1.1 also supports the optional grants below. The [Zed catalog](zed-extensions.md) remains declarative.

Install **WebAssembly Runtime** once from F11. The dependency installer selects the platform build and reuses it across components. The runtime has its own signature and version. Disabling it blocks dependent guests. To build it locally, run the following command.

```sh
cargo dist extension-debug wasm-runtime
```

Package the guest as a signed, portable component. For example, the greeting extension uses this source manifest.

```yaml
format: 1
api_version: 1
id: dotdirfm.greeting
name: Greeting
version: '1.0.0'
runtime: native
permissions: [context]
dependencies:
  dotdirfm.wasm-runtime: ^1.0.0
native:
  protocol: 1
  capabilities: [commands]
  component:
    world: dotdir@1.0.0
contributes:
  guestCommands:
    - {id: greet, title: Show greeting}
  configuration:
    properties:
      example.greeting: {type: string, default: Hello}
```

Place `extension.wasm` beside `extension.yaml`, the README and any required notices. Run `scripts/package-native-extension.py` with `--provider greeting`, signing key and output options, omitting platform directories. The signed manifest pins the guest digest. The package contains no native executable. At launch the desktop checks the guest and the installed runtime independently, then caches the verified worker by content hash. Each invocation gets its own process and the guest's permissions.

For a Zed HTML provider, replace the native and contribution sections with the following.

```yaml
native:
  protocol: 1
  capabilities: [language]
  component:
    world: zed@0.7.0
    server: {id: html, binary: vscode-html-language-server, args: [--stdio]}
contributes:
  languages:
    - {id: html, extensions: [.html]}
  languageService:
    protocol: lspV1
    languages: [html]
    executableSetting: demo.html.path
    settings:
      prefixes: [html.]
  configuration:
    properties:
      demo.html.path: {type: string}
```

DotDir first checks `demo.html.path` in user settings for an absolute executable. An invalid override stops discovery. Otherwise DotDir searches absolute PATH directories outside the current workspace for the declared name (an .exe on Windows).

To offer an offline fallback, include a self-contained `server.cjs` and add `tool: {node: ">=22.15.0"}` under `component.server`. Signing records the script digest. In F11, use **Set up server** to approve this release and let DotDir find a compatible Node.js or download a verified runtime from the configured mirror if policy permits. Opening a document never downloads a tool. **Disable bundled server** revokes approval. A changed manifest requires fresh consent.

Only trusted workspaces can start a component language service. Workspace overrides cannot choose the executable. By default the worker receives only the logical binary name. The desktop verifies the exact command and arguments, rejects guest environment variables and owns the LSP session. The installed server runs as a regular local process outside the guest sandbox.

Both interfaces require Workspace Trust and extension policy approval. The `context` permission supplies declared command settings or filtered language settings. The guest has no ambient filesystem, credentials, network or process APIs. It sees a synthetic `PWD=/` for initialization. Unsupported imports are rejected or trap when called.

Each invocation gets a fresh supervised process and store. The worker shares Wasmtime's compilation cache across runs. Limits include a 16 MiB component, two linear memories of at most 64 MiB each, 500 million fuel units, a 1 MiB reply and a 30 second worker deadline. Cancellation or removal stops the worker. A trap cannot leave an instance running for the next invocation.

### Companion discovery and server helpers

Set `contributes.languageService.role` to `companion` to attach alongside an active local primary service, including one supplied by VS Code. List the primary document language IDs under `languageService.languages`. A companion receives the original path and source even when the primary works on a generated projection. To change only the companion’s wire ID, supply a mapping such as `languageIds: {astro: html}`. A companion can serve existing language IDs without declaring file associations. To limit activation to specific filenames, supply case-insensitive basename globs in `languageService.filePatterns`, for example `[compose.yaml, compose.*.yaml]`. The language ID must still match.

Use `projectMarkers` for literal config filenames or `projectNpmDependencies` for exact npm names. When both are set, the first match walking upward from the document wins. Only the nearest `package.json` participates in npm matching, even if it is malformed. The desktop reads a regular file of up to 256 KiB in a trusted directory and checks dependency, dev, peer and optional dependency entries. The guest receives no file access from this rule.

List helper scripts under `native.component.server.tool.helpers`, for example `[oxide-helper.js]`. The packager records a signed SHA-256 digest per file. Use up to eight top-level files ending in `-helper.js`, each at most 2 MiB. The desktop verifies the helper files with `server.cjs` before launch. Changes to the signed manifest require fresh approval. Helpers that inherit the server's standard output must keep logs off the LSP stream.

### Command arguments

DotDir 2.38 and WebAssembly Runtime 1.2 support argument pickers for Zed SDK 0.7 commands. Use the shared command contribution and declare the runtime dependency in your signed package.

```yaml
dependencies:
  dotdirfm.wasm-runtime: ^1.2.0
native:
  protocol: 1
  capabilities: [commands]
  component:
    world: zed@0.7.0
contributes:
  guestCommands:
    - id: city
      title: Choose a city
      arguments:
        description: Enter a city and country
        tooltip: Show the selected city
        required: true
```

Open the command with **F1**. The picker splits arguments on whitespace, respects single and double quotes and treats backslashes outside single quotes as escapes. For example, `"San José" Costa\ Rica` supplies two arguments. No shell expansion occurs. A trailing space requests completion of the next argument. Accepting a suggestion replaces the final argument with its literal value, quoting it when necessary. Only suggestions marked `run_command` execute on acceptance. Otherwise choose **Run command**. Omit the arguments block for a direct, zero-argument command.

The command receives no worktree. Editing or closing the picker cancels pending requests. Only the current trusted registration can return results. Select a result to copy the full response or one labeled section. Ranges must be valid UTF-8 byte ranges. See the [executable fixture](../crates/dotdir-wasm/tests/zed-grants/src/lib.rs).

## Optional Zed language server grants

Require `dotdirfm.wasm-runtime: ^1.1.0` for these additions to `native.component.server`.

- With the `filesystemRead` permission, `worktreeFiles: [package.json]` lets the guest call `worktree.read-text-file` for that exact file in the trusted project root. Declare up to 16 simple filenames. Subpaths, symlinks, non-regular files, invalid UTF-8 and files larger than 64 KiB are rejected.
- Set `workspaceConfiguration: true` to translate filtered settings through `language-server-workspace-configuration` when they change. Only the configured server ID and worktree can request settings. The executable override remains private to DotDir. Use `context` to receive settings.
- An optional `tool.source` names an exact HTTPS artifact. A guest can call `download-file` only for that source, uncompressed, as `server.cjs`. DotDir confirms a cache hit on the approved, digest-checked bundled script. There is no network fetch, extraction or guest filesystem write.
- Each invocation shares a limit of 16 file, artifact and tool requests. Removing a grant or retiring the session cancels pending work.

### Approved tool requests

DotDir 2.39 and WebAssembly Runtime 1.3 support Zed SDK tool requests from reviewed components. Require `dotdirfm.wasm-runtime: ^1.3.0` for guests using these imports. The package ships the reviewed tool as a self-contained server.cjs. **Set up server** authorizes the signed version in F11. The guest sees an offline view of the approved release.

```yaml
tool:
  node: '>=22.15.0'
  source: https://github.com/example/server/releases/download/v1.2.3/server.cjs
  npm:
    name: '@example/server'
    version: '1.2.3'
    entry: cli.js
```

- A GitHub release URL grants lookup by exact repository and stable tag. Latest means the approved release, with one asset. Download accepts only the verified uncompressed server.cjs.
- The optional npm declaration grants version queries and installation checks for one exact installed version during server launch. There is no remote npm install, arbitrary package resolution or lifecycle script execution.
- When the desktop selects that bundle, the guest may request the approved Node path and its version with `--version`. Other executable paths, arguments and environment changes are denied.
- A guest may return that Node path with `node_modules/@example/server/cli.js` followed by the declared server arguments. DotDir checks the entire plan and uses the signed script from the package. It never searches the workspace for that path.


### Completion and symbol labels

Set `native.component.server.labels: [completions, symbols]` to opt into either or both Zed 0.7 label hooks. The CSS guest demonstrates property completions and selector labels. The desktop sends a single batch of up to 128 entries per server response. It sends presentation fields only. Label calls have no worktree, settings or artifact grants.

Code ranges use UTF-8 byte offsets into the supplied source. The filter range addresses the assembled display text. Syntax highlighting uses the installed grammar and current theme. An explicit LSP filter takes precedence. Invalid ranges, a missing grammar, unsupported hooks and timeouts fall back to ordinary text. Additional entries retain their original labels. Insertions, edits, commands, symbol destinations and completion resolution stay with the original LSP response.

### Cross-server settings

A Zed component can supply defaults for another service in the same trusted project. Both signed packages must opt in. In the contributing package (for example `example.styles`), add this under `native.component.server`.

```yaml
settingsFor: [example.html]
```

In the receiving package (`example.html`), specify the exact scalar keys the contributor may fill.

```yaml
settingsFrom:
  example.styles:
    initialization: [features.css]
    workspace: [html.format.wrapLineLength]
```

These declarations use package IDs. The guest receives the two manifest server IDs in the Zed additional initialization and workspace configuration hooks. Return nested JSON objects. The source gets its own filtered settings and declared worktree grants only. No settings from the receiver pass to the source.

The desktop consults enabled contributors whose project selectors match the receiving root. It never starts their language servers to request settings. Existing values win, including explicit nulls. Earlier package IDs in lexical order win ties. Up to four contributors can fill up to 32 individual keys each. Lists, objects at leaf keys, launch keys and prototype keys are excluded. The process executable, arguments and environment remain under desktop control.

Initialization runs at server startup. Workspace defaults are recomputed when either side’s settings change. Missing, disabled, revoked and failed contributors supply no defaults. Contributions are single-hop and cannot recursively load other providers.

### Test both interfaces

```sh
rustup target add wasm32-wasip2
python3 scripts/test-components.py
```

The opt-in test needs Cargo, Python with PyYAML, Node.js, desktop build dependencies and network access for uncached dependencies. It checks a pinned [upstream HTML source file](https://github.com/zed-industries/zed/blob/653d9b9fb1201edc55902db5996e190e260f720c/extensions/html/src/html.rs) by SHA-256, builds it unchanged against Zed API 0.7.0, and exercises both guests through the worker and desktop broker. Test packages use a temporary profile and a fixture key. No hosted marketplace access or installation is required.

## Byte-oriented language provider pilot

The JSON Language Service can run JSON and JSONC syntax validation and duplicate
key detection in a WebAssembly guest. The standard build stays native. The
desktop requires no new runtime. The optional build embeds the portable module
inside the native provider, which uses the existing package signature, language
service protocol and process lifetime. Standalone `.wasm` installation is
outside this pilot.

### Try it locally

Run from the repository root with its pinned Rust toolchain.

```sh
rustup target add wasm32-unknown-unknown
cargo build --locked -p dotdir-json-language --features wasm
cargo test --locked -p dotdir-wasm
cargo test --locked -p dotdir-json-language
cargo test --locked -p dotdir-json-language --features wasm
cargo test --locked -p dotdir-json-language --features wasm measure_syntax -- --ignored --nocapture
```

The last command uses an empty cache to measure compilation, reloading and 100
repeated syntax checks. On systems with `ps` it samples process RSS in KiB.
Compare like build profiles. These timings exclude LSP transport and rendering.
Dropping a store releases its instance. The allocator can keep freed pages in
the process until the provider exits.

### Guest contract v1

The host compiles WebAssembly bytes with Wasmtime on the provider
side. The local Wasmtime cache is shared across runs. Only the engine manages
native artifacts. A new module digest compiles independently.

A pure guest exports linear memory named `memory` and two functions.

* `dotdir_input_v1(len: i32) -> i32` returns the offset at which the host
  writes the input bytes.
* `dotdir_run_v1(flags: i32) -> i64` returns an unsigned 32-bit offset in
  the high half and the unsigned reply length in the low half. The host
  reads the result before dropping the store.

The JSON guest takes UTF-8 bytes. Bit zero enables JSONC. It returns a JSON
report with byte ranges, errors and an optional schema reference. The provider
maps offsets to UTF-16. It retains schema policy, network access, JSON Lines,
completion and hover. Schema errors may require a second, native parse to
resolve JSON pointers to source ranges.

Each call uses a fresh instance with no imports, a fuel budget, bounded memory
and a cancellation token. Up to four calls can run on separate workers per
runtime. The JSON server currently processes requests in order. The runtime
can interrupt work when the caller cancels a token. The synchronous JSON
transport does not read client cancellations during a request.

Use the native and guest test runs to compare behavior before porting other
providers. Keep I/O, authorization, project state and transport in the host.

## Environment

Guests can optionally export `dotdir_environment_v1(offset: i32, len: i32)`
with no return value. Before each request the worker allocates a buffer using
`dotdir_input_v1`, writes the UTF-8 environment JSON and calls this function.
Copy any needed values before returning. The next allocation may reuse the
buffer. The callback runs under the same memory, fuel and cancellation limits
as the request. The [SDK sample](../extensions/sdk/environment.json) shows
the current values. Guests still have no imports.

## Command workers

A signed Rust command worker can embed an import-free Wasm module and run
`plugin.serve_command(Guest::new(stdin.lock(), stdout.lock()), &plugin.token())`.
The worker supplies the command, context and event in one JSON object. The
desktop checks [service permissions](guest-services.md), policy and live
workspace trust on each call. Module code cannot select an owner, workspace,
protocol version or storage envelope.

The command returns UTF-8 JSON in the same packed offset/length format as
a parser. Return `{"result":{"message":"Done"}}` to finish or, for example,
`{"service":{"action":"openTerminal","name":"Build","placement":{"location":"editor","column":-2}}}`
to open a terminal beside the active pane. The latter requires the
`terminal` permission and a trusted workspace. The module must export
`dotdir_resume_v1(length: i32) -> i64`. The worker writes the JSON service
reply via `dotdir_input_v1` and resumes the same instance. A service error
ends the invocation. There are at most 32 callbacks, each with a 4 MiB
request and reply limit. The fuel budget and cancellation token span all
callbacks. Subscriptions require a persistent host.

Only command workers opt into this exchange. Ordinary `Plugin::call`
returns bytes unchanged, even if they look like a service request.

## Tree-sitter grammars

Both DotDir and imported packages use the same declarative contribution. A grammar is a core WebAssembly module with the Tree-sitter ABI. It has no access to the worker command interface. No Zed adapter or Zed account is needed to load an installed grammar.

```yaml
format: 1
api_version: 1
id: demo.make
name: Make
version: '1.0.0'
runtime: declarative
contributes:
  languages:
    - id: make
      filenames: [Makefile, GNUmakefile]
      extensions: [.mk, .mak]
  wasmGrammars:
    - language: make
```

Place `parser.wasm`, `config.toml`, `highlights.scm`, `indents.scm`, `brackets.scm` and `outline.scm` in `grammars/make/`. Include both upstream licenses in the package. The [Make bundle](zed-extensions.md#reviewed-inputs) has independent catalog pins. Other grammars require product review of source, parser, queries and licenses. A signed package can add languages without a desktop release.

For each declared language add an entry like this under `contributes.wasmGrammars`. Replace placeholders with lowercase SHA-256 values of the exact files in `grammars/example-json/`.

```yaml
- language: example-json
  parser: json
  files:
    parser.wasm: '<digest>'
    config.toml: '<digest>'
    highlights.scm: '<digest>'
    outline.scm: '<digest>'
```

The parser symbol must match the `grammar` field in config.toml. Indent, bracket and outline queries are optional. Omit their keys to leave them unloaded. Sign the byte prefix `dotdir.grammar.package.v1\0yaml\0` (each `\0` is one NUL) followed by the exact extension.yaml bytes with the product Ed25519 key. Store the raw signature in extension.sig. The host checks both signature and content on each refresh before reusing a compiled grammar.

To exercise another parser locally, set `DOTDIR_TEST_JSON_WASM` to the [v0.24.8 JSON parser](https://github.com/tree-sitter/tree-sitter-json/releases/tag/v0.24.8) and run `cargo test --locked -p dotdir --lib signed_json_highlights -- --ignored`. This uses a disposable test identity.

The grammar backend creates a Tree-sitter store per parser. Each module is limited to 4 MiB, each configuration or query file to 256 KiB and source text to 2 MiB. Highlighting uses a cooperative 250 ms ceiling. Outlines stop at 2,048 targets. Grammar code runs in-process, with no WASI capabilities. Cooperative parser timeouts cannot interrupt an infinite loop inside guest code. The host therefore refuses unreviewed modules.

Keep pure JSON parsing on the byte interface. It processes bytes without host services. The original command experiment also exercises resumable service callbacks that the component interface does not expose. New commands that need only settings and a text reply can use the typed component interface. Tree-sitter always uses its dedicated parser ABI.

### Reproduce the component compatibility matrix

Install the repository Rust toolchain, Python 3.11 or later with PyYAML, and the WASIp2 target. From the checkout, run

```sh
rustup target add wasm32-wasip2
python3 -m pip install PyYAML==6.0.3
python3 scripts/test-components.py --worker-only --report target/component-report
```

[Component compatibility](https://github.com/dotdirfm/dotdir/actions/workflows/component-matrix.yml) runs the worker suite for relevant pull requests and on demand. Download the Markdown and JSON reports for each platform from the workflow run. Reports record the commit, guest digests, WIT worlds, tested commands, flags, and timings. Omit `--worker-only` to test the signed desktop broker too. That requires desktop build prerequisites and a local Node.js 22.15 or newer.

| World | Exercised calls |
| --- | --- |
| DotDir 1.0.0 | `setting`, `which`, `run`, `language-server` |
| Zed 0.7.0 | `init-extension`, `language-server-command`, `language-server-initialization-options`, worktree ID and `which`, `get-settings` |
| Zed 0.7.0 with runtime 1.3 | Approved GitHub release, Node, npm and process version requests |
| Zed 0.7.0 with runtime 1.1 | `language-server-workspace-configuration`, `worktree.read-text-file`, `download-file` for preapproved cache hits |

The matrix builds the DotDir sample, the upstream HTML and Dockerfile guests and DotDir's CSS and Tailwind adapters from locked sources. A separate probe exercises host grants. Each timing starts with a new engine and ends when the guest returns its launch plan. The cold run uses an empty cache. The second run must record an actual cache hit and return settings for a different project. The harness verifies engine release and removes the cache. Timing excludes launching the LSP and varies with the runner and Rust profile.

A passing row covers only the operations above. It does not imply support for arbitrary Zed packages, guest-controlled installation, ambient environment access, debug adapters or other API versions. Unknown imports and incompatible versions are rejection tests. [Server smoke tests](zed-extensions.md#language-components-in-the-dir-marketplace) exercise Node separately. Neither test needs the hosted Zed registry.
