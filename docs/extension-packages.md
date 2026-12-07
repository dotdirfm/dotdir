# DotDir package format 1

A bundled or installed extension describes itself in `extension.json`. The host
determines where it came from. Keep the ID stable across releases so settings,
permissions and disabled state continue to refer to the same owner.

```json
{
  "format": 1,
  "api_version": 1,
  "id": "example.tools",
  "name": "Tools",
  "version": "1.2.0",
  "runtime": "quickjs",
  "main": "src/main.js",
  "dependencies": { "example.base": "^1.0.0" },
  "contributes": {}
}
```

Use a lowercase publisher and name. Dependencies map IDs to semver ranges.
Declarative packages omit `main`. QuickJS uses a relative script path.
Native providers declare `native` with protocol, capabilities and per-platform
executable hashes. The host verifies the publisher and selected executable
before launch. Packages cannot request a linked Rust implementation or declare
themselves bundled.

## Migration

Loose manifests without a format number retain their legacy reader. For shell
integrations, move `shellIntegrations` under `contributes` and use the bundled
Bash extension as an example. Local hooks require renewed approval when the
manifest or script bytes change. Unapproved hooks leave the bundled hook available.

The native packager still takes the existing marketplace source metadata.
It emits a ZIP with the registry XML files at the root and the following
files under `extension/`.

- `extension.json` contains the portable declaration.
- `package.json` retains compatibility metadata and a SHA-256 digest of the exact portable bytes.
- `package.sig` authenticates the compatibility manifest using the existing Ed25519 signature domain.
- `bin/<platform>/` contains the executable and notices.

This lets older clients and registry importers keep using the same paths.
DotDir checks agreement on identity, display metadata, dependencies, runtimes
and contributions. Missing or changed portable bytes invalidate a package that
declares the digest. Existing signed packages without the digest continue to
use their original manifest. An unreferenced sidecar has no authority.

The format describes dependencies independently of activation. During migration,
use the existing native installer for dependency resolution. Loose QuickJS and
shell extensions still use their profile loaders.
