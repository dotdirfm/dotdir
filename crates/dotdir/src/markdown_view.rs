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

pub(crate) fn icon_font(window: &Window) -> gpui_kit::Font {
    let mut font = window.text_style().font();
    let mut families = font
        .fallbacks
        .take()
        .map(|f| (*f.0).clone())
        .unwrap_or_default();
    families.insert(0, "codicon".into());
    font.fallbacks = Some(gpui_kit::FontFallbacks::from_fonts(families));
    font
}

// Replace tokens only in displayed Markdown text, preserving code and URLs.
pub(crate) fn theme_icons(source: &str) -> String {
    use markdown::mdast::Node;
    if !source.contains("$(") {
        return source.into();
    }
    let Ok(root) = markdown::to_mdast(source, &markdown::ParseOptions::gfm()) else {
        return source.into();
    };
    let mut result = source.to_owned();
    let mut pending = vec![&root];
    // Walk backwards so byte offsets stay valid after each replacement.
    while let Some(node) = pending.pop() {
        if let Some(children) = node.children() {
            pending.extend(children);
        }
        let Node::Text(text) = node else { continue };
        let Some(pos) = &text.position else { continue };
        let raw = &source[pos.start.offset..pos.end.offset];
        for (i, _) in raw.rmatch_indices("$(") {
            if raw[..i].ends_with('\\') {
                continue;
            }
            let Some((name, _)) = raw[i + 2..].split_once(')') else {
                continue;
            };
            if !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'~'))
            {
                continue;
            }
            if let Some(icon) = crate::app::prompt_ui::icon_character(name) {
                let start = pos.start.offset + i;
                result.replace_range(start..start + name.len() + 3, icon);
            }
        }
    }
    result
}

fn status_link(href: &str, trust: &serde_json::Value) -> Option<String> {
    let Some(target) = href.strip_prefix("command:") else {
        return external_url(href);
    };
    let id = target.split('?').next()?;
    if id.is_empty()
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return None;
    }
    (trust == true
        || trust
            .as_array()
            .is_some_and(|ids| ids.iter().any(|v| v == id)))
    .then(|| href.into())
}

pub(crate) fn status_markdown(
    source: String,
    trust: serde_json::Value,
    follow: impl Fn(Option<String>) + Send + Sync + 'static,
) -> TextView {
    extension_markdown("status-tooltip", source)
        .link(move |link, _| status_link(&link.url, &trust).map(|url| link.clone().url(url)))
        .on_link_click(move |href, _, _, cx| {
            if href.starts_with("command:") {
                follow(Some(href.to_string()));
            } else if let Some(url) = external_url(href) {
                cx.open_url(&url);
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn icons_in_link_labels_preserve_code_escapes_and_destinations() {
        let source = r"Git [$(source-control) $(pencil)](https://example.org/$(edit)) `$(edit)` \$(edit) $(unknown)";
        assert_eq!(
            theme_icons(source),
            "Git [\u{ea68} \u{ea73}](https://example.org/$(edit)) `$(edit)` \\$(edit) $(unknown)"
        );
    }

    #[test]
    fn tooltip_commands_require_explicit_trust() {
        let link = "command:oxc.show?%5B1%5D";
        for trust in [json!(true), json!(["oxc.show"])] {
            assert_eq!(status_link(link, &trust).as_deref(), Some(link));
        }
        for trust in [json!(false), json!(null), json!(["oxc.other"])] {
            assert_eq!(status_link(link, &trust), None);
        }
        assert!(status_link("https://example.org", &json!(false)).is_some());
        assert!(status_link("file:///tmp/example", &json!(true)).is_none());
    }
}
