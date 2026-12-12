# Temporary Taplo dependency updates

These are the Rust sources and normalized manifests from the crates.io releases
[taplo-common 0.6.0](https://crates.io/crates/taplo-common/0.6.0) and
[taplo-lsp 0.8.0](https://crates.io/crates/taplo-lsp/0.8.0). Both use the MIT
license shipped here and in the extension notices.

The released manifests require reqwest 0.11, pulling in rustls 0.21 and
rustls-webpki 0.101. They also require lru 0.11. Keep both HTTP clients on
the same reqwest 0.12 release and use lru 0.16.3 or later. These changes
keep Taplo's schema fetching and TLS support. No Rust source edits are needed.

Remove both patches and workspace exclusions when upstream releases accept
fixed versions. Run the TOML server tests and inspect the resolved graph with
`cargo tree -p dotdir-toml --locked` after updating.
