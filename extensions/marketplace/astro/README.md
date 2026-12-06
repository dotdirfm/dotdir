# Astro for .dir

Open an Astro project, trust its folder, and open a `.astro` file. Cmd-click
(Ctrl-click on Windows and Linux) a component or a frontmatter variable to
visit its definition. Hover over props to see their types.

## Upgrading

Install the signed Astro 2.x `.dotdirext` package for your platform or the universal package.
In **F11 → Installed**, enable Astro and check that TypeScript 1.x is enabled.
Restore bundled TypeScript there if necessary. Earlier Astro packages and
standalone grammars provide highlighting only in builds without the embedded
converter. Auto prefers this provider. Choose External for Astro for VS Code.

The converter runs in a separate process for trusted projects. No Node.js or
JavaScript TypeScript SDK is required. Install project dependencies for types.

## Building

Run `cargo dist extension astro` for the executable and notices. The manual **Package Marketplace extension** workflow signs platform and universal `.dotdirext` files
when you select **astro**. Only the publisher can sign production packages.
For local verification, run `python3 scripts/package-projection.py template`
and `python3 scripts/test-installed-typescript.py --astro` after building.
The test uses a temporary key confined to the test process.

## Licenses

The grammar comes from Astro for VS Code 2.17.4 under the MIT license
in LICENSE.txt. The Rust converter uses the MIT-licensed astro2tsx in `vendor/astro2tsx`.
Each platform directory includes dependency notices and Rust standard
library notices.

Set `DOTDIR_TEST_ASTRO_VSCODE` to an Astro for VS Code VSIX path to exercise
external provider selection alongside native Astro during the install test.
