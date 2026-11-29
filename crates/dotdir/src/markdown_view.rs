//! Native Markdown used for extension messages, documentation and READMEs.
use gpui_kit::{ElementId, SharedString, Styled, component::text::TextView, div};

pub(crate) fn markdown_view(id: impl Into<ElementId>, source: impl Into<SharedString>) -> TextView {
    TextView::markdown(id, source)
        .selectable(true)
        .code_block_actions(|_, _, _| div().size_0())
}
