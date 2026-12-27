# Tailwind CSS for DotDir

Complete Tailwind utility classes in HTML, CSS, JSX, TSX, Vue, Svelte and Astro.

## CSS-first projects (Tailwind v4)

Install Tailwind in the project and declare `tailwindcss` in the nearest `package.json`. In your CSS entrypoint, for example `src/styles/app.css`, add your theme.

```css
@import "tailwindcss";
@theme {
  --color-dotdir: #ea9822;
}
```

Open an HTML file in the same package and type `bg-dot` inside a class attribute. You should see `bg-dotdir`. The same utility is available in CSS after `@apply`. The server finds the stylesheet on disk, so save it first. You can open the HTML file directly without opening the stylesheet.

## Config-based projects (Tailwind v3)

DotDir also recognizes `tailwind.config.js`, `.cjs`, `.mjs`, `.ts`, `.cts` and `.mts`. Try typing `bg-re` in an HTML class attribute to complete `bg-red-500`.

## Setup

Install this extension and the shared WebAssembly Runtime 1.1 or later in **F11 → .dir**. Enable the primary language service for the files you edit and trust the project. For example, use the TypeScript extension for TSX and type `className="bg-dot"` to try the theme above. For Vue, Svelte or Astro, enable the corresponding framework extension too. CSS-first discovery requires a DotDir build with npm dependency discovery and signed helper support.

DotDir looks for `tailwindcss-language-server` on your PATH. To override discovery, set `tailwindCSS.server.path` in user settings to the absolute path of an executable. Otherwise use **Set up server** in F11 to approve the included server for this version. Setup uses Node.js 22.15 or newer and may offer a verified Node.js download. You can revoke permission with **Disable bundled server**.

The language server runs as a local process and may load workspace code. Its signed scanner helper uses the project’s own `@tailwindcss/oxide` when available. Only trust projects whose contents you know.

## Source and notices

DotDir provides the WebAssembly adapter for Zed SDK 0.7.0. This is independent of the built-in adapter in the Zed editor. The optional server uses [@tailwindcss/language-server 0.16.0](https://www.npmjs.com/package/@tailwindcss/language-server/v/0.16.0) (MIT). The package includes dependency and Rust notices. Installation uses the DotDir marketplace.
