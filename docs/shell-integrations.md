# Shell integrations

DotDir bundles Bash, Zsh and Fish hooks on Unix and a PowerShell hook for pwsh and powershell.exe. Turn off **Shell Integration**
in F9 for a conventional shell. Reopen the terminal after changing the setting.
Explicit startup arguments bypass injection. Your profile files stay untouched.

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
retains interactive input until the next prompt. The command line stays visible
and dims while the shell reports a running command. Alternate-screen programs
such as Midnight Commander also trigger this behavior without shell hooks.
With terminal focus, use arrows and Tab to navigate, and F1–F12 in alternate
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
