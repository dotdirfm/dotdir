# VS Code Compatibility

DotDir starts this adapter with the Node.js version selected for each compatible
group of extensions. The Node process is the supervised executable. It runs
either the command transport or the language transport, so stopping the process
also stops the adapter. VSIX files retain their own identities and settings.

The build assembles the JavaScript into one self-contained entry point. Both
Cargo and the distribution packager stage the same two files, `extension.yaml`
and `adapter.mjs`. The desktop executable contains the expected manifest and
SHA-256 digest. It selects a common service protocol, verifies the program and
runs a private snapshot of those bytes. The adapter checks the selected protocol
before activation. Missing or incompatible resources fail closed.

For local development use Cargo or `cargo dist debug`. When copying a packaged
binary, keep the adjacent `vscode-adapter` directory with it. On macOS it lives
in the app's Resources directory. A source checkout and Node installation are
unnecessary for users who only use DotDir extensions without Node dependencies.

The manifest uses the portable declarative format. Only the desktop's approved
adapter loader can execute the declared entry point. Merely contributing an
adapter in a third-party manifest grants no execution privileges.

## Installing an update offline

Open a signed `.dotdirext` in DotDir and confirm installation. The adapter runs
with the user's Node privileges. DotDir checks the product signature, platform,
manifest, service version and program digest before accepting an update. It
checks again before starting a session. Each VSIX keeps its own enablement,
workspace restrictions and Node requirements. Existing profiles need no edits.

Disable the update in Extensions to return to the bundled version. Removing
the update also leaves installed VSIX packages and settings intact. Keep the
bundled resources for offline recovery. A change to an already selected program
blocks startup until rediscovery or removal. Reinstall the desktop package if
its bundled resources are damaged.

## Packaging

Run `python3 scripts/test-vscode-adapter.py` with Node, Rust and OpenSSL 3
available. This uses a disposable signing key and profile. Pass
`--importer ../dotdir-dev/ops/import_vsix.py` to exercise a disposable registry.
For distribution use `scripts/package-vscode-adapter.py --key KEY --out DIR`
with Python 3 and repeat `--target` for each platform. Omitting the target
produces a portable offline package. The signature covers the exact package
manifest bytes prefixed with the ASCII domain `dotdir.vscode.adapter.v1` and
a zero byte. The signed manifest binds both the portable declaration and entry
point. Never distribute the test key.

## Release order

1. Deploy the registry and mirror that accept hyphenated release names. Check
   `/api/-/capabilities` and run the disposable registry test above.
2. Release a desktop containing the signed loader. Keep the bundled fallback.
3. After reviewing the adapter version, manually dispatch **Package Marketplace
   extension** on main with provider `vscode-adapter`. Success publishes an
   immutable extension release. The workflow checks both host modes on macOS,
   Linux and Windows, compares their staged files and checks the latest stable
   desktop and registry before signing. Increment the manifest version for
   every subsequent published change.
4. Verify the mirror lists all three targets. Test an existing and a fresh
   profile, offline installation and removal on each OS before retiring the
   fallback. Keep the last known good installer available.

## Measured size during migration

On macOS ARM64, building the desktop with the locked debug profile and
`fast-ui` produced a 310,739,752-byte executable at `ae55662` (before
extraction) and 310,220,296 bytes with signed updates and recovery UI.
The latter also ships 353,006 bytes of JavaScript and a 416-byte manifest.
Together those files and the executable used 166,034 fewer bytes. These
are raw file sizes before app signing. Debug paths, other code changes,
release optimization and installer compression can all affect the delta.
Removing the fallback eventually saves the two resource files in the app
bundle. Profiles running VSIX code would then need a separate installation.
