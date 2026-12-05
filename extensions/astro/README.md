# Astro for .dir

Open an Astro project, trust its folder, and open a `.astro` file. Cmd-click
(Ctrl-click on Windows and Linux) a component or a frontmatter variable to
visit its definition. Hover over props to see their types.

This package supplies syntax highlighting and selects DotDir's native Astro
converter. Language features require a DotDir build with virtual document
support (after 2.1.1). Older builds can still use the grammar. Leave the
TypeScript provider on Auto. Project dependencies supply framework types.

The grammar is from Astro for VS Code 2.17.4, distributed under the included
MIT license. No Node.js extension host or JavaScript TypeScript SDK is needed.
