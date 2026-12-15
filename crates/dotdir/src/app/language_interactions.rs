use super::*;
use crate::extension_window::Peer;
use gpui_kit::base::input::FoldRange;
use std::ops::Range;

#[derive(Default)]
pub(super) struct State {
    folds: Vec<(Peer, u64, Vec<FoldRange>)>,
    selection: Option<Chain>,
    pending: Option<Task<()>>,
}
struct Chain {
    id: u64,
    revision: u64,
    steps: Vec<Range<usize>>,
    index: usize,
}
impl DotDir {
    pub(super) fn update_folds(
        &mut self,
        peer: Peer,
        uri: &str,
        revision: Option<String>,
        ranges: Vec<(usize, usize)>,
        cx: &mut App,
    ) {
        let Some(doc) = self
            .documents
            .values()
            .find(|d| d.extension_uri().as_deref() == Some(uri))
        else {
            return;
        };
        let id = doc.id;
        let editor = doc.input.read(cx);
        if revision.is_some_and(|v| v != format!("{}:{}", id, editor.document_revision())) {
            return;
        }
        let len = editor.text().lines_len();
        let ranges: Vec<_> = ranges
            .into_iter()
            .filter(|&(a, b)| a < b && b < len)
            .map(|(a, b)| FoldRange::new(a, b))
            .collect();
        let before = self.interactions.folds.len();
        self.interactions
            .folds
            .retain(|(p, d, _)| *d != id || !p.ptr_eq(&peer));
        if ranges.is_empty() && before == self.interactions.folds.len() {
            return;
        }
        if !ranges.is_empty() {
            self.interactions.folds.push((peer, id, ranges));
        }
        self.apply_folds(id, cx);
    }
    fn apply_folds(&self, id: u64, cx: &mut App) {
        let Some(doc) = self.documents.get(&id) else {
            return;
        };
        let ranges = self
            .interactions
            .folds
            .iter()
            .filter(|(_, d, _)| *d == id)
            .flat_map(|(_, _, r)| r.iter().cloned())
            .collect();
        doc.input
            .update(cx, |state, cx| state.apply_provider_folds(ranges, cx));
    }
    pub(super) fn prune_interactions(&mut self, cx: &mut App) {
        let mut changed = vec![];
        self.interactions.folds.retain(|(peer, id, _)| {
            if peer.strong_count() == 0 || !self.documents.contains_key(id) {
                changed.push(*id);
                false
            } else {
                true
            }
        });
        for id in changed {
            self.apply_folds(id, cx);
        }
    }
    pub(super) fn resize_selection(&mut self, expand: bool, cx: &mut Context<Self>) {
        self.interactions.pending = None;
        let Some(id) = self.active_document() else {
            return;
        };
        let doc = &self.documents[&id];
        let editor = doc.input.read(cx);
        let revision = editor.document_revision();
        let selected = editor.selected_range();
        if let Some(chain) = &mut self.interactions.selection
            && chain.id == id
            && chain.revision == revision
            && chain.steps[chain.index] == selected
        {
            chain.index = if expand {
                (chain.index + 1).min(chain.steps.len() - 1)
            } else {
                chain.index.saturating_sub(1)
            };
            doc.input.update(cx, |s, cx| {
                s.set_selected_range(chain.steps[chain.index].clone(), cx)
            });
            return;
        }
        self.interactions.selection = None;
        if !expand {
            return;
        }
        let offset = if editor.is_selection_reversed() {
            selected.start
        } else {
            selected.end
        };
        let text = editor.text().clone();
        let tasks: Vec<_> = doc
            .services
            .buffers
            .iter()
            .filter(|b| b.providers.borrow().selection_ranges)
            .map(|b| {
                b.query(
                    &text,
                    "dotdir/selectionRanges",
                    b.position_params(&text, offset),
                    cx,
                )
            })
            .collect();
        if tasks.is_empty() {
            self.status =
                tr_static!("language-interactions-resize-selection-no-selection-range-provider")
                    .into();
            cx.notify();
            return;
        }
        self.interactions.pending = Some(cx.spawn(async move |this, cx| {
            let mut steps = vec![selected.clone()];
            for task in tasks {
                let Ok(value) = task.await else { continue };
                let Ok(ranges) = serde_json::from_value::<Vec<lsp_types::Range>>(value) else {
                    continue;
                };
                for range in ranges {
                    let (Some(a), Some(b)) = (
                        extension_adapter::offset_at(&text, range.start),
                        extension_adapter::offset_at(&text, range.end),
                    ) else {
                        continue;
                    };
                    let previous = steps.last().unwrap();
                    if a <= previous.start && previous.end <= b && &(a..b) != previous {
                        steps.push(a..b);
                    }
                }
                if steps.len() > 1 {
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| {
                if steps.len() < 2 || this.active_document() != Some(id) {
                    return;
                }
                let doc = &this.documents[&id];
                let state = doc.input.read(cx);
                if state.document_revision() != revision || state.selected_range() != selected {
                    return;
                }
                doc.input
                    .update(cx, |s, cx| s.set_selected_range(steps[1].clone(), cx));
                this.interactions.selection = Some(Chain {
                    id,
                    revision,
                    steps,
                    index: 1,
                });
            });
        }));
    }
}
