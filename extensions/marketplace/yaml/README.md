# YAML

Validate, complete, format and navigate YAML with a native language server.
Syntax highlighting comes from **Tree-sitter Languages**, which this extension
installs as a dependency. The server runs locally without Node.js.

## Features

Schema Store associations provide completion, hover and diagnostics for common
files such as GitHub workflows, Docker Compose files and Kubernetes manifests.
DotDir refreshes the catalog in the background and shares its cache with the
JSON and TOML language services. Add your own associations with `yaml.schemas`
in **F9** or a workspace settings file. A `# yaml-language-server: $schema=…` modeline also selects a schema for
one document, including relative paths such as `./schema.json`. Local schema
files are validated by a native companion server that also offers enum value
completion and schema hover.

Formatting, document symbols, folding, semantic tokens, anchors and aliases
navigation, and `.editorconfig` support are included.

Use **YAML Provider** in **F9** to select this native extension, an installed
YAML VS Code extension, or turn YAML language services off. This extension
supports local projects; archives and remote mounts are not supported yet.

## Extending

Other extensions can add features on top of this language service. A companion
extension can target all YAML files or a specific filename by contributing that
file association, and DotDir merges diagnostics, completion, hover and inlay
hints from both servers.
