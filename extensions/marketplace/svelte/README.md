# Svelte for .dir

Follow a component import, inspect a prop or complete an expression in a Svelte
template. Results include unsaved edits.

Enable **TypeScript** alongside Svelte and open a trusted local project. Install
project dependencies and generate SvelteKit route types if needed. Use **Cmd-click**
on macOS or **Ctrl-click** on Windows and Linux to follow a definition.

## Coverage

Supports JavaScript and TypeScript scripts, basic if and each blocks, PascalCase
components, exported props, typed `$props` and common Svelte 5 runes. Rune types are
approximate. Complex directives, slots, stores and reactive transforms can give
incomplete results.

The native provider uses the MIT-licensed tree-sitter-svelte-ng grammar and runs
without Node.js. For compiler-specific checks, enable Svelte for VS Code and choose
**External** for **editor.typescriptProvider** under `[svelte]`.
