# Virtual documents for .dir extensions

A template extension can reuse DotDir's bundled TypeScript server without
Node.js. Version 1 projects a local file into one in-memory TSX document.
The editor keeps the original path. Projected text is never saved beside it.

## Try the example

Run these commands from the repository root.

```sh
python3 scripts/package-projection.py template
python3 scripts/package-projection.py astro
```

Install the desired VSIX from `dist/` through Extensions. Enable the template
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

The [Astro package](../extensions/astro) uses
`{"version":1,"extension":"astro","builtin":"astro"}` and supplies a grammar.
This selects a converter compiled into DotDir. Packages cannot load native
libraries. An installed Astro grammar also selects this converter for
compatibility. No script enablement is needed for the built-in converter.

In trusted projects, Astro follows relative component imports, package
exports (including wildcard subpaths), and TypeScript paths from the
importer's tsconfig and its base configurations. DotDir resolves the
component on disk and rewrites its import only in the in-memory TSX.
Navigation and diagnostics use the original source positions.

Closed components must resolve inside the workspace, including after
following symlinks. The dependency scan loads at most 128 components
and 16 MiB of source. Aliases defined only in executable Vite or Astro
configuration are outside this resolver.
