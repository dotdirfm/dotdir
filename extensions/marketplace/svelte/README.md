# Svelte for .dir

Install **Svelte for .dir** from F11 and enable its **TypeScript** dependency.
Open a trusted local project. Hover over a variable, complete a member in a
template expression, or follow a component import with Cmd-click or Ctrl-click.
Unsaved edits are included. No Node process or JavaScript SDK is required.

The MIT-licensed tree-sitter-svelte-ng grammar supplies script, tag and
expression boundaries, including incomplete input. DotDir maps those ranges
into an in-memory TypeScript document. This keeps the provider small and
avoids running the project's Svelte compiler or preprocessors.

The first version covers JS and TS scripts, module scripts, basic if and each
blocks, PascalCase components, legacy exported props, typed $props and common
Svelte 5 runes. Rune types are approximations. Module and instance declarations
share a scope. Complex blocks, directives, slots, stores, reactive transforms,
CSS, preprocessors and SvelteKit-generated types can give incomplete results.
Install project dependencies and generate route types separately where needed.

Auto prefers this provider for Svelte files. To use Svelte for VS Code for
framework-specific checks, enable it and set editor.typescriptProvider to
external under the [svelte] language override. Disable the native package
to return to the external provider on older DotDir builds. Use a build with
the native component resolver for extensionless aliases.
