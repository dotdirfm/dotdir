# Third-party notices

`cargo dist` collects the manifests Cargo actually compiled for DotDir. This
includes some build tools. The packager reads license and notice files from
those sources, adds the Codicons and TypeScript notices, and groups identical
texts. It copies the Rust standard library's copyright document from the
active toolchain. Packaging needs no separate license service or network lookup.

Find `THIRD-PARTY-NOTICES.txt` and `RUST-STD-NOTICES.html` in these locations.

| Package | Location |
| --- | --- |
| macOS | Show Package Contents → Contents → Resources |
| Windows | Beside dotdir.exe in the installation directory |
| Linux | Inside the AppImage under usr/share/doc/dotdir |
| Unpackaged Windows or Linux build | Beside the executable in dist |

## Why DotDir keeps option-ext

The normal dependency trees for macOS, Windows and Linux include
`option-ext 0.2.0` through `dirs-sys`. Several dependencies use different
versions of the directory libraries. Removing DotDir's direct use of `dirs`
would leave transitive copies in the graph. Run `cargo tree -p dotdir -i option-ext`
to see the paths for your platform.

The [Mozilla Public License 2.0](https://www.mozilla.org/en-US/MPL/2.0/)
applies at file level. DotDir uses the crate unchanged. The notices include
its license, both Rust source files, manifests, README and a versioned source
archive link. If we patch it, distribute the actual modified sources under
the MPL and update that link. See [Mozilla's FAQ](https://www.mozilla.org/en-US/MPL/2.0/FAQ/).

## Maintaining the inventory

Each line of `index.txt` gives a crate name, exact version, supplemental file
and provenance URL. These files cover crates whose published archives omit
terms or refer to a shared upstream license. Prefer the revision recorded
in the crate's .cargo_vcs_info.json. Review the text when upgrading.

* Apache-2.0.txt comes from alacritty_terminal 0.25.1. MPL-2.0.txt comes
  from option-ext 0.2.0.
* Some older Objective-C bindings share Steven Sheldon's MIT terms.
  The newer objc2 entries also carry upstream SDK notes.
* SeaHash provides an MIT declaration and author metadata. Its supplemental
  notice uses the standard MIT terms with those author credits.
* cx448 declares BSD-3-Clause and includes curve25519-dalek code. Its
  supplemental notice combines source credits with the BSD terms from
  curve25519-dalek 4.1.3. Review these reconstructed notices if upstream
  publishes more specific attribution.

After dependency changes, check the three target inventories locally.

```sh
cargo fetch --locked
cargo test --locked -p xtask -- --include-ignored
```

A missing license stops packaging. File discovery cannot validate every
license expression or identify every embedded asset. Review new native
libraries, fonts, generated code and files added by installer tools separately.
Extensions and runtimes installed after distribution carry their own terms.
