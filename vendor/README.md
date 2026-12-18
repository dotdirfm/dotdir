# GPUI patch inventory

Cargo resolves both GPUI dependencies through the root `[patch.crates-io]`
table. Workspace `exclude` keeps their upstream package metadata independent
of DotDir's version and workspace commands. The source remains in this
repository so desktop builds use the reviewed patches offline.

## Baselines

| Package | Source | Files retained |
| --- | --- | --- |
| `gpui-base` | [GPUI Kit c770887](https://github.com/longbridge/gpui-kit/tree/c77088781e9197e23392f66c0f1a9674868ec5b6/crates/base) | `crates/base` except upstream benchmarks, examples and standalone tests |
| `gpui-component` | [Published crate 0.11.0](https://crates.io/crates/gpui-component/0.11.0) | Published sources and normalized manifest, excluding Cargo.lock, Cargo.toml.orig and .cargo_vcs_info.json |

The two upstream revisions differ. The component archive records
`e97fe438129c5e4ccab504f2e6fafd9a4e396bba`. Its SHA-256 and the full base
commit are pinned in [the audit script](../scripts/gpui-patches.py).

## Local changes

| Area | Purpose and upgrade checks |
| --- | --- |
| Base manifest | Resolve dependencies outside the upstream workspace. Compare versions and feature flags before rebuilding. |
| Base `input/base` | Caret geometry, blinking, selection, tab stops, snippets, undo and accessibility. Check a block caret on a tab, undo after a snippet, and screen reader access in a large document. |
| Base `input/editor/display_map`, decorations and highlighting | Lay out hints, debugger values, inline suggestions and decoration text by owner. Check caret affinity, part hit targets, wrapping, selection and edits across an anchor. |
| Base `input/editor/lsp`, language configuration, indentation and input exports | Wire completion, hover, definitions, semantic tokens, word boundaries and editor overlays to the host. Check an asynchronous completion while typing. |
| Component manifest and `highlighter` | Replace extension grammar registrations as a group, reuse compiled Tree-sitter queries across documents and aliases, and keep JSON available in component tests. Check that changing a grammar invalidates its queries and that open tabs retain independent parse trees. |
| Component `input`, `resizable` and `title_bar` | Control text padding, hide resting splitters and place an interactive control outside the caption drag region. Check the command line and title bar hit targets. |
| Component `styled.rs` | Use the shared control border for popup rings. Check light and dark themes. |

Independent fixes such as accessibility bounds and configurable padding are
candidates for upstream review. Host-specific language registration and
theme defaults should stay local until upstream exposes a suitable hook.
Drop a patch once a published dependency provides the behavior and the
corresponding interaction checks pass.

## Review a change

Run `python3 scripts/gpui-patches.py` at the workspace root. This offline
check compares the Git index to reviewed tree IDs and rejects unstaged
vendor edits. It works in a shallow checkout. For a full diff, use a GPUI
Kit clone containing the pinned commit and the original crate archive.
The following commands use a new temporary directory and Python 3.

```sh
work=$(mktemp -d)
kit="$work/kit"
crate="$work/gpui-component-0.11.0.crate"
git init -q "$kit"
git -C "$kit" fetch --depth 1 https://github.com/longbridge/gpui-kit.git c77088781e9197e23392f66c0f1a9674868ec5b6
curl -fL https://static.crates.io/crates/gpui-component/gpui-component-0.11.0.crate -o "$crate"
python3 scripts/gpui-patches.py --diff "$kit" "$crate" > "$work/gpui.patch"
git apply --stat "$work/gpui.patch"
python3 scripts/test-gpui-patches.py "$kit" "$crate"
```

The test applies the generated patch to pristine sources in a temporary
repository and compares both reconstructed Git trees, including filenames,
file modes and contents. The patch also applies to an empty checkout
populated with the two baseline directories under `vendor/`.

For an upgrade, save the old patch first. Update the upstream pins, replace
the vendored files with the new baselines, then reapply only the changes
still needed. Stage those files and inspect the new `--diff` output. Review
any change to dependency features, update the inventory above and set
`REVIEWED` to the new tree IDs printed by the offline check. Run both checks
again, then `cargo test --locked -p dotdir --lib --features fast-ui` and the
interaction checks for the affected areas.
