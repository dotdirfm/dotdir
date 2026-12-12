# Source reference

## Filesystem engine

The native port imported the original DotDir working tree on 24 November
2026, including uncommitted changes to atomic no-replace rename and its tests.
The reproducible baseline is the [first native commit](https://github.com/dotdirfm/dotdir/tree/855815e2f2621dd3d87f86d87f95e6bb99c50109/crates/dotdir-core).
A commit from the old project alone would omit those changes.

This repository maintains `crates/dotdir-core` directly. The old TypeScript
project is a historical reference. There is no ongoing sync or build step
that copies source from another checkout. When porting an old fix, review
the behavior against the current engine and add a regression test here.

Run these checks at the workspace root to inspect changes since import,
verify which crates use the engine and run the portable tests.

```sh
git diff 855815e2f2621dd3d87f86d87f95e6bb99c50109 -- crates/dotdir-core
cargo tree --locked --workspace --depth 1 --invert dotdir-core
cargo test --locked -p dotdir-core
```

## Historical visual references

Visual reference: `packages/ui/lib/styles/base.module.css`,
`packages/file-list/src/FileList/FileList.module.css`,
`packages/ui/lib/components/Tabs/Tabs.module.css`, and the command/keybinding
contributions under `packages/ui/lib/features/commands`.

The web UI uses 13 px system text, 26 px file rows, 28 px panel tabs, a 4 px pane
gap, 26 px file information footers, and Catppuccin Mocha/Latte base colors.
The first native interface followed these measurements and kept cursor and marked
selection separate.

The reference app used an Ayu Mirage theme override: background `#1f2430`,
foreground `#fefaecc4` (composited over that background), accent `#ffcc66`, and
selection `#63759926`. These colors describe the reference at import time.
