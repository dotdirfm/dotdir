# Vue for .dir

Trace a Vue 3 template expression back to its script, inspect prop types or follow an
imported component. Unsaved edits are included.

Enable **TypeScript** alongside Vue, install project dependencies and open a trusted
local project. Use **Cmd-click** on macOS or **Ctrl-click** on Windows and Linux to
follow a definition.

## Coverage

Supports JavaScript and TypeScript in script and script setup blocks, template
expressions, basic `v-if` and `v-for`, PascalCase component imports and common props,
emits and ref patterns.

Complex macros, Options API bindings and scoped slots can give incomplete results. The
native provider uses the MIT-licensed tree-sitter-vue-next grammar without running
Node.js or project compiler plugins.

For another Vue language provider, enable it and choose **External** for
**editor.typescriptProvider** under `[vue]`.
