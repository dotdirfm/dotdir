use super::DotDir;
use gpui_kit::{
    Context, Focusable, Keystroke, Subscription, Window,
    component::input::{EditorState, Redo, Rope, RopeExt, Undo},
};
use std::ops::Range;

#[derive(Default)]
pub(super) struct VimState {
    mode: Mode,
    operator: Option<Operator>,
    awaiting_g: bool,
    visual_anchor: usize,
    visual_head: usize,
    register: Option<(String, bool)>,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Mode {
    #[default]
    Normal,
    Insert,
    Visual,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operator {
    Delete,
    Yank,
    Change,
}

impl Operator {
    fn from_key(key: &str) -> Option<Self> {
        match key {
            "d" => Some(Self::Delete),
            "y" => Some(Self::Yank),
            "c" => Some(Self::Change),
            _ => None,
        }
    }
}

impl VimState {
    pub(super) fn label(&self) -> &'static str {
        match self.mode {
            Mode::Normal => "NORMAL",
            Mode::Insert => "INSERT",
            Mode::Visual => "VISUAL",
        }
    }

    fn key(
        &mut self,
        key: &str,
        readonly: bool,
        editor: &mut EditorState,
        window: &mut Window,
        cx: &mut Context<EditorState>,
    ) {
        let cursor = editor.cursor();
        if key == "escape" {
            if self.mode == Mode::Insert && editor.cancel_snippet() {
                cx.notify();
                return;
            }
            let cursor = match self.mode {
                Mode::Insert => previous(editor.text(), cursor).max(
                    editor
                        .text()
                        .line_start_offset(editor.text().offset_to_point(cursor).row),
                ),
                Mode::Visual => self.visual_head.min(editor.text().len()),
                Mode::Normal => cursor,
            };
            self.mode = Mode::Normal;
            self.operator = None;
            self.awaiting_g = false;
            editor.set_selected_range(cursor..cursor, cx);
            return;
        }

        let text = editor.text();
        let visual = self.mode == Mode::Visual;
        let cursor = if visual {
            let selection = editor.selected_range();
            if selection.start == self.visual_anchor.min(self.visual_head)
                && selection.end == next(text, self.visual_anchor.max(self.visual_head))
            {
                self.visual_head
            } else {
                // A mouse click or a non-Vim action moved the editor selection.
                self.mode = Mode::Normal;
                cursor
            }
        } else {
            cursor
        };
        let row = text.offset_to_point(cursor).row;
        let operator = Operator::from_key(key);
        if self.mode == Mode::Visual {
            if let Some(operator) = operator.or((key == "x").then_some(Operator::Delete)) {
                let range = editor.selected_range();
                self.apply_operator(operator, range, false, readonly, editor, window, cx);
                return;
            }
            if key == "v" {
                self.mode = Mode::Normal;
                editor.set_selected_range(cursor..cursor, cx);
                return;
            }
        }

        if key == "g" && !self.awaiting_g {
            self.awaiting_g = true;
            return;
        }
        let was_g = std::mem::take(&mut self.awaiting_g);
        if let Some(pending) = self.operator.take() {
            if operator == Some(pending) && !was_g {
                self.apply_operator(
                    pending,
                    line_range(text, row, row),
                    true,
                    readonly,
                    editor,
                    window,
                    cx,
                );
            } else if let Some(target) = motion(text, cursor, key, was_g) {
                let linewise = matches!(key, "j" | "k" | "down" | "up" | "g" | "G");
                let range = if linewise {
                    line_range(text, row, text.offset_to_point(target).row)
                } else {
                    let end = cursor.max(target);
                    cursor.min(target)..if matches!(key, "e" | "$") {
                        next(text, end).min(line_end(text, text.offset_to_point(end).row))
                    } else {
                        end
                    }
                };
                self.apply_operator(pending, range, linewise, readonly, editor, window, cx);
            }
            return;
        }

        if let Some(target) = motion(text, cursor, key, was_g) {
            if self.mode == Mode::Visual {
                self.select_visual(target, editor, cx);
            } else {
                editor.set_selected_range(target..target, cx);
            }
            return;
        }
        if was_g || self.mode == Mode::Visual {
            return;
        }
        if let Some(operator) = operator {
            self.operator = Some(operator);
            return;
        }

        match key {
            "v" => {
                self.mode = Mode::Visual;
                self.visual_anchor = cursor;
                self.select_visual(cursor, editor, cx);
            }
            "i" | "a" | "I" | "A" if !readonly => {
                let target = match key {
                    "a" => next(text, cursor).min(line_end(text, row)),
                    "I" => first_nonblank(text, row),
                    "A" => line_end(text, row),
                    _ => cursor,
                };
                self.mode = Mode::Insert;
                editor.set_selected_range(target..target, cx);
            }
            "x" if !readonly => {
                let end = next(text, cursor).min(line_end(text, row));
                self.apply_operator(
                    Operator::Delete,
                    cursor..end,
                    false,
                    readonly,
                    editor,
                    window,
                    cx,
                );
            }
            "p" | "P" if !readonly => {
                if let Some((contents, linewise)) = &self.register {
                    let after = key == "p";
                    let (target, insertion) = if *linewise {
                        let target = text.line_start_offset(row + usize::from(after));
                        if after && row + 1 == text.lines_len() && line_end(text, row) == target {
                            let (contents, newline) =
                                if let Some(contents) = contents.strip_suffix("\r\n") {
                                    (contents, "\r\n")
                                } else {
                                    (contents.strip_suffix('\n').unwrap_or(contents), "\n")
                                };
                            (target, format!("{newline}{contents}"))
                        } else {
                            (target, contents.clone())
                        }
                    } else {
                        let target = if after {
                            next(text, cursor).min(line_end(text, row))
                        } else {
                            cursor
                        };
                        (target, contents.clone())
                    };
                    editor.set_selected_range(target..target, cx);
                    editor.replace(insertion, window, cx);
                    editor.set_selected_range(target..target, cx);
                }
            }
            _ => {}
        }
    }

    fn select_visual(
        &mut self,
        head: usize,
        editor: &mut EditorState,
        cx: &mut Context<EditorState>,
    ) {
        self.visual_head = head;
        let range = self.visual_anchor.min(head)..next(editor.text(), self.visual_anchor.max(head));
        editor.set_selected_range_with_direction(range, head < self.visual_anchor, cx);
    }

    fn apply_operator(
        &mut self,
        operator: Operator,
        range: Range<usize>,
        linewise: bool,
        readonly: bool,
        editor: &mut EditorState,
        window: &mut Window,
        cx: &mut Context<EditorState>,
    ) {
        if readonly && operator != Operator::Yank {
            return;
        }
        if range.is_empty() && operator != Operator::Change {
            self.mode = Mode::Normal;
            return;
        }
        let start = range.start;
        let mut contents = editor.text().slice(range.clone()).to_string();
        let ends_in_newline = contents.ends_with('\n');
        let newline = if contents.ends_with("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        if linewise && !ends_in_newline {
            contents.push('\n');
        }
        self.register = Some((contents, linewise));
        match operator {
            Operator::Yank => {
                self.mode = Mode::Normal;
                editor.set_selected_range(start..start, cx);
            }
            Operator::Delete | Operator::Change => {
                let mut range = range;
                let mut replacement = "";
                if linewise && operator == Operator::Change && ends_in_newline {
                    replacement = newline;
                } else if linewise
                    && operator == Operator::Delete
                    && !ends_in_newline
                    && range.start > 0
                {
                    range.start =
                        line_end(editor.text(), editor.text().offset_to_point(start).row - 1);
                }
                let caret = range.start;
                editor.set_selected_range(range, cx);
                editor.replace(replacement, window, cx);
                editor.set_selected_range(caret..caret, cx);
                self.mode = if operator == Operator::Change {
                    Mode::Insert
                } else {
                    Mode::Normal
                };
            }
        }
    }
}

impl DotDir {
    pub(super) fn observe_vim_keys(window: &Window, cx: &mut Context<Self>) -> Subscription {
        let handle = window.window_handle();
        let view = cx.weak_entity();
        cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() == handle
                && view
                    .update(cx, |this, cx| {
                        this.handle_vim_key(&event.keystroke, window, cx)
                    })
                    .unwrap_or(false)
            {
                window.prevent_default();
                cx.stop_propagation();
            }
        })
    }

    fn handle_vim_key(
        &mut self,
        stroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.settings.vim_mode || self.has_dialog() {
            return false;
        }
        let Some(doc) = self
            .active_document()
            .and_then(|id| self.documents.get_mut(&id))
        else {
            return false;
        };
        let editor = doc.input.read(cx);
        if !editor.focus_handle(cx).is_focused(window) {
            return false;
        }
        let modifiers = stroke.modifiers;
        let escape = stroke.key == "escape" && !modifiers.modified();
        if doc.vim.mode == Mode::Insert && (!escape || editor.custom_completion_menu().is_some()) {
            return false;
        }
        if doc.vim.mode == Mode::Normal
            && doc.vim.operator.is_none()
            && !doc.vim.awaiting_g
            && !doc.readonly
            && !modifiers.alt
            && !modifiers.platform
            && !modifiers.shift
            && ((!modifiers.control && stroke.key == "u")
                || (modifiers.control && stroke.key == "r"))
        {
            let focus = editor.focus_handle(cx);
            let undo = stroke.key == "u";
            window.defer(cx, move |window, cx| {
                if focus.is_focused(window) {
                    if undo {
                        focus.dispatch_action(&Undo, window, cx);
                    } else {
                        focus.dispatch_action(&Redo, window, cx);
                    }
                }
            });
            return true;
        }
        if modifiers.control || modifiers.platform || modifiers.alt || modifiers.function {
            return false;
        }
        let shifted = stroke.key.to_ascii_uppercase();
        let key =
            stroke
                .key_char
                .as_deref()
                .unwrap_or(if modifiers.shift && stroke.key.len() == 1 {
                    &shifted
                } else {
                    &stroke.key
                });
        if !escape
            && stroke.key_char.is_none()
            && stroke.key.len() != 1
            && !matches!(
                key,
                "left"
                    | "right"
                    | "up"
                    | "down"
                    | "enter"
                    | "tab"
                    | "backspace"
                    | "delete"
                    | "space"
            )
        {
            return false;
        }
        let key = if escape { "escape" } else { key };
        doc.input.update(cx, |editor, cx| {
            doc.vim.key(key, doc.readonly, editor, window, cx)
        });
        cx.notify();
        true
    }
}

fn next(text: &Rope, offset: usize) -> usize {
    offset.min(text.len()) + text.get_char(offset).map_or(0, char::len_utf8)
}

fn byte_to_char(text: &Rope, offset: usize) -> usize {
    text.byte_to_char_idx(offset.min(text.len()))
}

fn previous(text: &Rope, offset: usize) -> usize {
    text.char_to_byte_idx(byte_to_char(text, offset).saturating_sub(1))
}

fn line_end(text: &Rope, row: usize) -> usize {
    let end = text.line_end_offset(row);
    if end > 0 && text.byte(end - 1) == b'\r' {
        end - 1
    } else {
        end
    }
}

fn last_in_line(text: &Rope, row: usize) -> usize {
    previous(text, line_end(text, row)).max(text.line_start_offset(row))
}

fn first_nonblank(text: &Rope, row: usize) -> usize {
    text.line_start_offset(row)
        + text
            .slice_line(row)
            .chars()
            .take_while(|ch| matches!(ch, ' ' | '\t'))
            .map(char::len_utf8)
            .sum::<usize>()
}

fn line_range(text: &Rope, row: usize, target: usize) -> Range<usize> {
    text.line_start_offset(row.min(target))..text.line_start_offset(row.max(target) + 1)
}

fn word_class(ch: char) -> u8 {
    if ch.is_whitespace() {
        0
    } else if ch.is_alphanumeric() || ch == '_' {
        1
    } else {
        2
    }
}

fn word_forward(text: &Rope, offset: usize) -> usize {
    let slice = text.slice(offset..);
    let mut chars = slice.chars().peekable();
    let Some(initial) = chars.peek().copied().map(word_class) else {
        return offset;
    };
    let mut target = offset;
    if initial != 0 {
        while let Some(ch) = chars.next_if(|ch| word_class(*ch) == initial) {
            target += ch.len_utf8();
        }
    }
    while let Some(ch) = chars.next_if(|ch| ch.is_whitespace()) {
        target += ch.len_utf8();
    }
    target
}

fn word_end(text: &Rope, offset: usize) -> usize {
    let mut target = next(text, offset);
    let slice = text.slice(target..);
    let mut chars = slice.chars().peekable();
    while let Some(ch) = chars.next_if(|ch| ch.is_whitespace()) {
        target += ch.len_utf8();
    }
    let Some(initial) = chars.peek().copied().map(word_class) else {
        return offset;
    };
    while let Some(ch) = chars.next_if(|ch| word_class(*ch) == initial) {
        target += ch.len_utf8();
    }
    previous(text, target)
}

fn word_backward(text: &Rope, offset: usize) -> usize {
    let mut target = offset;
    let mut class = 0;
    while target > 0 {
        let before = previous(text, target);
        let before_class = text.char_at(before).map_or(0, word_class);
        if class != 0 && before_class != class {
            break;
        }
        class = before_class;
        target = before;
    }
    target
}

fn motion(text: &Rope, cursor: usize, key: &str, was_g: bool) -> Option<usize> {
    if was_g {
        return (key == "g").then(|| first_nonblank(text, 0));
    }
    let row = text.offset_to_point(cursor).row;
    Some(match key {
        "h" | "left" => previous(text, cursor).max(text.line_start_offset(row)),
        "l" | "right" => next(text, cursor).min(last_in_line(text, row)),
        "j" | "down" | "k" | "up" => {
            let mut position = text.offset_to_position(cursor);
            position.line = if matches!(key, "j" | "down") {
                (position.line + 1).min(text.lines_len().saturating_sub(1) as u32)
            } else {
                position.line.saturating_sub(1)
            };
            text.position_to_offset(&position)
                .min(last_in_line(text, position.line as usize))
        }
        "0" => text.line_start_offset(row),
        "^" => first_nonblank(text, row),
        "$" => last_in_line(text, row),
        "w" => word_forward(text, cursor),
        "e" => word_end(text, cursor),
        "b" => word_backward(text, cursor),
        "G" => first_nonblank(text, text.lines_len().saturating_sub(1)),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motions_use_byte_offsets_and_respect_line_endings() {
        let text = Rope::from("ёж 🐈\r\n  test");
        assert_eq!(motion(&text, 0, "l", false), Some(2));
        assert_eq!(motion(&text, 0, "$", false), Some(5));
        assert_eq!(motion(&text, 0, "e", false), Some(2));
        assert_eq!(motion(&text, 2, "e", false), Some(5));
        assert_eq!(motion(&text, 0, "w", false), Some(5));
        assert_eq!(motion(&text, 0, "G", false), Some(13));
        assert_eq!(motion(&text, 13, "b", false), Some(5));
        assert_eq!(line_range(&text, 0, 0), 0..11);
    }
}
