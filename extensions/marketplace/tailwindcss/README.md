# Tailwind CSS for DotDir

Complete Tailwind utility classes alongside the HTML or CSS language server.

Enable the HTML or CSS extension too. In a trusted Tailwind project with a `tailwind.config.js`, `.cjs`, `.mjs` or `.ts` file, type `bg-re` in an HTML class attribute. The companion adds utilities like `bg-red-500` alongside ordinary completions. It also attaches to CSS files. This release targets config-based projects, tested with Tailwind 3.4.17. CSS-first v4 discovery and native scanning are outside this release.

## Setup

Install and enable this extension in **F11 → .dir** with the shared WebAssembly Runtime 1.1 or later. Open a trusted project in DotDir 2.37 or newer.

DotDir looks for `tailwindcss-language-server` on your PATH. To override discovery, set `tailwindCSS.server.path` in user settings to the absolute path of an executable. Otherwise use **Set up server** in F11 to approve the included server for this version. Setup uses Node.js 22.15 or newer and may offer a verified Node.js download. You can revoke permission with **Disable bundled server**.

The language server runs as a local process and may load workspace code. Only trust projects whose contents you know.

## Source and notices

DotDir provides the WebAssembly adapter for Zed SDK 0.7.0. This is independent of the built-in adapter in the Zed editor. The optional server uses [@tailwindcss/language-server 0.16.0](https://www.npmjs.com/package/@tailwindcss/language-server/v/0.16.0) (MIT). The package includes dependency and Rust notices. Installation uses the DotDir marketplace.
