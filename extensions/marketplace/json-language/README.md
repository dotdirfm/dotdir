# JSON, JSON with Comments and JSON Lines

Catch mistakes while editing configuration files. DotDir suggests property names
and values, explains settings on hover and marks invalid values when a schema is
available. Duplicate object keys are reported as errors, and property completion
does not offer keys already present in the current object.

Install and enable **JSON Language Service** in **F11 → .dir**. It runs locally
without Node.js. Settings completion and packaged schemas work offline. For
syntax coloring, install a grammar pack separately.

Try opening `.vscode/settings.json` and starting a property name. Suggestions
include settings contributed by installed extensions. Projects and extensions
can also associate schemas with other filenames.

Schema Store automatically associates schemas with known JSON files such as
`package.json`, `tsconfig.json` and `composer.json`. DotDir refreshes the catalog in
the background and caches catalog and schema documents under its cache
directory. An explicit `$schema` or an extension-contributed association takes
precedence over Schema Store.

JSON Lines files (`.jsonl` and `.ndjson`) are validated one record per line.
Each line has its own duplicate-key checks, schema validation and completion, so
a key used in one record does not hide the same key in the next.

In Restricted Mode, the service uses settings definitions, schemas supplied by
installed extensions, and already cached Schema Store schemas. Trust a project
only if you know its authors. Trusted projects can also load local schemas and
follow new HTTPS references. A relative `$schema` path resolves next to the
document, including local meta-schemas used to edit JSON Schema files.
