# Astro for .dir

Open an Astro project, trust its folder, and open a `.astro` file. Cmd-click
(Ctrl-click on Windows and Linux) a component or a frontmatter variable to
visit its definition. Hover over props to see their types.

Astro 1.1 requires `dotdirfm.typescript` 1.x. In **F11 → Installed**, select
Astro and choose **Manage dotdirfm.typescript** to enable the provider. If you
removed it, choose **Restore bundled TypeScript** or install a signed VSIX.
Installing Astro never silently enables or downloads another extension.

This package supplies syntax highlighting and selects DotDir's native Astro
converter. Language features require a DotDir build with virtual document
support (after 2.1.1). Older builds can still use the grammar. Leave the
TypeScript provider on Auto. Project dependencies supply framework types.

The grammar is from Astro for VS Code 2.17.4, distributed under the included
MIT license. No Node.js extension host or JavaScript TypeScript SDK is needed.
