# HTML (Zed)

Get tag and attribute completions, matching tags, formatting and diagnostics for CSS and JavaScript embedded in HTML. Open a trusted project and try typing `<ma` to complete `<main>`.

## Getting started

1. Install **HTML (Zed)** from **F11 → .dir**. DotDir installs the shared **WebAssembly Runtime** dependency. Keep both enabled.
2. If you already have `vscode-html-language-server` on your PATH, DotDir can use it directly. You can also set **html.server.path** in user settings to an absolute executable path.
3. Otherwise, select **Set up server** on the installed extension. This approves the included server for this release. DotDir looks for Node.js 22.15 or later and may download a verified runtime from the official source or your configured mirror. No project npm install is required.

**Disable bundled server** revokes permission for the included server. The server runs as a local process in trusted workspaces. Revisit setup after updating the package. HTML syntax highlighting is provided separately by a grammar extension.

## Sources and licenses

DotDir packages the [Zed HTML extension 0.3.2](https://github.com/zed-industries/zed/tree/653d9b9fb1201edc55902db5996e190e260f720c/extensions/html) with its unmodified Rust source and Zed SDK 0.7.0. The independent Cargo manifest pins the SDK for a standalone build. The guest uses DotDir’s server discovery. It does not contact the Zed marketplace.

The optional server bundles [@zed-industries/vscode-langservers-extracted 4.10.8](https://www.npmjs.com/package/@zed-industries/vscode-langservers-extracted/v/4.10.8) with its dependencies and an in-memory TypeScript library loader. See LICENSE-APACHE, LICENSE-DEPENDENCIES.txt and LICENSE-RUST.html in the package. The [Microsoft localization license](https://github.com/microsoft/vscode-l10n/blob/main/LICENSE) is included separately in the source tree because the npm package omits it.
