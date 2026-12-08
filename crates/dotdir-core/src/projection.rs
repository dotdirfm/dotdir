//! In-memory language projections. All offsets are UTF-8 bytes, never LSP columns.
use std::{
    collections::HashSet,
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Create once per buffer revision and clone for outstanding requests.
#[derive(Clone, Debug)]
pub struct Snapshot(Arc<Source>);
#[derive(Debug)]
struct Source {
    path: PathBuf,
    text: String,
}

/// Optional metadata for the primary output. Component anchors are navigation-only.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Metadata {
    /// Byte ranges of module specifiers in the generated document, excluding quotes.
    pub imports: Vec<Range<usize>>,
    pub diagnostics: Vec<(Range<usize>, String)>,
    pub component: Option<Range<usize>>,
}

pub trait Provider: Send + Sync {
    /// Providers that can interrupt long conversions may bind a per-buffer epoch.
    /// Editing or closing the buffer increments it without waiting for the worker.
    fn bind(
        self: Arc<Self>,
        _epoch: Arc<std::sync::atomic::AtomicU64>,
    ) -> Option<Arc<dyn Provider>> {
        None
    }

    fn project(&self, path: &Path, text: &str) -> Result<Vec<Output>, String>;
    fn project_with_metadata(
        &self,
        path: &Path,
        text: &str,
    ) -> Result<(Vec<Output>, Metadata), String> {
        Ok((self.project(path, text)?, Metadata::default()))
    }
}

/// A stable, provider-local ID identifies an output across revisions.
/// Each span pairs identical source and generated text. Helpers have no span.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Output {
    pub id: String,
    pub language: String,
    pub text: String,
    pub spans: Vec<Span>,
}
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Span {
    pub source: Range<usize>,
    pub generated: Range<usize>,
}

pub struct Document {
    snapshot: Snapshot,
    output: Output,
}

impl Snapshot {
    pub fn new(path: PathBuf, text: String) -> Self {
        Self(Arc::new(Source { path, text }))
    }
    pub fn project(&self, provider: &dyn Provider) -> Result<Vec<Document>, String> {
        Ok(self.project_with_metadata(provider)?.0)
    }
    pub fn project_with_metadata(
        &self,
        provider: &dyn Provider,
    ) -> Result<(Vec<Document>, Metadata), String> {
        let mut ids = HashSet::new();
        let (outputs, metadata) = provider.project_with_metadata(&self.0.path, &self.0.text)?;
        outputs
            .into_iter()
            .map(|mut output| {
                if output.id.trim().is_empty()
                    || output.language.trim().is_empty()
                    || !ids.insert(output.id.clone())
                {
                    return Err("Expected unique document IDs and nonempty languages".into());
                }
                output.spans.sort_by_key(|s| s.generated.start);
                let mut checked: Vec<Span> = Vec::new();
                for span in output.spans.drain(..) {
                    let original = self.0.text.get(span.source.clone());
                    if span.source.is_empty()
                        || original.is_none()
                        || original != output.text.get(span.generated.clone())
                    {
                        return Err(format!("Invalid projection span {span:?}"));
                    }
                    if let Some(last) = checked.last_mut() {
                        if last.generated.end > span.generated.start {
                            return Err("Overlapping generated spans".into());
                        }
                        if last.generated.end == span.generated.start
                            && last.source.end == span.source.start
                        {
                            last.generated.end = span.generated.end;
                            last.source.end = span.source.end;
                            continue;
                        }
                    }
                    checked.push(span);
                }
                output.spans = checked;
                Ok(Document {
                    snapshot: self.clone(),
                    output,
                })
            })
            .collect::<Result<Vec<_>, String>>()
            .map(|docs| (docs, metadata))
    }
}

impl Document {
    pub fn id(&self) -> &str {
        &self.output.id
    }
    pub fn language(&self) -> &str {
        &self.output.language
    }
    pub fn text(&self) -> &str {
        &self.output.text
    }
    pub fn is_current(&self, current: &Snapshot) -> bool {
        Arc::ptr_eq(&self.snapshot.0, &current.0)
    }
    /// A template may use one source expression in several generated contexts.
    pub fn to_generated(&self, current: &Snapshot, range: Range<usize>) -> Vec<Range<usize>> {
        if !self.is_current(current) || current.0.text.get(range.clone()).is_none() {
            return vec![];
        }
        self.output
            .spans
            .iter()
            .filter_map(|s| translate(&range, &s.source, &s.generated))
            .collect()
    }
    /// Reject stale replies, synthetic code and ambiguous insertions at seams.
    pub fn to_source(&self, current: &Snapshot, range: Range<usize>) -> Option<Range<usize>> {
        if !self.is_current(current) {
            return None;
        }
        self.output.text.get(range.clone())?;
        let spans = &self.output.spans;
        let first = spans.partition_point(|s| s.generated.end < range.start);
        let mut hits = spans[first..]
            .iter()
            .take_while(|s| s.generated.start <= range.start)
            .filter_map(|s| translate(&range, &s.generated, &s.source));
        let hit = hits.next()?;
        hits.next().is_none().then_some(hit)
    }
}

fn translate(r: &Range<usize>, from: &Range<usize>, to: &Range<usize>) -> Option<Range<usize>> {
    (from.start <= r.start && r.end <= from.end)
        .then(|| to.start + (r.start - from.start)..to.start + (r.end - from.start))
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fixture(fn() -> Vec<Output>);
    impl Provider for Fixture {
        fn project(&self, _: &Path, _: &str) -> Result<Vec<Output>, String> {
            Ok((self.0)())
        }
    }
    fn source() -> Snapshot {
        Snapshot::new("component".into(), "🦀ab".into())
    }
    fn span(source: Range<usize>, generated: Range<usize>) -> Span {
        Span { source, generated }
    }
    fn output(id: &str) -> Output {
        Output {
            id: id.into(),
            language: "typescriptreact".into(),
            text: "(🦀ab)a".into(),
            spans: vec![span(4..6, 5..7), span(0..4, 1..5), span(4..5, 8..9)],
        }
    }
    #[test]
    fn unicode_repeated_and_generated_regions() {
        let s = source();
        let docs = s
            .project(&Fixture(|| vec![output("template"), output("script")]))
            .unwrap();
        assert_eq!(docs.len(), 2);
        let d = &docs[0];
        assert_eq!(d.to_generated(&s, 4..5), vec![5..6, 8..9]);
        assert_eq!(d.to_source(&s.clone(), 1..7), Some(0..6));
        assert_eq!(d.to_source(&s, 7..7), Some(6..6));
        for r in [0..1, 2..3, 6..9, 10..10] {
            assert_eq!(d.to_source(&s, r), None)
        }
        assert!(d.to_generated(&s, 1..1).is_empty());
    }
    #[test]
    fn rejects_stale_replies_even_after_undo() {
        let s = source();
        let docs = s.project(&Fixture(|| vec![output("a")])).unwrap();
        assert_eq!(docs[0].to_source(&source(), 1..7), None);
        assert!(docs[0].to_generated(&source(), 0..6).is_empty());
    }
    #[test]
    fn ambiguous_insertions_are_unsafe() {
        let s = source();
        let docs = s
            .project(&Fixture(|| {
                vec![Output {
                    text: "aa".into(),
                    spans: vec![span(4..5, 0..1), span(4..5, 1..2)],
                    ..output("a")
                }]
            }))
            .unwrap();
        assert_eq!(docs[0].to_source(&s, 1..1), None);
        assert_eq!(docs[0].to_source(&s, 1..2), Some(4..5));
    }
    #[test]
    fn malformed_outputs_fail_atomically() {
        let s = source();
        assert!(
            s.project(&Fixture(|| vec![output("a"), output("a")]))
                .is_err()
        );
        assert!(
            s.project(&Fixture(|| vec![Output {
                spans: vec![span(0..2, 1..3)],
                ..output("a")
            }]))
            .is_err()
        );
        assert!(
            s.project(&Fixture(|| vec![Output {
                spans: vec![span(4..5, 5..6); 2],
                ..output("a")
            }]))
            .is_err()
        );
    }
}
