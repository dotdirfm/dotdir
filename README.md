# .dir

**A two-panel file manager for people who write code.**

Keep the project on the left. Open a file on the right. Jump to a definition,
stage a change, or drop into a shell without losing your place.

DotDir runs natively on macOS, Windows, and Linux. Built with Rust and GPUI.

**[Download .dir](https://github.com/dotdirfm/dotdir/releases/latest)** · [Manual](https://dotdir.dev/docs/) · [Feature guides](https://dotdir.dev/features/) · [Keyboard shortcuts](https://dotdir.dev/docs/#keyboard) · [Build from source](#build-from-source)

![DotDir browsing its own Rust source, with the file list and editor side by side](docs/screenshots/dotdir.png)

*Shown with [Material Icon Theme by Philipp Kief](https://github.com/material-extensions/vscode-material-icon-theme).*

## Two panels. You decide what goes in them.

**Browse and edit.** Walk through a folder with a live preview beside it.
Open text, images, or binary files. Start typing in an editor preview and
the tab stays open.

**Follow the code.** Find every reference to a symbol in the opposite panel
and jump through the results. Rename across files, inspect diagnostics,
and apply quick fixes. Install **TypeScript and JavaScript for .dir** from the
.dir marketplace in F11 for native language support.

**Collect files from anywhere.** Send search results or individual files to
a Temporary Panel. Edit the originals in place, save the collection for
tomorrow, or copy the whole set to another folder.

**Work across machines.** Install **Remote Connections** in F11 and put a
local folder beside an S3 bucket, FTP server,
WebDAV location, or SMB share. Use the same copy and move commands on both sides.

**Ship from here.** Install Git from the .dir marketplace in F11 to review changes, stage individual hunks, and commit.
Open the integrated terminal for everything else.

## Already know the keys?

| Key | Action |
| --- | --- |
| **F1** | Find a command or discover its shortcut |
| **Tab** | Switch file panels |
| **F3** / **F4** | View / edit |
| **Alt+F3** / **Alt+F4** (Option on Mac) | Preview / edit in the opposite panel |
| **F5** / **F6** | Copy / move |
| **F11** | Explore extensions |
| **F12** | Switch focus between the active panel and terminal |
| **Ctrl+F12** (Cmd+F12 on Mac) | Show or hide output from the terminal or command line |

Prefer the mouse? Drag files between panels and customize the toolbar.
Hold **Alt** or **Option** to reveal shortcuts.

## Make it yours

Browse Open VSX for themes, file icons, and language tools. DotDir supports
a growing subset of the VS Code extension API. See the
[compatibility guide](docs/vscode-api-audit.md) for details.

## Build from source

Want to run the code you reviewed? Install Git and [Rust via rustup](https://rustup.rs/),
then clone the repository. To build a particular release, check out its tag before building.

```sh
git clone https://github.com/dotdirfm/dotdir.git
cd dotdir
```

Run the commands below from the repository root. `cargo dist` is a
[project alias](.cargo/config.toml) that builds the app with the
[pinned Rust toolchain](rust-toolchain.toml) and [locked dependencies](Cargo.lock).
Use `cargo dist debug` for faster local builds.

### macOS

Install the full Xcode app, open it once to finish setup, and make sure
`xcode-select -p` points into Xcode. Install the Metal Toolchain in Xcode’s
Components settings if your version ships it separately.

```sh
cargo dist
open "dist/macos/DotDir.app"
```

### Windows

Install Visual Studio Build Tools with **Desktop development with C++**,
including MSVC, the Windows SDK, and CMake tools. Use the MSVC Rust toolchain.
In Developer PowerShell, run

```powershell
cargo dist
.\dist\windows\dotdir.exe
```

### Linux

On Ubuntu 24.04, install the native dependencies below. On other distributions,
use the equivalent development packages.

```sh
sudo apt update
sudo apt install build-essential clang cmake pkg-config \
  libfontconfig-dev libwayland-dev libx11-xcb-dev libxkbcommon-x11-dev \
  libwebkit2gtk-4.1-dev libssl-dev libzstd-dev libvulkan1 desktop-file-utils
cargo dist
./dist/linux/dotdir
```

Keep the files in the output directory together. If you want to package a
DMG, Windows installer, or AppImage, the [release build workflow](.github/workflows/build-packages.yml)
contains the exact packaging steps. Each package includes [third-party notices and source information](packaging/notices/README.md).

[User guide](docs/guide.md) · [Architecture](docs/architecture.md) · [Report an issue](https://github.com/dotdirfm/dotdir/issues/new)
