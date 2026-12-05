# Node.js distribution verification

The binary keyring contains only the eight active public release keys listed by
[nodejs/release-keys](https://github.com/nodejs/release-keys) on 2026-12-03.
The upstream gpg/pubring.kbx Git blob was 95960 bytes, SHA-1
f42ff8dcad7213a059a7b797e110f3532fdf7ea9.

When rotating keys, review the active fingerprints upstream and export those
keys from the official keyring using GnuPG with an isolated home directory and
`--export-options export-minimal --export`. Never import keys from a mirror.
Run the signed installation fixture with an isolated DOTDIR_CONFIG_DIR and
DOTDIR_NODE_FIXTURE pointing to the archive and its two checksum files.

DotDir uses the verification-only [irongall](https://github.com/gregordinary/irongall)
library with its default certificate policy and the current system time. It
implements its own cryptographic primitives and reports no independent audit.
Review upstream security changes when updating it. The former rPGP dependency
pulled in rsa 0.9.10. DotDir used it only for public signature verification,
which did not expose a private key to the Marvin timing attack.

The offline regression fixtures under `crates/dotdir/tests/fixtures/node` are
the original SHASUMS256.txt and SHASUMS256.txt.sig from the official
[v24.15.0](https://nodejs.org/dist/v24.15.0/) (Ed25519) and
[v24.18.0](https://nodejs.org/dist/v24.18.0/) (RSA) distributions. Verify each
pair independently with `gpgv --keyring /absolute/path/to/release-keys.gpg SHASUMS256.txt.sig SHASUMS256.txt`.
When rotating the keyring, replace fixtures signed by retired keys. The tests
use a fixed verification date so they remain reproducible.
