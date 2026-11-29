//! Display-only labels anchored to source UTF-8 byte offsets.
use gpui::{Pixels, SharedString};
use std::{ops::Range, rc::Rc};

pub(crate) type Inlays = [(usize, SharedString)];

pub(crate) fn font_size(code_size: Pixels) -> Pixels {
    code_size * 0.8
}

pub(crate) fn padding(code_size: Pixels) -> Pixels {
    code_size * 0.12
}

pub(super) fn adjust_for_edit(hints: &mut Rc<Inlays>, range: &Range<usize>, inserted_len: usize) {
    if hints.last().is_none_or(|(at, _)| *at < range.start) {
        return;
    }
    *hints = hints
        .iter()
        .filter_map(|(at, label)| {
            if range.contains(at) {
                return None;
            }
            let shifted = if *at >= range.end {
                *at - range.len() + inserted_len
            } else {
                *at
            };
            Some((shifted, label.clone()))
        })
        .collect();
}

/// A wrap boundary belongs to the following row. The last row also owns labels at EOF.
pub(crate) fn within(hints: &Inlays, range: Range<usize>, include_end: bool) -> &Inlays {
    let start = hints.partition_point(|(at, _)| *at < range.start);
    let end = hints.partition_point(|(at, _)| *at < range.end || include_end && *at == range.end);
    &hints[start..end]
}

/// Emit source fragments and zero-width anchors in display order, shared by paint and wrap.
pub(crate) fn visit(
    source: &str,
    start: usize,
    hints: &Inlays,
    mut emit: impl FnMut(Range<usize>, Option<&SharedString>),
) {
    let mut from = 0;
    for (at, label) in hints {
        let at = *at - start;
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

    #[test]
    fn anchors_follow_edits_and_drop_only_replaced_source() {
        let mut hints: Rc<Inlays> = vec![(0, "a".into()), (4, "b".into()), (7, "c".into())].into();
        adjust_for_edit(&mut hints, &(4..4), "🦀".len());
        assert_eq!(hints.iter().map(|h| h.0).collect::<Vec<_>>(), [0, 8, 11]);
        adjust_for_edit(&mut hints, &(7..11), 1);
        assert_eq!(hints.as_ref(), &[(0, "a".into()), (8, "c".into())]);
    }

    #[test]
    fn shared_anchors_and_line_end_are_laid_out_once_across_wraps() {
        let hints = [(4, "a".into()), (4, "中".into()), (5, "end".into())];
        assert!(within(&hints, 0..4, false).is_empty());
        let mut parts = Vec::new();
        visit("x", 4, within(&hints, 4..5, true), |r, label| {
            parts.push((r, label.map(ToString::to_string)));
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
