# Standalone Node hosts

DotDir embeds the generated ES modules in `dist` with Rust's `include_str!`.
Edit the TypeScript sources in `src`. Commit both source and output so Cargo
builds need no Node toolchain.

- The filesystem host runs with Node's module eval flag. It loads a provider
  for one operation and reserves stdout for a binary reply.
- The archive host runs from a temporary module. Its worker loads that same
  module and resolves the TypeScript SDK from the installed Native Preview
  extension. The development SDK supplies types and runs the integration test.
  It is never bundled.

With Node 24 and pnpm 10, run `pnpm install --frozen-lockfile --ignore-scripts`,
then `pnpm build`. Stage regenerated files before `pnpm check`, which rebuilds,
checks for drift and exercises both hosts.
