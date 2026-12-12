# Developing the VS Code adapter

The adapter ships as a signed marketplace VSIX; it is no longer embedded in the
desktop binary. Commit `src/generated.d.ts` and `dist/adapter.mjs` together so
the marketplace signer and the desktop consume the same committed bytes.
Building DotDir from a checkout requires no JavaScript build step. Running VS
Code extensions still requires Node and the installed adapter.

## Editing the adapter

Use the workspace Rust toolchain, Node 24 and pnpm 10.26.2 in this directory.

```sh
pnpm install --frozen-lockfile --ignore-scripts
pnpm build
pnpm check
```

Run `pnpm lint:fix` before building to apply safe Oxlint fixes, including converting
string concatenation to template literals. Review the diff and run `pnpm check`.

Commit the sources, `src/generated.d.ts` and `dist/adapter.mjs` together.
Install the signed package from the marketplace to exercise the adapter.

The first type check fetches Microsoft's reviewed VS Code declarations and
verifies the SHA-256 shared with the runtime audit. Subsequent runs reuse
`target/vscode-audit`. For offline development, populate that cache and the
pnpm store beforehand. The editor reads the generated `.types/vscode.d.ts`.

- Write new modules in strict TypeScript. Use type-only imports for VS Code.
  The runtime supplies the API to extensions.
- All adapter source modules use strict TypeScript. Use `.js` specifiers for
  relative imports so TypeScript and esbuild resolve the same modules.
  The build tools, Node test runners and generated ESM bundle remain JavaScript.
  Some dynamically supplied extension objects and protocol payloads still
  need narrower types. Keep new service boundaries explicit and add negative
  compile checks in `tests/contracts.ts` when tightening them.
- Edit desktop command requests in `crates/dotdir-vscode-protocol`. Run
  `pnpm generate` to refresh the declarations, or `pnpm build` to refresh
  both artifacts. Only generation enables the optional ts-rs dependency.
  `src/protocol.ts` refines opaque JSON payloads and language activation.
  Replies and other service protocols still have separate definitions.
  Runtime checks remain responsible for protocol versions and permissions.
- Keep startup in `src/index.ts`. Both host modes share the same program.
  Some services refer back to the host. Read those bindings inside callbacks
  after initialization. The Rust fixtures replace the final transport call
  to exercise the initialized API without reading stdin.

`pnpm check` checks types, lints, checks generated declarations, compares a fresh
in-memory bundle with the committed bytes and runs tests. Both PR checks and marketplace packaging run it.
The release bundle simplifies syntax and removes whitespace while retaining
identifiers for host probes and stack traces. For local debugging, `pnpm debug` emits a separate `dist/debug.mjs` with a
linked source map. Run that file under Node with `--enable-source-maps` in a
host harness. The signed artifact does not ship maps or TypeScript sources.

## Integration checks

From the repository root, run the following with Node 24 available.

```sh
rustc --edition=2024 --test scripts/test-vscode-hosts.rs -o /tmp/dotdir-host-tests
/tmp/dotdir-host-tests
node --test crates/dotdir/node-tests/*.test.mjs scripts/test-{chat,models,edit-session}.mjs
python3 scripts/test-vscode-adapter.py
```

The Python test uses disposable keys and profiles. See the
[API audit and release guide](../../../docs/vscode-api-audit.md) for prerequisites
and public delivery checks. Bump the adapter version before publishing changed bytes.

The adapter and the [standalone Node hosts](../../../crates/dotdir-storage/node-hosts/README.md)
reject explicit `any` through Oxlint. Use the pinned VS Code declarations for provider
contracts and narrow unknown values at runtime. Keep language request parameters
in `src/protocol.ts` and add negative type checks in `tests/contracts.ts`.
The method map checks internal calls. Incoming JSON still needs runtime checks
where malformed values could cause incorrect behavior.
