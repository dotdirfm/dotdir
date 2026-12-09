# Building and testing marketplace packages

Keep each package README focused on using the extension. The native packager includes README.md and an optional icon.png beside extension.yaml. Run `python3 scripts/extension-icons.py` with librsvg installed to regenerate the artwork. Pass a package directory name to update just one icon. Published archives are immutable, so artwork and copy ship with the next package version.

## TextMate

Build with `python3 scripts/package-textmate.py --out dist`. The build takes the
grammar catalog and provenance from the irosashi version in Cargo.lock. It does
not include its themes. See provenance.lock.json for upstream revisions.

## Tree-sitter

The library runs inside the editor. Only the product-signed package is accepted.
Changes in F11 refresh open editors. Previously loaded parser libraries stay
mapped until exit so existing trees can finish using them. Build with `cargo dist extension tree-sitter`.

## YAML, TOML and JSON

These native packages link their language servers into the verified package
binary, so no external server or Node.js runtime is required. Build with
`cargo dist extension yaml`, `cargo dist extension toml`, or
`cargo dist extension json` and run `cargo test -p dotdir-<name>`.

YAML embeds `rlsp-yaml`; TOML embeds `taplo-lsp`; JSON5 embeds the tabnas
JSON5 grammar. The packages expose their native settings through
`settings.prefixes` and `settings.stripPrefix`, and JSON depends on JSON
Language Service for JSON/JSONC schema features.

## TypeScript

Extensions can declare a `dotdirDependencies` object mapping package IDs to
Node semver ranges, for example `{"dotdirfm.typescript":"^1.0.0"}`. DotDir
checks the installed graph before activation. Interactive installs fetch missing
required dependencies. A dependency you previously disabled can be enabled in
Extensions. Updates that would
break an active dependency are paused.

The package's `contributes.languageService` block declares the language IDs and
file associations the server owns, the provider setting, configuration
prefixes, URI aliases, standard-library commands and projected-document
support. DotDir launches the verified binary from that manifest; adding another
native LSP provider does not require language-specific desktop code.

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
`cargo dist typescript`, run `python3 scripts/test-native-typescript.py PATH_TO_SERVER`
to exercise the packaged server.

### Distribution

Bump the matching versions in `extension.yaml` and `Cargo.toml`. Once merged
to main, the Marketplace workflows build and test each platform, sign the
packages and publish the release. The registry mirrors platform packages.
The universal artifact is also available for offline installation.

The signature covers the exact `extension.yaml` bytes prefixed with
`dotdir.native.package.v1\0yaml\0` (each `\0` is a NUL byte). The manifest
binds the publisher, version, protocol and SHA-256 of each platform executable.
Registry checksums and enterprise archive pins are additional checks.

### Testing an installed build

After `cargo dist typescript`, run `python3 scripts/test-installed-typescript.py`
with OpenSSL 3 available. It builds a platform package with a temporary key,
checks that the production key rejects it, then trusts the test key only in
the test thread. It exercises installation, launch, disabling and tampering
in a temporary profile. The packaging workflow also runs the standalone
LSP smoke test on each build machine before signing.

## Astro

### Building

Run `cargo dist extension astro` for the executable and notices. The manual **Package Marketplace extension** workflow signs platform and universal `.dotdirext` files
when you select **astro**. Only the publisher can sign production packages.
For local verification, run `python3 scripts/package-projection.py template`
and `python3 scripts/test-installed-typescript.py --astro` after building.
The test uses a temporary key confined to the test process.

### Licenses

The grammar comes from Astro for VS Code 2.17.4 under the MIT license
in LICENSE.txt. The Rust converter uses the MIT-licensed astro2tsx in `vendor/astro2tsx`.
Each platform directory includes dependency notices and Rust standard
library notices.

Set `DOTDIR_TEST_ASTRO_VSCODE` to an Astro for VS Code VSIX path to exercise
external provider selection alongside native Astro during the install test.
