# Publishing desktop updates

A stable tag must match the workspace version. The reusable packaging workflow
enables installation only for release builds from version tags. Local builds
can check the feed and open downloads. Keep the release signing secret
`DOTDIR_UPDATE_KEY` restricted to trusted release workflows.

The publish job signs the exact UTF-8 payload of `stable.json` using Ed25519
and checks it against `scripts/update-public.pem`. The mirror verifies the
signature, version, sizes and digests before replacing the public feed at
https://downloads.dotdir.dev/updates/stable.json. Clients use fixed HTTPS
origins and derive package names from their platform. GitHub Releases is the
fallback. Do not replace published packages in place. Publish a higher version
for fixes, including reverts.

Back up the private key separately. Changing the public key immediately
breaks updates for old clients. Plan a transition release that accepts the
new key before changing signers. If the key is compromised, distribute a
fresh trusted installer separately. Feed signatures are independent of
Apple notarization and Windows Authenticode.

## Verification

- Run `cargo test -p dotdir --bin dotdir desktop_update` for offline checks.
- Add `-- --include-ignored` to exercise real downloads and cache repair.
- Run `python3 scripts/test-desktop-update.py` on Linux. On macOS append a
  DMG path and its version to check bundle replacement and simulated launch
  failure in a temporary directory.
- The packaging workflow exercises Inno Setup in an isolated installation.
  Before rollout, smoke-test a real restart on each platform, including
  multiple windows and an unsaved editor.

Updates require an explicit restart. macOS and Linux retain the previous
installation in a hidden sibling directory. Review the install log before
removing backups. Windows relies on Inno Setup. There is no automatic
rollback after a successfully launched application crashes.
