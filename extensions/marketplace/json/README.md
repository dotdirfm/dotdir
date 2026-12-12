# JSON and JSON5

JSON and JSONC schema validation, completion and hover come from **JSON
Language Service**, which this extension installs as a dependency. This
extension adds native JSON5 language services without Node.js.

## Features

For JSON5, the server provides syntax diagnostics, completion, hover,
document symbols, semantic tokens and folding. Syntax highlighting comes from
**TextMate Grammars**, which this extension installs as a dependency.

JSON and JSONC files keep schema-aware property and value completion, hover
descriptions, and diagnostics from JSON Language Service. Add a `$schema`
field or associate a schema with `jsonValidation` in an extension manifest.

Use **JSON Provider** in **F9** to select the native JSON5 server, an installed
JSON5 VS Code extension, or turn JSON5 language services off. This extension
supports local projects; archives and remote mounts are not supported yet.

## Extending

Other extensions can add features on top of these services. A companion
extension can target all JSON files, a specific dialect, or a filename such as
`package.json`, and DotDir merges diagnostics, completion, hover and inlay
hints from the primary and companion servers. This is useful for features such
as dependency hints or version completion.
