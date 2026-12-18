//! Display-only labels anchored to source UTF-8 byte offsets.
use gpui::{Pixels, SharedString};
use std::{ops::Range, rc::Rc};

/// Stable order at a common anchor. Only the completion follows the caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum InjectionOwner {
    Before(u64),
    Hint,
    Debug,
    After(u64),
    Completion,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Injection {
    pub offset: usize,
    pub owner: InjectionOwner,
    pub index: usize,
    pub text: SharedString,
    pub color: gpui::Hsla,
}

pub(crate) type Inlays = [Injection];

impl Injection {
    pub(crate) fn font_size(&self, size: Pixels) -> Pixels {
        if matches!(self.owner, InjectionOwner::Hint | InjectionOwner::Debug) {
            font_size(size)
        } else {
            size
        }
    }
    pub(crate) fn padding(&self, size: Pixels) -> Pixels {
        if matches!(self.owner, InjectionOwner::Hint | InjectionOwner::Debug) {
            padding(size)
        } else {
            size * 0.
        }
    }
}

pub(crate) fn font_size(code_size: Pixels) -> Pixels {
    code_size * 0.8
}

pub(crate) fn padding(code_size: Pixels) -> Pixels {
    code_size * 0.12
}

pub(super) fn adjust_for_edit(hints: &mut Rc<Inlays>, range: &Range<usize>, inserted_len: usize) {
    if hints.last().is_none_or(|i| i.offset < range.start) {
        return;
    }
    let first = hints.partition_point(|i| i.offset < range.start);
    let end = hints.partition_point(|i| i.offset < range.end);
    if first != end {
        *hints = hints[..first]
            .iter()
            .chain(&hints[end..])
            .cloned()
            .collect();
    }
    if inserted_len != range.len() && first < hints.len() {
        for hint in &mut Rc::make_mut(hints)[first..] {
            hint.offset = hint.offset - range.len() + inserted_len;
        }
    }
}

/// A wrap boundary belongs to the following row. The last row also owns labels at EOF.
pub(crate) fn within(hints: &Inlays, range: Range<usize>, include_end: bool) -> &Inlays {
    let start = hints.partition_point(|i| i.offset < range.start);
    let end =
        hints.partition_point(|i| i.offset < range.end || include_end && i.offset == range.end);
    &hints[start..end]
}

/// Emit source fragments and zero-width anchors in display order, shared by paint and wrap.
pub(crate) fn visit(
    source: &str,
    start: usize,
    hints: &Inlays,
    mut emit: impl FnMut(Range<usize>, Option<&Injection>),
) {
    let mut from = 0;
    for label in hints {
        let at = label.offset - start;
        if !source.is_char_boundary(at) {
            continue;
        }
        if from < at {
            emit(from..at, None);
        }
        emit(at..at, Some(label));
        from = at;
    }
    if from < source.len() {
        emit(from..source.len(), None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn item(offset: usize, text: &str) -> Injection {
        Injection {
            offset,
            text: text.to_owned().into(),
            owner: InjectionOwner::Hint,
            index: 0,
            color: gpui::red(),
        }
    }

    #[test]
    fn anchors_follow_edits_and_drop_only_replaced_source() {
        let mut hints: Rc<Inlays> = vec![item(0, "a"), item(4, "b"), item(7, "c")].into();
        adjust_for_edit(&mut hints, &(4..4), "🦀".len());
        assert_eq!(
            hints.iter().map(|h| h.offset).collect::<Vec<_>>(),
            [0, 8, 11]
        );
        adjust_for_edit(&mut hints, &(7..11), 1);
        assert_eq!(hints.as_ref(), &[item(0, "a"), item(8, "c")]);
    }

    #[test]
    fn split_views_keep_their_own_anchors() {
        let mut hint = item(4, "type");
        let mut ghost = item(4, "preview");
        ghost.owner = InjectionOwner::Completion;
        let mut first: Rc<Inlays> = vec![ghost, hint.clone()].into();
        Rc::make_mut(&mut first).sort_by_key(|i| (i.offset, i.owner));
        let second = first.clone();
        adjust_for_edit(&mut first, &(0..0), 3);
        hint.offset = 7;
        assert_eq!(first[0], hint);
        assert_eq!(second[0].offset, 4);
        assert_eq!(first[1].owner, InjectionOwner::Completion);
        assert_eq!(first[1].offset, 7);
    }

    #[test]
    fn shared_anchors_and_line_end_are_laid_out_once_across_wraps() {
        let hints = [item(4, "a"), item(4, "中"), item(5, "end")];
        assert!(within(&hints, 0..4, false).is_empty());
        let mut parts = Vec::new();
        visit("x", 4, within(&hints, 4..5, true), |r, label| {
            parts.push((r, label.map(|i| i.text.to_string())));
        });
        assert_eq!(
            parts,
            [
                (0..0, Some("a".into())),
                (0..0, Some("中".into())),
                (0..1, None),
                (1..1, Some("end".into()))
            ]
        );
    }
}
