use super::*;

const HISTORY_LIMIT: usize = 256;

#[derive(Clone)]
struct Stop {
    pane: usize,
    path: SavedLocation,
    readonly: bool,
    cursor: CursorPosition,
}

#[derive(Default, Clone)]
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
        self.push(stop);
        None
    }

    fn jump_within_document(&mut self, cursor: CursorPosition) {
        let Some(mut stop) = self.stops.get(self.current).cloned() else {
            return;
        };
        if stop.cursor.same_position(cursor) {
            return;
        }
        stop.cursor = cursor;
        self.push(stop);
    }

    fn push(&mut self, stop: Stop) {
        self.pending = None;
        self.stops.truncate(self.current + 1);
        self.stops.push_back(stop);
        if self.stops.len() > HISTORY_LIMIT {
            self.stops.pop_front();
        }
        self.current = self.stops.len() - 1;
    }

    pub(super) fn remember_cursor(&mut self, doc: &Document, cx: &App) {
        if self.live_document == Some(doc.id) {
            let stop = &mut self.stops[self.current];
            stop.cursor = CursorPosition::capture(doc.input.read(cx));
            stop.path = SavedLocation::from(&doc.path);
            stop.readonly = doc.readonly;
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
        match (self.can_navigate(true), self.can_navigate(false)) {
            (true, true) => "TextEditor NavigationBack NavigationForward",
            (true, false) => "TextEditor NavigationBack",
            (false, true) => "TextEditor NavigationForward",
            (false, false) => "TextEditor",
        }
    }

    pub(super) fn can_navigate(&self, back: bool) -> bool {
        let pane = &self.panes[self.active];
        pane.tabs
            .get(pane.active)
            .is_some_and(|tab| match &tab.content {
                TabContent::Directory(browser) => browser.history.can_go(back),
                TabContent::Document(_) => tab.navigation.can_go(back),
                _ => false,
            })
    }

    // Copy the trail only for a deliberate source jump. Merely focusing another
    // tab must never connect two unrelated files.
    pub(super) fn document_history(&self, cx: &App) -> NavigationHistory {
        let Some(doc) = self
            .active_document()
            .and_then(|id| self.documents.get(&id))
        else {
            return Default::default();
        };
        let pane = &self.panes[self.active];
        let mut history = pane.tabs[pane.active].navigation.clone();
        history.remember_cursor(doc, cx);
        history
    }

    pub(super) fn jump_in_active_document(
        &mut self,
        pane: usize,
        path: &Location,
        position: Option<lsp_types::Position>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (Some(id), Some(position)) = (self.active_document(), position) else {
            return false;
        };
        if pane != self.active || self.documents[&id].path != *path {
            return false;
        }
        let mut history = self.document_history(cx);
        self.reveal_source_position(id, position, window, cx);
        history.jump_within_document(CursorPosition::capture(self.documents[&id].input.read(cx)));
        let panel = &mut self.panes[pane];
        panel.tabs[panel.active].navigation = history;
        cx.notify();
        true
    }

    pub(super) fn visit_document(&mut self, id: u64, cx: &App) -> Option<CursorPosition> {
        let doc = self.documents.get(&id)?;
        let pane = self.active;
        let request = self.panes[pane].request();
        let panel = &mut self.panes[pane];
        let history = &mut panel.tabs[panel.active].navigation;
        if history.pending.is_none() && history.live_document == Some(id) {
            history.stops[history.current].pane = pane;
            return None;
        }
        history.visit(
            id,
            Stop {
                pane,
                path: SavedLocation::from(&doc.path),
                readonly: doc.readonly,
                cursor: CursorPosition::capture(doc.input.read(cx)),
            },
            request,
        )
    }

    pub(super) fn navigate_history(
        &mut self,
        backward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.active;
        if let Some(browser) = self.browser_mut(pane) {
            // Navigation may rebuild the entire column chain. Preserve the
            // traversal stacks instead of recording that rebuild as a new visit.
            let mut history = std::mem::take(&mut browser.history);
            let Some(stop) = history.traverse(browser.current(), backward) else {
                browser.history = history;
                return;
            };
            self.navigate_preserving_columns(pane, stop.path, window, cx);
            if let Some(browser) = self.browser_mut(pane) {
                browser.history = history;
                let dir = browser.current_mut();
                if dir.loading {
                    dir.restore_name = stop.cursor.or_else(|| dir.restore_name.take());
                    dir.restore_top = stop.first;
                }
            }
            cx.notify();
            return;
        }
        let mut history = self.document_history(cx);
        while let Some(target) = history.target(backward) {
            let stop = &history.stops[target];
            let pane = stop.pane;
            let readonly = stop.readonly;
            // Prefer a live buffer even when its backing file was removed.
            let document = self.documents.values().find(|doc| {
                doc.readonly == readonly && SavedLocation::from(&doc.path) == stop.path
            });
            let existing = document.and_then(|doc| {
                self.panes[pane]
                    .tabs
                    .iter()
                    .position(|tab| matches!(tab.content, TabContent::Document(id) if id == doc.id))
            });
            let after = self.preview_origin(pane);
            let request = self.panes[pane].request() + 1;
            if let Some(mut index) = existing {
                if after.is_some() && self.panes[pane].tabs[index].preview {
                    self.panes[pane].activate_preview(index, after);
                    index = self.panes[pane].active;
                    self.release_unused_documents(cx);
                }
                history.pending = Some((target, request));
                self.panes[pane].tabs[index].navigation = history;
                self.set_tab(pane, index, window, cx);
                return;
            }
            let path = document
                .map(|doc| doc.path.clone())
                .or_else(|| stop.path.clone().restore_file(&ARCHIVE_FORMATS));
            if let Some(path) = path {
                history.pending = Some((target, request));
                self.panes[pane].opening.pending_navigation = Some((request, history));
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
            history.forget(target);
            let panel = &mut self.panes[self.active];
            panel.tabs[panel.active].navigation = history.clone();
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
    fn same_file_jumps_restore_scroll_and_branch_without_duplicate_stops() {
        let mut h = NavigationHistory::default();
        let a = stop(0, "same.ts", 8);
        let b = stop(0, "same.ts", 90);
        h.visit(1, a.clone(), 1);
        h.jump_within_document(b.cursor);
        h.jump_within_document(b.cursor);
        assert_eq!(h.stops.len(), 2);
        h.pending = Some((h.target(true).unwrap(), 2));
        assert!(h.visit(1, b.clone(), 2) == Some(a.cursor));
        h.jump_within_document(a.cursor);
        assert!(h.can_go(false));
        h.pending = Some((h.target(false).unwrap(), 3));
        assert!(h.visit(1, a.clone(), 3) == Some(b.cursor));
        h.pending = Some((0, 4));
        h.visit(1, b, 4);
        h.jump_within_document(stop(0, "same.ts", 44).cursor);
        assert!(h.can_go(true) && !h.can_go(false));
    }

    #[test]
    fn independent_opens_do_not_join_definition_trails() {
        let mut first = NavigationHistory::default();
        first.visit(1, stop(0, "first.rs", 12), 1);
        let mut second = NavigationHistory::default();
        second.visit(2, stop(0, "second.rs", 7), 2);
        assert!(!second.can_go(true));
        let mut jump = first.clone();
        jump.visit(3, stop(1, "definition.rs", 4), 3);
        assert!(jump.can_go(true));
        assert!(!first.can_go(false));
        assert!(!second.can_go(true));
        jump.pending = Some((0, 4));
        assert!(jump.visit(1, stop(0, "first.rs", 0), 4) == Some(stop(0, "first.rs", 12).cursor));
        assert!(jump.can_go(false));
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
        assert!(history.visit(1, stop(1, "shared.rs", 1), 1).is_none());
        assert_eq!(history.pending, Some((0, 2)));
        history.forget(0);
        assert_eq!(history.stops[history.current].pane, 1);
        assert!(!history.can_go(true));
        assert!(!history.can_go(false));
    }
}
