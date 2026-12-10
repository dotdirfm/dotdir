# TOML

Validate, complete, format and navigate TOML with a native language server.
Syntax highlighting comes from **Tree-sitter Languages**, which this extension
installs as a dependency. The server runs locally without Node.js.

## Features

Schema Store associations provide completion, hover and diagnostics for known
files such as `Cargo.toml`, `pyproject.toml` and `taplo.toml`. Schema downloads
are cached in DotDir's shared Schema Store cache directory. Add your own
associations with `toml.schema.associations` in **F9** or a workspace settings
file. Formatting, document symbols, folding, semantic tokens and schema links
are included.

Taplo also reads `.taplo.toml` and `taplo.toml` project configuration files.
Disable that with `toml.taplo.configFile.enabled` when a project configuration
should not be used.

Use **TOML Provider** in **F9** to select this native extension, an installed
TOML VS Code extension, or turn TOML language services off. This extension
supports local projects; archives and remote mounts are not supported yet.

## Extending

Other extensions can add features on top of this language service. A companion
extension can target all TOML files or a specific filename such as
`Cargo.toml`, and DotDir merges diagnostics, completion, hover and inlay hints
from both servers.
