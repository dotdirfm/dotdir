# DotDir guide

Start with [keyboard shortcuts](#keyboard), or try a walkthrough for [S3](features/s3.md), [Git](features/git.md), [VS Code extensions](features/vscode-extensions.md) or [temporary panels](features/temporary-panels.md).

Managing a fleet? See the [enterprise policy deployment preview](features/enterprise.md).

## Toolbar

The top bar follows the focused panel or terminal. Hover for the current shortcut
or hold Alt (Option on macOS) to reveal shortcuts. Arrows beside actions open
related commands. A right chevron appears when more actions are available than fit on the toolbar.

Right-click the toolbar or press F1 and choose **Customize Toolbar**. Click to add or
remove commands, including extension commands, and drag to reorder them.
Edit **Everywhere** for shared actions and the position of the panel group.
Use the current panel category for its own actions. Separators and flexible
space can be repeated.

Right-click the toolbar to choose **Labels below icons**, labels beside
icons, icons only, text only, or hide the toolbar. The View and Sort menus before Search
control the active panel layout and file order.
Function keys still work with the toolbar hidden.

## Floating panels

**F9** opens Settings and **F11** opens Extensions. Drag the title bar to
move the panel or drag an edge or corner to resize it. Double-click the
title bar to fill the workspace or restore the previous size.

Use the left or right dock button to keep the page open as a tab alongside
your files. Your search and selection stay in place. While docked, the
shortcut returns to that tab. To float it again, right-click its tab and
choose **Open as Floating Panel**.

## Application updates

If you use 0.7.0 or earlier, install the first updater-enabled release from
[dotdir.dev](https://dotdir.dev/) manually. Official builds with the updater
check for stable releases shortly after startup and every six hours while
a window is active. All windows share one download.

Save your work in every window, then click the green update arrow in the title bar or use
**F1 → DotDir: Restart to Update**. DotDir waits for your explicit restart.
You can also use F1 to check, download or read release notes.

In **F9 → User → Application Updates**, choose periodic checks, startup only,
manual checks or disabled. You can change the interval and silence update
notifications. Project settings cannot change this policy. Local builds
offer manual downloads.

DotDir verifies the signed release manifest and package checksum before
installation. On macOS, move the app out of the disk image first. On Linux,
run a writable AppImage. Windows uses the existing per-user installer.
If installation fails, see `desktop-updates/install.log` in your DotDir
configuration directory. On macOS and Linux the log records the previous
copy retained beside your installation.

## Restore unsaved changes

**Available after 2.0.1.** Quit DotDir with an edited local text file open.
On the next launch the tab returns in the same pane, marked as modified,
with its cursor and scroll position restored. Untitled text tabs work too.
The original file stays untouched until you save. If it changed or disappeared
while DotDir was closed, review the warning before overwriting it or use **Save As**.

In **F9 → User**, search for **Hot Exit** (`files.hotExit`).

| Setting | When DotDir keeps drafts |
| --- | --- |
| `onExit` (default) | Quit, restart to update, or close the last window |
| `onExitAndWindowClose` | Also keep drafts from individual windows and reopen those windows at the next launch |
| `off` | Disable draft backups and prompt before discarding edits |

Closing an edited tab still asks what to do. Save remote files, archive members,
hex edits and custom editors before restarting. Undo history starts fresh.

DotDir checkpoints edits about once a second and flushes pending drafts before
a normal restart. A crash can lose the latest keystrokes. If a backup fails,
DotDir keeps the window open so you can save manually.

Drafts contain the full text in the profile's `state.sqlite3`. DotDir does
not encrypt this database. Saving or discarding removes the active draft,
but database journals and backups may retain copies.

## Interface font

Open **F9 → DotDir → Interface Font**. Choose **Monospace** or search for
an installed font. Use the arrow keys to preview, Enter to keep the choice
across windows, or Escape to cancel. Choose **System Default** to reset.
Code and terminal text keep their own fonts.

## File and folder menus

Right-click a file or folder to open it, copy its path, copy or move it,
rename it, create a folder, or move items to Trash. Files also offer **View**
and **Edit**. Right-clicking a marked item keeps the marked group for bulk
operations. Right-clicking an unmarked item targets just that item.

Extensions can add commands for local files and folders through
`contributes.menus["explorer/context"]`. Use `when` conditions such as
`explorerResourceIsFolder` or `resourceExtname == .ts`, and `group` for
ordering. Commands receive the clicked URI followed by the selected URIs.

## Virtual panels

Brief, Large Icons and Details use the same grid and scrolling as ordinary
folders. Brief fills columns from top to bottom. Large Icons fills rows from
left to right. In Details, each provider chooses its own fields.

Use **Columns** to choose visible fields, drag a header divider to resize,
and click a heading to sort. DotDir remembers these choices per provider.

**Filter** (Cmd+F or Ctrl+F) searches all columns, including hidden ones.
Enter and Shift+Enter cycle through matches. Escape restores the full list.
Hidden marks survive filtering and stay out of file operations.

## Temporary Panel

Temporary Panel ships with DotDir and works offline without installation.

Use **F1 → Send to Temporary Panel** to collect files in the opposite panel.
Search and reference results also offer **Send to Temporary Panel**, which
collects each matching file once and respects the path filter.
**New Temporary Panel** creates an independent collection. Open collections
are saved with the window. F5 or dropping onto a collection adds references.
F3 views the original and F4 edits it in place. Delete and F8 only remove
references. With a real folder opposite the collection, F5 copies the originals
and F6 moves them. Transfer local, remote and archive groups separately.

Choose **Save As…** to name a collection. DotDir saves subsequent reference
changes automatically. Use **F1 → Open Saved Collection** to reopen it after
closing its tab. Saving under another name creates an independent list.
**Forget…** removes the saved list and leaves open copies as temporary panels.
Original files stay in place.

## Processes

Install and enable **Processes** from the .dir marketplace in F11. Open **Processes** from F1 or the panel location menu. Click a column
heading to sort. CPU and resident memory refresh about once a second while
the panel is visible. CPU can exceed 100% for a multithreaded process.

Switch between **Details**, **Brief** and **Large icons** in the toolbar.
In Details, choose **Tree** to group children under parents and sort siblings
together. Filtering promotes matches whose parents are hidden. **Columns**
also offers parent PID, uptime, virtual memory and cumulative disk reads and
writes. These counters depend on operating system support and permissions.

Type a name prefix to find a process. F3 opens a read-only snapshot and Enter
reveals its executable when available. Delete asks for confirmation before
requesting termination. Shift+Delete requests force termination. On Windows
both use force termination. The extension checks the PID and start time again before
sending the signal and does not elevate privileges.

## Run

```sh
cargo build --release
cargo run --release -p dotdir -- /path/to/start
```

Omit the path to restore the previous directory tabs. The project pins Rust
1.100.0 and GPUI Kit 0.11.0. Rustup installs the project toolchain automatically.
On macOS, install full Xcode and its command-line tools for GPUI/Metal builds.

Build a runnable package on the platform where you plan to run it:

```sh
cargo dist        # optimized release
cargo dist debug  # faster build for development
```

Linux includes a standalone webview window for displays that cannot embed one.
On macOS and Windows, only the standalone integration tests need this helper.
For those tests, build with `cargo build -p dotdir --features standalone-webview`
and point `DOTDIR_TEST_WEBVIEW_EXE` at the resulting executable.
For the ignored Rust custom-editor tests, also set `DOTDIR_TEST_VSIX` to the
signed VS Code Compatibility adapter package for your platform and
`DOTDIR_TEST_PUBLIC_DER` to the matching Ed25519 public key in DER format.
The same adapter variables are required for the cancelled untitled save test.

Install the native TypeScript extension from **F11 → Filter → .dir**. To build the
standalone server for extension packaging, run `cargo dist extension typescript`.

Debug packages use GPUI Fast. For the same backend with Cargo, run
`cargo run -p dotdir --features fast-ui`. Set `DOTDIR_UI_BACKEND=pre` when
building a debug package to compare with the release backend. Fast uses native
webview composition on macOS and composited X11 desktops. Set
`DOTDIR_WEBVIEW_COMPOSITION=0` at launch to use the dialog snapshot fallback.

To pull the current branch from its upstream and build in one step, run the
script for your platform. Both scripts require a fast-forward pull and build
in debug mode by default. Pass `release` for an optimized build.

**Windows PowerShell**

```powershell
.\scripts\pull-and-build.ps1
.\scripts\pull-and-build.ps1 release
```

**macOS or Linux**

```sh
sh scripts/pull-and-build.sh
sh scripts/pull-and-build.sh release
```

Extension webviews open in panel tabs on macOS, Windows and Linux/X11. Native Wayland sessions use a separate window. Windows requires the WebView2 runtime. Linux requires WebKitGTK 4.1, including its web process runtime. On Ubuntu install `libwebkit2gtk-4.1-0` to run DotDir or `libwebkit2gtk-4.1-dev` to build it.

| Platform | Run this artifact |
| --- | --- |
| macOS | `dist/macos/DotDir.app` |
| Windows | `dist/windows/dotdir.exe` |
| Linux | `dist/linux/dotdir` |

Each build replaces that platform's package. The built-in extensions are part
of the executable. The macOS bundle is signed ad hoc for local use. Linux and
Windows builds need the platform prerequisites described by
[GPUI](https://github.com/zed-industries/zed/tree/main/crates/gpui).

Release builds optimize for executable size, use full link-time optimization,
and strip symbols. They take longer to compile. A Rust panic terminates the
process; ordinary application errors and JavaScript exceptions remain handled.
Development and test builds retain panic unwinding.
See the [release size measurements](release-size.md) for the build comparison.

### Test packages

**Test packages** runs only when started manually from the Actions tab.
Download the artifacts from the run summary. Version tags still trigger
the release workflow automatically.

| Platform | Download | Install |
| --- | --- | --- |
| macOS Apple Silicon | `DotDir-macOS-arm64.dmg` | Open the disk image and drag DotDir to Applications. |
| Windows x64 | `DotDir-Windows-x64-Setup.exe` | Run the per-user installer. |
| Linux x64 | `DotDir-Linux-x86_64.AppImage` | Make the AppImage executable with `chmod +x` and run it. |

The DMG contains an ad-hoc signed app, and the Windows installer is unsigned.
The Linux job builds on Ubuntu 24.04.

### GitHub Releases

Push a version tag in the form `vMAJOR.MINOR.PATCH` (for example, `v0.1.0`)
on the commit you want to release. The **Release desktop packages** workflow
builds and verifies the three packages above, then publishes them together on
GitHub Releases with generated release notes. The release uses the same
package and signing settings as the test builds. You can also choose a new
version tag when publishing a release in GitHub's web UI. The workflow then
attaches the packages to that release and preserves its title and notes.

## Source control gutter

In **F9 → Text Editor → Change Indicators**, choose both indicators,
the gutter only, the scrollbar only, or Off. Choose **Scrollbar only** to
hide the left markers while keeping the overview. The text stays aligned
when marks change. The corresponding setting is `scm.diffDecorations`
(`all`, `gutter`, `overview`, or `none`).

The text editor and viewer mark added and modified lines with thin bars and
deleted lines with a short tick. Matching marks on the scrollbar show changes
throughout the file, alongside diagnostics. Themes can override the default green, blue
and red colors. Markers include unsaved edits and skip files larger than 4 MiB.

Git compares against HEAD, including staged changes. In trusted working copies,
enabled DotDir Source Control providers such as Subversion can supply unified
diffs. DotDir checks these providers periodically and compares edits locally.

## Git source control

Install and enable **Git** in the .dir marketplace (F11). The Git extension shows the active local branch, change count and
ahead/behind counts even in Restricted Mode. Reading status does not grant
workspace trust or run repository hooks. It uses libgit2 and works without
Node.js or a Git executable. File panels mark untracked (U), added (A), modified
(M), deleted (D), renamed (R) and conflicted (!) entries. Folders summarize
their descendants, with a dot for mixed changes. Status refreshes periodically
and compares against the last fetched upstream refs. Turn off **Git Status** in **F9 → Git** to hide these indicators.

Automatic fetching is off by default. DotDir offers to enable it when a trusted
repository with a remote is visible and no explicit choice is configured.
**No** or dismissal remembers your decision. **Ask Me Later** defers the
prompt until another session.

Use **F1 → Git: Configure Auto Fetch**, click **Auto Fetch** in Source Control,
or go to **F9 → Git**. Choose **Default remote** or **All remotes** for
`git.autofetch`. Set `git.autofetchPeriod` in seconds (default 180).
Repository settings can override these preferences. DotDir only starts background
fetches for visible, trusted repositories while the window is focused and Git
is idle. It skips metered connections and submodule recursion. Authentication
failures pause retries for that repository until a successful manual remote
operation, toggling auto-fetch, or restarting DotDir.

Click the branch indicator or run **Source Control: Open** from F1.
The panel groups staged, unstaged, conflicted and untracked files. Stage or
unstage files, or use **Hunks…** for individual changes in modified text files.
Staging reads the saved file on disk. Discard asks for confirmation and restores
the index version or sends an untracked file to Trash. Save or close dirty
editors before discarding. Commits require a trusted workspace and system Git
so hooks and signing use your Git configuration.

Click a changed filename to open a read-only diff in the opposite panel.
Staged files compare HEAD with the index. Other changes compare the index with
the saved working file. These comparisons refresh automatically. Use **Open**
to edit a file, or double-click a diff tab to keep it open.

**History…** compares HEAD with its first parent. Enter commit IDs, branches
or tags in **From** and **To** and select **Compare**. An empty **From** uses
the first parent, or an empty tree for the initial commit. Use **Previous** and
**Next** to move between changes and **Refresh** to resolve revisions again.

Open **Repository…** in Source Control to create or switch branches, track
remote branches, fetch, pull, push and manage stashes. Pull only fast-forwards.
Push shows the destination for confirmation and sets the upstream on first
publish. **Stash** saves tracked changes. **Stash with untracked** also includes
new files. Apply keeps the stash, Pop removes it on success, and Drop asks for
confirmation.

These operations run system Git in trusted workspaces and can use configured
credential helpers. Terminal password prompts are disabled. Save or close
unsaved editors in the current window before changing the working tree.

If an enabled extension supplies repository
controls, DotDir keeps its clickable status items alongside native file badges.
The Git marketplace extension works without Node.js. When a JavaScript extension
requests `vscode.git` or `vscode.git-base`, each host prefers the enabled package
loaded in that host and otherwise supplies a built-in version 1 compatibility API.
The fallback needs an enabled provider such as **Git** to access repositories.
Turning off `dotdir.git.enabled` also disables these fallbacks.

The bridge discovers the current local repository, supports opening nested
repositories explicitly, and reports branch, ref, remote and file changes. It
refreshes after operations and polls every 2.5 seconds while the API is active.
It supports repository lookup, Git API query commands, Git Base remote pickers
and provider actions. Staging, unstaging, staged commits and local branch checkout
require a trusted workspace containing the repository root. Commit and checkout
use system Git and can run hooks. Extensions needing other Git methods should
use the Microsoft packages. Commit messages, interactive rebase plans and ignore
files get syntax highlighting from TextMate Languages.

## Extension editors and views

Extensions that depend on other enabled extensions share their JavaScript APIs
in the command host, including dependencies that also contribute languages.
Sidebar webviews open as reusable tabs. Extension walkthroughs offer their
declared, argument-free command links in a picker. This supports GitStudio's
getting-started and commit graph commands with the Git extension APIs.
Some optional VS Code registrations allow activation without a corresponding
DotDir UI, including CodeLens, timelines, file badges and inline review threads.


For local files, **F1 → Open With** lists available custom editors. F4 uses default associations from enabled command extensions. Override a pattern in `workbench.editorAssociations`, for example `{"*.draw": "publisher.drawing"}`, or use `"default"` for the built-in editor. Editors registered by a language extension need its project session to be active.

**New View** shares the same document when the provider allows it. Text editors use a pinned text tab for ordinary editing and undo. Custom documents use provider actions for save, undo, redo and revert. **Save a Copy** leaves the original open. Recovery across host restarts requires provider backup support. Save before changing workspace trust or disabling an extension, as either can stop its host.

## Keyboard

F1 displays shortcuts as individual keycaps for the current platform and focus,
including custom bindings. On Windows and Linux, common application shortcuts
use Ctrl (for example, Ctrl+Shift+C for Copy Path and Ctrl+N for New Window).
Alt+D opens Go to Folder on those platforms. Ctrl+L focuses the command line.

| Key | Action |
| --- | --- |
| Tab | Switch panes from a file list, viewer or saved text document. Indent in a modified document |
| Arrows / Home / End / Page Up / Page Down | Navigate entries and columns |
| Enter / Backspace | Open entry / parent directory |
| Shift+Enter | Open a folder in a new tab. On `..`, show the current folder in the system file manager. Open local files with their default app and launch valid macOS `.app` bundles. |
| ⌘Shift+Enter (macOS) / Alt+Shift+Enter (Windows and Linux) | Open the focused folder in a new tab in the opposite panel. |
| Space / Insert / Shift+arrows / ⌘A | Mark entries |
| F1 / ⌘⇧P | Command palette |
| F2 / ⌘S | Rename entry / save editor |
| F3 / F4 | View / edit a file at full width by default |
| F3 on a folder | Calculate its recursive size. On `..`, measure the current folder. The status line shows progress. Press Escape to cancel. |
| ⌘F3 / ⌘F4 (also Option on macOS or Alt on Windows) | Live preview / edit in opposite pane |
| ⌘← / ⌘→ on macOS, Alt+← / Alt+→ on Windows and Linux | Go back or forward through folders in the current tab or follow a code navigation trail |
| ⌘Shift+Enter | Keep Preview Tab (make it permanent) |
| F5 / F6 / F7 / F8 | Copy / move / New Folder / Trash |
| ⌘⇧C | Copy the selected paths or current file path |
| F9 / F10 / F11 | Settings / close / extensions |
| F12 | Switch focus between the active panel and terminal. With output hidden, focus the command line. |
| ⌘F12 on macOS, Ctrl+F12 on Windows and Linux | Show or hide output while the terminal or command line has focus. Running a shell command shows output automatically. |
| ⌘L / ⌘T / ⌘W / Ctrl+PageDown | Go to path / new tab / close tab / next tab |
| ⌘R / ⌘. / ⌘1 | Refresh / hidden entries / toggle Brief and Details |
| Alt+F7 | Recursive filename/content search |
| ⌘Enter in search | Reveal selected result in file pane |
| Ctrl+Tab | Switch panes, including while editing |
| Ctrl+L | Focus the command line |
| ⌘O | Toggle file panes over terminal |
| Escape | Cancel dialog or close document with dirty-buffer confirmation |

With the terminal and file panels visible, drag the divider above the terminal
to resize it one text row at a time. DotDir remembers the height. Double-click
the divider to restore the default height.

Click **+** beside the terminal tabs or run **Terminal: New Terminal** in F1
to choose a shell for one tab. Search by name or executable path. The list
includes installed shells recognized by [shell integrations](shell-integrations.md)
and available extension terminal profiles. Use **Terminal: Select Default Shell**
in F1 to change the default for future tabs. **System Default** clears the
override. You can also enter a custom executable under **F9 → User → Terminal → Default Shell**.

In the same category, **Cursor Style** and **Cursor Blinking** apply to both
the command line and terminal. The default is a steady block. You can switch
to a vertical line or underline and enable blinking independently.

On a normal exit, DotDir remembers each window’s regular shell tabs, active
tab, last reported folder, scrollback (up to 10,000 history rows), integrated
command history (up to 500 entries), and unfinished command line. Each tab
starts a fresh shell. A shell picked explicitly reopens if it is still available.
Other tabs use your current default. Previous output stays
above a session divider. Commands are never replayed. Shell variables, jobs,
and extension-owned terminals do not carry over.

With the terminal open, the command line sits directly below the latest
output. Short transcripts align to the bottom. Scroll into history to hide
the prompt and see an extra row. Scroll back to the end or focus the command
line to return to your draft. While a command runs, the prompt disappears
and the program can use the full terminal height. The prompt returns when
the shell is ready.

In a file panel or the command line, **Ctrl+Enter** inserts the focused name
at the caret. **⌘F** on macOS or **Ctrl+F** elsewhere inserts its full path.
Both replace selected input and add a space when needed. Executable
names include a current-directory prefix such as `./` or `.\` in Windows
PowerShell. Paths with spaces are quoted for the shell.

In the command line, **⌘C** on macOS or **Ctrl+C** elsewhere copies selected
text. With no input or terminal output selected, it copies the entire draft.

Press **Shift+Enter** to add a line or paste a block. **Enter** runs the
whole draft in the current Bash, Zsh, Fish or PowerShell session. The input
grows to four rows and scrolls for longer commands. Up and Down move within
a block before browsing history at its edges. Multiline submission is
unavailable in cmd.exe.

Use **Up** and **Down** to browse command history. Suggestions resume when
you edit a recalled command or press **Tab**. With the command line focused,
**Esc** clears the draft and its suggestions. If the line is already empty,
**Esc** keeps its usual behavior.

Drag to select terminal output, then press **⌘C** on macOS or **Ctrl+Shift+C**
on Windows and Linux. **Ctrl+C** also copies a selection and clears it. With
nothing selected, Ctrl+C can interrupt a running command. You can also
right-click a selection and choose **Copy**. In programs that handle mouse
events, hold **Shift** while dragging and use the keyboard shortcut.
**Clear** in the terminal menu and **Clear Screen** on the toolbar erase
visible output and scrollback, including saved output. The shell keeps
running and Up-arrow command history remains available.

Each terminal tab shows its shell icon. When shell integration reports a
command finishing in an inactive tab or window, a green check indicates
success and a red error icon indicates failure. Hover for the exit code.
Viewing the tab clears the indicator.

Windows shows combined progress on the taskbar for each window. On macOS,
the Dock icon combines progress across all DotDir windows and adds an
exclamation badge for errors. Both include terminal jobs and file operations
such as Copy, Move, and Delete. Each job with a known percentage counts
equally. The bar animates when no total is available and turns yellow when
a file operation needs input. A background failure turns the bar red until
you return to the window. Cancelling a file operation clears its progress.

After two seconds of file work, DotDir asks macOS, Windows or Linux to
prevent idle sleep. This covers transfers, deletion, folder size calculation,
Find and Replace in Files, saves and writes through DotDir’s extension
filesystem service. Overlapping jobs
share the request until the last job finishes or stops. The display can still
turn off. Sleep prevention depends on operating system permissions and does
not override manual sleep or lid-close policies.

A steady dot marks a running command in its tab. Programs that report
[OSC 9;4 progress](https://learn.microsoft.com/en-us/windows/terminal/tutorials/progress-bar-sequences)
get a progress ring and a percentage in the tab tooltip. DotDir advertises
this capability with `TERM_FEATURES=P`. For older Cargo versions that do
not detect it, set [`term.progress.term-integration`](https://doc.rust-lang.org/cargo/reference/config.html#termprogressterm-integration)
to `true` in your Cargo configuration. Hover over the dot or ring
to reveal the close button. Closing a terminal or exiting its shell removes
its saved history from DotDir. An exited tab keeps its output visible until
you close it.

DotDir asks before closing a terminal or window, quitting, or restarting for an update
when it detects running or pending terminal work. Detached processes and
shells without integration can be harder to detect.

Terminal text can contain secrets. To avoid saving it in the local profile
database, turn off **F9 → User → Terminal → Restore Terminals** (`dotdir.restoreTerminals`).
Your shell may also maintain its own history.

DotDir stores settings and keybindings in its profile folder.

| Platform | Default profile |
| --- | --- |
| Windows | `%APPDATA%\DotDir` |
| macOS | `~/Library/Application Support/DotDir` |
| Linux | `$XDG_CONFIG_HOME/DotDir` or `~/.config/DotDir` |

Set `DOTDIR_CONFIG_DIR` to use a different profile. Existing profiles under
`dev.dotdir.native` stay in place. DotDir starts fresh in the new default folder.
Edit `keybindings.json` to override commands. Restart
after changing bindings. Hold Option or Alt to see toolbar shortcut badges.

Right-click a folder to open it in a new tab in either panel or in the system
file manager. Right-click `..` to show the current folder. Local files offer
**Open with Default Application**.

Use **F1 → Open with System Default** to open an ordinary folder in Finder
or Explorer. To make that the default for Shift+Enter again, add this entry
to the array in `keybindings.json`:

```json
{ "key": "shift-enter", "command": "open-system", "when": "FilePane && isFolder" }
```

`when` is an alias for DotDir’s `context` expression. File panels expose
`isFolder` (also `explorerResourceIsFolder`), `isParentEntry`, and
`isApplicationBundle`. The two tab commands are `open-folder-tab` and
`open-folder-opposite-tab`.

Open **F1 → Preferences: Keyboard Shortcut Profile…** to select DotDir Default,
VS Code, Visual Studio, JetBrains, Zed, Norton Commander, or an installed keymap.
Profiles add familiar shortcuts for supported DotDir commands. At the same
keyboard context, your `keybindings.json` overrides the active profile.

Open **F1 → Preferences: Toggle Vim Mode** to enable or disable Vim in text
editors. The editor status shows **NORMAL**, **INSERT**, or **VISUAL**. Use
`i`, `a`, `I`, or `A` to enter Insert mode, `Esc` to return to Normal, and
`v` to select characters in Visual mode. Normal mode supports `h j k l`,
`w b e`, `0 ^ $`, `gg G`, `x`, `d y c` with motions, `dd yy cc`, `p P`,
`u`, and `Ctrl+R`. F1 and profile shortcuts with modifiers remain available.

To jump by filename, focus a file panel and type the start of the name.
Pause for about a second to start a new prefix. Use **Jump To…** in the panel
menu to search the current directory and cycle through matches. The Jump To
field accepts ordinary text with Vim enabled. While a text editor has focus,
Normal-mode letters act on the document. Use **Ctrl+Tab** to move to the
other pane or click a file panel before typing a filename.

In **Settings → DotDir**, use **File Panel Wheel Sensitivity** to adjust how far
vertical scrolling moves through file entries. The default is 100%. For a wheel
that usually moves three or four entries at a time, try 25% or 50%.

### Sort and select groups

Use **View** on the toolbar to change the panel layout and **Sort** to order
by name, extension, size or modification time. **Numeric Sort** in F9 puts
`abc2.txt` before `abc11.txt`.

Press keypad **+** to select matching entries or **−** to unselect them.
You can also use **Select Group** and **Unselect Group** in F1. Only listed
entries are affected. Leave a criterion blank or set it to **any** to ignore it.

For reusable presets, edit **Sort Groups** in F9. For example, put these
keys in `.vscode/settings.json` for one workspace or under
`vscode.configuration` in user settings for all folders.

```json
{
  "dotdir.files.numericSort": true,
  "dotdir.files.sortGroups": [
    { "name": "Sources", "masks": "*.rs;*.ts", "exclude": "*.generated.ts", "kind": "file", "position": "top" },
    { "name": "Build output", "masks": "target;dist", "kind": "directory", "position": "bottom" },
    { "name": "Large logs", "masks": "*.log", "minBytes": 1048576, "position": "preset" }
  ]
}
```

Workspace lists replace user lists. The first matching sorting rule wins.
Groups keep their listed order above or below ordinary entries. Within each
group, folders come first and the toolbar sort applies. Use `preset` for
selection only. Other filters include `caseSensitive`, `maxBytes`, `hidden`,
`readOnly` and `executable`. Permission filters require available metadata.
Types include file, directory, symlink, device, fifo, socket and other.

### Find files and search their contents

For multiline regular expressions, try `one\r?\ntwo` or `(?s)start.*?end`.
The anchors `^` and `$` match line boundaries.

**Replace in Files** (Cmd+Shift+H on macOS, Ctrl+Shift+H elsewhere) opens the
same dialog with a replacement field. Leave it empty to remove matches.
Regex replacements support `$1`, `${name}`, `$$`, `\n`, `\r`, `\t` and `\\`.
Click a result to preview the change. Hover over an icon for its action.
Replace one match, confirm a file,
or confirm all listed editable matches. Path filtering, search limits and
**First match per file** narrow this set. Open editors keep unsaved changes
and undo history. Closed UTF-8 files are written directly. Refresh if the
text changed after the search. Archive, BOM and alternate-encoding disk hits
are read-only.

Press **Alt+F7** to start with file names or **Cmd+Shift+F** on macOS
(**Ctrl+Shift+F** elsewhere) to start with content. Both open the same dialog.
**Start in** shows the active scope. Choose the current folder, panel root,
parent folder, opposite panel or selected folders when available. Identical
paths appear once. Type directly into the path field for a custom location.

Hover over the information icons for syntax and history tips. The icons
inside the search field toggle case sensitivity, whole words, regular
expressions and hex bytes. Highlighted icons are active. Use the replacement
icon next to the field to show or hide **Replace with**. Its **Preserve case**
toggle follows uppercase, lowercase and initial-capital matches and leaves
mixed-case replacements as typed.

- Leave **Containing** empty to find names, optionally including folders.
  An empty mask matches everything. Try `*.rs;*.toml`, `src/**/*.ts` or
  `"sales,2026.csv"`. Double quotes protect commas and semicolons.
  Bare masks match the name. Masks with slashes match the relative path,
  including archive names. Use the quote icon to treat names literally.
- **Exclude paths** takes the same glob syntax and skips entire matching
  folders. Hidden entries, recursion and symbolic links have separate switches.
  Ignore files apply on disk. Inside archives, use explicit exclusions.
  Archive links are skipped.
- Search text literally or with a Rust regular expression. Name and
  content case sensitivity are independent. **First match per file** still
  searches every file. Text searches use open buffers, including unsaved edits.
- Automatic decoding uses a Unicode BOM or UTF-8. Choose UTF-16LE, UTF-16BE,
  Windows-1251 or Windows-1252 explicitly when needed. **Try common encodings**
  checks UTF-8 and the two Windows encodings, keeping the first matching
  interpretation. Text containing NUL is skipped.
- **Hex bytes** searches stored data, including NUL. For example, `00 FF 41`
  and `00ff41` match the same bytes. Open a hit to jump to its offset in Dump.
- Use Up and Down for field history and Shift+Delete to remove an entry.
  Recent queries and options are saved locally. Reset restores the defaults.

**Search in archives** enters supported containers even if their names do
not match the mask. For example, `*.rs` can find `release.zip → src/lib.rs`.
When you start inside an archive, that folder is already the search root.
Leave the switch off to avoid descending into further archives. With recursion
off, only direct children of each search root or entered container are searched.
Password prompts let you unlock, skip a container, skip remaining locked
containers or cancel. Searching does not write to the archive.

Results appear in a preview tab in the opposite panel. Double-click its tab
to keep it. Filter by path, use Up and Down to select a result and press Enter
to visit it. Name hits reveal the file or enter the folder. Text hits jump to
the matching line. **Refresh** repeats the query. **Stop** or Escape keeps
partial results. Open **Skipped** for the first 50 reasons.

Select **Count only** for a running total without result rows. It counts
past the usual 10,000-hit display limit. **First match per file** counts
each matching file once. Replace always shows previews.

After a search finishes or stops, use **Send all results to Temporary Panel**
in the results header. It adds each matching file or folder once, including
archive entries, even if a path filter hides it. This works in count mode too.
With a filter applied, **Send visible results** sends just the filtered set.
A stopped or capped search sends only what it found.

Text reads are limited to 64 MiB per file.
Archive search also limits individual members to 64 MiB, budgets 512 MiB
of member reads and visits up to 250,000 archive entries per search.
The normal archive nesting limit applies.

DotDir stores window layouts, editor and viewer cursors, destination history, and
VS Code extension global and workspace state in `state.sqlite3` in the profile.
Extensions can still keep their own files in `vscode-storage/`. Dragging the
divider within 8 pixels of the center snaps the panels to equal widths.

Use **F1 → Show Keystrokes** to briefly display shortcuts and navigation keys
near the bottom of the window during a presentation. **Hide Keystrokes** turns it
off. The overlay starts off each time you launch DotDir.

F1 lists commands available for the active pane. The same capability rules are
checked again when executing a command, including through custom keybindings
and the contextual toolbar. Keyboard contexts still control where shortcuts match;
opening the palette does not change the pane those commands target.
Play/Pause requires a playable video, media navigation requires a neighboring
file, file operations require a selection and no running transfer, and Save
requires an editable document that is not already saving. Read-only previews,
images and failed videos do not offer video playback. Existing API v1 extension
commands remain global; native viewer registrations are not executable commands.

In a text editor or read-only text viewer, use **F1 → Disable Line Wrap** or
**Enable Line Wrap**. The choice applies to the open document, including when
the same file is shown in both panes.

⌘F3 opens an italic preview tab in the opposite pane and keeps keyboard focus
in the source file list. Moving to another file updates that same preview,
including text, images and video. Double-click its header or run **Keep Preview
Tab** from F1 (⌘Shift+Enter) to bind it to the current file. The command also
works while the source list has focus. Once kept, navigation leaves the tab
unchanged, and ⌘F3 opens a new preview beside it. Directory selections show an
empty preview until another file is selected.
Tab moves into the preview, and Tab from a preview returns to its source tab.

**F3** opens a read-only viewer and **F4** opens an editor. Both temporarily
expand the current pane across the window and use a reusable, italic preview tab.
To keep both panes visible, turn off **Open files at full width with F3 and F4**
in **F9 → DotDir** or set `"full_width_editor": false` in
`settings.json`. **⌘F4** opens an editable preview in the opposite pane.

While editing at full width, **Go to Definition** keeps the original file open
and reuses a preview tab for other files. **Find All References** opens a
resizable results pane. Press **Esc** to put the results away and return to
full width. Press **Esc** in the viewer or editor to return to the original file list
and restore the previous split. Edited and pinned tabs stay open. **Ctrl+Tab**
switches to the opposite pane, revealing it if hidden.

Closing the last tab in a pane shows **Welcome**. Open a file, choose a
location, go to your home folder, or reopen the previous folder.

Each file panel tab keeps its own folder history. Back and Forward also work
between active columns. Previewing a child column leaves history unchanged.

Opening a file directly starts a fresh navigation history. Following a definition
centers the target vertically when space allows. Back and Forward remember
both locations, even when the definition is in the same file.
Back and Forward use a preview when reopening a file. The first edit pins the tab, even if
you later undo that edit. Returning to an already pinned file focuses its tab.

Drag a file or folder in any direction to copy it. Hold Shift when dropping to
move it. Dragging a marked entry includes all marked items. Drop directly on a
folder tab to activate it and open the transfer dialog for that directory.
Hover over an inactive tab for one second to switch to it and continue dragging.

Local files and folders can also be dragged between DotDir windows, or between
DotDir and Finder or File Explorer. Dropping into DotDir opens its transfer
dialog. Dragging out to the desktop file manager offers a copy. Archive members
and remote entries use their virtual paths inside the originating DotDir window.

Drag tab headers to reorder them or move them to the other pane. Hold
**Option** while dropping into the other pane to duplicate a tab. Two tabs for
the same file share its edits.

When viewing or editing in the opposite pane, **Escape** closes the file and
returns to the originating tab. Unsaved edits still require confirmation.
**Tab** switches panes when a text document has no unsaved changes. While
the document is modified, Tab indents. Saving or undoing back to the saved
text restores panel switching.
**Ctrl+Tab** switches panes throughout.

Open the three-dot menu on a pane, or press **Alt+F1** for the left pane and
**Alt+F2** for the right. On macOS, **⌘F1** and **⌘F2** also work.
For a removable volume or network share, select its mounted drive entry and press **Delete**. Confirm to disconnect it. DotDir never forces an unmount. Close open files and try again if the drive is busy. On Windows, ejecting a device can disconnect all its volumes.

Choose the opposite pane’s location, your home folder, a bookmark, a mounted
drive, a temporary panel, Processes, or a path you enter. Middle-click a saved location or use **Shift+Enter** to
open it in a new tab. Choose **Save Current Folder As…** or type
`cd::work` in the command line to bookmark the active folder. Edit saved
bookmarks in the `pathAliases` object in
`settings.json` with the bookmark name as the key and a path or filesystem URI
as the value.

Type `cd:` to see names and destinations. Use ↑ and ↓ to select a suggestion,
Tab to insert it, and Enter to run the completed command. An exact name wins.
A unique prefix also works. Try `cd:work/src` to browse below a bookmark.

In Copy, Move, New File, Make Folder and Enter Path, use the full name, such
as `@work/src`. Prefix a literal local name with `./` to avoid expansion.
In a shell command, accept an `@work` suggestion with Tab to insert a quoted
local path. Pressing Enter without selecting a suggestion leaves shell syntax
alone. Right Arrow at the end accepts a faint suggestion from shell history.

See [shell integrations](shell-integrations.md) for command-line extension hooks.

In **F1**, **Duplicate Tab** copies the current tab and **Jump To…** moves
the cursor to matching names in the current folder. Use
**↑** and **↓** to cycle through matches, **Enter** to open the selected match,
and **`.*`** to toggle regular expressions.

## File pane presentations

Each pane has its own **Brief / Large icons / Details / Columns** selector below
its path. Each directory tab remembers its focused file and first visible file.
Columns also remembers the root, open column trail, active column, and horizontal
scroll position. These positions are saved separately for each window.

- **Large icons** (⌘2): a grid using the selected file-icon theme. Arrows follow
  the grid; only visible tiles are rendered.
- **Details** (⌘3): a single list with Name, Size, Kind and Modified columns.
  Click a column heading to sort.
- **Columns** (⌘4): Finder-style directory browsing. Select a folder to preview
  its contents to the right. Only the first column shows `..`, and only when
  that directory has a parent. Left/Right moves between directory columns;
  each overflowing column has a persistent thin scrollbar. Horizontal trackpad
  scrolling, Shift+wheel, the horizontal scrollbar and ‹/› buttons
  move across the trail. File commands use the selected column, including while
  a child folder is being previewed. Revealing columns and using ‹/› animates
  with a 220 ms ease-out; direct scrolling stays responsive. Reduce Motion
  disables the transition.
- **Brief** (⌘⇧1): the original compact, column-based presentation. ⌘1 retains
  the existing Brief/Details toggle. Left/Right at a viewport edge scrolls a
  whole column, keeping the cursor's screen position when the list bounds allow.

Selection, marking, F3/F4, transfers, tabs, breadcrumbs and filesystem watches
are shared across all four presentations. Large icons are file-type icons;
image/video previews remain available through F3.
Vertical wheel input moves the cursor and viewport together, keeping the cursor
visible. In Large icons it advances grid rows. Small trackpad deltas accumulate,
and file-list bounds limit movement without changing marked entries.

## File presentations

Press **F3** and click the presentation name at the bottom right. DotDir
remembers the choice by file extension. Choose **Automatic** to restore
automatic detection, or **Hex** to inspect the original bytes.

Automatic detection inspects the file when you open it. For example, F3 can
recognize a PDF named `report.dat`, an extensionless SQLite database, or a ZIP
named `backup.bin`. A saved presentation still takes precedence.

For text, DotDir checks explicit `files.associations` patterns and known names
before trying first-line rules, interpreter lines and structured content.
For example, a JSON object in `config.data` can use JSON highlighting and
language services. To assign a language even when the file is incomplete, set
`"files.associations": {"*.data": "json"}` in user or workspace settings.

Click the language name at the bottom right of the editor or text viewer to
search available languages. This choice overrides file associations for that
path and survives restarts. Choose **Automatic** to forget it, or **Plain Text**
to turn off syntax highlighting. Presentation remains a separate choice.

The editor recognizes common filenames without installing a parser. For incremental
parsing and structural highlighting, install and enable **Tree-sitter Languages**
in F11. Package changes refresh open documents automatically. Both language packs are optional and can be used together.
Without a matching grammar, files remain readable and editable.

### Extension suggestions

The file panel and binary viewer can suggest viewers and archive support.
The editor also checks for language tools, formatting and highlighting.
Click a suggestion to review the package in Extensions. Right-click for
alternatives, to hide it in this window or to dismiss that package permanently.
Installation, enablement and Workspace Trust remain separate decisions.

DotDir refreshes public matching rules alongside extension update checks and
keeps the last successful index locally. It matches names, compound suffixes,
language IDs and already detected MIME types on your computer. Browsing a folder
does not upload paths or read file contents for recommendations. The two official
grammar packs also have offline matching rules. Explicit Plain Text suppresses
editor suggestions. Installed packages and disallowed versions are skipped.

Install the archive formats you use from **F11 → Filter → .dir**. For nested archives, enable a provider for each format.

Install **TextMate Languages** from F11 for [TextMate grammars](embedded-grammars.md) for XML, HTML, SQL, Ruby and many other
languages. Individual grammar extensions take precedence. You can also select an installed
grammar by language ID in `files.associations`.

Both VS Code and .dir packages can declare `firstLine` and `mimetypes` in
`contributes.languages`. Signed .dir viewers can also use them directly in
`contributes.dotdirViewer`. For example,

```json
{
  "contributes": {
    "languages": [{
      "id": "example",
      "firstLine": "^#!.*example",
      "mimetypes": ["text/x-example"]
    }]
  }
}
```

First-line expressions use Rust regex syntax and inspect up to 4 KiB.
MIME declarations match recognized types. A custom MIME name alone cannot
identify an unfamiliar format. Detection never installs extensions or bypasses
Workspace Trust.

Three optional signed .dir extensions add presentations.

- **PDF** renders one page at a time. Use Previous and Next to turn pages.
- **Font** previews TTF, OTF, collections, WOFF and WOFF2 without installing
  the font. Type sample text and choose Apply.
- **SQLite** lists tables and views, with 50 rows per page. In a trusted
  local database, select a scalar cell in a rowid table and choose Save cell.
  This commits immediately and can run database triggers. Refresh to see
  external changes. Views, blobs and long or multiline values are read-only.

## Archives

Install and enable **ISO Images** or **DMG Images** from the .dir Marketplace in **F11**. These extensions open disk images as read-only
folders. Press **Enter** (or **Right** in Columns) to browse and copy files
without mounting the image. **F3** opens the raw bytes in Dump view.

- ISO works with single-extent ISO 9660 files, Joliet names
  and basic Rock Ridge names. UDF-only images are unsupported.
- Compressed and uncompressed UDIF DMGs require a recent **7-Zip** executable
  (`7zz` or `7z`). On macOS, install it with `brew install sevenzip`.
  Filesystem support depends on the installed decoder. DotDir stages a
  temporary copy of the image, so allow space for it. Encrypted images,
  symbolic links and alternate streams are unsupported.

Install **ZIP Archives**, **7-Zip Archives** or **TAR Archives** from **F11 → Filter → .dir**.
ZIP and 7-Zip support editing. TAR supports browsing and creating plain TAR and
gzip, bzip2, xz, and Zstandard tarballs.

Press **Enter** to browse an archive like a folder, or **Right** in Columns view.
DotDir also recognizes local archives by their contents, including ZIP files named
`.jsdos`. **F3** opens the archive in the byte viewer instead.
Formats can be mixed within the same nested path, up to eight levels deep.
Use **F3** to preview text, hex, images, or supported videos, and **⌘F3** to
preview in the opposite pane. Use **Left/Right** in the media viewer to browse
images and videos in the same archive folder.

Browsing and previews use no temporary files. Text and image previews of
archive entries are limited to 16 MiB. Hex, video, and nested archive reads use
direct seeks for plain TAR and stored ZIP or 7z entries. Other entries that
need random access use up to 64 MiB each in memory. System AVIF decoding is
available on macOS. Video playback on Windows and Linux requires libmpv.

Click the presentation name at the bottom right of an **F3** viewer to choose
**Text**, **Hex**, **Dump**, or **Image**/**Video** for supported media. DotDir
remembers the choice by file extension across windows and restarts. Choose
**Automatic** to restore detection. Text previews use UTF-8 with replacement
characters for invalid bytes. Files over the 16 MiB text limit use a paged byte view.

**F3** defaults to **Dump** for archives and binary files without a dedicated
viewer. A saved presentation takes precedence. **F4** edits local binaries in Hex.
**View as Hex** and **Edit as Hex** in the command palette can also open any
supported file as bytes. Use the offset field to jump to a hexadecimal address.
**View as Dump** fills the pane with one character per byte. It shows printable
ASCII as-is, ASCII control bytes as DOS-style glyphs, NUL as a blank, and bytes
above `0x7f` as bullets. Use **Hex** and **Dump** in the read-only byte viewer to
switch views without changing the current byte offset.
The byte inspector shows the current byte in hexadecimal and decimal. Choose
2, 4, or 8 bytes to read an unsigned integer starting at the cursor in little
or big endian order.
Type hex digits to overwrite bytes, then press **F2** to save only the changed
ranges. Hex previews read data on demand, and local binary files can exceed
the text editor's 16 MiB limit.

ZIP, 7z, and TAR support browsing, previews, extraction, and creation. ZIP
and 7z also support editing existing archives. Editing 7z needs no external tool.
DotDir copies untouched compressed blocks and recompresses the remaining files
in a changed solid block. Large solid archives can take time to save. Encrypted
archives keep their protection. Archives with mixed encryption, multiple
passwords or executable wrappers cannot be edited.

Press **F4** to edit text inside a local ZIP or 7z and **⌘S** to save it back.
Saving checks for external changes and replaces the archive only after the
rewrite succeeds. Nested saves rebuild inner archives in memory with the same
64 MiB limit.

With the native **TypeScript** extension enabled in **F11**, editing TypeScript
or JavaScript in a ZIP enables diagnostics, completion, hover, and Go to
Definition. The server reads source files and unsaved edits from memory and the
archive. The workspace is never unpacked to disk.

Use **F5** to copy and **F6** to move files or folders between a local directory
and a writable archive, or between archive directories. Open the destination
in the opposite pane before transferring. **F5 → Extract** also works from
read-only archives. A move removes a source only after its destination has
been written. A folder with skipped conflicts stays at the source.

Inside a writable ZIP or 7z, use **Shift+F4** to open or create a file, **F7** to make
a folder, or **F8** to permanently delete the selected entries. These operations
also work in nested writable archives.

To pack a selection, open **F1 → Create Archive…** and choose a format and
local output path. ZIP offers storage and three DEFLATE levels. 7z offers
storage and three LZMA2 presets. Both support optional AES-256 passwords.
A 7z password protects both file contents and names. TAR offers uncompressed,
gzip, bzip2, xz, and Zstandard output. The chosen codec sets the filename suffix.

DotDir asks for a password when an operation needs encrypted ZIP or 7z contents,
or when it opens an encrypted 7z header.
Passwords are encrypted in memory and remembered for 15 minutes by default.
Change the duration under **F9 → Archive password cache**, or set
`archive_password_cache_minutes` in `settings.json`. Set it to 0 to keep a
password only for the operation in progress. Passwords are never stored on disk.

## Opening files safely

**Enter** runs local Unix executables in the active terminal. On Windows,
DotDir reads the executable's PE subsystem and sends console programs,
`.bat`, `.cmd` and `.ps1` scripts to the terminal. GUI applications and
unrecognized executables use the system launcher. **Enter** browses `.app` folders on
every platform. On macOS, use **Shift+Enter** to launch a valid application
bundle. Archives still open as folders.

**Shift+Enter** on a file always requests its system application. To choose
the terminal explicitly, use **Run in Terminal** in F1 or the file menu.
The working folder is the file's parent. DotDir reuses a shell with a confirmed
idle prompt. If the terminal is busy or shell integration cannot confirm that
it is ready, DotDir offers a new tab. With no terminal open, it starts one.

**Source in Current Shell** executes a compatible script inside the shell.
Use this to load variables or functions from a trusted script, even without
an executable bit. Bash and Zsh use `.`, Fish uses `source`, and PowerShell
uses dot sourcing. This always requires confirmation. If you accept a new
tab, changes apply only to that new shell. The command IDs for custom
bindings are `run-in-terminal` and `source-in-current-shell`.

DotDir normally asks before launching programs, scripts, installers and
links. Tick **Don't ask again** or turn off **F9 → Ask before running programs
and scripts** to skip ordinary launch confirmations. The setting is
`confirm_run_programs` in `settings.json`.

Ordinary Unicode names, including `Солнце.txt` and names that mix writing
systems, keep their original spelling. DotDir makes directional overrides,
invisible formatting and control characters visible (for example, `⟨U+202E⟩`).
It flags these names and undecodable names and asks before opening them externally.

Local copies preserve macOS quarantine and Windows Mark of the Web by default.
Extracted files inherit their archive’s download marker. Remote downloads receive
a marker on filesystems that support it.

On macOS, select a downloaded item in the file panel and use **F1 → Remove
Quarantine**. This affects the selected entries themselves. To remove the marker
only from newly copied files, tick **Remove quarantine from copies** in the
Copy, Extract, or Download dialog. The option starts unchecked for each operation.

Copies keep symbolic links as links by default. **Smart** and **Always copy
target** in the copy dialog copy what links point to, which can include files
outside the selection.

In **Restricted Mode**, DotDir runs enabled VS Code extensions that declare
full or limited support in `capabilities.untrustedWorkspaces`. Extensions that
require trust, including those without a declaration, stay off. Extensions can
check `workspace.isTrusted` to decide which tools to start. Settings listed in
`restrictedConfigurations` use user values and defaults in this mode, even if
the workspace supplies a language-specific override.

Opening a file whose language extension is limited or disabled prompts once per
folder per session. The **Workspace Trust** editor lists affected extensions,
their explanations, and restricted setting IDs. Choose **Continue in Restricted Mode** to keep editing, or **Trust
Folder** to enable project tools. To trust sibling projects too, select the
parent-folder checkbox and review the displayed path before confirming.

Reopen the editor from **F1 → Workspaces: Manage Workspace Trust** or click
**Restricted Mode** in the editor status bar. Trust decisions are stored in the
profile's `state.sqlite3` rather than `settings.json`. The trusted folders list
is shared across windows. Remove a folder there to revoke its grant. A folder
still inherits trust from any remaining trusted ancestor. Existing grants in
`settings.json` from older versions are imported automatically.

Trust expires after 180 days without use. DotDir keeps up to 500 recently used
grants across windows. Existing grants without a usage date start their clock
on upgrade. Viewing a folder or document refreshes the applicable grant.

In Workspace Trust, a trusted folder can opt into automatically trusting local
projects reached through **Go to Definition**. This allows project tools and
extensions to run in the destination without confirmation. Only enable it for
sources whose definition targets you trust. DotDir requires a detected project
root and leaves automatic trust off for each new grant. Removing an automatic
grant also switches off the originating folder’s opt-in. Native TypeScript
declarations open read-only and need no grant.

Remote connections over plain `ftp://` or `http://` show a warning, and saving a
password for one requires confirming that it may be sent unencrypted.

## Comparing text documents

Extensions can run `vscode.diff` to open the original on the left and the
modified document on the right. The numbered buttons jump to additions (+),
deletions (−), and replacements (~). Editing either side refreshes the comparison.
Switching away from either tab ends it. Diff commands run against the modified
editor and do nothing outside a comparison.

## Extensions

Press **F11** and search by name, extension ID or Open VSX page URL.
DotDir searches all available marketplaces together. The badge beside each
name identifies its source. For example, **Biome (Zed)** uses the Zed
extension API and comes from **.dir**.

Choose the funnel in the search box or type one filter before the search
words. Changing the filter keeps your words. Choose **All marketplaces** to
remove the filter, or use **Clear search and filter** to start over.

| Search | Results |
| --- | --- |
| `@source:dotdir biome` | Biome packages from .dir |
| `@source:openvsx python` | Python extensions from Open VSX |
| `@source:zed` | DotDir’s reviewed Zed catalog and the import action |
| `@installed git` | Installed extensions matching Git |
| `@updates` | Extensions with available updates |
| `@builtin` | Extensions bundled with DotDir |
| `@enabled` or `@disabled` | Installed extensions by enablement |

An organization can limit the available sources. Installed filters run
locally. A collection contributed by an extension appears in the same menu.

Select a result to read its README and
install a compatible release. Marketplace and VSIX installs also install missing
required extensions and enable new executable extensions. Updates keep their
current enabled state. Open **Features** to inspect its declared themes, commands,
settings and other contributions. Badges identify partial or unsupported contributions
in DotDir. The Installed view reads the installed version’s manifest. README screenshots and animated GIFs render
inline. Direct video embeds play on macOS, with a browser link also available.
Use **Installed** to find local packages,
uninstall a package, enable or disable executable extensions, and apply color or file
icon themes. DotDir asks for confirmation before removing a package required by
other installed extensions. Extension commands and features depend on DotDir's VS Code API
support.

**Extension updates.** DotDir checks Open VSX every 12 hours by default,
including at startup if a check is due. All windows share the schedule.
Use **F9 → DotDir → Extension updates** to change the interval or turn off
checks and automatic installation independently. For a custom interval, set
`vscode.updates.interval_hours` to a positive integer in settings.json.

Use **F1 → Extensions: Check for Updates** to open the `@updates` filter.
**Update All Extensions** explicitly requests all listed updates, including
packages with automatic installation turned off. Each installed extension
has an **Auto Update** checkbox. Local VSIX installations are excluded unless
you opt in. Automatic updates follow the installed stable or pre-release
channel. **Install Another Version…** lets you switch channels or revert to
an older release. Downgrading turns off automatic updates for that extension.

DotDir stages the package and checks its Node.js requirements with its
dependencies. If a compatible runtime is missing, you can approve a verified
download, keep the current version, or disable an enabled extension.
Dismissing the prompt postpones the update. Remembered download or keep
decisions can be reset on the extension page. Disabling always requires an
explicit action.

Updates wait while language documents are active in any window. Choose
**Apply and Restart Extensions** to apply ready updates with documents open.
If package replacement fails, DotDir attempts to restore the previous files.

Open a `.dotdirext` package to review and confirm installation in DotDir.
The Windows installer and macOS application register this file type. To add
DotDir to **Open With** on Linux, run the AppImage with
`--register-file-types`. The AppImage should be in the location you intend to
keep it.

Use **F11 → Install from File…** to select a `.dotdirext` or `.vsix` package
manually. Choose the package for your platform.

For **Go**, enable `golang.go` in **F11 → Filter → Installed**. With Go and `gopls`
installed, the extension provides diagnostics for unsaved edits, hover,
completion, and Go to Definition across files.

For **JavaScript and TypeScript**, including JSX and TSX, install **TypeScript**
(`dotdirfm.typescript`) from **F11 → Filter → .dir**. The extension runs
[tsrs](https://github.com/oxc-project/tsrs) for trusted files and provides diagnostics,
completion, signature help, hover and navigation without Node.js. DotDir reuses
the server per project for 30 seconds after the last editor closes.

In **F9 → TypeScript and JavaScript for .dir → TypeScript Provider**
(`editor.typescriptProvider`), choose **auto** (prefer an enabled matching
extension), **native** (installed tsrs provider), **external** (require an
extension), or **disabled**. The extension contributes this setting and the
language associations it owns. The editor status shows the active providers.
Changes apply to open editors, including unsaved buffers. Trusted projects can
override the choice in `.vscode/settings.json`, including language overrides
such as `[typescriptreact]`.

Several providers can serve the same document. For example, Svelte can listen
to changes in a TypeScript file while native TypeScript handles navigation.
Auto uses file associations and language activation events to distinguish
dedicated TypeScript clients from companion extensions.

DotDir combines diagnostics, navigation results, hover, completions, code actions
and inlay hints. Completion resolution and actions return to their provider.
Rename uses one session and semantic highlighting uses one token provider.
Save listeners run in order. Formatting uses the first capable provider unless
`editor.defaultFormatter` specifies an extension ID, optionally per language.
This choice also applies to Format on Save. For example, put
`"[typescript]": {"editor.defaultFormatter": "esbenp.prettier-vscode"}`
in `.vscode/settings.json` to prefer Prettier for TypeScript in that workspace.

Right-click an editable document and select **Format Code** to use that default.
**Format Code With…** chooses an available formatter for one operation without
changing settings. Both items appear when a document formatter is available.

Native TypeScript adds semantic highlighting for JavaScript and TypeScript,
including expressions inside JSX and TSX. JSX tag names keep their syntax
colors. Use `editor.semanticHighlighting.enabled` and
`editor.semanticTokenColorCustomizations` to override theme defaults.

See the [TypeScript benchmarks and package sizes](release-size.md#bundled-typescript).

With native TypeScript, **F1 → Language: Rename Symbol** updates references
across local files. Open editors keep their unsaved changes and receive undoable
edits. Closed files are updated on disk. Review the changes before committing.

Local moves through F6, Shift+F6 and drag-and-drop can update imports after
the move succeeds. Use **Native Language Server: Show Project Status** to see
the project configuration and open document count, or **Native Language
Server: Restart** to reconnect the editors with their current contents.
Configure parameter and type hints under `js/ts.inlayHints` in F9.

The import commands are

- **Organize Imports** sorts imports and removes unused ones.
- **Sort Imports** keeps unused imports.
- **Remove Unused Imports** preserves the remaining order.

Place the cursor on a diagnostic and open the lightbulb for available quick
fixes, such as adding a missing import. These actions use the current editor
contents and support Undo.

In editable archives, the installed native TypeScript server reads configs,
declarations and unsaved imports through DotDir, including nested archives.
No project files are extracted. **auto** and **native** use the native server;
**external** and **disabled** turn off TypeScript services in archives and
remote mounts. Cross-file workspace edits still require local files.

On remote connections the installed native server reads through the selected mount.
S3 editors can use unsaved imports. Read-only protocols can use navigation
in the text viewer. Each mount has its own server and in-memory cache. Refresh
to pick up external changes. Disconnecting cancels outstanding reads.
Remote project discovery enumerates branches containing open documents and
follows explicit imports. Unopened, unrelated branches can be absent from
project-wide results. Limits per mount are 4 MiB per fetched file, 32 MiB of
cached file contents, 256 directory listings and 32,768 entries. Dependencies
outside those limits may appear unresolved. Run
`python3 scripts/test-native-typescript-remote.py target/debug/dotdir` after
building to exercise both protocols on loopback.

Right-click a symbol and choose **Find All References**, or press **Shift+F12**.
The opposite panel groups matches by file. Click a match to open its source,
or filter by path and press **Enter** for the first match. Double-click the
italic References tab to keep the results when starting another search.

**Shift+F6** opens **Rename
Symbol** with the current name selected. Both commands also appear in **F1**
when the language extension provides them. Rename applies text edits across the
project. Open editors keep the edits as undoable, unsaved changes. Files
without an open editor are updated on disk.

In a file panel, **F6**, **Shift+F6**, and **Shift-drag** can update imports
when moving or renaming local files. Active language extensions can use
`workspace.onWillRenameFiles` and `event.waitUntil` to propose text edits
while the old path still exists. For example, rust-analyzer can update
`mod widget;` and uses of `widget` when you rename `widget.rs` to `panel.rs`.
rust-analyzer currently handles module renames within the same parent folder.
DotDir applies the edits after the move succeeds and discards them if it is
cancelled or fails. Extensions such as Svelte can also update imports through
`workspace.onDidRenameFiles`. Open importers keep their changes in the editor
until you save. Closed importers are updated on disk.

The editor lightbulb opens Code Actions. A quick fix can edit several local
text files, run an extension command, or apply edits and then run its command.

Commands can also submit text changes through `vscode.workspace.applyEdit`.
DotDir checks each target before writing, including unsaved buffers in other
windows. When a target changes, reopen Code Actions to request a fresh fix.
A local `WorkspaceEdit` can also create, rename, and delete files and combine
those operations with text edits in order. Renaming a file or directory updates
its open text tabs. Close a target's open editors before deleting or overwriting
it. A mixed edit stops at the first failure and earlier successful operations
remain applied. Snippet edits and entries requiring confirmation are unsupported.

Enabled extensions can register a VS Code `FileSystemProvider`. Open its scheme
(for example, `memfs://`) from a panel's location menu. F3 previews files and
F4 edits files from writable providers. Provider changes refresh open directories.
Command extensions can declare `onFileSystem:<scheme>` for activation on first
access. Language extensions can register providers while their session is running.

Extensions can use `vscode.workspace.fs` to read DotDir locations such as
`ext-logs://` and configured remote connections. Writes depend on the provider.
Remote copy and rename use native transfers within one connection when available.
Native VFS reads through this API are limited to 16 MiB per file.

Extensions can call `window.showInformationMessage`, `window.showWarningMessage`,
and `window.showErrorMessage` to display a toast in the bottom-right of the
window. The message and detail render as Markdown. Web and email links open
in the default browser or mail app and leave the action buttons available.
Clicking a button returns its original string or `MessageItem` object.
Closing the toast returns `undefined`. Messages with actions stay open until
answered or dismissed. Messages without actions close automatically.

Both extension hosts support `window.withProgress`. Window progress appears in
the bottom status bar. Notification progress appears in a bottom-right toast with a
progress bar and, when requested by the extension, a **Cancel** button.
Cancel signals the extension. The indicator clears when the task settles or its
host exits.

**Ctrl+F12** runs **Go to Implementation**. To jump from a variable to its
type declaration, use **F1 → Language: Go to Type Definition**. A single
destination opens in a preview tab. Multiple destinations appear in a
searchable list. Both commands appear when the language extension registers
the corresponding provider for the current document.

**Ctrl+Shift+Space** shows the signature of the current call in the editor
footer, with the active parameter highlighted. Typing a trigger character
registered by the extension (usually `(` or `,`) also opens signature help.
Press **Esc** to dismiss it.

Inlay hints appear beside arguments and inferred types in the editor. Choose
**F1 → Language: Toggle Inlay Hints** to show or hide them across editors. DotDir remembers this setting when you reopen files or windows.
Hover over a hint to read details supplied by the language extension. **Cmd-click**
a label part on macOS or **Ctrl-click** on Windows and Linux to follow its
location or run its command. If a hint offers text edits, double-click it to
apply them together. One undo reverses the change. Commands and edits require
a trusted workspace and a writable document.

DotDir enables TypeScript parameter hints for literal arguments by default.
For TypeScript variable types, set `js/ts.inlayHints.variableTypes.enabled` to
`true` in `vscode.configuration`. Rust uses rust-analyzer’s inlay hint settings.

Editors use semantic tokens from language extensions to color symbols such as
types, functions, and properties with the active syntax theme. DotDir requests
the visible region when the extension supports range requests. Themes can style custom
types and modifiers with selectors such as `method.private:java`. DotDir also
resolves contributed supertypes and language-specific TextMate scope mappings. Set
`editor.semanticHighlighting.enabled` to `false` in `vscode.configuration` to
use syntax highlighting alone.

Use **Language: Go to Symbol in File** (**⌘⇧O** on macOS) to filter the current
file's outline, or **Language: Go to Symbol in Workspace** (**⌘⌥O** on macOS)
to search the active language server's project, including unopened files.
Choose a result and press **Enter** to jump to its declaration.

**Shift+Alt+F** (Mac: **Shift+Option+F**) runs **Format Document**. To
format a selection, select text and choose **F1 → Language: Format Selection**.
The commands appear when the active language extension supplies a formatter.
Manual formatting is undoable. To format automatically, enable **Format On Save**
in F9, or set `"[go]": { "editor.formatOnSave": true }` in a project's
`.vscode/settings.json` for Go files. The default is off.
Extensions can register `workspace.onWillSaveTextDocument` and pass edits to
`event.waitUntil(...)`. DotDir applies those edits before formatting and writing.
If you type while a participant is responding, the pending save is cancelled
and your newer text stays in the editor.
For Rust selection formatting, rust-analyzer requires nightly rustfmt and
`rust-analyzer.rustfmt.rangeFormatting.enable` set to `true` in
`vscode.configuration`.

Click a diagnostic marker on the editor scrollbar to jump to the issue. Go to
Definition reuses an italic preview tab for definitions in other files.
Double-click its header to keep the tab.

Install **Rust for .dir** (`dotdirfm.rust`) from F11. It uses the installed
rust-analyzer without Node.js. Install the server and standard-library sources
with `rustup component add rust-analyzer rust-src`, then open a Cargo project.
The **Tree-sitter Languages** dependency provides syntax highlighting, while
rust-analyzer adds diagnostics, completion, hover, inlay hints, semantic
highlighting and navigation. If DotDir starts from Finder and Cargo is outside
the app's PATH, the extension adds Cargo's bin directory and the analyzer's
directory to the server environment. Set `rust-analyzer.server.path` in **F9**
or a workspace setting when the analyzer is elsewhere.
Choose **native**, **external**, or **disabled** under **Rust Provider** in F9.
The external option uses an enabled `rust-lang.rust-analyzer` VSIX through the
VS Code extension host. Rust projects use the same features as TypeScript.
[rust-analyzer releases](https://github.com/rust-lang/rust-analyzer/releases)

**Red Hat YAML** runs through the VS Code extension host. Unpack
`redhat.vscode-yaml` into the extensions directory, enable **YAML** through
**F11**, and open a `.yaml` or `.yml` file in Edit. Its JavaScript client
starts the bundled server and provides schema diagnostics, completions, and
hover documentation. You can associate a local schema with a
`# yaml-language-server: $schema=./schema.json` comment.

**Node.js runtimes.** F1 → **Developer: Manage Node.js Runtimes** lists detected
versions, paths and assigned extensions. DotDir checks executable extensions
when installed or enabled. Themes and grammars without a desktop entry point
need no runtime. Skip setup to keep the package installed.

DotDir requires stable Node.js 22.15 or newer and honors npm `engines.node`
ranges. It prefers `vscode.node` when compatible, then the newest matching
installed version. Command extensions share a process per executable.
Language providers select their runtime per project. Dependencies must agree
on a runtime to share JavaScript exports. Commands can cross host boundaries.

In **F9 → DotDir → Node.js runtimes**, open the manager to change the
distribution URL and choose **Save as default** (`vscode.node_mirror`).
Downloads default to [nodejs.org](https://nodejs.org/dist/) and prefer LTS.
An HTTPS mirror needs the same layout, including `index.json` and the signed
checksums. For offline installs, select the official Windows ZIP or macOS/Linux
tar.gz with `SHASUMS256.txt` and `SHASUMS256.txt.sig` beside it. DotDir verifies
the release signature and checksum and installs just the executable under
`<config>/runtimes/node/<version>`. It leaves global installations untouched.

Previously assigned downloads are cleaned up on extension refresh or startup
when no installed extension needs them. Preferred versions and unassigned
manual downloads are retained. A runtime used by a running DotDir instance
can remain locked until exit. Restart to finish deferred cleanup.

**Example extension setup**

1. Unpack the [Sort Lines VSIX](https://marketplace.visualstudio.com/items?itemName=Tyriar.sort-lines)
   into a subdirectory of `<config>/extensions` so that the subdirectory
   contains `extension/package.json`. A package with `package.json` directly
   in the subdirectory also works.
2. Open **F11 → Extension Tools → Reload Extensions**, then enable **Sort lines**.
3. Open a text file with **F4**, select multiple lines, and run **Sort lines
   (ascending, case sensitive)** from **F1**. Use **⌘Z** to undo the edit.

The host supports command activation, the active editor and primary selection,
document reads, and undoable text edits. Enabled extensions run with the
same OS permissions as DotDir.

Open **F9 → Settings** to search DotDir preferences and installed extension
settings by display name or configuration ID. Hover over a setting title to see its ID.
Expand **Extensions** in the settings tree to browse by extension and configuration group.
Descriptions wrap and support Markdown. Highlight an option in a dropdown to read its description.
Simple lists and fixed-property objects can be edited inline. For nested or open-ended
settings, **Edit in settings.json** selects the value in the editor. A missing override
is inserted as an unsaved edit.
Choose **User** for all projects or **Workspace** for the folder
shown in the header. Add `@lang:rust` to the search to view or change a Rust override. **Reset** removes the override at the selected scope.
Click a registered setting in the Open VSX **Features** tab to jump to it.

DotDir reads both `configuration` and `configurationDefaults` from installed
extension manifests. Object settings inherit individual properties, including
semantic token styling rules. Arrays are replaced as a whole. Both Node hosts
receive the effective settings. DotDir stores user overrides in `vscode.configuration`
in the profile. For local projects, F9 and extensions share the detected workspace’s
`.vscode/settings.json`. It accepts comments, trailing commas, and language blocks
such as `[rust]` and `[javascript][typescript]`. Edits reload in open windows.
An invalid file keeps the last valid settings active until corrected. Existing
profile workspace overrides supply fallback values. Restricted Mode filters
restricted settings from the workspace layer, including language overrides.

For JSON completion, hover help and validation, install and enable **JSON Language Service** from **F11 → Filter → .dir**. Installing **JSON and JSON5** also brings it in. Settings in F9 work without it.

In the editor, **Ctrl+Space** completes setting names and values from the same
catalog as F9. JSON diagnostics flag unknown settings, invalid types, and enum
values as you type. Installed extensions can associate schemas with other files
through `contributes.jsonValidation`, including extensionless files like
`.prettierrc`. The JSON language service supports JSON and JSONC,
including document `$schema` declarations and relative `$ref` references. In Restricted
Mode it uses built-in, packaged and already cached schemas. Trusted workspaces
can also load project schemas and fetch remote schemas over HTTPS. DotDir
refreshes the Schema Store catalog in the background and caches it and fetched
schemas, so JSON, YAML and TOML language services share one download cache.
Schema Store associations do not override `$schema` or extension-contributed
associations.

Install **JSON and JSON5** from **F11 → Filter → .dir** for native JSON5 diagnostics,
completion, hover, document symbols, semantic tokens and folding. Choose
**JSON Provider** in **F9** to use the native server, an installed JSON5 VS
Code extension, or no JSON5 services. **TextMate Grammars** supplies JSON5
syntax highlighting and is installed as a dependency.

DotDir provides highlighting for YAML (`.yaml`, `.yml`), TOML (`.toml`),
and INI-style files (`.ini`, `.conf`). Install **YAML** from **F11 → Filter → .dir** for
native schema validation, completion, hover, formatting, navigation and Schema
Store associations. Install **TOML** for the same features in TOML files,
including `Cargo.toml` schema completion and formatting. Both servers run
without Node.js. Use **YAML Provider** or **TOML Provider** in **F9** to choose
the native server, an installed VS Code extension, or no language services.
Red Hat YAML remains available from **F11 → Filter → Open VSX** for setups that prefer
the VS Code extension host.

YAML and TOML settings such as `yaml.schemas` and
`toml.schema.associations` live in **F9** and workspace settings. A
`# yaml-language-server: $schema=…` modeline still selects a schema for one
YAML document, including relative local schema paths. Local YAML schemas also
provide enum value completion and schema hover.

Enabled packages in the command host can discover each other with
`vscode.extensions.getExtension`, activate declared dependencies, call
exported APIs, and execute each other’s registered commands. Language servers
run in separate project hosts.

### Display language

Press **F1 → Configure Display Language** or open **Settings → User → DotDir** and find **Display Language** under **Appearance**. Choose **System Default**, **English**, **Русский** or **简体中文**. This preference applies to all windows. The file language picker still controls syntax and language services.

Choose **Restart Now** to apply your choice or **Restart Later** to keep working. Your selection is saved either way. You can return to the setting to restart later. DotDir checks for pending operations, running terminals and changes that cannot be restored before restarting.

Russian and Simplified Chinese cover the language controls and parts of Git and Source Control. Other text falls back to English. F1 also matches the original English command name.

Extensions supply their own translations. You can still set `vscode.locale` in `settings.json` to another locale such as `fr-CA` and restart. **System Default** removes this override.

F1 filters extension commands using their `menus.commandPalette` conditions and
command `enablement`. Contributed shortcuts use their own `when` clauses, OS
overrides and chords. Rules can use the active editor language, focus, selection,
file properties, and context keys set by the extension. For example,
rust-analyzer’s **Ctrl+Shift+J** joins lines in a focused Rust editor.

Enabled language extensions activate from their manifest language associations
and `onLanguage` events. The language host supports document open, change,
save, and close events, workspace folders, file watches, diagnostic collections,
and hover, completion, and definition providers. Enabled Node extensions can also activate after the window opens
(`onStartupFinished`) or when a local workspace matches a `workspaceContains`
glob such as `**/*.{sln,slnf,slnx}`. The outermost directory that directly
owns a matching marker wins, up to the nearest Git root. If no ancestor owns a
marker, DotDir checks nested paths inside the Git workspace or the open folder.
Recursive discovery respects ignore files and skips nested repositories.

Both Node extension hosts support `window.showInputBox`, `window.showQuickPick`,
`window.createInputBox`, and `window.createQuickPick`. Extensions can validate
text asynchronously, mask passwords, update choices while you type, and build
multi-step prompts with Back and custom actions. In a multi-select picker,
click rows or use **Ctrl+Space** to toggle the highlighted item. **Enter**
confirms and **Escape** dismisses. A cancelled one-shot prompt returns
`undefined`.

Extensions can open the marketplace with `workbench.extensions.search`, show a
package with `extension.open`, or request installation with
`workbench.extensions.installExtension`. Installation accepts a `publisher.name`
ID and asks for confirmation. The usual registry, enterprise policy, dependency
and Node.js checks apply. To install a local VSIX, use the marketplace directly.

A language extension can request another enabled extension’s API on demand.
DotDir loads a compatible copy in the requesting host so callbacks work across
the two extensions. Workspace Trust still applies. Each host has its own runtime
state, so a provider can run more than once.

Both Node hosts can update user and workspace settings, including language overrides.
User settings also work for standalone files. Extensions receive change notifications
without restarting when you change a user setting.

Open **F11 → Extension Tools → Extension Logs** to see recent extension output, startup events,
and errors from this DotDir run. Use **Copy Logs** to copy the log history.

The inspector above the logs shows activation time, the latest command duration,
pending time, failures and host restarts for up to 128 extensions. Several extensions
can share a host. **Copy metrics** copies extension IDs and measurements separately
from the raw logs. Start DotDir with `DOTDIR_DISABLE_HOST_METRICS=1` to disable
collection.

Open **F11 → Extension Tools → Browse Logs**, or enter `ext-logs://` in **⌘L**, to browse the same
logs in a file panel. Each extension has a folder with a read-only `output.log`
containing its retained output for this session. Open it with **Enter** or **F3**.

Open **F11 → Extension Tools → Open DotDir Log** for persistent app and extension errors.
DotDir appends these errors to `dotdir.log` next to `settings.json`, including
VS Code command IDs and JavaScript stack traces when available. The default
path on macOS is `~/Library/Application Support/DotDir/dotdir.log`.

Node.js extensions can register custom protocols for browsing folders and
previewing files in DotDir. [Filesystem extension API](architecture.md#filesystem-extensions)

### Remote connections

Install and enable **Remote Connections** from **F11 → Filter → .dir**. If you disable
or uninstall the provider, saved profiles remain visible in F1. To reconnect
or edit a profile, enable a provider for its protocol.

Open **F1 → Remote Connections → New Connection…** to set up FTP/FTPS,
WebDAV, SMB, or S3. Saved connections can also be opened through **⌘L** using
URLs such as `webdav://office/projects` or `s3://backups/2026`. Passwords
and S3 secret access keys go into the system credential store. S3 can also
use an AWS profile. On Linux, saving credentials requires a running
Secret Service.

For SSH, run **SSH: New Connection** from the command palette. Browsing uses
SFTP and works with accounts that have no shell. The SSH terminal has a separate
session. Use the panel's SFTP status to cancel a listing or reconnect. Your open
drafts stay in the editor. If a save loses its connection, check the remote file
before retrying. The server may already have applied the change. DotDir checks
the remote revision on a manual retry.

To reach a development server through SSH, open its SFTP folder and run
**SSH: Local Port Forwarding** from the command palette. Enter `8080:3000`
to reach the remote service on port 3000 at `http://127.0.0.1:8080`.
The listener and destination both use IPv4 loopback. Other users on the
local machine may be able to reach that listener. Keep service authentication
enabled.

Each window can own one forward. Run the command again from any pane in that
window to inspect the route, restart it or stop it. Closing the window stops
the forward. Restarting disconnects existing clients. SFTP and terminal sessions
stay independent.

The listener opens immediately. Each client starts a separate system OpenSSH
connection on demand, up to 16 at once. The host must already be verified, key
authentication must work without a password prompt and the server must permit
TCP forwarding. DotDir disables SSH agent forwarding. If the service refuses a
connection, the management dialog shows a warning.

Press **Alt+F7** in an SFTP folder to search by name or content. Switch to the
results pane and use **F3** to preview or **F4** to edit at the matching line.
Search visits up to 50,000 entries and 64 directory levels. Content reads allow
4 MiB per file and 64 MiB per search. Results can be incomplete if the connection
drops or a folder denies access.

FTPS uses explicit TLS. An SMB connection opens a named share, and an S3
connection opens a named bucket. S3 prefixes appear as folders, so each
object and folder in a listing needs a distinct name.

Use **Enter** to browse and **F3** to preview. **F5** copies and **F6**
moves files or folders between the panes. The destination can be a local
folder or a remote connection. You can also enter a remote URI in the
destination field. **F8** asks for confirmation before deleting remote
entries and their contents.

DotDir uses native operations for same-connection S3 copies, WebDAV
copies and moves, and FTP/FTPS and SMB renames. SMB copies use the
server's copy operation when available. Other remote-to-remote transfers
stream through DotDir without storing local copies. A streamed move
removes each source file after the destination write completes. Empty
WebDAV source folders can remain after a streamed move or a folder merge.

Archives up to the configured size are copied into a disposable local cache
when opened from a remote connection, so later files in the same archive open
without another remote read. The cache is validated against remote modification
metadata and bounded on disk. Change the limit in Settings under **Remote
archive cache**, or set it to 0 to disable caching.

For S3 text files up to 16 MiB, use **F4** to edit and **Save** to write
back. Saving requires `s3:PutObject` and uses the ETag from the opened
or last saved object. If the object has changed, your edits stay open
and unsaved.

S3 saves preserve content headers and custom metadata. Object attributes
such as tags, ACLs, and storage class may reset on replacement.

The bundled **Image & Video Viewer** is a native port of the original 1.1.6
extension. Press **F3** on an image or video, then use **Left/Right** to browse the
gallery, **Space** to play/pause, and **Escape** to close. The video controls
provide seeking and volume, and hidden tabs pause playback. macOS uses AVKit
and the system AVIF decoder. On Windows, put an architecture-matched
`libmpv-2.dll` next to DotDir or in its profile directory. On Linux, install the
system package that provides `libmpv.so.2`. On either platform you can set
`DOTDIR_LIBMPV` to the library’s absolute path. See [mpv’s installation
guide](https://mpv.io/installation/) for runtime sources. Unsupported local
files show an external-open action. See the
[media viewer notes](../extensions/embedded/image-viewer/README.md).

Open **F1 → Preferences: Color Theme…** or **Preferences: File Icon Theme…**
to switch themes. DotDir Midnight is the default dark theme. Choose DotDir Daylight
for a light theme. Install additional color themes from Extensions. Use the arrow keys to preview
the highlighted theme in open windows. **Enter** saves the choice and **Escape**
restores the saved theme. In the command palette and theme pickers, **Home**
and **End** jump to the first and last matches, and **Page Up** and **Page Down**
move by one page.

To load a color theme by path, open **F9 → Load VS Code Color Theme…** and enter a JSON,
JSONC, or TextMate theme file, or an unpacked VS Code extension directory.
Choose a variant when the extension includes several. DotDir restores the
selected theme on startup and maps its syntax styles to Tree-sitter captures.

**F3 View** and **F4 Edit** can
use TextMate grammars from installed VS Code extensions. For example, installing
the VS Code HTML language pack enables highlighting for `.html` and `.htm`.
TextMate Languages includes a C# TextMate grammar for `.cs`, `.csx`, and `.cake` files.
JSX and TSX use TextMate component-tag scopes for syntax colors, including
when a language server supplies no semantic token for a tag.
Use **F11 → Extension Tools → Reload Extensions** after unpacking a grammar manually. Grammar-only
extensions work without Node.js. VS Code themes style the grammar’s scope
names directly, including rules for nested scopes. Installed grammars can reference
other installed grammars by scope, so Svelte script blocks and template expressions
can use JavaScript and TypeScript highlighting.

With the Svelte extension enabled, open a `.svelte` file and choose **Svelte:
Show Compiled Code** or **Svelte: Show Compiled CSS** from F1. Both commands
use the same read-only preview tab in the opposite panel. The preview updates
as you edit, including before you save.

For file icons, open **F11 → Extension Tools → Load icon theme…** (also available in Settings)
and enter the directory of a VS Code file-icon extension, such as Material Icon
Theme. Choose a variant if the extension contributes multiple icon themes.
File panels and tabs can mix images with glyphs from TTF, OTF, WOFF, and WOFF2
fonts. DotDir uses each definition’s glyph, color, and size. Exact filenames
take precedence over compound extensions, language IDs, and defaults. Named
folders and light-theme overrides use the same rules for images and glyphs.
DotDir loads these declarative mappings in the background and caches rendered
icons at the display resolution. **Use built-in icons** restores the default
appearance. Enable Material Icon Theme in **F11 → Filter → Installed** to use its configuration
commands from F1 or change its saturation in F9. DotDir reloads the generated
theme when the extension rewrites its icon manifest.

Use **F1 → Selection: Show Summary** for the selected item count.

DotDir loads JavaScript extensions from
`<config>/extensions/<extension-name>/extension.yaml`. For an interactive table, copy
[`examples/virtual-panel`](../examples/virtual-panel) into the same extensions
directory, restart, select files and run **Review selected files** from F1.
Press Enter to toggle review marks. **Clear review marks** refreshes the open table.
The same example adds **Live selection** to F1. It follows the opposite file
panel every second. Use F3/F4 to view or edit an original, F5/F6 to copy or
move it, or drag rows to a destination.

See [architecture](architecture.md) for API v1, bytecode caching, ownership,
and the draft WASM-panel contract. The original DOM/Monaco extensions require
porting to the native panel API.

## Verify

```sh
cargo test --workspace
cargo check --workspace
cargo fmt --all -- --check
```

### Native Astro language support

Install and enable Astro for .dir 2.x and TypeScript 1.x in F11. See the
[package build and installation instructions](virtual-documents.md).
In a trusted local project, open an `.astro` file and use Go to Definition,
hover or completion in frontmatter and template expressions. DotDir converts
the buffer to TSX in memory and uses the installed native TypeScript server. No Node.js
or JavaScript TypeScript SDK is required for this provider. Install your
project dependencies for Astro's own types.

Auto prefers native Astro. Select External in the TypeScript provider setting
to use a separately installed language extension instead. Syntax grammars
remain independent. Relative imports of closed Astro components are followed
inside the project root (up to 128 components and 16 MiB). Package exports and tsconfig aliases are supported. Standalone script and style tooling, formatting and cross-file rename are
outside the current Astro provider.

### Native Svelte language support

Install **Svelte for .dir** in F11. It uses the native TypeScript extension for
completion, hover, diagnostics and navigation in scripts and template expressions.
Open a trusted project. Component imports can point to closed files, including
through tsconfig aliases. See the [Svelte package guide](../extensions/marketplace/svelte/README.md)
for rune support, limitations and switching to the VS Code provider.

### Native Vue language support

Install **Vue for .dir** from F11 for Vue 3 single-file components. It uses
the native TypeScript extension in trusted local projects. Follow imports,
inspect types and complete expressions in script setup and templates. See
the [Vue package guide](../extensions/marketplace/vue/README.md) for macro
coverage, limitations and switching providers.
