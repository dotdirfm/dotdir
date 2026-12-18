use crate::input::EditorMode;
use crate::input::RopeExt as _;
use anyhow::Result;
use gpui::{App, Context, EntityInputHandler, Pixels, Task, Window, px};
use lsp_types::{
    CompletionContext, CompletionItem, CompletionResponse, InlineCompletionContext,
    InlineCompletionItem, InlineCompletionResponse, InlineCompletionTriggerKind,
    request::Completion,
};
use ropey::Rope;
use std::{cell::RefCell, ops::Range, rc::Rc, time::Duration};

use crate::input::{InputBaseState, ShowCompletions};

/// Default debounce duration for inline completions.
const DEFAULT_INLINE_COMPLETION_DEBOUNCE: Duration = Duration::from_millis(300);

/// Decides which bytes of a completion label the menu paints as the match.
///
/// `query` is the word typed since the menu opened. Returned ranges are byte
/// offsets into [`CompletionItem::label`].
pub type CompletionHighlighter = dyn Fn(&str, &CompletionItem) -> Vec<Range<usize>>;

/// Highlight a prefix of the completion label, matching today's menu.
///
/// The painted length is [`CompletionItem::filter_text`] when the item sets
/// one, otherwise the query. It is shortened so the range never splits a
/// character. An empty length paints nothing.
pub fn highlight_prefix(query: &str, item: &CompletionItem) -> Vec<Range<usize>> {
    let matched_len = item
        .filter_text
        .as_ref()
        .map(|text| text.len())
        .unwrap_or(query.len())
        .min(item.label.len());
    let end = item.label.floor_char_boundary(matched_len);
    if end == 0 { Vec::new() } else { vec![0..end] }
}

/// Highlight the first case-insensitive occurrence of `query` in the label.
///
/// An empty query, or a query that does not occur as a contiguous span,
/// paints nothing.
pub fn highlight_contains(query: &str, item: &CompletionItem) -> Vec<Range<usize>> {
    let query: Vec<char> = query.chars().collect();
    if query.is_empty() {
        return Vec::new();
    }

    let label: Vec<(usize, char)> = item.label.char_indices().collect();
    let Some(last_start) = label.len().checked_sub(query.len()) else {
        return Vec::new();
    };

    for start in 0..=last_start {
        let matched = query
            .iter()
            .zip(label[start..].iter())
            .all(|(query_char, (_, label_char))| chars_eq_ignore_case(*query_char, *label_char));
        if !matched {
            continue;
        }

        let byte_start = label[start].0;
        let (last_index, last_char) = label[start + query.len() - 1];
        return vec![byte_start..last_index + last_char.len_utf8()];
    }
    Vec::new()
}

/// Highlight each character of `query` in order, skipping characters in between.
///
/// Matching is case-insensitive. Adjacent hits merge into one range, so a
/// contiguous match still paints as a single span. A query that cannot be
/// matched in full paints nothing.
pub fn highlight_characters(query: &str, item: &CompletionItem) -> Vec<Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }

    let mut ranges: Vec<Range<usize>> = Vec::new();
    let mut rest = item.label.as_str();
    let mut base = 0usize;
    for query_char in query.chars() {
        let Some((index, matched)) = rest
            .char_indices()
            .find(|(_, label_char)| chars_eq_ignore_case(query_char, *label_char))
        else {
            return Vec::new();
        };

        let start = base + index;
        let end = start + matched.len_utf8();
        let next = index + matched.len_utf8();
        base += next;
        rest = &rest[next..];
        if let Some(last) = ranges.last_mut() {
            if last.end == start {
                last.end = end;
                continue;
            }
        }
        ranges.push(start..end);
    }
    ranges
}

fn chars_eq_ignore_case(left: char, right: char) -> bool {
    left == right
        || left.eq_ignore_ascii_case(&right)
        || left.to_lowercase().eq(right.to_lowercase())
}

/// Display options for the LSP completion popover.
///
/// Accessed through [`super::Lsp::completion_menu`] so embedders can tweak the
/// popover without growing the [`InputBaseState`] API. Label highlighting is
/// configured separately, on [`super::Lsp::completion_highlighter`].
///
/// ```
/// use gpui_base::input::CompletionMenuOptions;
/// let options = CompletionMenuOptions {
///     max_width: gpui::px(480.),
/// };
/// let _copied = options;
/// let _again = options;
/// ```
#[derive(Debug, Clone, Copy)]
pub struct CompletionMenuOptions {
    /// Maximum width of the popover.
    ///
    /// Defaults to 320 px, which is fine for most identifiers but can
    /// truncate longer labels. Widen this when hosting an editor that
    /// surfaces long completion labels.
    pub max_width: Pixels,
}

impl Default for CompletionMenuOptions {
    fn default() -> Self {
        Self {
            max_width: px(320.),
        }
    }
}

/// A trait for providing code completions based on the current input state and context.
pub trait CompletionProvider {
    fn accepted_inline(&self, _command: lsp_types::Command, _text: &Rope, _cx: &mut App) {}
    /// Fetches completions based on the given byte offset.
    ///
    /// - The `offset` is in bytes of current cursor.
    ///
    /// textDocument/completion
    ///
    /// https://microsoft.github.io/language-server-protocol/specifications/lsp/3.17/specification/#textDocument_completion
    fn completions(
        &self,
        text: &Rope,
        offset: usize,
        trigger: CompletionContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<Result<CompletionResponse>>;

    /// Fetches an inline completion suggestion for the given position.
    ///
    /// This is called after a debounce period when the user stops typing.
    /// The provider can analyze the text and cursor position to determine
    /// what inline completion suggestion to show.
    ///
    ///
    /// # Arguments
    /// * `rope` - The current text content
    /// * `offset` - The cursor position in bytes
    ///
    /// textDocument/inlineCompletion
    ///
    /// https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_inlineCompletion
    fn inline_completion(
        &self,
        _rope: &Rope,
        _offset: usize,
        _trigger: InlineCompletionContext,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Task<Result<InlineCompletionResponse>> {
        Task::ready(Ok(InlineCompletionResponse::Array(vec![])))
    }

    /// Returns the debounce duration for inline completions.
    ///
    /// Default: 300ms
    #[inline]
    fn inline_completion_debounce(&self) -> Duration {
        DEFAULT_INLINE_COMPLETION_DEBOUNCE
    }

    /// Resolve deferred fields for an accepted item before applying its text edits.
    fn resolve_completion_item(
        &self,
        _text: &Rope,
        _item: &CompletionItem,
        _: &mut App,
    ) -> Option<Task<Result<CompletionItem>>> {
        None
    }

    fn resolve_completions(
        &self,
        _completion_indices: Vec<usize>,
        _completions: Rc<RefCell<Box<[Completion]>>>,
        _: &mut App,
    ) -> Task<Result<bool>> {
        Task::ready(Ok(false))
    }

    /// Determines if the completion should be triggered based on the given byte offset.
    ///
    /// This is called on the main thread.
    fn is_completion_trigger(&self, offset: usize, new_text: &str, cx: &mut App) -> bool;
}

pub(crate) struct InlineCompletion {
    candidates: Vec<(InlineCompletionItem, String)>,
    index: usize,
    /// Completion item to display as an inline completion suggestion
    pub(crate) item: Option<InlineCompletionItem>,
    /// Task for debouncing inline completion requests
    pub(crate) task: Task<Result<InlineCompletionResponse>>,
}

impl Default for InlineCompletion {
    fn default() -> Self {
        Self {
            candidates: vec![],
            index: 0,
            item: None,
            task: Task::ready(Ok(InlineCompletionResponse::Array(vec![]))),
        }
    }
}

impl InputBaseState<EditorMode> {
    pub(crate) fn handle_completion_trigger(
        &mut self,
        _range: &Range<usize>,
        new_text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.completion_inserting {
            return;
        }

        let Some(provider) = self.extras.lsp.completion_provider.clone() else {
            return;
        };

        // Always schedule inline completion (debounced).
        // It will check if menu is open before showing the suggestion.
        self.schedule_inline_completion(window, cx);

        let new_offset = self.cursor();
        // Measure the inserted text in the current document. The replaced range
        // uses pre-edit coordinates, which preceding multi-cursor edits can
        // shift. The active caret ends immediately after the normalized input,
        // including selection replacements and IME commits.
        let Some(start) = new_offset.checked_sub(new_text.len()) else {
            return;
        };

        if !provider.is_completion_trigger(start, new_text, cx) {
            return;
        }

        // `trigger_start_offset` latches where the word a menu was opened for
        // begins, so later keystrokes refine the same query instead of starting
        // over at each character. It only describes this edit while the edit
        // continues that word: the document between the latch and the edit
        // must still read as a prefix of the last query. Deleting back into
        // the word keeps it; typing somewhere else, or into a document that
        // has since been replaced, starts a new query at this edit instead of
        // handing the provider text the user never typed as a prefix.
        let completion = &self.extras.context_menu_content.completion;
        let latched = completion.trigger_start_offset.filter(|&latched| {
            latched <= start
                && start <= latched + completion.query.len()
                && self.text.is_char_boundary(latched)
                && self.text.is_char_boundary(start)
                && completion
                    .query
                    .starts_with(self.text.slice(latched..start).to_string().as_str())
        });
        let start_offset = latched.unwrap_or(start);
        if new_offset < start_offset {
            return;
        }

        let query = self
            .text_for_range(
                self.range_to_utf16(&(start_offset..new_offset)),
                &mut None,
                window,
                cx,
            )
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        self.request_completions(
            provider,
            start_offset,
            query.clone(),
            CompletionContext {
                trigger_kind: lsp_types::CompletionTriggerKind::TRIGGER_CHARACTER,
                trigger_character: Some(query),
            },
            window,
            cx,
        );
    }

    pub(crate) fn on_action_show_completions(
        &mut self,
        _: &ShowCompletions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_completions(window, cx);
    }

    /// Request completions at the caret and focus the editor, without editing text.
    ///
    /// The current identifier prefix is used to refine the menu. An empty
    /// prefix still asks the provider for suggestions. There is no default
    /// keybinding; applications can dispatch [`ShowCompletions`] in the
    /// `Input && mode == editor` context or call this method from a command.
    ///
    /// Disabled/readonly editors, IME preedit, and an already-open completion
    /// menu are left alone. A new request cancels the previous overlay request
    /// and inline suggestion, and closes the code-action menu.
    pub fn show_completions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.disabled
            || self.readonly
            || self.completion_inserting
            || self.ime_marked_range.is_some()
            || self.extras.context_menu_content.completion.open
        {
            return;
        }
        let Some(provider) = self.extras.lsp.completion_provider.clone() else {
            return;
        };

        let offset = self.cursor();
        let word_len: usize = self
            .text
            .chars_at(offset)
            .reversed()
            .take_while(|ch| ch.is_alphanumeric() || *ch == '_')
            .map(char::len_utf8)
            .sum();
        let start_offset = offset - word_len;
        let query = self.text.slice(start_offset..offset).to_string();

        self.hide_context_menu(cx);
        self.clear_inline_completion(cx);
        self.focus(window, cx);

        self.request_completions(
            provider,
            start_offset,
            query,
            CompletionContext {
                trigger_kind: lsp_types::CompletionTriggerKind::INVOKED,
                trigger_character: None,
            },
            window,
            cx,
        );
    }

    /// Record the word a menu is for and ask `provider` about the caret.
    fn request_completions(
        &mut self,
        provider: Rc<dyn CompletionProvider>,
        start_offset: usize,
        query: String,
        completion_context: CompletionContext,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let new_offset = self.cursor();
        let revision = self.document_revision;
        self.extras.context_menu_task = Task::ready(Ok(()));
        self.extras.context_menu_content.code_action.open = false;
        self.extras
            .context_menu_content
            .completion
            .trigger_start_offset = Some(start_offset);
        self.extras
            .context_menu_content
            .completion
            .query
            .clone_from(&query);

        let provider_responses =
            provider.completions(&self.text, new_offset, completion_context, window, cx);
        self.extras.context_menu_task = cx.spawn_in(window, async move |editor, cx| {
            let mut completions: Vec<CompletionItem> = vec![];
            if let Some(provider_responses) = provider_responses.await.ok() {
                match provider_responses {
                    CompletionResponse::Array(items) => completions.extend(items),
                    CompletionResponse::List(list) => completions.extend(list.items),
                }
            }

            editor
                .update_in(cx, |editor, window, cx| {
                    if !editor.focus_handle.is_focused(window)
                        || editor.document_revision != revision
                        || editor.cursor() != new_offset
                        || editor.ime_marked_range.is_some()
                        || editor.disabled
                        || editor.readonly
                    {
                        return;
                    }

                    editor.extras.context_menu_content.completion.open = !completions.is_empty();
                    editor.extras.context_menu_content.completion.items = completions;
                    editor.extras.context_menu_content.completion.bump();
                    editor.resolve_selected_completion(window, cx);
                    cx.notify();
                })
                .ok();

            Ok(())
        });
    }

    fn resolve_selected_completion(&self, window: &mut Window, cx: &mut Context<Self>) {
        let menu = &self.extras.context_menu_content.completion;
        let (index, revision) = (menu.selected, menu.revision());
        if menu.selected_item().is_none_or(|item| item.data.is_none()) {
            return;
        }
        let timer = cx.background_executor().timer(Duration::from_millis(100));
        cx.spawn_in(window, async move |editor, cx| {
            timer.await;
            let task = editor
                .update(cx, |editor, cx| {
                    let menu = &editor.extras.context_menu_content.completion;
                    if menu.revision() != revision || menu.selected != index {
                        return None;
                    }
                    editor
                        .extras
                        .lsp
                        .completion_provider
                        .as_ref()?
                        .resolve_completion_item(&editor.text, menu.selected_item()?, cx)
                })
                .ok()
                .flatten();
            if let Some(task) = task
                && let Ok(item) = task.await
            {
                let _ = editor.update(cx, |editor, cx| {
                    let menu = &mut editor.extras.context_menu_content.completion;
                    if menu.open && menu.revision() == revision {
                        menu.items[index] = item;
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub(crate) fn hide_context_menu(&mut self, cx: &mut Context<Self>) {
        self.extras.context_menu_content.completion.open = false;
        self.extras.context_menu_content.code_action.open = false;
        self.extras.context_menu_task = Task::ready(Ok(()));
        cx.notify();
    }

    pub(crate) fn is_context_menu_open(&self, _cx: &gpui::App) -> bool {
        self.extras.context_menu_content.completion.open
            || self.extras.context_menu_content.code_action.open
    }

    pub fn select_completion(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let menu = &mut self.extras.context_menu_content.completion;
        if !menu.open || index >= menu.items.len() || menu.selected == index {
            return;
        }
        menu.selected = index;
        self.resolve_selected_completion(window, cx);
        cx.notify();
    }

    pub fn accept_completion(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let menu = &self.extras.context_menu_content.completion;
        if !menu.open {
            return;
        }
        let Some(item) = menu.items.get(index).cloned() else {
            return;
        };
        let end = self.cursor();
        let start = menu.trigger_start_offset.unwrap_or(end).min(end);
        self.hide_context_menu(cx);
        self.insert_completion(&item, start..end, window, cx);
    }

    pub(crate) fn handle_action_for_context_menu(
        &mut self,
        action: Box<dyn gpui::Action>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some((menu, index)) = self.custom_completion_menu() {
            let count = menu.items.len();
            if crate::input::Enter::is_primary(&*action) {
                self.accept_completion(index, window, cx);
            } else if action.partial_eq(&crate::input::Escape) {
                self.hide_context_menu(cx);
            } else if action.partial_eq(&crate::input::MoveUp) {
                self.select_completion((index + count - 1) % count, window, cx);
            } else if action.partial_eq(&crate::input::MoveDown) {
                self.select_completion((index + 1) % count, window, cx);
            } else {
                return false;
            }
            return true;
        }
        let closes_overlay =
            crate::input::Enter::is_primary(&*action) || action.partial_eq(&crate::input::Escape);
        let kind = if self.extras.context_menu_content.completion.open {
            Some(super::InputOverlayKind::Completion)
        } else if self.extras.context_menu_content.code_action.open {
            Some(super::InputOverlayKind::CodeAction)
        } else {
            None
        };
        let Some((kind, handler)) = kind.zip(self.overlay_action_handler.clone()) else {
            return false;
        };
        let previous = action.partial_eq(&crate::input::MoveUp);
        let next = action.partial_eq(&crate::input::MoveDown);
        let handled = handler(kind, action, window, cx);
        if handled && kind == super::InputOverlayKind::Completion && (previous || next) {
            let menu = &mut self.extras.context_menu_content.completion;
            let count = menu.items.len();
            if count != 0 {
                menu.selected = if previous {
                    (menu.selected + count - 1) % count
                } else {
                    (menu.selected + 1) % count
                };
                self.resolve_selected_completion(window, cx);
                cx.notify();
            }
        }
        if handled && closes_overlay {
            self.hide_context_menu(cx);
        }
        handled
    }

    /// Schedule an inline completion request after debouncing.
    pub(crate) fn schedule_inline_completion(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request_inline(false, 0, window, cx)
    }
    pub fn trigger_inline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_completion_overlay(cx);
        self.focus(window, cx);
        self.request_inline(true, 0, window, cx);
    }
    pub fn cycle_inline(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let step = if back { -1 } else { 1 };
        if self.extras.inline_completion.candidates.is_empty() {
            self.request_inline(true, step, window, cx)
        } else {
            self.select_inline(step, cx)
        }
    }
    fn select_inline(&mut self, step: isize, cx: &mut Context<Self>) {
        let state = &mut self.extras.inline_completion;
        let n = state.candidates.len();
        if n == 0 {
            return;
        }
        state.index = (state.index as isize + step).rem_euclid(n as isize) as usize;
        let (mut item, preview) = state.candidates[state.index].clone();
        item.insert_text = preview;
        let label = item.insert_text.clone();
        state.item = Some(item);
        self.set_injected_text(
            crate::input::InjectionOwner::Completion,
            vec![(self.cursor(), label.into())],
            self.editor_style.muted_foreground.opacity(0.5),
            cx,
        );
        cx.notify();
    }
    fn request_inline(
        &mut self,
        explicit: bool,
        step: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let revision = self.document_revision();
        // Clear any existing inline completion on text change
        self.clear_inline_completion(cx);

        let Some(provider) = self.extras.lsp.completion_provider.clone() else {
            return;
        };

        let offset = self.cursor();
        let text = self.text.clone();
        let debounce = if explicit {
            Duration::ZERO
        } else {
            provider.inline_completion_debounce()
        };
        let background_executor = cx.background_executor().clone();

        self.extras.inline_completion.task = cx.spawn_in(window, async move |editor, cx| {
            // Debounce: wait before fetching to avoid unnecessary requests while typing
            background_executor.timer(debounce).await;

            // Now fetch the inline completion after the debounce period
            let task = editor.update_in(cx, |editor, window, cx| {
                // Check if cursor has moved during debounce
                if editor.cursor() != offset {
                    return None;
                }

                // Don't fetch if completion menu is open
                if editor.is_context_menu_open(cx) {
                    return None;
                }

                let trigger = InlineCompletionContext {
                    trigger_kind: if explicit {
                        InlineCompletionTriggerKind::Invoked
                    } else {
                        InlineCompletionTriggerKind::Automatic
                    },
                    selected_completion_info: None,
                };

                Some(provider.inline_completion(&text, offset, trigger, window, cx))
            })?;

            let Some(task) = task else {
                return Ok(InlineCompletionResponse::Array(vec![]));
            };

            let response = task.await?;

            editor.update_in(cx, |editor, window, cx| {
                if editor.cursor() != offset
                    || editor.document_revision() != revision
                    || !editor.focus_handle.is_focused(window)
                    || editor.is_context_menu_open(cx)
                {
                    return;
                }
                let items = match response.clone() {
                    InlineCompletionResponse::Array(v) => v,
                    InlineCompletionResponse::List(v) => v.items,
                };
                for item in items {
                    let range = item
                        .range
                        .map(|r| {
                            editor.text.position_to_offset(&r.start)
                                ..editor.text.position_to_offset(&r.end)
                        })
                        .unwrap_or(offset..offset);
                    if range.start > offset || range.end < offset {
                        continue;
                    }
                    let prefix = editor.text.slice(range.start..offset).to_string();
                    let expanded =
                        if item.insert_text_format == Some(lsp_types::InsertTextFormat::SNIPPET) {
                            Self::snippet_text(&item.insert_text, &Default::default())
                        } else {
                            item.insert_text.clone()
                        };
                    if !item
                        .filter_text
                        .as_ref()
                        .unwrap_or(&expanded)
                        .starts_with(&prefix)
                    {
                        continue;
                    }
                    let preview = expanded
                        .strip_prefix(&prefix)
                        .unwrap_or(&expanded)
                        .to_owned();
                    if !preview.is_empty() {
                        editor
                            .extras
                            .inline_completion
                            .candidates
                            .push((item, preview))
                    }
                }
                if !editor.extras.inline_completion.candidates.is_empty() {
                    editor.extras.inline_completion.index = 0;
                    editor.select_inline(step, cx);
                }
            })?;
            Ok(response)
        });
    }

    /// Check if an inline completion suggestion is currently displayed.
    #[inline]
    pub(crate) fn has_inline_completion(&self) -> bool {
        self.extras.inline_completion.item.is_some()
    }

    /// Clear the inline completion suggestion.
    pub(crate) fn clear_inline_completion(&mut self, cx: &mut Context<Self>) {
        self.extras.inline_completion = InlineCompletion::default();
        self.set_injected_text(
            crate::input::InjectionOwner::Completion,
            Vec::new(),
            self.editor_style.muted_foreground,
            cx,
        );
        cx.notify();
    }

    /// Accept the inline completion, inserting it at the cursor position.
    /// Returns true if a completion was accepted, false if there was none.
    pub(crate) fn accept_inline_completion(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(completion_item) = self.extras.inline_completion.item.take() else {
            return false;
        };

        let state = &self.extras.inline_completion;
        let item = state
            .candidates
            .get(state.index)
            .map(|v| v.0.clone())
            .unwrap_or(completion_item);
        let range = item
            .range
            .map(|r| self.text.position_to_offset(&r.start)..self.text.position_to_offset(&r.end))
            .unwrap_or(self.cursor()..self.cursor());
        self.clear_inline_completion(cx);
        if item.insert_text_format == Some(lsp_types::InsertTextFormat::SNIPPET) {
            if !self.insert_snippets(
                vec![(range, item.insert_text, Default::default())],
                vec![],
                true,
                true,
                window,
                cx,
            ) {
                return false;
            }
        } else {
            let range = self.range_to_utf16(&range);
            self.replace_text_in_range_silent(Some(range), &item.insert_text, window, cx);
        }
        if let (Some(command), Some(provider)) =
            (item.command, self.extras.lsp.completion_provider.clone())
        {
            provider.accepted_inline(command, &self.text, cx)
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(label: &str, filter_text: Option<&str>) -> CompletionItem {
        CompletionItem {
            label: label.to_string(),
            filter_text: filter_text.map(str::to_string),
            ..Default::default()
        }
    }

    #[test]
    fn prefix_uses_the_query_length_unless_filter_text_is_set() {
        assert_eq!(highlight_prefix("fl", &item("flag", None)), vec![0..2]);
        assert_eq!(highlight_prefix("fl", &item("flag", Some("f"))), vec![0..1]);
        assert_eq!(
            highlight_prefix("flagpole", &item("flag", None)),
            vec![0..4]
        );
        assert!(highlight_prefix("", &item("flag", None)).is_empty());
    }

    #[test]
    fn prefix_does_not_split_a_character() {
        assert_eq!(highlight_prefix("你", &item("你好", None)), vec![0..3]);
        assert!(highlight_prefix("a", &item("你", None)).is_empty());
    }

    #[test]
    fn contains_highlights_the_first_contiguous_match() {
        // "dialog" itself ends in "log", so that hit comes before the suffix.
        assert_eq!(
            highlight_contains("log", &item("dialog_log", None)),
            vec![3..6]
        );
        assert_eq!(
            highlight_contains("LOG", &item("dialog_log", None)),
            vec![3..6]
        );
        assert_eq!(
            highlight_contains("log", &item("catalog", None)),
            vec![4..7]
        );
        assert_eq!(
            highlight_contains("好世", &item("你好世界", None)),
            vec![3..9]
        );
        assert!(highlight_contains("log", &item("flag", None)).is_empty());
        assert!(highlight_contains("", &item("flag", None)).is_empty());
    }

    #[test]
    fn characters_highlight_gaps_and_merge_adjacent_hits() {
        assert_eq!(highlight_characters("fl", &item("flag", None)), vec![0..2]);
        assert_eq!(
            highlight_characters("fl", &item("file_loader", None)),
            vec![0..1, 2..3]
        );
        assert_eq!(
            highlight_characters("你世", &item("你好世界", None)),
            vec![0..3, 6..9]
        );
        assert!(highlight_characters("fx", &item("flag", None)).is_empty());
        assert!(highlight_characters("", &item("flag", None)).is_empty());
    }
}
