use super::*;
use crate::extension_window::Peer;
use gpui_kit::{
    FontStyle, FontWeight, HighlightStyle, StrikethroughStyle, UnderlineStyle,
    base::input::{InjectionOwner, TextDecoration, TextDecorationCollection},
};
use serde_json::Value;

pub(super) struct Layer {
    owner: u64,
    editor: Entity<EditorState>,
    peer: Peer,
    key: String,
    document: u64,
    options: Value,
    style: HighlightStyle,
    collection: TextDecorationCollection,
}

impl Layer {
    fn dispose(&self, cx: &mut App) {
        self.collection.dispose(cx);
        self.editor.update(cx, |state, cx| {
            for owner in [
                InjectionOwner::Before(self.owner),
                InjectionOwner::After(self.owner),
            ] {
                state.set_injected_text(owner, Vec::new(), Hsla::default(), cx);
            }
        });
    }
}

fn attachment(options: &Value, entry: &Value, side: &str, dark: bool) -> Option<SharedString> {
    let theme = if dark { "dark" } else { "light" };
    let local = &entry["renderOptions"];
    [&local[theme], local, &options[theme], options]
        .into_iter()
        .find_map(|v| v[side]["contentText"].as_str())
        .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
        .map(|s| s.to_owned().into())
}

fn style(options: &Value, p: Palette) -> HighlightStyle {
    let variant = &options[if p.mode.is_dark() { "dark" } else { "light" }];
    let get = |key: &str| variant.get(key).unwrap_or(&options[key]);
    let color = |value: &Value| {
        if let Some(s) = value.as_str() {
            return crate::vscode_theme::parse_color(s);
        }
        match value["id"].as_str()? {
            "editor.foreground" | "foreground" => Some(p.fg),
            "editor.background" => Some(p.bg),
            "editorError.foreground" | "errorForeground" => Some(p.error),
            "editor.selectionBackground" => Some(p.selected),
            "descriptionForeground" => Some(p.secondary),
            "textLink.foreground" | "focusBorder" => Some(p.accent),
            _ => None,
        }
    };
    let decoration = get("textDecoration").as_str().unwrap_or_default();
    HighlightStyle {
        color: color(get("color")),
        background_color: color(get("backgroundColor")),
        font_weight: matches!(
            get("fontWeight").as_str(),
            Some("bold" | "700" | "800" | "900")
        )
        .then_some(FontWeight::BOLD),
        font_style: (get("fontStyle") == "italic").then_some(FontStyle::Italic),
        underline: decoration.contains("underline").then(|| UnderlineStyle {
            thickness: px(1.),
            wavy: decoration.contains("wavy"),
            ..Default::default()
        }),
        strikethrough: decoration
            .contains("line-through")
            .then(|| StrikethroughStyle {
                thickness: px(1.),
                ..Default::default()
            }),
        ..Default::default()
    }
}

impl DotDir {
    pub(super) fn set_extension_decorations(
        &mut self,
        peer: Peer,
        key: String,
        uri: Option<String>,
        data: Value,
        cx: &mut App,
    ) {
        let owner = self.id();
        let target = uri.as_ref().and_then(|uri| {
            self.documents
                .values()
                .find(|d| d.extension_uri().as_ref() == Some(uri))
        });
        if uri.is_some() && target.is_none() {
            return;
        }
        if let Some(doc) = target
            && let Some(revision) = data["revision"].as_str()
            && revision != format!("{}:{}", doc.id, doc.input.read(cx).document_revision())
        {
            return;
        }
        self.decorations.retain(|layer| {
            let remove = layer.peer.ptr_eq(&peer)
                && layer.key == key
                && target.is_none_or(|d| d.id == layer.document);
            if remove {
                layer.dispose(cx);
            }
            !remove
        });
        let Some(doc) = target else { return };
        let options = data["style"].clone();
        let style = style(&options, self.palette);
        let text = doc.input.read(cx).text();
        let mut before = Vec::new();
        let mut after = Vec::new();
        let ranges: Vec<_> = data["ranges"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let range: lsp_types::Range =
                    serde_json::from_value(entry["range"].clone()).ok()?;
                let a = extension_adapter::offset_at(text, range.start)?;
                let b = extension_adapter::offset_at(text, range.end)?;
                if a > b {
                    return None;
                }
                let dark = self.palette.mode.is_dark();
                if let Some(s) = attachment(&options, entry, "before", dark) {
                    before.push((a, s));
                }
                if let Some(s) = attachment(&options, entry, "after", dark) {
                    after.push((b, s));
                }
                if a == b {
                    return None;
                }
                let mut decoration = TextDecoration::new(a..b, style);
                decoration.hover = entry["hover"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_owned().into());
                Some(decoration)
            })
            .collect();
        if ranges.is_empty() && before.is_empty() && after.is_empty() {
            return;
        }
        let collection = doc.input.update(cx, |state, cx| {
            let color = style.color.unwrap_or(self.palette.muted);
            state.set_injected_text(InjectionOwner::Before(owner), before, color, cx);
            state.set_injected_text(InjectionOwner::After(owner), after, color, cx);
            state.create_decorations_collection(ranges, cx)
        });
        self.decorations.push(Layer {
            owner,
            editor: doc.input.clone(),
            peer,
            key,
            document: doc.id,
            options,
            style,
            collection,
        });
    }
    pub(super) fn refresh_extension_decorations(&mut self, cx: &mut App) {
        self.decorations.retain_mut(|layer| {
            if layer.peer.strong_count() == 0 || !self.documents.contains_key(&layer.document) {
                layer.dispose(cx);
                return false;
            }
            let next = style(&layer.options, self.palette);
            if layer.style != next {
                layer.collection.restyle(next, cx);
                layer.style = next;
            }
            true
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{FontWeight, Palette, style};
    use serde_json::json;
    #[test]
    fn inline_attachments_inherit_and_override_by_side() {
        let options = json!({"before":{"contentText":"a"},"dark":{"before":{"contentText":"b"}},"after":{"contentText":"c"}});
        let entry = json!({"renderOptions":{"after":{"contentText":"d"}}});
        assert_eq!(
            super::attachment(&options, &entry, "before", true).as_deref(),
            Some("b")
        );
        assert_eq!(
            super::attachment(&options, &entry, "after", true).as_deref(),
            Some("d")
        );
        assert!(
            super::attachment(
                &options,
                &json!({"renderOptions":{"before":{"contentText":""}}}),
                "before",
                true
            )
            .is_none()
        );
    }

    #[test]
    fn decoration_theme_overrides_inherit_other_properties() {
        let options =
            json!({"fontWeight":"bold","light":{"color":"#112233"},"dark":{"color":"#445566"}});
        let dark = style(&options, Palette::fallback(false));
        let light = style(&options, Palette::fallback(true));
        assert_ne!(dark.color, light.color);
        assert_eq!(light.font_weight, Some(FontWeight::BOLD));
    }
}
