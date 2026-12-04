# Use VS Code extensions in DotDir

Bring familiar color themes, file icons and language tools into both panels. DotDir implements a subset of the VS Code extension API, so compatibility depends on what an extension uses.

## Check an extension before installing

Press **F11** and browse Open VSX. Search by name or paste an extension ID. Select **Features** to see its declared commands, languages and settings. DotDir flags contributions with limited or missing support.

A supported contribution does not guarantee that every runtime API an extension calls is available.

## Recreate the website screenshot

Install [DotDir Midnight](https://extensions.dotdir.dev/extension/dotdirfm/midnight) from its VSIX package. For the directory and file icons, search Open VSX for `PKief.material-icon-theme`.

In **Installed**, select each extension and apply its color or icon theme. The two choices are independent.

## Add language tools

TypeScript support comes bundled. For another language, install a compatible extension and check its README for required tools. Some extensions need Node.js or a separate language server.

Only enable executable extensions you trust. Workspace Trust can also limit what they do in an unfamiliar repository.

## Control updates

Use **F9 → DotDir → Extension updates** to change the check interval. To keep one package at its current version, turn off **Auto Update** on its extension page.

Read the [extension guide](../guide.md#extensions) for runtime installation, updates and workspace settings.
