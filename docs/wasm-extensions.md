# WebAssembly language provider pilot

The JSON Language Service can run JSON and JSONC syntax validation and duplicate
key detection in a WebAssembly guest. The standard build stays native. The
desktop requires no new runtime. The optional build embeds the portable module
inside the native provider, which uses the existing package signature, language
service protocol and process lifetime. Standalone `.wasm` installation is
outside this pilot.

## Try it locally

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

## Guest contract v1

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

Place `parser.wasm`, `config.toml`, `highlights.scm`, `indents.scm`, `brackets.scm` and `outline.scm` in `grammars/make/`. Include both upstream licenses in the package. The desktop currently approves the exact [Make bundle](zed-extensions.md#reviewed-inputs) only. A new grammar requires reviewing the source, compiler artifact, queries and license notices and adding independent digest pins to the host. A manifest cannot authorize its own parser.

The grammar backend creates a Tree-sitter store per parser. Each module is limited to 4 MiB, each configuration or query file to 256 KiB and source text to 2 MiB. Highlighting uses a cooperative 250 ms ceiling. Outlines stop at 2,048 targets. Grammar code runs in-process, with no WASI capabilities. Cooperative parser timeouts cannot interrupt an infinite loop inside guest code. The host therefore refuses unreviewed modules.

The optional command and language worker still uses its existing byte interface. Its fuel, memory, permission and cancellation controls remain independent. A future Zed WASI component host would need explicit bindings for the operations it supports.
