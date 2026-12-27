use super::*;

impl DotDir {
    pub(super) fn preview_target(&self) -> Option<(usize, usize)> {
        let pane = &self.panes[self.active];
        let tab = pane.tabs.get(pane.active)?;
        if tab.preview {
            return Some((self.active, pane.active));
        }
        self.panes[1 - self.active]
            .tabs
            .iter()
            .position(|target| target.preview && target.preview_source == Some(tab.id()))
            .map(|index| (1 - self.active, index))
    }
    pub(super) fn preview_origin(&self, pane: usize) -> Option<u64> {
        (pane == self.active).then(|| self.panes[pane].tabs[self.panes[pane].active].id())
    }

    pub(super) fn start_preview(
        &mut self,
        source: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source_id = self.panes[source].tabs[self.panes[source].active].id();
        let pane = 1 - source;
        if let Some(index) = self.panes[pane]
            .tabs
            .iter()
            .position(|tab| tab.preview && tab.preview_source.is_some())
            .or_else(|| {
                self.panes[pane]
                    .tabs
                    .iter()
                    .position(Tab::is_definition_preview)
            })
        {
            self.panes[pane].tabs[index].preview_source = Some(source_id);
            self.panes[pane].active = index;
        } else {
            let id = self.id();
            let mut tab = Tab::new(TabContent::Pending {
                id,
                path: None,
                error: None,
            });
            tab.preview = true;
            tab.preview_source = Some(source_id);
            self.panes[pane].insert_after_active(tab);
        }
        let panel = &mut self.panes[pane];
        panel.tabs[panel.active].opposite_file = Some(OppositeFile {
            source: source_id,
            modified: false,
        });
        self.sync_previews(window, cx);
        cx.notify();
    }
    pub(super) fn sync_previews(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.panels_visible || self.maximized_pane().is_some() {
            return;
        }
        for pane in 0..2 {
            let source = 1 - pane;
            let Some(source_tab) = self.panes[source].tabs.get(self.panes[source].active) else {
                continue;
            };
            let source_id = source_tab.id();
            if !self.panes[pane]
                .tabs
                .iter()
                .any(|tab| tab.preview && tab.preview_source == Some(source_id))
            {
                continue;
            }
            let path = self
                .directory(source)
                .and_then(Directory::focused)
                .filter(|entry| !entry.directory && !entry.parent)
                .map(|entry| entry.path.clone());
            // A switched-away source tab pauses following; it does not clear its preview.
            let targets = self.panes[pane]
                .tabs
                .iter()
                .filter(|tab| tab.follows_changed_file(source_id, &path))
                .map(Tab::id)
                .collect::<Vec<_>>();
            for id in targets {
                let request = self.id();
                let refocus = self.has_tab_focus(pane, id, window, cx);
                if let Some(tab) = self.panes[pane].tabs.iter_mut().find(|tab| tab.id() == id) {
                    tab.navigation = Default::default();
                    tab.begin_preview_load(path.clone(), request, Instant::now());
                }
                if refocus {
                    self.focus_pane(pane, window, cx);
                }
                self.release_unused_documents(cx);
                if let Some(path) = path.clone() {
                    self.open_document_into(pane, path, true, FileTab::Existing(id), window, cx);
                }
                cx.notify();
            }
        }
    }
    pub(crate) fn update_preview_display(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let mut next_redraw = None;
        let mut released = false;
        let mut refocus = None;
        let maximized = self.maximized_pane();
        for (pane_index, pane) in self.panes.iter_mut().enumerate() {
            for (index, tab) in pane.tabs.iter_mut().enumerate() {
                let visible = self.panels_visible
                    && maximized.is_none_or(|p| p == pane_index)
                    && pane.active == index;
                if let Some(previous) = &tab.previous_preview {
                    if now >= previous.deadline
                        || (visible
                            && matches!(&tab.content, TabContent::Media { view, .. }
                            if view.update(cx, |view, cx| view.preview_ready(window, cx))))
                    {
                        tab.previous_preview = None;
                        released = true;
                        if visible && pane_index == self.active && self.focus.is_focused(window) {
                            refocus = Some(tab.id());
                        }
                    } else {
                        if visible {
                            next_redraw =
                                Some(next_redraw.map_or(previous.deadline, |deadline: Instant| {
                                    deadline.min(previous.deadline)
                                }));
                        }
                        if let TabContent::Media { view, .. } = &previous.content {
                            view.update(cx, |view, cx| view.set_visible(false, cx));
                        }
                    }
                }
                if let TabContent::Media { view, .. } = &tab.content {
                    view.update(cx, |view, cx| {
                        view.set_visible(visible && tab.previous_preview.is_none(), cx)
                    });
                }
            }
        }
        if released {
            self.release_unused_documents(cx);
        }
        if let Some(deadline) = next_redraw {
            self.redraw_at(deadline, window, cx);
        }
        if let Some(id) = refocus {
            let view = cx.weak_entity();
            window.on_next_frame(move |window, cx| {
                let _ = view.update(cx, |this, cx| {
                    let pane = &this.panes[this.active];
                    if !this.has_dialog()
                        && this.focus.is_focused(window)
                        && pane.tabs[pane.active].id() == id
                    {
                        this.focus_active_content(window, cx);
                    }
                });
            });
        }
    }
}
