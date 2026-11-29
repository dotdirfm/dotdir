use super::*;

const HISTORY_LIMIT: usize = 256;

#[derive(Clone)]
struct Stop {
    pane: usize,
    path: SavedLocation,
    readonly: bool,
    cursor: CursorPosition,
}

#[derive(Default)]
pub(super) struct NavigationHistory {
    stops: VecDeque<Stop>,
    current: usize,
    live_document: Option<u64>,
    // A closed file can take several frames to reopen. Commit the traversal
    // only when its own open request actually focuses the destination.
    pending: Option<(usize, u64)>,
}

impl NavigationHistory {
    fn target(&self, backward: bool) -> Option<usize> {
        if backward {
            self.current.checked_sub(1)
        } else {
            (self.current + 1 < self.stops.len()).then_some(self.current + 1)
        }
    }

    pub(super) fn can_go(&self, backward: bool) -> bool {
        self.target(backward).is_some()
    }

    fn visit(&mut self, id: u64, stop: Stop, request: u64) -> Option<CursorPosition> {
        let matches = |candidate: &Stop| candidate.pane == stop.pane && candidate.path == stop.path;
        if let Some((target, expected)) = self.pending
            && request == expected
            && matches(&self.stops[target])
        {
            self.pending = None;
            self.current = target;
            self.live_document = Some(id);
            return Some(self.stops[target].cursor);
        }
        self.live_document = Some(id);
        if self.stops.get(self.current).is_some_and(matches) {
            return None;
        }
        self.pending = None;
        self.stops.truncate(self.current + 1);
        self.stops.push_back(stop);
        if self.stops.len() > HISTORY_LIMIT {
            self.stops.pop_front();
        }
        self.current = self.stops.len() - 1;
        None
    }

    pub(super) fn remember_cursor(&mut self, doc: &Document, cx: &App) {
        if self.live_document == Some(doc.id) {
            let stop = &mut self.stops[self.current];
            stop.cursor = CursorPosition::capture(doc.input.read(cx));
            stop.path = SavedLocation::from(&doc.path);
            stop.readonly = doc.readonly;
        }
    }

    pub(super) fn finish_without_document(&mut self, pane: usize, request: u64, retryable: bool) {
        if let Some((index, expected)) = self.pending
            && expected == request
            && self.stops[index].pane == pane
        {
            self.pending = None;
            if !retryable {
                self.forget(index);
            }
        }
    }

    fn forget(&mut self, target: usize) {
        self.pending = None;
        self.stops.remove(target);
        if target < self.current {
            self.current -= 1;
        }
    }
}

impl DotDir {
    pub(crate) fn editor_navigation_context(&self) -> &'static str {
        match (self.navigation.can_go(true), self.navigation.can_go(false)) {
            (true, true) => "TextEditor NavigationBack NavigationForward",
            (true, false) => "TextEditor NavigationBack",
            (false, true) => "TextEditor NavigationForward",
            (false, false) => "TextEditor",
        }
    }

    pub(super) fn visit_document(&mut self, id: u64, cx: &App) -> Option<CursorPosition> {
        let doc = self.documents.get(&id)?;
        let pane = self.active;
        // The deferred second focus of the same editor is common. Avoid
        // capturing it twice, and preserve a forward branch on refocus.
        if self.navigation.pending.is_none()
            && self.navigation.live_document == Some(id)
            && self.navigation.stops[self.navigation.current].pane == pane
        {
            return None;
        }
        if let Some(previous) = self
            .navigation
            .live_document
            .and_then(|id| self.documents.get(&id))
        {
            self.navigation.remember_cursor(previous, cx);
        }
        self.navigation.visit(
            id,
            Stop {
                pane,
                path: SavedLocation::from(&doc.path),
                readonly: doc.readonly,
                cursor: CursorPosition::capture(doc.input.read(cx)),
            },
            self.open_request[pane],
        )
    }

    pub(super) fn navigate_history(
        &mut self,
        backward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        while let Some(target) = self.navigation.target(backward) {
            let stop = &self.navigation.stops[target];
            let pane = stop.pane;
            let readonly = stop.readonly;
            // Prefer a live buffer even when its backing file was removed.
            let document = self
                .documents
                .values()
                .find(|doc| SavedLocation::from(&doc.path) == stop.path);
            let existing = document.and_then(|doc| {
                self.panes[pane]
                    .tabs
                    .iter()
                    .position(|tab| matches!(tab.content, TabContent::Document(id) if id == doc.id))
            });
            let after = self.preview_origin(pane);
            let request = self.open_request[pane] + 1;
            if let Some(mut index) = existing {
                if after.is_some() && self.panes[pane].tabs[index].preview {
                    self.panes[pane].activate_preview(index, after);
                    index = self.panes[pane].active;
                    self.release_unused_documents(cx);
                }
                self.navigation.pending = Some((target, request));
                self.set_tab(pane, index, window, cx);
                return;
            }
            let path = document
                .map(|doc| doc.path.clone())
                .or_else(|| stop.path.clone().restore_file(&ARCHIVE_FORMATS));
            if let Some(path) = path {
                self.navigation.pending = Some((target, request));
                self.open_document_into(
                    pane,
                    path,
                    readonly,
                    FileTab::Preview { after },
                    window,
                    cx,
                );
                return;
            }
            self.navigation.forget(target);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{NavigationHistory, SavedLocation, Stop};
    use serde_json::json;

    fn stop(pane: usize, name: &str, line: usize) -> Stop {
        Stop {
            pane,
            path: SavedLocation::Local(name.into()),
            readonly: false,
            cursor: serde_json::from_value(json!({
                "position": { "line": line, "character": 7 },
                "scroll_x": 0.,
                "scroll_y": -(line as f64) * 16.,
            }))
            .unwrap(),
        }
    }

    #[test]
    fn history_restores_each_visit_and_branches_after_going_back() {
        let mut history = NavigationHistory::default();
        let a = stop(0, "caller.ts", 20);
        let b = stop(1, "definition.ts", 55);
        for (id, entry) in [
            (1, a.clone()),
            (2, b.clone()),
            (3, stop(0, "example.ts", 5)),
        ] {
            history.visit(id, entry, 1);
        }
        history.pending = Some((history.target(true).unwrap(), 4));
        // A focus callback for the old editor arrives while the preview is reopening.
        assert!(history.visit(3, stop(0, "example.ts", 8), 2).is_none());
        let restored = history.visit(4, stop(1, "definition.ts", 0), 4);
        assert!(restored == Some(b.cursor));
        history.pending = Some((history.target(true).unwrap(), 5));
        assert!(history.visit(1, stop(0, "caller.ts", 0), 5) == Some(a.cursor));
        assert!(!history.can_go(true));
        history.pending = Some((history.target(false).unwrap(), 6));
        assert!(history.visit(4, stop(1, "definition.ts", 0), 6) == Some(b.cursor));
        history.visit(4, b, 6);
        assert!(history.can_go(false));
        history.visit(1, stop(1, "caller.ts", 2), 7);
        assert!(!history.can_go(false));
        assert_eq!(history.stops.len(), 3);
    }

    #[test]
    fn stale_replies_and_missing_targets_preserve_the_current_stop() {
        let mut history = NavigationHistory::default();
        for pane in [0, 1] {
            history.visit(1, stop(pane, "shared.rs", pane), 1);
        }
        assert!(history.can_go(true));
        history.pending = Some((0, 2));
        history.finish_without_document(1, 2, false);
        history.finish_without_document(0, 1, false);
        assert_eq!(history.pending, Some((0, 2)));
        history.finish_without_document(0, 2, true);
        assert!(history.can_go(true));
        assert!(history.pending.is_none());
        history.forget(0);
        assert_eq!(history.stops[history.current].pane, 1);
        assert!(!history.can_go(true));
        assert!(!history.can_go(false));
    }
}
