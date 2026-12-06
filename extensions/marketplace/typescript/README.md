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

Run the manual **Package Marketplace extension** workflow on main after bumping the version
in both manifests. It builds the server independently using
`cargo dist extension typescript`, signs the package manifest with the desktop update
key and exports `.dotdirext` artifacts. Import each platform artifact into the .dir registry. The optional universal
artifact is convenient for offline deployments covering multiple platforms. The workflow
does not publish automatically.

The signature covers the exact package.json bytes prefixed with
`dotdir.native.package.v1` and a NUL byte. The manifest binds the publisher,
version, protocol and SHA-256 of each platform executable. Registry checksums
and enterprise archive pins are additional checks.

## Testing an installed build

After `cargo dist typescript`, run `python3 scripts/test-installed-typescript.py`
with OpenSSL 3 available. It builds a platform package with a temporary key,
checks that the production key rejects it, then trusts the test key only in
the test thread. It exercises installation, launch, disabling and tampering
in a temporary profile. The manual packaging workflow also runs the standalone
LSP smoke test on each build machine before signing.
