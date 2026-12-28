# WebAssembly Runtime

Install once to run signed WebAssembly extensions in DotDir. Extensions that need this runtime list it as a dependency. Each command or language server setup runs in its own short-lived process with a memory limit and a deadline.

Keep the runtime enabled while you use these extensions. You can disable it from F11 to stop dependent components. Existing syntax highlighting from Tree-sitter works independently.

Components require a trusted workspace. A language extension may also need a separate language server installed on your computer.

Version 1.2 adds argument suggestions and labeled output for Zed commands, rich completion and symbol labels, and settings shared between approved language services. In DotDir 2.38, use **F1** to choose a command and **Esc** to cancel it. A command receives no shell or file access through the argument picker.

Version 1.3 supports language extensions that ask for a reviewed GitHub release or npm tool. In DotDir 2.39 or later, **F11 → Set up server** shows the tool and required Node.js version. The server comes with the extension. Setup may download Node.js. Use **Disable bundled server** to revoke approval.
