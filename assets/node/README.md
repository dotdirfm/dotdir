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
