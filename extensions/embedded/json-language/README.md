# Embedded JSON language service

DotDir runs this Rust LSP server with `dotdir --language-server json`. It reuses
DotDir's settings catalog and JSON schema associations. It provides diagnostics,
completion, and hover for JSON and JSONC, and follows the workspace trust policy
when resolving schema files and HTTPS references.
