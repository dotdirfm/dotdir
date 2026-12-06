# Release executable size

Measured on 24 November 2026 with Rust 1.100.0, macOS ARM64, and the same
application features and language parsers in every build. This comparison
predates the native image/video port. Sizes below are
the executable produced by Cargo, before the bundle script signs its copy.

| Build | Bytes | MiB |
| --- | ---: | ---: |
| Previous release: opt-level 3, thin LTO, unwinding, unstripped | 30,401,264 | 28.99 |
| Previous release with local symbols stripped using `strip -x` | 25,709,456 | 24.52 |
| Full LTO, abort on panic, stripped, opt-level `s` | 17,004,064 | 16.22 |
| Full LTO, abort on panic, stripped, opt-level `z` **(selected)** | 14,027,424 | 13.38 |

The selected build is 53.9% smaller than the previous release. The release
profile in the workspace `Cargo.toml` applies size optimization, full LTO,
one codegen unit, no debug information, symbol stripping, and abort-on-panic.
The native UI, editors and syntax parsers, image decoders, PTY terminal,
QuickJS extension host, and external icon-theme support remain enabled.

Build with `cargo build --release` or package it with `cargo dist`. To repeat
the other optimizer comparison, run:

```sh
CARGO_PROFILE_RELEASE_OPT_LEVEL=s cargo build -p dotdir --release
```

Run the ordinary release build again afterwards to restore the selected `z`
configuration. Full LTO increases build time, and size optimization can trade
peak throughput for smaller code; these measurements are not a performance
benchmark. No executable compression was used and no dependency forks were
introduced for this reduction.

Release Rust panics terminate the process rather than unwinding. Ordinary
application errors and JavaScript exceptions still use their existing error
handling. Development and test profiles keep unwinding.

Validation: all 46 workspace tests pass. The selected release was launched
and checked for directory navigation, Material icons, Rust source editing,
typing and scrolling, undo back to clean state, Unicode save verified on disk,
QuickJS panel rendering and refresh interaction, PTY shell output, binary hex
viewing, and PNG image viewing. The ad-hoc macOS signature verifies.

After adding the native image/video port, the same `z` profile produces
14,094,288 bytes (13.44 MiB) before bundle signing, or 14,030,480 bytes
(13.38 MiB) in the signed app. The port adds 66,864 bytes (65.3 KiB) to the
Cargo executable. Playback uses system AVKit/CoreMedia frameworks, with no
bundled codec library. All 49 current workspace tests pass; native media
interaction checks are recorded in `validation.md`.

## Bundled TypeScript

These measurements describe the earlier desktop bundle. TypeScript is now
installed separately from the DotDir Marketplace.

The initial server and standard declarations added 2.62–4.23 MiB to the
distributed packages. These are the downloaded installer files inside the
Actions artifacts from [the parent commit](https://github.com/dotdirfm/dotdir/actions/runs/47050347480)
and [the first tsrs commit](https://github.com/dotdirfm/dotdir/actions/runs/47064584479).
This isolates the initial dependency change from subsequent editor work.

| Package | Before (bytes) | With tsrs (bytes) | Increase |
| --- | ---: | ---: | ---: |
| macOS ARM64 DMG | 12,976,640 | 17,064,448 | 3.90 MiB (31.5%) |
| Windows x64 installer | 12,192,690 | 14,937,849 | 2.62 MiB (22.5%) |
| Linux x64 AppImage | 18,676,216 | 23,112,184 | 4.23 MiB (23.8%) |

The [desktop package check](https://github.com/dotdirfm/dotdir/actions/runs/47097195229)
launches each staged executable with an empty PATH and checks hover, cross-file
definition, diagnostics on unsaved text and clean shutdown. This exercises
the server independently of the graphical editor.

### Server measurements

Measured on an 8 GiB Apple M1 running macOS 27.2.1 with DotDir's release
build at 9f4cfa0 and Microsoft's TypeScript 7.0.2. Both binaries are ARM64.
Each process serves the same generated strict project with a barrel module
and either 100 or 1,000 imported modules.

| Modules | Server | Cold diagnostics (ms) | Warm diagnostics (ms) | Completion (ms) | Idle RSS (MiB) |
| ---: | --- | ---: | ---: | ---: | ---: |
| 100 | DotDir (tsrs) | 72.81 | 0.95 | 0.64 | 46.22 |
| 100 | Microsoft | 59.82 | 0.61 | 0.46 | 63.69 |
| 1,000 | DotDir (tsrs) | 87.47 | 1.73 | 0.77 | 58.80 |
| 1,000 | Microsoft | 76.48 | 1.35 | 1.63 | 102.42 |

Microsoft returned diagnostics sooner in both projects. DotDir used less
resident memory in both and returned completions sooner in the larger one.

Cold measures process launch through the first expected type error. The OS
file cache stays warm between runs. Warm measures an unsaved edit through
the next diagnostic response. Completion measures a member request on
that revision. RSS is the server process alone after two idle seconds and
can fluctuate under memory pressure. The editor, Node extension host and
rendering are excluded. These small synthetic modules do not predict
performance on a dependency-heavy application.

The script alternates launch order over five fresh processes per provider.
It reports medians, taking the median of ten edits and completions within
each process first. Run from the repository root on macOS or Linux.

```sh
python3 scripts/benchmark-native-typescript.py /path/to/dotdir /path/to/tsc
python3 scripts/test-native-typescript.py /path/to/dotdir
python3 scripts/test-native-typescript-remote.py /path/to/dotdir
```

The native provider works without Node and can read virtual projects.
The Microsoft extension remains useful for extension-specific commands
and SDK selection. Cross-file workspace edits require local files.
Remote discovery follows imports and open branches, so references in
unopened branches can be missing. Use Refresh after external remote edits.
