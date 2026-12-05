# Native TypeScript server

`cargo build -p dotdir-typescript` builds the native server and its embedded
TypeScript declarations. DotDir currently distributes it beside the desktop
executable. The host never searches the project or PATH for this executable.

The first argument selects the process protocol. Version 1 accepts these calls.

| Arguments after `--dotdir-v1` | Result |
| --- | --- |
| `describe` | JSON package identity, version, languages and capabilities |
| `serve` | Standard LSP over stdin and stdout for a local project |
| `serve ROOT` | LSP with read-only filesystem requests multiplexed over the same pipes |
| `list-libraries` | JSON declaration names and byte lengths |
| `read-library NAME` | UTF-8 declaration text from this server build |

The host owns workspace trust, project selection, virtual document mapping
and cancellation. Projected TSX uses the same LSP messages as ordinary TSX.
The server rejects unknown protocol versions. Its self-description is
information for compatibility checks and does not authenticate a publisher.

Run `cargo test -p dotdir-typescript` for the process contract. After
`cargo dist debug`, run `python3 scripts/test-native-typescript.py PATH_TO_DOTDIR`
to exercise the desktop compatibility entry point and the packaged server.
