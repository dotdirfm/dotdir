# DotDir security review

Nov 29, 2026 · @Mike

This report describes the state before the fixes. Current filename display, workspace trust, and download-marker behavior are documented in [Opening files safely](../README.md#opening-files-safely).

## Scope

Read-only review of `/Users/mike/github/dotdir2` (v0.4.1): a Rust/GPUI dual-pane file manager with archive browsing (ZIP/7z/TAR), remote filesystems (FTP, WebDAV, SMB, S3), an embedded terminal, a QuickJS extension API, and a Node-based VS Code extension host that installs from Open VSX. No code was changed. Dependencies were checked against the RustSec advisory database (cloned today). Line numbers refer to the working tree as of today.

## Summary

The archive, VSIX, remote-path and atomic-rename code is careful: traversal (`..`, absolute paths, symlinks in archives) is rejected and tested. The biggest gap is exactly the one you asked about. File names are rendered verbatim everywhere, so bidi overrides and invisible characters can disguise a file, and **Enter hands the real file to the OS to run**. A second, quieter problem is that non-UTF-8 names are converted lossily and then used as the path, so DotDir can act on a different file than the one listed.

| # | Severity | Finding |
| --- | --- | --- |
| 1 | High | Bidi / invisible / control characters in names are displayed raw, and Enter launches the file |
| 2 | High | Copy strips macOS quarantine; archive extraction never applies Mark-of-the-Web or quarantine |
| 3 | Medium | Lossy UTF-8 conversion of names makes DotDir operate on the wrong file |
| 4 | Medium | Language servers start in untrusted projects with `isTrusted: true` |
| 5 | Medium | "Smart" symlink copy silently copies data from outside the selection |
| 6 | Low | Plain FTP / HTTP WebDAV send passwords in cleartext without warning |
| 7 | Low | Vulnerable / unmaintained dependencies |
| 8 | Low | Distribution integrity: ad-hoc macOS signing, unsigned Windows installer; Open VSX checksum is integrity-only |
| 9 | Info | Other surfaces checked and found sound |

## 1. High: spoofable file names, and Enter runs the real file

**Where**

- `crates/dotdir/src/panels.rs:159` builds the label as `format!("{}{}", entry.name, …)` and renders it as-is. The status bar does the same at `panels.rs:716`.
- Names come straight from `read_dir` in `crates/dotdir-core/src/ops.rs:307` with no filtering. Archive member names pass `valid_component` (`crates/dotdir/src/archive.rs:1132`), which only rejects control characters on Windows. Remote names pass `component()` (`extensions/embedded/remote/src/lib.rs:83`), which rejects controls but not bidi or zero-width characters.
- The **Details** "kind" column (`panels.rs:17-31`) shows the real extension, but Brief, Icons and Columns views don't have it.
- `open` is bound to **Enter** (`crates/dotdir/src/commands.rs:604-606`) and calls `open::that(path)` (`crates/dotdir/src/app.rs:6652`) with no check of the file type. On Windows that runs `.exe/.bat/.cmd/.scr/.lnk/.js/.vbs`, and on macOS `.command` and other executables.

**Attack.** Someone sends a file named `invoice\u{202E}fdp.exe`. DotDir shows it as `invoiceexe.pdf`. Pressing Enter runs the executable. The same trick works with U+2066–2069 isolates, U+200B/200C/200D/2060/FEFF (invisible padding, so two names look identical), U+115F/3164 Hangul fillers, and look-alike letters (Cyrillic `а` vs Latin `a`) for impersonating known files such as `.bashrc` or `config`. On Linux/macOS a name can also contain `\n`, `\r`, `\t` or ESC, which can fake an extra row or truncate what you see.

**Fix**

1. Add one `display_name(&str) -> SharedString` helper and use it for every name shown in the UI: panel rows, status bar, tab titles, dialogs (delete/rename/copy/conflict), progress `current_file`, the terminal title, and archive/remote listings. It should:
   - replace C0/C1 controls and DEL with visible escapes (`\n`, `\x1b`, or `␊`/`␛` glyphs);
   - make bidi controls U+202A–202E, U+2066–2069, U+200E/200F, U+061C visible, e.g. as `⟨U+202E⟩`, in a warning colour;
   - make default-ignorable/invisible characters visible (U+200B–200D, U+2060–2064, U+FEFF, U+00AD, U+034F, U+115F, U+1160, U+3164, U+FFA0, variation selectors, tag characters U+E0000–E007F);
   - wrap the whole label in a first-strong isolate (U+2068 … U+2069) so a legitimate RTL name can't reorder the size or date columns next to it.
2. Show a warning badge on such entries, and show the escaped name in the rename field and Properties.
3. Add a mixed-script / confusable check (Unicode TR39 skeleton, e.g. the `unicode-security` crate) and flag names that mix scripts.
4. Before `open::that`, check the real extension (and the executable bit on Unix). If it's executable, or the displayed name contained any of the characters above, ask first and show the true extension.
5. Optionally reject these characters in archive and remote component validators, or at least warn on extraction/download.

## 2. High: copy and extraction remove the "downloaded from the internet" flag

**Where**

- `crates/dotdir-core/src/copy.rs:63,87`: `copy_xattrs` defaults to **false**. On the macOS `clonefile` path, `copy.rs:305-312` then actively removes **every** xattr, including `com.apple.quarantine`. The chunked fallback doesn't copy xattrs either.
- Archive extraction (`crates/dotdir/src/archive.rs:933-992`) writes a temp file and persists it. Nothing in the repo writes `com.apple.quarantine` or the Windows `Zone.Identifier` stream (search for `quarantine` / `Zone.Identifier` / `MOTW` finds no matches).

**Impact.** A downloaded app or script loses its quarantine flag as soon as it's copied with DotDir, so Gatekeeper never checks it. Anything extracted from a downloaded ZIP/7z/TAR on Windows has no Mark-of-the-Web, so SmartScreen and Office Protected View are skipped. This is the same class as 7-Zip CVE-2025-0411 and CVE-2025-11001. Together with finding 1 it makes the disguised-executable attack work end to end.

**Fix.** Always keep `com.apple.quarantine` (and `com.apple.provenance`) even when the user turns xattr copying off. When extracting, copy the archive's quarantine xattr onto each extracted file (macOS) and write a `Zone.Identifier` ADS with the archive's zone (Windows; read the source archive's ADS). Do the same for files downloaded from remote connections (ZoneId=3).

## 3. Medium: non-UTF-8 names are converted and then used as the path

**Where.** `crates/dotdir-core/src/ops.rs:307` uses `file_name().to_string_lossy()`, and `crates/dotdir/src/model.rs:72` rebuilds the path with `path.join(&e.name)`. Invalid bytes become U+FFFD.

**Attack.** In one directory, put `report\xff.txt` (invalid UTF-8) and `report\u{FFFD}.txt` (valid). Both show as `report�.txt`, and both entries resolve to the second file. Deleting, editing or overwriting the "odd" one hits the other one. Two different invalid names also collapse into one, so one of them can't be managed at all. Windows names with unpaired surrogates behave the same way.

**Fix.** Keep the original `OsString`/`PathBuf` from `read_dir` in `EntryInfo` and `Entry`, and use it for every operation. Use the lossy string for display only, and mark such entries with a "non-UTF-8 name" badge. The remote-transfer code already refuses non-UTF-8 names (`remote_transfer.rs:68`), which is the right model.

## 4. Medium: language servers run project code with no trust prompt

**Where.** `crates/dotdir/src/app.rs:6923` (`enable_language_server`) starts the matching installed VS Code extension's server when a local file is opened for editing, with `current_dir(root)` (`lsp.rs:1419-1421`). The host hard-codes `workspace.isTrusted: true` (`crates/dotdir/src/vscode_language.mjs:315`).

**Impact.** If, say, rust-analyzer is installed, editing any `.rs` file in a freshly cloned or downloaded repo runs that repo's `build.rs` and proc-macros. Other extensions also read project-local config that can name executables. That is code execution from just opening a file, which VS Code blocks with Restricted Mode.

**Fix.** Add a per-folder trust decision, kept in the profile. Until a folder is trusted, set `isTrusted: false`, don't start language servers (or start them with build scripts and proc-macros off), and show a banner offering to trust the folder.

## 5. Medium: "Smart" symlink copy pulls in data from outside

**Where.** `crates/dotdir-core/src/copy.rs:754-756`. With the default `SymlinkMode::Smart`, a symlink whose target lies outside the selection is dereferenced and its target copied.

**Impact.** Copying a folder from an untrusted source (a cloned repo, a shared drive) that contains `notes -> ~/.ssh` or `-> ~/Library/Keychains` puts copies of those secrets into the destination, which might be a USB stick, a synced folder or a shared mount. Remote uploads are not affected: they reject symlinks (`remote_transfer.rs:58-63`).

**Fix.** Default to copying links as links, or ask ("This folder contains N links pointing outside it") before dereferencing. Never dereference into the user's home config, key or credential directories without confirmation.

## 6. Low: cleartext credentials over FTP / HTTP

`extensions/embedded/remote/src/lib.rs:113-115` accepts `ftp://` and `http://` endpoints, and the password is then sent in clear (FTP `USER/PASS`, WebDAV Basic auth in `webdav.rs:51`). I found no warning in `remote_connections.rs`. **Fix:** default to `ftps`/`https`, and show a confirmation when the user saves a password for a cleartext endpoint.

## 7. Low: dependencies (RustSec, today)

| Crate | Version | Advisory | Pulled in by | Action |
| --- | --- | --- | --- | --- |
| h2 | 0.4.13 | RUSTSEC-2026-0258: unbounded empty DATA frames (DoS) | hyper / reqwest (WebDAV, S3) | `cargo update -p h2` to ≥ 0.4.16 |
| curve25519-dalek | 5.0.0-rc.1 | RUSTSEC-2026-0620: scalar-mult bug in AVX-512 backend | sspi / picky (SMB auth) | update to ≥ 5.1.0 when `smb`/`sspi` allow it |
| rsa | 0.10.0-rc.18 | RUSTSEC-2023-0071: Marvin timing side channel | sspi / picky (SMB) | update to 0.10.0 final; low practical risk for a client |
| chrono, instant, paste, pin-utils, rustls-pemfile, rustybuzz, ttf-parser, zbus\_names, zvariant(\_derive) | — | unmaintained notices | various | track; no known exploit |

Add `cargo audit` (or `cargo deny check advisories`) to the `test-packages` workflow so new advisories fail CI.

## 8. Low: distribution integrity

- macOS bundles are ad-hoc signed (`xtask/src/main.rs:65-66`, `--sign -`) and not notarised. The Windows installer is not Authenticode-signed. Users can't verify releases, and are trained to click through warnings.
- Open VSX installs check the SHA-256 published by the same server (`open_vsx.rs:379-390`). That catches corruption, not a compromised registry or account. Consider checking Open VSX signatures (`.sigzip`) when one is available.
- Installed VS Code extensions run as normal Node processes with the user's full rights (`vscode.rs:1207-1225`, `filesystems.rs:851-866`). That matches VS Code, but the install dialog should say so clearly.
- GitHub Actions are pinned to commit SHAs and run with `contents: read` except the release job. That part is good.

## 9. Checked and looks sound

- **Archive extraction**: symlink entries are rejected, `..` and absolute components are refused, existing symlinked directories in the destination are rejected (`archive.rs:1166-1180`, with a test), files are created with no-clobber persist, sizes are enforced, and it refuses to overwrite the source archive.
- **VSIX unpack** (`open_vsx.rs:539-590`): `enclosed_name`, a component allow-list, regular-file-only modes, `create_new`, and size caps. Asset URLs are restricted to the Open VSX origin with HTTPS.
- **Delete** uses `symlink_metadata`, so it doesn't follow links out of the tree. **Rename** uses `renameat2(RENAME_NOREPLACE)`, `renamex_np(RENAME_EXCL)` or `MoveFileExW` without replace, so there is no check-then-rename race.
- **Provider paths** (`filesystems.rs:66-110`) reject `.`, `..`, separators, controls and URL delimiters after percent-decoding.
- **Command / shell injection**: subprocesses use `Command` with argument arrays, never a shell string. The command line sends text you type yourself to your own shell. Terminal paste strips ESC and uses bracketed paste. OSC 52 clipboard requests from terminal output are ignored.
- **Links in hovers, notifications and READMEs** allow only `http(s)`, `mailto`, or local `file:` opened in the editor. `command:` URIs are blocked, with tests.
- **Credentials** live in the OS keychain (`keyring`) and are held in `Zeroizing` buffers. Archive passwords are sealed per archive.
- **Deserialization**: only `serde_json`/JSONC/plist/XML into typed structs, with size caps on network replies. QuickJS bytecode is generated locally, and package-supplied bytecode is never loaded.

## Suggested order

1. Name sanitising plus an executable check on Enter (finding 1). This is small, central and the highest value.
2. Preserve quarantine and Mark-of-the-Web (finding 2).
3. Carry `OsString` paths end to end (finding 3).
4. Folder trust for language servers (finding 4).
5. Change the symlink default, add the cleartext warning, run `cargo update -p h2`, and add `cargo audit` to CI.
