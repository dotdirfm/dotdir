# Emmet

Type `ul>li*3` in HTML or `m10` in a CSS rule. Open completions and accept the expansion to insert three list items or `margin: 10px;`. The original language server continues to provide its own results.

Install **Emmet (Zed)** and enable an HTML or CSS language service in a trusted project. SCSS and Less work with the CSS service too. DotDir installs the shared WebAssembly Runtime. Use **Set up server** to approve the included server with Node.js 22.15 or later. No project installation is needed. Alternatively, put `emmet-language-server` on PATH or set `emmet.server.path` to an absolute executable in user settings.

**Disable bundled server** revokes approval. The server runs as a local process. Only trust projects whose contents you know.

## Sources and notices

DotDir's Apache-2.0 guest uses Zed SDK 0.7.0. The package includes [Emmet Language Server 2.8.1](https://github.com/olrtg/emmet-language-server) under MIT. Dependency and Rust notices accompany the package.
