# JSON and JSON with Comments

Catch mistakes while editing configuration files. DotDir suggests property names
and values, explains settings on hover and marks invalid values when a schema is
available.

Install and enable **JSON Language Service** in **F11 → .dir**. It runs locally
without Node.js. Settings completion and packaged schemas work offline. For
syntax coloring, install a grammar pack separately.

Try opening `.vscode/settings.json` and starting a property name. Suggestions
include settings contributed by installed extensions. Projects and extensions
can also associate schemas with other filenames.

In Restricted Mode, the service uses settings definitions and schemas supplied
by installed extensions. Trust a project only if you know its authors. Trusted
projects can also load local schemas and follow HTTPS references.
