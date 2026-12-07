# Vue for .dir

Install **Vue for .dir** in F11 and enable the native **TypeScript** dependency.
Open a trusted Vue 3 project. Hover over a script variable in a template,
complete a member, or follow a PascalCase component import with Cmd-click
or Ctrl-click. Component files stay on disk in their original format. The
TypeScript server sees a mapped document in memory, including unsaved edits.

The provider uses the MIT-licensed tree-sitter-vue-next grammar to locate
scripts, tags, directives and interpolations even while typing. It runs
without Node.js and does not execute the project's Vue compiler or plugins.
Install the project's dependencies for types imported from Vue and other packages.

## Scope

- JavaScript and TypeScript in script and script setup blocks, template
  interpolations, bound attributes, event expressions and basic v-if and v-for.
- Typed defineProps, common runtime prop declarations, typed defineEmits calls
  and simple template unwrapping for ref, shallowRef and computed variables.
- Relative component imports, package exports and tsconfig aliases within the
  project. Use explicit .vue suffixes with older DotDir builds.

Macro types approximate the compiler. Imported prop types may require explicit
access through the props object. Complex defaults, conditional types, aliases,
Options API instance bindings, kebab-case components, scoped slots, multiple
loop bindings, custom directives and event listener validation are incomplete.
External scripts, template preprocessors, CSS tooling, formatting and framework
code generation are outside this version.

Auto prefers the native provider. To use a separate Vue language extension,
enable it and choose External for editor.typescriptProvider under the [vue]
language override. On older builds, disable the native Vue package to switch.
