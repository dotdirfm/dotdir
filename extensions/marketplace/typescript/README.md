# Native TypeScript server

Install **TypeScript** (`dotdirfm.typescript`) from **F11 → DotDir** or install a
signed `.dotdirext` package offline. In **F11 → Installed**, you can disable or uninstall the
provider, or use **Install Another Version** to downgrade.

Extensions can declare a `dotdirDependencies` object mapping package IDs to
Node semver ranges, for example `{"dotdirfm.typescript":"^1.0.0"}`. DotDir
checks the installed graph before activation. Interactive installs fetch missing
required dependencies. A dependency you previously disabled can be enabled in
Extensions. Updates that would
break an active dependency are paused.

The first argument selects the process protocol. Version 1 accepts these calls.

| Arguments after `--dotdir-v1` | Result |
| --- | --- |
| `describe` | JSON package identity, version, languages and capabilities |
| `serve` | Standard LSP over stdin and stdout for a local project |
| `serve ROOT` | LSP with read-only filesystem requests multiplexed over the same pipes |
| `list-libraries` | JSON declaration names and byte lengths |
| `read-library NAME` | UTF-8 declaration text from this server build |

The host owns workspace trust, project selection, virtual document mapping
and cancellation. Projected TSX uses the same LSP messages as ordinary TSX.
The server rejects unknown protocol versions. Its self-description is
information for compatibility checks and does not authenticate a publisher.

Run `cargo test -p dotdir-typescript` for the process contract. After
`cargo dist typescript`, run `python3 scripts/test-native-typescript.py PATH_TO_SERVER --standalone`
to exercise the packaged server.

## Distribution

Bump the matching versions in `extension.yaml` and `Cargo.toml`. Once merged
to main, the Marketplace workflows build and test each platform, sign the
packages and publish the release. The registry mirrors platform packages.
The universal artifact is also available for offline installation.

The signature covers the exact `extension.yaml` bytes prefixed with
`dotdir.native.package.v1\0yaml\0` (each `\0` is a NUL byte). The manifest
binds the publisher, version, protocol and SHA-256 of each platform executable.
Registry checksums and enterprise archive pins are additional checks.

## Testing an installed build

After `cargo dist typescript`, run `python3 scripts/test-installed-typescript.py`
with OpenSSL 3 available. It builds a platform package with a temporary key,
checks that the production key rejects it, then trusts the test key only in
the test thread. It exercises installation, launch, disabling and tampering
in a temporary profile. The packaging workflow also runs the standalone
LSP smoke test on each build machine before signing.
