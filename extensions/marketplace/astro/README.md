# Astro for .dir

Follow a component import from an Astro page to its source. Hover over props, complete
expressions and navigate variables in frontmatter while editing the original `.astro`
file.

Enable **TypeScript** alongside Astro, install project dependencies and open a trusted
local project. Use **Cmd-click** on macOS or **Ctrl-click** on Windows and Linux to
follow a definition. Package exports and TypeScript path aliases are supported.

The native provider works without Node.js. To use Astro for VS Code instead, enable it
and choose **External** for **editor.typescriptProvider** under the `[astro]`
override.

The grammar comes from Astro for VS Code 2.17.4 under the MIT license. The converter
uses the MIT-licensed astro2tsx.
