# Zed extension sources

## Registry decision

DotDir has no confirmed permission to use Zed's hosted marketplace as a third-party client. The [terms](https://zed.dev/terms) and [product terms](https://zed.dev/terms/zed) distinguish access to services from open-source licenses. A working endpoint establishes technical reachability only. Keep hosted search, download, polling and proxying off. Before changing this decision, obtain documented permission covering client distribution, authentication, rate limits, caching and attribution. Record the answer and review it against the then-current terms.

The pilot uses a local list of reviewed revisions. Installations fetch individual sources directly from their upstream repositories. DotDir operates no mirror. An update requires a new review and digest. [Zed's license requirements](https://zed.dev/docs/extensions/publishing/license-requirements) cover multiple licenses and exclude external tools. A listing is insufficient evidence for reuse.

## Executable components

The [signed component worker](wasm-extensions.md#signed-components) can run a limited set of Zed API 0.7.0 operations. Only separately reviewed, signed DotDir packages can register these commands and language servers. The interoperability test builds pinned HTML extension source locally. It adds no executable to the catalog and makes no requests to Zed's hosted registry.

## Reviewed inputs

All rows below use the [MIT license](https://opensource.org/license/mit). Retain the full copyright and permission notices alongside the installed files, including converted data. Review each new version for additional asset licenses. No endorsement or trademark rights are assumed.

| Input | Upstream license at reviewed revision | Scope |
| --- | --- | --- |
| Catppuccin | [2021 Catppuccin](https://github.com/catppuccin/zed/blob/4314cb05c74d141b7962290a41d6087e8c0ad02f/LICENSE) | Theme data |
| Catppuccin Icons | [2021 Catppuccin](https://github.com/catppuccin/zed-icons/blob/f695ec0d81d53d6776471c3d3cad702cf11670e3/LICENSE) | Mappings and SVGs |
| Icon source | [Catppuccin and thang-nm](https://github.com/catppuccin/vscode-icons/blob/b6915da9f6889b683a110aa747de96c2820a537d/LICENSE) | Additional notice for generated icons |
| Rust Snippets | [2025 Bobby Mannino](https://github.com/bobbymannino/rust-snippets-for-zed/blob/e41a43f39f507930c10236237b349a22ac51afa0/LICENSE) | Rust snippets |
| Make | [2024 Caius Durling](https://github.com/caius/zed-make/blob/f7c5052790c20b4ec2aad87f28fc85860d151443/LICENSE) | Config and queries |
| tree-sitter-make | [2021 Alexandre A. Muller](https://github.com/tree-sitter-grammars/tree-sitter-make/blob/5e9e8f8ff3387b0edcaa90f46ddf3629f4cfeb1d/LICENSE) | Parser v1.1.1 and upstream highlights |

Exclude screenshots, branding assets, build scripts, language servers and executable extension code. A future mirror would need its own provenance, licensing and notice checks for every artifact and dependency before distribution.

## Marketplace collections

An enabled declarative DotDir extension can add a curated F11 tab using its own ID. List one to eight distinct package IDs. The host chooses each package's provider, resolves the release and enforces the usual installation policy. Collections cannot specify URLs, override another publisher or install packages silently. A private marketplace takes precedence over public providers and collections.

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

Open **F11 → Zed**. Select Catppuccin or Catppuccin Icons, install the package, then use the theme chooser on its details page. The importer maps editor and workbench colors, syntax scopes and file and folder icons to DotDir. Some Zed-specific styles have no matching DotDir setting.

Install and enable Rust Snippets, open a Rust document for editing, then press F1 and search for a prefix such as `let-vec`. Select the snippet and use Tab to move through its placeholders.

Update checks consult the reviewed versions included in DotDir. There is no background polling of upstream repositories. Remove an imported package from **F11 → Installed**. Managed marketplace configurations exclude the upstream catalog.

## Makefiles

Install and enable **Make** under **F11 → Zed**. Open a Makefile or a file ending in `.mk` or `.mak`. F3 and F4 use the same highlighting engine. In the editor, press Enter after a target for recipe indentation. Use **Go to Symbol in File** to jump to targets. DotDir prefers an existing language server for symbols. This package runs no language server, build command or Zed extension component.

The importer downloads the pinned parser from the [tree-sitter-make v1.1.1 release](https://github.com/tree-sitter-grammars/tree-sitter-make/releases/tag/v1.1.1). The installed package uses the same [grammar contribution](wasm-extensions.md#tree-sitter-grammars) as a DotDir-authored package. Removing or disabling the extension removes its parser registration on the next inventory refresh.
