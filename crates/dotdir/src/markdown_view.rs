//! Native Markdown used for extension messages, documentation and READMEs.
use gpui_kit::{
    App, ElementId, ImageSource, SharedString, Styled, Window, component::text::TextView, div,
};

pub(crate) fn markdown_view(id: impl Into<ElementId>, source: impl Into<SharedString>) -> TextView {
    TextView::markdown(id, source)
        .selectable(true)
        .code_block_actions(|_, _, _| div().size_0())
}

/// Markdown supplied by extensions in settings and notification descriptions.
pub(crate) fn extension_markdown(
    id: impl Into<ElementId>,
    source: impl Into<SharedString>,
) -> TextView {
    markdown_view(id, source)
        .markdown_extensions(gpui_kit::base::text::MarkdownExtensions::default().raw_html(false))
        .image_source(|_| ImageSource::from(|_: &mut Window, _: &mut App| None))
        .link(|link, _| external_url(&link.url).map(|url| link.clone().url(url)))
}

pub(crate) fn external_url(href: &str) -> Option<String> {
    let url = url::Url::parse(href).ok()?;
    matches!(url.scheme(), "http" | "https" | "mailto").then(|| url.into())
}
