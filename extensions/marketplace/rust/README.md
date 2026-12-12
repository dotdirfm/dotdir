# Rust

Navigate, inspect, complete and fix Rust with the installed rust-analyzer.
Syntax highlighting comes from **Tree-sitter Languages**, which this extension
installs as a dependency. The language server runs locally without Node.js.

## Requirements

Install rust-analyzer and the standard-library sources with rustup:

```sh
rustup component add rust-analyzer rust-src
```

Cargo and rustc must be available. When DotDir is started outside a shell, the
extension adds Cargo's bin directory and the analyzer's directory to the
server's `PATH`. If your toolchain is elsewhere, set
`rust-analyzer.server.path` in **F9** or the workspace settings.

Rust analysis can run build scripts and procedural macros from the project.
Trust the workspace before opening build scripts or macros from unknown code.

## Features

Open a Cargo project and use Go to Definition, Find All References, Rename,
Workspace Symbols, completion, hover, inlay hints and diagnostics. Semantic
tokens from rust-analyzer layer over the Tree-sitter syntax highlighting.

Use **Rust Provider** in **F9** to select this native extension, an installed
rust-analyzer VS Code extension, or turn Rust language services off. This
extension supports local projects; archives and remote mounts are not supported
yet.
