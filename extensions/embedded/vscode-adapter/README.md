# VS Code Compatibility

DotDir starts this adapter with the Node.js version selected for each compatible
group of extensions. The Node process is the supervised executable. It runs
either the command transport or the language transport, so stopping the process
also stops the adapter. VSIX files retain their own identities and settings.

The build assembles the JavaScript into one self-contained entry point. Both
Cargo and the distribution packager stage the same two files, `extension.json`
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
