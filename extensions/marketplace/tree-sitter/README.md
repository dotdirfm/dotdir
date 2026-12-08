# Tree-sitter Languages

Install and enable this signed native package, then restart DotDir. It supplies
incremental parsing, highlighting and structural queries. TextMate Languages
can be installed independently for additional languages and embedded scopes.

The library runs inside the editor. Only the product-signed package is accepted.
Updates, disabling and removal take effect on restart because open trees retain
pointers to parser tables. Build with `cargo dist extension tree-sitter`.
