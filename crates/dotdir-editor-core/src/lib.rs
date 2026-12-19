//! Headless source coordinates, display anchors and atomic edit planning.
use lsp_types::Position;
use ropey::{LineType, Rope};
use std::{ops::Range, rc::Rc};

/// Stable order at a common anchor. Only the completion follows the caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum InjectionOwner {
    Before(u64),
    Hint,
    Debug,
    Unicode,
    After(u64),
    Completion,
}

pub trait Anchored {
    fn anchor(&self) -> (usize, InjectionOwner);
    fn offset_mut(&mut self) -> &mut usize;
}

/// A stable sort preserves provider order for equal keys.
pub fn order<T: Anchored>(items: &mut [T]) {
    items.sort_by_key(Anchored::anchor);
}

pub fn adjust_for_edit<T: Anchored + Clone>(
    hints: &mut Rc<[T]>,
    range: &Range<usize>,
    inserted_len: usize,
) {
    if hints.last().is_none_or(|i| i.anchor().0 < range.start) {
        return;
    }
    let first = hints.partition_point(|i| i.anchor().0 < range.start);
    let end = hints.partition_point(|i| i.anchor().0 < range.end);
    if first != end {
        *hints = hints[..first]
            .iter()
            .chain(&hints[end..])
            .cloned()
            .collect();
    }
    if inserted_len != range.len() && first < hints.len() {
        for hint in &mut Rc::make_mut(hints)[first..] {
            *hint.offset_mut() = hint.anchor().0 - range.len() + inserted_len;
        }
    }
}

/// Host and editor revisions can advance independently.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HintRevision {
    pub document: u64,
    pub editor: u64,
    pub buffer: i32,
    pub provider: u64,
}

impl HintRevision {
    pub fn accepts(self, current: Self, attached: bool) -> bool {
        attached && self == current
    }
}

fn line_content(text: &Rope, row: usize) -> Option<Range<usize>> {
    let count = text.len_lines(LineType::LF);
    if row >= count {
        return None;
    }
    let start = text.line_to_byte_idx(row, LineType::LF);
    if row + 1 == count {
        return Some(start..text.len());
    }
    let mut end = text.line_to_byte_idx(row + 1, LineType::LF) - 1;
    if end > start && text.byte(end - 1) == b'\r' {
        end -= 1;
    }
    Some(start..end)
}

pub fn position_at(text: &Rope, offset: usize) -> Position {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    let row = text.byte_to_line_idx(offset, LineType::LF);
    let range = line_content(text, row).expect("row comes from the same rope");
    let col = (offset - range.start).min(range.len());
    Position::new(row as u32, text.slice(range).byte_to_utf16_idx(col) as u32)
}

pub fn offset_at(text: &Rope, position: Position) -> Option<usize> {
    let range = line_content(text, position.line as usize)?;
    let line = text.slice(range.clone());
    let col = position.character as usize;
    if col > line.len_utf16() {
        return None;
    }
    let byte = line.utf16_to_byte_idx(col);
    (line.byte_to_utf16_idx(byte) == col).then_some(range.start + byte)
}

pub struct OffsetMap(Vec<(Range<usize>, String)>);

pub struct Plan {
    pub offsets: OffsetMap,
    pub range: Range<usize>,
    pub text: String,
}

impl Plan {
    pub fn prepare(
        source: &Rope,
        edits: impl IntoIterator<Item = (Position, Position, String)>,
    ) -> Option<Self> {
        let mut edits = edits
            .into_iter()
            .map(|(from, to, text)| {
                let start = offset_at(source, from)?;
                let end = offset_at(source, to)?;
                (start <= end).then_some((start..end, text))
            })
            .collect::<Option<Vec<_>>>()?;
        edits.sort_by_key(|(range, _)| (range.start, range.end));
        let start = edits.first()?.0.start;
        let mut end = start;
        let mut text = String::new();
        for (range, replacement) in &edits {
            if range.start < end {
                return None;
            }
            text.extend(source.slice(end..range.start).chunks());
            text.push_str(replacement);
            end = range.end;
        }
        Some(Self {
            offsets: OffsetMap(edits),
            range: start..end,
            text,
        })
    }
}
impl OffsetMap {
    pub fn translate(&self, offset: usize) -> usize {
        let mut delta = 0isize;
        for (range, text) in &self.0 {
            if offset < range.start {
                break;
            }
            if offset < range.end {
                let mut within = (offset - range.start).min(text.len());
                while !text.is_char_boundary(within) {
                    within -= 1;
                }
                return range.start.saturating_add_signed(delta) + within;
            }
            delta += text.len() as isize - range.len() as isize;
        }
        offset.saturating_add_signed(delta)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use InjectionOwner::*;

    #[derive(Clone)]
    struct Label(usize, InjectionOwner, usize);
    impl Anchored for Label {
        fn anchor(&self) -> (usize, InjectionOwner) {
            (self.0, self.1)
        }
        fn offset_mut(&mut self) -> &mut usize {
            &mut self.0
        }
    }

    #[test]
    fn wrap_anchors_are_stable_and_split_edits_are_local() {
        let mut labels = [
            Label(5, Completion, 0),
            Label(5, Hint, 1),
            Label(2, Before(1), 2),
            Label(5, Hint, 3),
        ];
        order(&mut labels);
        assert_eq!(labels.each_ref().map(|l| l.2), [2, 1, 3, 0]);
        let mut left: Rc<[Label]> = labels.into();
        let right = left.clone();
        adjust_for_edit(&mut left, &(2..5), 4);
        assert_eq!(left.iter().map(|l| l.0).collect::<Vec<_>>(), [6, 6, 6]);
        adjust_for_edit(&mut left, &(6..6), 1);
        assert_eq!(left[0].0, 7);
        assert_eq!(right[0].0, 2);
        assert_eq!(right[1].0, 5);
    }

    #[test]
    fn offsets_respect_crlf_surrogates_and_empty_last_line() {
        let text = Rope::from("x😀\r\n中\n");
        for (line, col, byte) in [
            (0, 0, 0),
            (0, 1, 1),
            (0, 3, 5),
            (1, 0, 7),
            (1, 1, 10),
            (2, 0, 11),
        ] {
            let position = Position::new(line, col);
            assert_eq!(position_at(&text, byte), position);
            assert_eq!(offset_at(&text, position), Some(byte));
        }
        assert_eq!(position_at(&text, 6), Position::new(0, 3));
        assert_eq!(position_at(&text, 3), Position::new(0, 1));
        for p in [
            Position::new(0, 2),
            Position::new(0, 4),
            Position::new(3, 0),
        ] {
            assert_eq!(offset_at(&text, p), None);
        }
    }

    #[test]
    fn reject_stale_or_detached_responses() {
        let issued = HintRevision {
            document: 9,
            editor: 3,
            buffer: 4,
            provider: 5,
        };
        assert!(issued.accepts(issued, true));
        assert!(!issued.accepts(issued, false));
        for stale in [
            HintRevision {
                document: 10,
                ..issued
            },
            HintRevision {
                editor: 4,
                ..issued
            },
            HintRevision {
                buffer: 5,
                ..issued
            },
            HintRevision {
                provider: 6,
                ..issued
            },
        ] {
            assert!(!issued.accepts(stale, true));
        }
    }

    #[test]
    fn plan_all_or_nothing_and_keep_caret_on_utf8_boundary() {
        let text = Rope::from("ab cd");
        let edit = |a, b, s: &str| (Position::new(0, a), Position::new(0, b), s.to_owned());
        let plan = Plan::prepare(&text, [edit(3, 5, "Z"), edit(0, 2, "😀")]).unwrap();
        assert_eq!(plan.text, "😀 Z");
        assert_eq!(plan.range, 0..5);
        assert_eq!(plan.offsets.translate(1), 0);
        assert_eq!(plan.offsets.translate(5), 6);
        for invalid in [edit(1, 3, ""), edit(3, 2, ""), edit(4, 6, "")] {
            assert!(Plan::prepare(&text, [edit(0, 2, "ok"), invalid]).is_none());
        }
        assert_eq!(text.to_string(), "ab cd");
    }
}

/// Keep each part's byte span separate for hit testing, including multibyte labels.
pub fn hint_label(
    h: &lsp_types::InlayHint,
    text: &Rope,
) -> Option<(usize, String, Vec<Range<usize>>)> {
    let at = offset_at(text, h.position)?;
    let mut label = String::new();
    if h.padding_left == Some(true) {
        label.push(' ');
    }
    let mut parts = Vec::new();
    let mut append = |s: &str| {
        let start = label.len();
        label.push_str(s);
        parts.push(start..label.len());
    };
    match &h.label {
        lsp_types::InlayHintLabel::String(s) => append(s),
        lsp_types::InlayHintLabel::LabelParts(items) => {
            for part in items {
                append(&part.value);
            }
        }
    }
    if parts.iter().all(Range::is_empty) || label.chars().any(char::is_control) {
        return None;
    }
    if h.padding_right == Some(true) {
        label.push(' ');
    }
    Some((at, label, parts))
}

pub fn merge_labels<T: Clone, K: Eq + std::hash::Hash>(
    groups: &[Vec<T>],
    key: impl Fn(&T) -> (usize, K),
) -> Vec<T> {
    let mut seen = std::collections::HashSet::new();
    let mut labels: Vec<_> = groups
        .iter()
        .flatten()
        .filter(|item| seen.insert(key(item)))
        .cloned()
        .collect();
    labels.sort_by_key(|item| key(item).0);
    labels
}

/// Decorations are independent layers. Preserve empty attachment anchors,
/// overlaps and provider order. Invalid endpoints invalidate just this layer.
pub fn decoration_range(text: &Rope, range: lsp_types::Range) -> Option<Range<usize>> {
    let start = offset_at(text, range.start)?;
    let end = offset_at(text, range.end)?;
    (start <= end).then_some(start..end)
}

/// Validate the whole selection update before the view mutates any cursors.
/// Endpoints here are anchor and active, even when the selection runs backward.
pub fn selections(text: &Rope, ranges: &[lsp_types::Range]) -> Option<Vec<(Range<usize>, bool)>> {
    if !(1..=1024).contains(&ranges.len()) {
        return None;
    }
    ranges
        .iter()
        .map(|r| {
            let anchor = offset_at(text, r.start)?;
            let active = offset_at(text, r.end)?;
            Some((anchor.min(active)..anchor.max(active), active < anchor))
        })
        .collect()
}

#[cfg(test)]
mod layout_tests {
    use super::*;
    fn span(start: u32, end: u32) -> lsp_types::Range {
        lsp_types::Range::new(Position::new(0, start), Position::new(0, end))
    }
    #[test]
    fn overlapping_layers_and_reversed_cursors() {
        let text = Rope::from("e\u{301}🦀abc");
        assert_eq!(decoration_range(&text, span(0, 4)), Some(0..7));
        assert_eq!(decoration_range(&text, span(2, 5)), Some(3..8));
        assert_eq!(decoration_range(&text, span(2, 2)), Some(3..3));
        assert_eq!(decoration_range(&text, span(4, 2)), None);
        assert_eq!(
            selections(&text, &[span(4, 2), span(5, 6)]),
            Some(vec![(3..7, true), (8..9, false)])
        );
        assert!(selections(&text, &[span(0, 1), span(3, 4)]).is_none());
        let plan = Plan::prepare(
            &text,
            [
                (Position::new(0, 0), Position::new(0, 2), "X".into()),
                (Position::new(0, 5), Position::new(0, 6), "YZ".into()),
            ],
        )
        .unwrap();
        assert_eq!(plan.text, "X🦀aYZ");
        assert_eq!(
            (plan.offsets.translate(7), plan.offsets.translate(9)),
            (5, 8)
        );
    }
    #[test]
    fn merge_keeps_distinct_labels_at_the_same_anchor() {
        let groups = vec![vec![(3, "a"), (0, "b")], vec![(3, "a"), (3, "c")]];
        assert_eq!(
            merge_labels(&groups, |item| *item),
            vec![(0, "b"), (3, "a"), (3, "c")]
        );
    }
}
