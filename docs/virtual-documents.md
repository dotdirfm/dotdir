# Virtual documents for .dir extensions

A template extension can reuse DotDir's installed native TypeScript server without
Node.js. Version 1 projects a local file into one in-memory TSX document.
The editor keeps the original path. Projected text is never saved beside it.

## Try the example

Run these commands from the repository root.

```sh
python3 scripts/package-projection.py template
```

Install the `.dotdirext` package from `dist/` through Extensions. Enable the template
example explicitly. In a trusted project, save this as `demo.ddtemplate` and
Cmd-click or Ctrl-click the second occurrence of `greeting`.

```text
{{ const greeting = "hello"; console.log(greeting) }}
```

## Declare a provider

Add this contribution to a VSIX package.json. A projection-only extension
does not need a Node entry point.

```json
{
  "contributes": {
    "dotdirVirtualDocuments": [
      { "version": 1, "extension": "ddtemplate", "script": "project.js" }
    ]
  }
}
```

The extension is a lowercase suffix without a dot. Use a unique suffix.
Existing JavaScript and TypeScript suffixes are reserved. DotDir rejects
conflicting registrations and reports the package error.

The script is a synchronous function expression. It receives the basename
and the current source string, including unsaved changes. Return an object
with `text` and `spans`. Each span is
`[sourceStart, generatedStart, length]` in JavaScript UTF-16 code units.
Both slices must match exactly. Omit generated helpers. Source text can be
reused at multiple generated positions. Generated spans cannot overlap.
See [the example converter](../examples/template-projection/project.js).

DotDir maps navigation, hover, diagnostics and completion edits back to the
source. It drops ambiguous edits, stale replies and unmapped diagnostics.
Formatting, rename, multiple outputs and custom dependency discovery are
outside version 1.

## Execution and permissions

DotDir checks package policy, profile enablement and workspace trust.
Each conversion gets a fresh QuickJS realm with no host filesystem, network,
Node or module loader. The generated TSX is analyzed by the trusted project's
TypeScript server, which can resolve imports. Only enable providers you trust.
The interpreter limits are not OS process isolation.

The script limit is 512 KiB, input 2 MiB, output JSON 4 MiB and 65,536 spans.
The VM has a 32 MiB heap limit and 512 KiB stack limit. Its interrupt handler
checks a 250 ms deadline and cancellation on edit or close. Conversion runs
on the language worker after the normal edit debounce or before a query.

## Native Astro

Install and enable [Astro for .dir 2.x](../extensions/marketplace/astro) in F11.
It requires the TypeScript 1.x provider. If you used the old built-in
converter or installed only a grammar, upgrade the extension. Grammar files
alone provide highlighting. Choose External to use Astro for VS Code instead.

Signed .dir providers can declare
`{"version":1,"extension":"astro","native":true}` in
`contributes.dotdirVirtualDocuments`. DotDir verifies the package identity,
publisher signature, protocol and platform executable digest. Native code
runs with your user permissions. Enable only providers you trust.

Each request launches the provider with `--dotdir-project-v1`. Standard
input carries a JSON pair of basename and source text. Standard output
returns a JSON pair containing an array with one TSX output and its metadata.
Ranges use UTF-8 byte offsets. See the serializable types in
[projection.rs](../crates/dotdir-core/src/projection.rs).
The host limits source to 8 MiB, output to 64 MiB and runtime to ten seconds.
Cancellation stops the child. A later conversion starts a fresh process.

In trusted projects, Astro follows relative component imports, package
exports (including wildcard subpaths), and TypeScript paths from the
importer's tsconfig and its base configurations. DotDir resolves the
component on disk and rewrites its import only in the in-memory TSX.
Navigation and diagnostics use the original source positions.

Closed components must resolve inside the workspace, including after
following symlinks. The dependency scan loads at most 128 components
and 16 MiB of source. Aliases defined only in executable Vite or Astro
configuration are outside this resolver.
