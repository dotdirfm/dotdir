# WebAssembly Runtime

Install once to run signed WebAssembly extensions in DotDir. Extensions that need this runtime list it as a dependency. Each command or language server setup runs in its own short-lived process with a memory limit and a deadline.

Keep the runtime enabled while you use these extensions. You can disable it from F11 to stop dependent components. Existing syntax highlighting from Tree-sitter works independently.

Components require a trusted workspace. A language extension may also need a separate language server installed on your computer.
