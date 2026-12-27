//! Optional, display-only decoration. Keep the LSP item and its resolve payload intact.
use super::*;
use dotdir_provider_api::{
    Cancellation,
    component::{CodeLabel, LABEL_BATCH, LabelInput, LabelSpan, LabelTarget},
};
use gpui_kit::{
    BackgroundExecutor, StyledText,
    component::{Theme, highlighter::SyntaxHighlighter},
};

struct Cancel(Cancellation);
impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

impl Buffer {
    pub(crate) async fn labels(
        &self,
        target: LabelTarget,
        revision: i32,
        inputs: impl Iterator<Item = LabelInput>,
        executor: &BackgroundExecutor,
    ) -> Vec<Option<CodeLabel>> {
        let Some(service) = self
            .labeler
            .borrow()
            .as_ref()
            .filter(|s| s.labels.contains(&target))
            .cloned()
        else {
            return vec![];
        };
        let current = || {
            !self.closed.get()
                && !self.detached.get()
                && self.revision() == revision
                && !self.connection.launch_stop.cancelled()
        };
        if !current() {
            return vec![];
        }
        let items: Vec<_> = inputs
            .take(LABEL_BATCH)
            .take_while(|i| i.label.len() <= 1024)
            .collect();
        if items.is_empty() {
            return vec![];
        }
        let cancel = Cancel(Cancellation::default());
        let stop = cancel.0.clone();
        let reply = executor
            .spawn(async move {
                crate::native_package::component::labels(&service, target, items, &stop)
            })
            .await;
        if current() {
            reply.unwrap_or_default()
        } else {
            vec![]
        }
    }

    pub(super) async fn label_completions(
        &self,
        items: &mut [lsp_types::CompletionItem],
        text: &Rope,
        offset: usize,
        revision: i32,
        executor: &BackgroundExecutor,
    ) {
        use dotdir_provider_api::component::LabelDetails;
        if self.labeler.borrow().is_none() {
            return;
        }
        // Large lists often arrive in alphabetical order before the editor filters them.
        // Prioritize prefix matches without rearranging the original response.
        let mut candidates: Vec<_> = items.iter_mut().filter(|i| i.label.len() <= 1024).collect();
        if candidates.len() > LABEL_BATCH {
            let count: usize = text
                .chars_at(offset)
                .reversed()
                .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '-'))
                .map(char::len_utf8)
                .sum();
            let prefix = text
                .slice(offset - count..offset)
                .to_string()
                .to_lowercase();
            if !prefix.is_empty() {
                candidates.sort_by_cached_key(|i| !i.label.to_lowercase().starts_with(&prefix));
            }
        }
        let inputs = candidates.iter().map(|item| {
            let short = |s: &Option<String>| s.as_ref().filter(|v| v.len() <= 1024).cloned();
            LabelInput {
                label: item.label.clone(),
                kind: item.kind.and_then(number),
                detail: short(&item.detail),
                label_details: item.label_details.as_ref().map(|d| LabelDetails {
                    detail: short(&d.detail),
                    description: short(&d.description),
                }),
                insert_text_format: item.insert_text_format.and_then(number),
            }
        });
        let result = self
            .labels(LabelTarget::Completions, revision, inputs, executor)
            .await;
        for (item, label) in candidates.into_iter().zip(result) {
            if let Some(label) = label {
                apply(item, label, &self.language);
            }
        }
    }
}

fn number(t: impl serde::Serialize) -> Option<i32> {
    serde_json::from_value(serde_json::to_value(t).ok()?).ok()
}

fn apply(item: &mut lsp_types::CompletionItem, label: CodeLabel, language: &str) {
    let Some(text) = label.display() else { return };
    if item.filter_text.is_none() && !label.filter.is_empty() {
        item.filter_text = Some(text[label.filter.clone()].to_owned());
    }
    let data = item.data.get_or_insert_with(|| json!({}));
    data["codeLabel"] = json!(label);
    data["language"] = json!(language);
}

pub(crate) fn completion(
    item: &lsp_types::CompletionItem,
    query: &str,
    accent: gpui_kit::Hsla,
    cx: &App,
) -> Option<StyledText> {
    let data = item.data.as_ref()?;
    let label = serde_json::from_value(data.get("codeLabel")?.clone()).ok()?;
    styled(
        &label,
        data.get("language")?.as_str()?,
        Some((query, accent)),
        cx,
    )
}

pub(crate) fn styled(
    label: &CodeLabel,
    language: &str,
    matched: Option<(&str, gpui_kit::Hsla)>,
    cx: &App,
) -> Option<StyledText> {
    let text = label.display()?;
    let theme = &Theme::global(cx).highlight_theme;
    let mut parser = None;
    let mut highlights = vec![];
    let mut offset = 0;
    for span in &label.spans {
        match span {
            LabelSpan::Code(range) => {
                let highlighter = parser.get_or_insert_with(|| {
                    let mut h = SyntaxHighlighter::new(language);
                    h.update(
                        None,
                        &Rope::from(label.code.as_str()),
                        Some(Duration::from_millis(2)),
                    );
                    h
                });
                for (r, style) in highlighter.styles(range, theme.as_ref()) {
                    highlights.push((
                        offset + r.start - range.start..offset + r.end - range.start,
                        style,
                    ));
                }
                offset += range.len();
            }
            LabelSpan::Literal { text, highlight } => {
                if let Some(style) = highlight
                    .as_deref()
                    .and_then(|name| theme.style.syntax.style(name))
                {
                    highlights.push((offset..offset + text.len(), style));
                }
                offset += text.len();
            }
        }
    }
    if let Some((query, color)) = matched {
        let filter = lsp_types::CompletionItem {
            label: text[label.filter.clone()].to_owned(),
            ..Default::default()
        };
        let matches = gpui_kit::base::input::highlight_characters(query, &filter)
            .into_iter()
            .map(|r| {
                (
                    r.start + label.filter.start..r.end + label.filter.start,
                    gpui_kit::HighlightStyle {
                        color: Some(color),
                        ..Default::default()
                    },
                )
            });
        highlights = gpui_kit::combine_highlights(highlights, matches).collect();
    }
    Some(StyledText::new(text).with_highlights(highlights))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn label_is_presentation_only_and_validates_utf8() {
        let mut item = lsp_types::CompletionItem {
            label: "raw".into(),
            insert_text: Some("raw()".into()),
            data: Some(json!({"original":{"data":13}})),
            ..Default::default()
        };
        let mut label = CodeLabel {
            code: "é()".into(),
            spans: vec![
                LabelSpan::Code(0..1),
                LabelSpan::Literal {
                    text: "()".into(),
                    highlight: None,
                },
            ],
            filter: 0..2,
        };
        apply(&mut item, label.clone(), "rust");
        assert!(item.filter_text.is_none());
        label.spans[0] = LabelSpan::Code(0..2);
        apply(&mut item, label.clone(), "rust");
        assert_eq!(item.label, "raw");
        assert_eq!(item.insert_text.as_deref(), Some("raw()"));
        assert_eq!(item.data.as_ref().unwrap()["original"]["data"], 13);
        assert_eq!(item.filter_text.as_deref(), Some("é"));
        label.filter = 0..1;
        assert!(label.display().is_none());
        label.filter = 0..4;
        item.filter_text = Some("server".into());
        apply(&mut item, label, "rust");
        assert_eq!(item.filter_text.as_deref(), Some("server"));
    }
}
