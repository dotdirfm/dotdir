# Zed extension sources

## Registry decision

DotDir has no confirmed permission to use Zed's hosted marketplace as a third-party client. The [terms](https://zed.dev/terms) and [product terms](https://zed.dev/terms/zed) distinguish access to services from open-source licenses. A working endpoint establishes technical reachability only. Keep hosted search, download, polling and proxying off. Before changing this decision, obtain documented permission covering client distribution, authentication, rate limits, caching and attribution. Record the answer and review it against the then-current terms.

The pilot uses a local list of reviewed revisions. Installations fetch the extension data from upstream repositories. Optional Just and Nginx parser downloads come from a pinned DotDir commit. An update requires a new review and digest. [Zed's license requirements](https://zed.dev/docs/extensions/publishing/license-requirements) cover multiple licenses and exclude external tools. A listing is insufficient evidence for reuse.

## Import a source folder or GitHub repository

In **F11 → Filter → Zed**, choose **Import Zed Extension…**. Enter the absolute path of a folder containing extension.toml or a public https://github.com/owner/repository URL. You can append `/tree/` and a full commit SHA. Otherwise DotDir resolves HEAD once. A local folder works offline.

Review the source and contributions before choosing **Install**. Cancel discards the snapshot. DotDir installs the previewed bytes under `zed-import.<id>`. Look under **Installed** to enable snippets or uninstall the package. Imports receive no automatic registry updates. Import a newer version explicitly. Local installation and marketplace policies apply.

The importer reads schema version 1, language filename associations in languages/*/config.toml, JSON snippets, JSON color themes and a single icon theme family with package-local SVG files. It retains source information and root license notices. It skips build scripts, executable components, unapproved parsers, queries and server registrations. Use the reviewed catalog for parser support. Importing for personal use does not authorize redistribution.

## Executable components

The [signed component worker](wasm-extensions.md#signed-components) can run a limited set of Zed API 0.7.0 operations. Only separately reviewed, signed DotDir packages can register these commands and language servers. The interoperability test builds pinned HTML extension source locally. It adds no executable to the catalog and makes no requests to Zed's hosted registry.

## Reviewed inputs

The first five rows below use the [MIT license](https://opensource.org/license/mit). Retain the full copyright and permission notices alongside the installed files, including converted data. Review each new version for additional asset licenses. No endorsement or trademark rights are assumed.

| Input | Upstream license at reviewed revision | Scope |
| --- | --- | --- |
| Catppuccin | [2021 Catppuccin](https://github.com/catppuccin/zed/blob/4314cb05c74d141b7962290a41d6087e8c0ad02f/LICENSE) | Theme data |
| Catppuccin Icons | [2021 Catppuccin](https://github.com/catppuccin/zed-icons/blob/f695ec0d81d53d6776471c3d3cad702cf11670e3/LICENSE) | Mappings and SVGs |
| Icon source | [Catppuccin and thang-nm](https://github.com/catppuccin/vscode-icons/blob/b6915da9f6889b683a110aa747de96c2820a537d/LICENSE) | Additional notice for generated icons |
| Rust Snippets | [2025 Bobby Mannino](https://github.com/bobbymannino/rust-snippets-for-zed/blob/e41a43f39f507930c10236237b349a22ac51afa0/LICENSE) | Rust snippets |
| Make | [2024 Caius Durling](https://github.com/caius/zed-make/blob/f7c5052790c20b4ec2aad87f28fc85860d151443/LICENSE) | Config and queries |
| Justfile | [MIT, Jack Taylor](https://github.com/jackTabsCode/zed-just/blob/e14f689c9b7fe06bc3c25cda07b590f28482d5f1/LICENSE) | Config, highlight, indentation and outline queries |
| Nginx | [Apache-2.0](https://github.com/d1y/nginx-zed/blob/f9f48469d5234768482e8282562b2f5fcbce2ef5/LICENSE) | Config and highlighting |
| tree-sitter-make | [2021 Alexandre A. Muller](https://github.com/tree-sitter-grammars/tree-sitter-make/blob/5e9e8f8ff3387b0edcaa90f46ddf3629f4cfeb1d/LICENSE) | Parser v1.1.1 and upstream highlights |

Exclude screenshots, branding assets, build scripts, language servers and executable extension code. A future mirror would need its own provenance, licensing and notice checks for every artifact and dependency before distribution.

## Marketplace collections

An enabled declarative DotDir extension can add a curated F11 filter using its own ID. List one to eight distinct package IDs. The host chooses each package's provider, resolves the release and enforces the usual installation policy. Collections cannot specify URLs, override another publisher or install packages silently. A private marketplace takes precedence over public providers and collections.

```yaml
format: 1
api_version: 1
id: demo.favorites
name: Favorites
runtime: declarative
version: '1.0.0'
contributes:
  marketplaceCollection: [dotdirfm.git, dotdirfm.rust, dotdirfm.typescript]
```

## Using the reviewed catalog

Open **F11 → Filter → Zed**. Select Catppuccin or Catppuccin Icons, install the package, then use the theme chooser on its details page. The importer maps editor and workbench colors, syntax scopes and file and folder icons to DotDir. Some Zed-specific styles have no matching DotDir setting.

Install and enable Rust Snippets, open a Rust document for editing, then press F1 and search for a prefix such as `let-vec`. Select the snippet and use Tab to move through its placeholders.

Update checks consult the reviewed versions included in DotDir. There is no background polling of upstream repositories. Remove an imported package from **F11 → Filter → Installed**. Managed marketplace configurations exclude the upstream catalog.

## Justfile and Nginx

Enable **Justfile** or **Nginx** under **F11 → Filter → Zed**. F3 and F4 share highlighting. In F4, use Go to Symbol to find recipes and Nginx blocks. Just registers Justfile names and .just files. Nginx matches nginx.conf and leaves other .conf files alone. DotDir adds bracket queries for both and indentation and outline queries for Nginx. Disable or remove a package to fall back to other available grammars.

The [optional parser archives](../extensions/zed-parsers/README.md) include original sources, notices and rebuild instructions. Follow the parser repositories’ license files (Apache-2.0 for Just, GPL-3.0-or-later for Nginx) despite MIT package metadata. The catalog pins source revisions, download hashes and all six installed assets per grammar.

The Just guest can download and install just-lsp. The Nginx guest expects nginx-language-server on PATH. Neither executable nor the associated guest runs through this passive importer.

## Makefiles

Install and enable **Make** under **F11 → Filter → Zed**. Open a Makefile or a file ending in `.mk` or `.mak`. F3 and F4 use the same highlighting engine. In the editor, press Enter after a target for recipe indentation. Use **Go to Symbol in File** to jump to targets. DotDir prefers an existing language server for symbols. This package runs no language server, build command or Zed extension component.

The importer downloads the pinned parser from the [tree-sitter-make v1.1.1 release](https://github.com/tree-sitter-grammars/tree-sitter-make/releases/tag/v1.1.1). The installed package uses the same [grammar contribution](wasm-extensions.md#tree-sitter-grammars) as a DotDir-authored package. Removing or disabling the extension removes its parser registration on the next inventory refresh.

## Language components in the .dir marketplace

From DotDir 2.37, install these packages from **F11 → Filter → .dir** with the shared WebAssembly Runtime 1.1. In a trusted project, use an existing server executable or choose **Set up server** on the installed package to approve its signed offline script. The language server is a local process that can load project code. The [component broker](wasm-extensions.md#optional-zed-language-server-grants) applies to the Wasm guest.

| Package | Guest source with Zed SDK 0.7.0 | Included server | Verified use |
| --- | --- | --- | --- |
| CSS | [DotDir adapter](../extensions/marketplace/css/guest/src/lib.rs) | [vscode-langservers-extracted 4.10.0](https://www.npmjs.com/package/vscode-langservers-extracted/v/4.10.0) | Complete CSS properties. Also registers SCSS and Less. |
| Dockerfile | [Upstream 0.3.0](https://github.com/zed-extensions/dockerfile/tree/b7654306705893d3617565443e1156ff956aacbe) | [dockerfile-language-server-nodejs 0.15.0](https://www.npmjs.com/package/dockerfile-language-server-nodejs/v/0.15.0) | Complete Dockerfile instructions. No debugger, Docker Compose or Go server. |
| Tailwind CSS | [DotDir adapter](../extensions/marketplace/tailwindcss/guest/src/lib.rs) | [@tailwindcss/language-server 0.16.0](https://www.npmjs.com/package/@tailwindcss/language-server/v/0.16.0) | Complete utility classes in Tailwind 3.4.17 and custom CSS-first utilities in Tailwind 4.1.18. Requires an active primary language service. |
| Biome | [DotDir adapter](../extensions/marketplace/biome/guest/src/lib.rs) | External Biome CLI 2.x | Diagnostics and dynamically registered formatting in trusted Biome projects. |
| Emmet | [DotDir adapter](../extensions/marketplace/emmet/guest/src/lib.rs) | [@olrtg/emmet-language-server 2.8.1](https://www.npmjs.com/package/@olrtg/emmet-language-server/v/2.8.1) | Expand HTML and CSS abbreviations alongside the primary language service. |
| Docker Compose | [DotDir adapter](../extensions/marketplace/docker-compose/guest/src/lib.rs) | [@microsoft/compose-language-service 1.0.0](https://www.npmjs.com/package/@microsoft/compose-language-service/v/1.0.0) | Complete service properties in compose and docker-compose YAML files, including overrides. |

For Biome, install the CLI on PATH or set `biome.server.path` in user settings. DotDir 2.40 supports its dynamic formatter registration. The [reference implementation](https://github.com/biomejs/biome-zed/tree/23fe34e40fc8e3442b4bfbb1bc666b2da756ab06) (MIT) installs dependencies or executes workspace binaries. The independent adapter uses the host-approved CLI and starts alongside a primary service only when a Biome config or nearest package dependency matches. Run `python3 scripts/test-language-server.py biome` with Biome 2 on PATH to verify diagnostics and formatting.

Use DotDir 2.38 or newer for Emmet and Compose. Both use independent Apache-2.0 adapters and MIT servers. [Upstream Emmet 0.0.15](https://github.com/zed-extensions/emmet/tree/aa6ce76eda5cc267d0f8a54a8199fb0f104ec638) (Apache-2.0) expects host npm installation and Node discovery. [Upstream Compose 0.1.0](https://github.com/eth0net/zed-docker-compose/tree/e55a2aeefc6a7c1beb67ee31c4b3c48cfa97783e) (MIT) also targets SDK 0.0.6. The replacements use only the approved server and scoped settings. Disabling either companion leaves the primary service in place.

CSS and Tailwind are built into Zed. The two independent adapters use its public SDK. The Dockerfile Rust sources are pinned by digest, with a standalone build manifest. Guests use Apache-2.0. All three npm server packages declare MIT. The package builder collects Rust and JavaScript dependency notices, including Tailwind’s third-party notices and the original Dockerfile server license. The CSS package also includes Microsoft's license for the extracted VS Code code. All three use a signed script for Node.js 22.15 or later.

The [Tailwind companion](../extensions/marketplace/tailwindcss/README.md) activates for HTML, CSS, JSX, TSX, Vue, Svelte and Astro files in trusted projects. A Tailwind configuration or a direct `tailwindcss` dependency in the nearest package selects the root. The language server discovers v4 CSS entrypoints containing `@import "tailwindcss"` within that root. The desktop does no recursive CSS search. The signed JavaScript scan helper can load the project's own Oxide module. The package uses the JavaScript watcher and ships no native Node add-ons.

To reproduce the builds with Node.js 24 and the pinned Rust toolchain, run the following from the repository root. No signing key or Zed marketplace connection is needed.

```sh
rustup target add wasm32-wasip2
for name in html css dockerfile tailwindcss emmet docker-compose; do
  python3 scripts/build-language-component.py "$name"
done
```

## Reviewing upstream changes

Use **Actions → Component compatibility → Run workflow** to compare sources and check the reviewed packages on Linux, macOS and Windows. The Linux server job runs the same offline smoke tests as packaging. The monthly run on the first day of each month checks sources and offline review fixtures only. Pull requests exercise the reviewed code and fixtures without depending on live upstream comparisons.

For a local, read-only report, run `python3 scripts/component_review.py --out /tmp/zed-review` with Python 3.11 or newer. Run `python3 scripts/test-component-review.py -v` for offline tests. The report uses public GitHub sources, crates.io and npm. It never uses Zed's hosted marketplace. Candidates are data only. The tool does not update pins, execute candidate code, install or publish packages.

- Open `review.md` for the summary and `review.json` for the exact revisions, upstream URLs, hashes and declaration changes. GitHub comparisons use the repository head, which may have changed without a version bump. The Make parser uses the latest published release. The SDK and direct npm tools, including test dependencies, use stable releases. Keep the Tailwind 3 fixture when checking newer versions.
- For each review, inspect the source diff and any new host calls, permissions, server declarations and notices. GitHub archives include notice hashes. The HTML check reads the packaged source, manifest and license from the monorepo. The registry comparisons use declared licenses and integrity metadata, so review all dependency notices again when a package digest changes. An unchanged manifest cannot establish unchanged behavior.
- Treat missing releases, moved tags, changed pinned bytes and failed tests as blockers. A rate limit means the check is incomplete. Retry it later. Untested rows mean the corresponding job did not run.
- After human review, propose a pin change in a separate PR. Rebuild the guest and offline server, run the component matrix and server probes on the proposed pins, then review the resulting notices before approving distribution.

## Debug adapters

Signed Zed SDK 0.7.0 command components can register stdio adapters in DotDir 2.40 with WebAssembly Runtime 1.4. Enable the package, install its adapter on PATH outside the project, configure the target and run the contributed command in a trusted workspace. Each invocation asks for approval. Use **Debug Sessions** in F1 to see output and stack frames, step, resume or disconnect. A dismissed prompt never starts a process.

Example manifest excerpt for a package containing the [C# guest 1.3.0](https://github.com/zed-extensions/csharp/tree/268591cef0faf367018b5a410333b72a43ccd665) (Apache-2.0). The integration test builds it from source. It is not part of the passive catalog.

```yaml
permissions: [context, debugging]
dependencies:
  dotdirfm.wasm-runtime: ^1.4.0
native:
  protocol: 1
  capabilities: [commands]
  component:
    world: zed@0.7.0
    debugAdapters:
      - command: start
        id: netcoredbg
        binary: netcoredbg
        args: [--interpreter=vscode]
        setting: demo.launch
contributes:
  guestCommands:
    - { id: start, title: Debug with netcoredbg }
  configuration:
    properties:
      demo.launch:
        type: object
        default: {}
```

Set `demo.launch` to an object such as `{"request":"launch","program":"/project/bin/Demo.dll","stopOnEntry":true}` or `{"request":"attach","processId":1234}`. A declared `locators: [example]` permits `{"request":"locator","locator":"example","task":{"label":"Demo","command":"demo"}}`. Locators can return a direct launch scenario or resolve a prebuilt target through a template. The host never executes the task. Locators that invoke external processes, such as the C# locator's MSBuild query, are denied. Use an explicit DLL path for C#. TCP, reverse requests, environment injection into the adapter, guest-selected adapter arguments and automatic installs are unsupported.

For the upstream test, check out the pinned C# revision outside this tree. From DotDir run `cargo build --manifest-path /path/to/csharp/Cargo.toml --release --locked --target wasm32-wasip2`, then set `DOTDIR_TEST_ZED_DAP` to its built zed_csharp.wasm and run `cargo test --locked -p dotdir-wasm --features components --test components upstream_debug -- --ignored`. To test the actual adapter, set `DOTDIR_TEST_DEBUG_PROGRAM` to a local test DLL with debug symbols and run `cargo test --locked -p dotdir --lib real_dap_session -- --ignored --nocapture`. The latter test executes the DLL.
