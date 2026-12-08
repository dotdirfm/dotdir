# VS Code Compatibility

Use compatible VS Code extensions in DotDir. Open **F11 → Open VSX** to find
one, or install a VSIX package from disk. Each extension keeps its own settings
and can be disabled or removed independently.

Extensions that run JavaScript need a compatible Node.js runtime. DotDir can
offer to download one when a suitable installation is missing.

DotDir 2.12 includes this compatibility layer. Install this signed package to
update it independently. Disable the package to return to the bundled copy.
Your installed extensions keep their own entries in F11.

Some VS Code features are unavailable. Check **Features** on an extension's
page and review Workspace Trust if a command or language server is inactive.
