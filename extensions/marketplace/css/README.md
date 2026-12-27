# CSS for DotDir

Complete CSS properties and values, format stylesheets and check for errors.

Open a CSS, SCSS or Less file and type `col` in a rule to complete `color`. Use **Format Code** to reformat the stylesheet.

## Setup

Install and enable this extension in **F11 → .dir** with the shared WebAssembly Runtime 1.1 or later. Open a trusted project in DotDir 2.37 or newer.

DotDir looks for `vscode-css-language-server` on your PATH. To override discovery, set `css.server.path` in user settings to the absolute path of an executable. Otherwise use **Set up server** in F11 to approve the included server for this version. Setup uses Node.js 22.15 or newer and may offer a verified Node.js download. You can revoke permission with **Disable bundled server**.

The language server runs as a local process and may load workspace code. Only trust projects whose contents you know.

## Source and notices

DotDir provides the WebAssembly adapter for Zed SDK 0.7.0. This is independent of the built-in adapter in the Zed editor. The optional server uses [vscode-langservers-extracted 4.10.0](https://www.npmjs.com/package/vscode-langservers-extracted/v/4.10.0) (MIT). The package includes dependency and Rust notices. Installation uses the DotDir marketplace.
