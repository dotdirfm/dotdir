# VS Code Compatibility

Use compatible VS Code extensions in DotDir. Open **F11 → Open VSX** to find
one, or install a VSIX package from disk. Each extension keeps its own settings
and can be disabled or removed independently.

Extensions that run JavaScript need a compatible Node.js runtime. DotDir can
offer to download one when a suitable installation is missing.

The standalone package requires DotDir 2.13 or a later release supporting
protocol 3. Install and enable the signed package to receive adapter updates
independently. On versions without a bundled adapter, disabling this package
stops VSIX execution. Your installed extensions keep their own entries in F11.

With DotDir 2.20 or later, version 1.0.2 routes local file changes through
DotDir’s workspace filesystem service. When an extension writes or copies a
file, DotDir stages the new contents before replacing the destination.
Earlier protocol 3 releases keep their existing file handling.

Some VS Code features are unavailable. Check **Features** on an extension's
page and review Workspace Trust if a command or language server is inactive.
