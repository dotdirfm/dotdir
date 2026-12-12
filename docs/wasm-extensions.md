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
