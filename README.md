# .dir

**A two-panel file manager for people who write code.**

Keep the project on the left. Open a file on the right. Jump to a definition,
stage a change, or drop into a shell without losing your place.

DotDir runs natively on macOS, Windows, and Linux. Built with Rust and GPUI.

**[Download .dir](https://github.com/dotdirfm/dotdir2/releases/latest)** · [Keyboard shortcuts](docs/guide.md#keyboard) · [Build from source](docs/guide.md#run)

![DotDir browsing its own Rust source, with the file list and editor side by side](docs/screenshots/dotdir.png)

*Shown with [Material Icon Theme by Philipp Kief](https://github.com/material-extensions/vscode-material-icon-theme).*

## Two panels. You decide what goes in them.

**Browse and edit.** Walk through a folder with a live preview beside it.
Open text, images, or binary files. Start typing in an editor preview and
the tab stays open.

**Follow the code.** Find every reference to a symbol in the opposite panel
and jump through the results. Rename across files, inspect diagnostics,
and apply quick fixes. TypeScript support comes bundled.

**Collect files from anywhere.** Send search results or individual files to
a Temporary Panel. Edit the originals in place, save the collection for
tomorrow, or copy the whole set to another folder.

**Work across machines.** Put a local folder beside an S3 bucket, FTP server,
WebDAV location, or SMB share. Use the same copy and move commands on both sides.

**Ship from here.** Review Git changes, stage individual hunks, and commit.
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
| **F12** | Toggle the terminal |

Prefer the mouse? Drag files between panels and customize the toolbar.
Hold **Alt** or **Option** to reveal shortcuts.

## Make it yours

Browse Open VSX for themes, file icons, and language tools. DotDir supports
a growing subset of the VS Code extension API. See the
[compatibility guide](docs/vscode-api-audit.md) for details.

[User guide](docs/guide.md) · [Architecture](docs/architecture.md) · [Report an issue](https://github.com/dotdirfm/dotdir2/issues/new)
