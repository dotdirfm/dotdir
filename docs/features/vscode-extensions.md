# Use VS Code extensions in DotDir

Bring familiar color themes, file icons and language tools into both panels. DotDir implements a subset of the VS Code extension API, so compatibility depends on what an extension uses.

## Check an extension before installing

Press **F11** and browse Open VSX. Search by name or paste an extension ID. Select **Features** to see its declared commands, languages and settings. DotDir flags contributions with limited or missing support.

A supported contribution does not guarantee that every runtime API an extension calls is available.

## Recreate the website screenshot

Press **F11** and select **.dir**. The browser also has **Open VSX** and **Installed** tabs.

[![The Extensions dialog with the .dir extensions button beside Browse extensions](images/f11.png)](images/f11.png)

Select **DotDir Midnight** and click **Install**.

[![DotDir Midnight in the .dir catalog with the Install button visible](images/extensions.png)](images/extensions.png)

If your version has no **.dir** button, download [DotDir Midnight](https://extensions.dotdir.dev/extension/dotdirfm/midnight) and open the downloaded `.dotdirext` package in DotDir or choose **F11 → Install from File…**.

For the directory and file icons, search Open VSX for `PKief.material-icon-theme`.

In **Installed**, select each extension and apply its color or icon theme. The two choices are independent.

## Add language tools

For TypeScript and JavaScript, install **TypeScript and JavaScript for .dir** from **F11 → .dir**. It runs without Node.js.

For other languages, check the extension README for required tools. Some extensions need Node.js or a separate language server.

Only enable executable extensions you trust. Workspace Trust can also limit what they do in an unfamiliar repository.

## Control updates

Use **F9 → DotDir → Extension updates** to change the check interval. To keep one package at its current version, turn off **Auto Update** on its extension page.

Read the [extension guide](../guide.md#extensions) for runtime installation, updates and workspace settings.

For centrally managed installations, see the [enterprise policy deployment preview](enterprise.md).
