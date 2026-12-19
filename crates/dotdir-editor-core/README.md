# Editor boundaries

The headless crate owns UTF-16 and byte conversion on borrowed ropes, atomic edit plans and offset mapping, selection validation, inlay label spans and stable provider ordering, stale hint rejection and decoration ranges. Empty decoration anchors can carry attachments. Overlapping layers retain their original paint order.

The desktop owns the document version, provider lifecycle, hit testing, themes, focus and GPUI entities. It checks the incoming version before applying a complete selection update. GPUI owns cursor merging, scrolling and painting. Neither the selection nor the decoration path flattens a document.

Run `cargo test --locked -p dotdir-editor-core` and inspect `cargo tree -p dotdir-editor-core` for dependency changes. Compare the desktop with `scripts/visual/check.py` and the [workflow benchmark](../../scripts/benchmark-workflows.md).
