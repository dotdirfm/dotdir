# Material Icons for DotDir

Recognize source files, configuration, tests and framework folders at a glance.
Choose **Material Icons** in the F9 file icon theme picker for the default set,
or pick a framework variant such as **Material Icons · React** or **Material Icons · Vue**.
All artwork and associations are included. No network connection, Node installation
or VS Code adapter is needed to display the icons.

This is an unofficial DotDir port of [Material Icon Theme](https://github.com/material-extensions/vscode-material-icon-theme)
by PKief and Material Extensions. The port generates separate theme entries
for upstream icon packs and uses DotDir's file icon renderer. The accompanying
license and provenance files identify the source version and artwork.
Third-party marks belong to their respective owners. This port is independent
of the upstream project and the brands depicted.

## Customize your icons

In F1, choose **Customize File Icons** or open F9 and search for
`material-icon-theme`. DotDir 2.24 or later applies the settings as you edit
them. Pick a framework, adjust saturation, opacity or contrast, choose
grayscale, change the default file and folder colors, or hide the arrows
in Columns view. Reset a setting to restore the theme default.

For example, set these keys in workspace settings to use React in one
project, keep gray folders in another and recognize your own file names.

```json
{
  "material-icon-theme.activeIconPack": "react",
  "material-icon-theme.folders.color": "#718096",
  "material-icon-theme.contrast": 1.15,
  "material-icon-theme.files.associations": {
    "Cargo.template": "rust",
    "*.build.ts": "typescript"
  },
  "material-icon-theme.folders.customClones": [
    {
      "name": "checks",
      "base": "test",
      "color": "#90caf9",
      "lightColor": "#1565c0",
      "overlay": "git",
      "folderNames": ["checks"]
    }
  ]
}
```

Workspace settings override user settings by key. An explicit pack overrides
the selected framework theme. Exact file names take precedence over wildcard
patterns, followed by extension and language matches. Use six-digit hex
colors. Custom colors for generic files and folders leave special icons intact.
High-contrast themes use the corresponding light or dark artwork.

DotDir uses its own settings and command palette in place of VS Code commands.
Associations can reference bundled icon names or paths such as
`./icons/rust.svg`. External SVG files are excluded. Use a clone to recolor
a bundled icon. Enable logging to see the selected pack when settings load.
If another extension exposes the same settings, the selected icon theme
determines which artwork appears.

Built from [Material Icon Theme 5.41.0](https://github.com/material-extensions/vscode-material-icon-theme/tree/fc676cab6b20f7db908c22bebc518a51349bf8e0).
See `NOTICE.txt`, `LICENSE.txt` and `LICENSE-APACHE.txt` for credits and licenses.
