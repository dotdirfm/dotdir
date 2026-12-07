# Shell integrations

DotDir bundles Bash, Zsh and Fish hooks on Unix and a PowerShell hook for pwsh and powershell.exe. Turn off **Shell Integration**
in F9 for a conventional shell. Reopen the terminal after changing the setting.
Explicit startup arguments bypass injection. Your profile files stay untouched.

Under **F9 → User → Terminal**, **Cursor Style** sets the shape for both the
command line and terminal. Choose Block, Line or Underline. The default is a
steady block. Turn on **Cursor Blinking** to make it blink. Both settings apply
immediately and leave the text editor unchanged.

A local declarative extension can contribute a script for a compatible shell.
Place this manifest and the script under the profile's extensions directory.

```json
{
  "id": "example.mybash",
  "api_version": 1,
  "runtime": "declarative",
  "shellIntegrations": [
    {
      "label": "My Bash",
      "executables": ["mybash"],
      "searchDirectories": {
        "macos": ["/opt/homebrew/bin", "${HOME}/.local/bin"],
        "linux": ["/opt/mybash/bin"]
      },
      "prompt": "{fg:green}{user}{reset} {shortPath}$",
      "startup": "bash",
      "script": "hook.bash"
    }
  ]
}
```

**Discovery.** The terminal picker searches absolute directories on `PATH`
for each executable, followed by optional `searchDirectories` for the current
platform (`macos`, `linux`, or `windows`). Use absolute paths or start a path
with an environment variable such as `${ProgramFiles}/PowerShell/7`.
Give executable basenames without the Windows `.exe` suffix. DotDir adds it
on Windows, where the PowerShell startup adapter is supported.
The picker shows each distinct installation with its launch path. The optional
`label` defaults to the executable name. Discovery never runs a probe command.
External contributions require the same approval as their startup hooks.

The executable is matched by basename. The startup adapter selects the launch
mechanism (Bash rcfile, Zsh startup directory, Fish init command or PowerShell startup script). See the bundled scripts in
`extensions/embedded/shell-*`. DotDir replaces `@KEY@` with a session token.
Send OSC 633 records terminated by BEL, with payload `DotDir;@KEY@;start;COMMAND`
before execution and `DotDir;@KEY@;STATUS;ABSOLUTE_DIRECTORY` at each prompt.
Treat terminal output as untrusted.

**Scripts run with your account permissions in every matching new shell.**
Review both files first. To authorize a specific version, run
`cat extension.json hook.bash | shasum -a 256` and put the resulting lowercase
digest in `shell-integrations.json` beside DotDir's user settings, for example
`{"example.mybash":"<digest>"}`. Remove the entry to revoke future launches.
Changing either file invalidates approval. Enterprise package restrictions
disable external hooks. Workspace settings cannot grant approval.

## Integrated prompt

In a supported user terminal, enter commands in DotDir's command line (Ctrl+L).
The transcript shows the submitted command with its directory, for example
`/tmp> ls`. DotDir leaves unexpected or multiline shell echoes intact. The shell
retains interactive input until the next prompt. The command line hides while an integrated command runs with output visible.
Press **F12** to move between the active panel and the terminal. When output
is hidden, F12 focuses the command line. Starting a shell command shows output.
With the terminal or command line focused, **Cmd+F12** on macOS or **Ctrl+F12**
on Windows and Linux toggles output. Hiding a running command keeps it running.
Hiding output brings back the command line. Submit another command and choose
**New Session** to run it immediately, **Wait** to run it in the same shell at
its next prompt, or **Cancel** to keep editing. Wait keeps the directory you
submitted from. It is available for integrated shells with no command already
waiting. Closing the session drops its waiting command.

Use the same shortcut to reopen output, or choose **Toggle Terminal Visibility** in F1.

With terminal focus, use arrows and Tab to navigate, and F1–F11 in alternate
screen mode. Programs that request mouse input receive clicks and wheel events.

DotDir follows a directory change in the original local panel. When you
change panels, the next command switches the shell directory first. That switch
can appear in native shell history. Extension terminals keep their own prompts.
Turn off **Integrated Shell Prompt** in F9 and reopen the shell to keep the usual
prompt and integration events together.

Scripts receive `@MODE@` as `integrated` or `normal`. Only in integrated mode,
clear the primary prompt and emit `DotDir;@KEY@;ready` after the status record.
Keep continuation prompts visible.

PowerShell requires PSReadLine for command tracking. DotDir respects the local
script execution policy. If the hook cannot load, keep using the ordinary
terminal. PowerShell reports success or failure, with the last native exit code
when available. A failed cmdlet may leave that code from an earlier process.

## Customize the prompt

Open **F9 → User** and search for **Shell Prompt Presets**. Pick a style
under **All shells**, or set a different style for an individual shell.
**Automatic** inherits the shared choice. **Shell default** restores the
integration's original prompt for that shell. **Custom template** uses the
text in **Shell Prompt Templates**. Existing templates continue working
when no named preset is selected.

| Preset | What it shows |
| --- | --- |
| Minimal | Folder and an arrow that turns red on failure |
| Classic | User, host and home-relative path |
| Robby | Oh My Zsh-style arrow, folder, branch and dirty marker |
| Worktree | Path, branch, change counts, upstream counts and errors |
| Clock | Local time, folder and previous command duration |
| Blocks | Colored shell, folder, branch and error segments |

Changes apply to the
command line and future transcript entries, including in open tabs. Existing
scrollback keeps its original formatting.

| Shell | Example default |
| --- | --- |
| Zsh | `/work/site>` |
| Bash | `/work/site$` |
| Fish | `/work/site❯` |
| PowerShell | `PS C:\work\site>` |

For a compact prompt such as `mike@desktop site>`, choose **Custom template** and enter this in the Zsh field under **Shell Prompt Templates**.

```text
{fg:green}{user}@{host}{reset} {fg:cyan}{folder}>
```

Use the `*` field to set a shared prompt. An empty field inherits the next
available default. DotDir checks the lowercase executable name (without
`.exe`), the integration's startup adapter (so `powershell` covers `pwsh`),
then `*`, then the optional `prompt` in the approved extension manifest.
The final fallback is `{path}>`. For other executable names, use **Edit in
settings.json** and add a key to `dotdir.shellPrompts` in `vscode.configuration`.

| Variable | Value |
| --- | --- |
| `{path}` | Full current path |
| `{shortPath}` | Same path with the home directory shortened to `~` |
| `{folder}` | Last folder name, or the root path at the root |
| `{user}`, `{host}` | Local username and computer name |
| `{shell}` | Shell executable name |
| `{date}`, `{time}` | Local date and time. Use strftime formats such as `{date:%a %d %b}` or `{time:%H:%M}` |
| `{exit}`, `{duration}` | Previous integrated command's exit code and elapsed time |
| `{repo}`, `{branch}` | Repository folder and branch or detached revision |
| `{changes}` | Number of changed files |
| `{staged}`, `{unstaged}`, `{untracked}`, `{conflicts}` | File counts by group. A file can have both staged and unstaged edits |
| `{ahead}`, `{behind}` | Commit counts relative to the last known upstream, blank without tracking |
| `{vcs}` | Branch and nonzero counts, e.g. `main +2 ~1 ?3 !1 ↑2 ↓1`, in the order above |

The clock updates while the prompt is visible. Submitted commands retain their
original timestamp. Repository variables use DotDir's cached Git status.
Rendering a prompt never fetches or launches a VCS command.

Wrap optional text and its punctuation in `{if:vcs}…{end}`. Other conditions
are `dirty`, `tracking`, `last` (a completed command), and `error` (nonzero
exit code). Use `{else}` for an alternative. Blocks can nest and restore the previous colors at `{end}`.

```text
{time:%H:%M} {fg:cyan}{folder}{if:vcs} {fg:green}({branch}){end}{if:error} {fg:red}exit {exit}{end}{reset} >
```

Set foreground and background independently with `{fg:cyan}` and
`{bg:#123456}`. Both accept six-digit RGB, `default`, or a terminal palette
name (black, red, green, yellow, blue, magenta, cyan, white), optionally
prefixed with `bright-`. Use `{reset}` to restore both defaults. DotDir resets
colors and adds a space before the command automatically.

Templates are single-line display text. Use `{{` for a literal opening brace.
DotDir never evaluates shell expressions in a template. Native shell prompts
and shell startup files remain under the shell's control.

### Contribute a prompt

Add `dotdirShellPrompts` to the `contributes` object in a package manifest.
The contribution is declarative and needs no executable entry point.

```json
{
  "contributes": {
    "dotdirShellPrompts": [
      {
        "id": "compact",
        "label": "Compact",
        "description": "Folder and optional branch",
        "template": "{folder}{if:vcs} {fg:green}{branch}{end}>"
      }
    ]
  }
}
```

Legacy declarative `extension.json` packages use the same array at top-level
`shellPrompts`. In user settings, `vscode.configuration` stores preset choices
under `dotdir.shellPromptPreset`. Each value is an extension ID followed by
`/` and the preset ID. For example, this selects Worktree everywhere except
PowerShell, which keeps its native integration default.

```json
{
  "dotdir.shellPromptPreset": {
    "*": "dotdir.shell-prompts/worktree",
    "powershell": "default"
  }
}
```

## Command completion and history

With an integrated shell ready, focus the command line and press Tab at the end
of a simple command or path. A single match fills the input. For several matches,
cycle with Tab, Shift+Tab or the arrow keys. Click or press Enter to accept a
highlighted suggestion. Press Enter with the menu closed to run the command.
Escape restores the original input while the list is open.

Up and Down recall commands submitted in this terminal. Down past the newest
entry or Escape restores your draft. DotDir keeps up to 500 commands in memory
per terminal and skips lines starting with whitespace. The shell's own history
policy is independent. Input sent directly to interactive programs is excluded.

Bundled hooks refresh a session file named by `DOTDIR_COMMANDS` at each prompt.
Its first line is PATH, followed by one command name per line. This lets DotDir
include live aliases, functions and built-ins alongside executables and local
paths. Lookup runs in the background. DotDir does not evaluate the draft or
invoke programmable completion scripts. Complex shell expressions, existing
quoted arguments and command-specific options are outside this first version.

## Command-line extensions

DotDir colors commands, quoted text, options, variables and operators while
you type. It uses the active editor theme and tolerates incomplete input.
Color is a reading aid. It does not validate a command or run the shell.

A QuickJS extension can add named locations, handle a command, or supply
suggestions and semantic colors. For example, put these two files in a
subdirectory of the profile's `extensions` directory and restart DotDir.

**extension.json**

```json
{
  "id": "example.projects",
  "name": "Projects",
  "version": "1.0.0",
  "api_version": 1,
  "main": "main.js",
  "locationAliases": { "projects": "~/projects" },
  "commandLineCommands": [{ "prefix": "project:", "command": "open" }],
  "commandLineCompletions": [{ "prefix": "project:", "command": "suggest" }],
  "commandLineHighlights": [{ "prefix": "project:", "command": "color" }]
}
```

**main.js**

```js
dotdir.registerCommandLineHandler("open", (_, event) => ({
  navigate: "@projects/" + event.argument
}))
dotdir.registerCommandLineHandler("suggest", async ({ line, cursor }) => ({
  completions: "website".startsWith(line.slice(8)) && cursor === line.length
    ? [{ start: 8, end: cursor, insertText: "website", label: "Website",
         description: "Open the website project", icon: "folder" }]
    : []
}))
dotdir.registerCommandLineHandler("color", ({ cursor }) => ({
  highlights: [{ start: 8, end: cursor, kind: "type" }]
}))
```

Try `project:w`, Tab, Enter. Adjust the example paths first. A declarative
extension can also supply just `locationAliases`. User bookmarks take precedence.

Command prefixes are literal, case-sensitive and end in a colon. Use at least
two characters before the colon. The longest prefix wins. A tie stops execution.
The execution handler receives the usual panel context and an event with
`line`, `argument`, `prefix` and `cwd`. It can return a message, panel, listing
or a folder to navigate to.

Passive handlers can also match a command word such as `git`. They receive
`{ line, cursor, cwd }` and an event whose type is `complete` or `highlight`.
**Matching drafts may contain secrets.** Install only providers you trust.
Leading whitespace suppresses passive extension requests. DotDir skips drafts
containing common command separators or substitutions. Passive replies only
supply suggestions or colors. Late replies to older drafts are ignored.

Offsets are UTF-8 bytes, with an exclusive end. JavaScript string indices
count UTF-16 units. For non-ASCII text, convert offsets before slicing or
returning ranges. The example only completes an ASCII name.
