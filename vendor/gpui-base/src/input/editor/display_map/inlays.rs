//! Map a visual row containing display-only labels to the original UTF-8 byte offsets.
use gpui::{SharedString, TextRun};
use std::ops::Range;

pub(crate) type Inlays = [(usize, SharedString)];

pub(crate) struct Projection {
    pub text: SharedString,
    // (source byte offset, range occupied by the label in the displayed string)
    spans: Vec<(usize, Range<usize>)>,
}

impl Projection {
    pub(crate) fn new(
        source: &str,
        start: usize,
        include_end: bool,
        hints: &Inlays,
    ) -> Option<Self> {
        let end = start + source.len();
        let first = hints.partition_point(|(offset, _)| *offset < start);
        let mut spans = Vec::new();
        let mut text = String::new();
        let mut at = 0;
        for (offset, label) in &hints[first..] {
            if *offset > end || *offset == end && !include_end {
                break;
            }
            let offset = *offset - start;
            if !source.is_char_boundary(offset) {
                continue;
            }
            text.push_str(&source[at..offset]);
            let before = text.len();
            text.push_str(label);
            spans.push((offset, before..text.len()));
            at = offset;
        }
        if spans.is_empty() {
            return None;
        }
        text.push_str(&source[at..]);
        Some(Self {
            text: text.into(),
            spans,
        })
    }

    pub(crate) fn display_offset(&self, source: usize, after_labels: bool) -> usize {
        let i = self
            .spans
            .partition_point(|(at, _)| *at < source || after_labels && *at == source);
        i.checked_sub(1).map_or(source, |i| {
            let (at, span) = &self.spans[i];
            span.end + (source - at)
        })
    }

    pub(crate) fn source_offset(&self, display: usize) -> usize {
        let i = self
            .spans
            .partition_point(|(_, span)| span.start <= display);
        i.checked_sub(1).map_or(display, |i| {
            let (at, span) = &self.spans[i];
            at + display.saturating_sub(span.end)
        })
    }

    pub(crate) fn runs(&self, original: &[TextRun], hint: TextRun) -> Vec<TextRun> {
        let mut runs = Vec::with_capacity(original.len() + self.spans.len() * 2);
        let mut spans = self.spans.iter().peekable();
        let mut at = 0;
        for run in original {
            let end = at + run.len;
            while let Some((offset, span)) = spans.next_if(|(offset, _)| *offset <= end) {
                if *offset > at {
                    runs.push(TextRun {
                        len: offset - at,
                        ..run.clone()
                    });
                }
                runs.push(TextRun {
                    len: span.len(),
                    ..hint.clone()
                });
                at = *offset;
            }
            if end > at {
                runs.push(TextRun {
                    len: end - at,
                    ..run.clone()
                });
            }
            at = end;
        }
        // Empty source rows have no syntax runs.
        runs.extend(spans.map(|(_, span)| TextRun {
            len: span.len(),
            ..hint.clone()
        }));
        runs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn labels_share_a_source_position_and_never_consume_a_source_byte() {
        let hints = [(4, "a".into()), (4, "中".into()), (5, " end".into())];
        let p = Projection::new("🦀x", 0, true, &hints).unwrap();
        assert_eq!(p.text.as_ref(), "🦀a中x end");
        for i in 4..=8 {
            assert_eq!(p.source_offset(i), 4);
        }
        for i in [0, 4, 5] {
            assert_eq!(p.source_offset(p.display_offset(i, true)), i);
        }
        assert!(Projection::new("🦀", 0, false, &hints).is_none());
        assert_eq!(
            Projection::new("x", 4, true, &hints).unwrap().text.as_ref(),
            "a中x end"
        );
    }
}
