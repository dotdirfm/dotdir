# Shell integrations

DotDir bundles Bash and Zsh startup hooks on Unix. Turn off **Shell Integration**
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
    {"executables": ["mybash"], "startup": "bash", "script": "hook.bash"}
  ]
}
```

The executable is matched by basename. The startup adapter selects the launch
mechanism (Bash rcfile or Zsh startup directory). See the bundled scripts in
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
The shell echoes each command once and retains interactive input until the next
prompt. DotDir follows a directory change in the original local panel. When you
change panels, the next command switches the shell directory first. That switch
can appear in native shell history. Extension terminals keep their own prompts.
Turn off **Integrated Shell Prompt** in F9 and reopen the shell to keep the usual
prompt and integration events together.

Scripts receive `@MODE@` as `integrated` or `normal`. Only in integrated mode,
clear the primary prompt and emit `DotDir;@KEY@;ready` after the status record.
Keep continuation prompts visible.
