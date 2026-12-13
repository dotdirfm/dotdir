use super::*;

impl DotDir {
    pub(crate) fn pane_widths(&self, window: &Window) -> [f32; 2] {
        panel_widths(
            workspace::content_bounds(window).size.width.into(),
            self.settings.panel_split,
        )
    }
    pub(super) fn panel_content_height(&self, window: &Window) -> f32 {
        let prompt_height = if self.terminal_visible {
            COMMAND_LINE_HEIGHT
        } else {
            self.line_state.rows() as f32 * TERMINAL_ROW_HEIGHT
                + 2. * TERMINAL_PADDING
                + PANEL_MARGIN
        };
        f32::from(workspace::content_bounds(window).size.height)
            - 138.
            - PANEL_MARGIN
            - prompt_height
            - self.toolbar_extra_height(window)
            - if self.operation.active().is_some() {
                30.
            } else {
                0.
            }
            - if self.output_view.is_some() {
                OUTPUT_HEIGHT
            } else {
                0.
            }
    }

    pub(crate) fn terminal_height_for(&self, window: &Window, requested: f32) -> f32 {
        // Keep some file rows visible even at the top of the drag range.
        let available = self.panel_content_height(window) - 60. - PANEL_SPLITTER_WIDTH;
        snapped_terminal_height(requested, available)
    }

    pub fn layout_for(&self, pane: usize, window: &Window) -> PanelLayout {
        let terminal = if self.terminal_visible {
            self.terminal_height_for(window, self.settings.terminal_height) + PANEL_SPLITTER_WIDTH
        } else {
            0.
        };
        PanelLayout::new(
            self.listing(pane)
                .map_or_else(|| self.settings.presentation(pane), |l| l.mode),
            self.pane_widths(window)[pane] - 8.,
            self.panel_content_height(window) - terminal,
        )
    }
    pub fn layout(&self, window: &Window) -> (usize, usize) {
        let layout = self.layout_for(self.active, window);
        (layout.rows, layout.columns)
    }
    pub fn browser(&self, pane: usize) -> Option<&DirectoryBrowser> {
        match self.panes[pane]
            .tabs
            .get(self.panes[pane].active)
            .map(|tab| &tab.content)
        {
            Some(TabContent::Directory(browser)) => Some(browser),
            _ => None,
        }
    }
    pub fn browser_mut(&mut self, pane: usize) -> Option<&mut DirectoryBrowser> {
        let index = self.panes[pane].active;
        match self.panes[pane]
            .tabs
            .get_mut(index)
            .map(|tab| &mut tab.content)
        {
            Some(TabContent::Directory(browser)) => Some(browser),
            _ => None,
        }
    }
    pub(crate) fn leave_unmounted_drive(&mut self, path: &std::path::Path, cx: &App) {
        let mut old = vec![];
        let mut reload = vec![];
        for tab in self.panes.iter_mut().flat_map(|p| &mut p.tabs) {
            let TabContent::Directory(b) = &mut tab.content else {
                continue;
            };
            let Some(i) = b
                .columns
                .iter()
                .position(|d| d.path.host_path().is_some_and(|p| p.starts_with(path)))
            else {
                continue;
            };
            old.extend(b.columns[i..].iter().map(|d| d.id));
            if i == 0 {
                let fallback = dirs::home_dir()
                    .filter(|p| !p.starts_with(path))
                    .or_else(|| path.parent().map(ToOwned::to_owned))
                    .unwrap_or_default();
                *b = DirectoryBrowser::new(b.id, fallback.into());
            } else {
                b.columns.truncate(i);
                b.active = b.active.min(i - 1);
            }
            reload.push(b.current().id);
        }
        self.unwatch_removed_columns(old);
        for id in reload {
            self.reload(id);
        }
        self.persist(cx);
    }
    pub(super) fn unwatch_removed_columns(&mut self, ids: Vec<u64>) {
        for id in ids {
            if self.directory_by_id(id).is_none()
                && let Some(w) = &self.watcher
            {
                w.remove(&id.to_string());
            }
        }
    }
    pub(crate) fn redraw_at(&mut self, deadline: Instant, window: &Window, cx: &Context<Self>) {
        if self
            .redraw_deadline
            .is_some_and(|scheduled| scheduled <= deadline)
        {
            return;
        }
        self.redraw_deadline = Some(deadline);
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(deadline.saturating_duration_since(Instant::now()))
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.redraw_deadline == Some(deadline) {
                    this.redraw_deadline = None;
                    cx.notify();
                    window.refresh();
                }
            });
        })
        .detach();
    }
    pub fn reveal_column(&mut self, pane: usize, preview: bool) {
        if self.settings.presentation(pane) != Presentation::Columns {
            return;
        }
        if let Some(browser) = self.browser(pane) {
            let id = browser.id;
            let index = (browser.active + usize::from(preview)).min(browser.columns.len() - 1);
            self.panel_scrolls.entry(id).or_default().reveal(index);
        }
    }
    pub fn update_column_preview(&mut self, pane: usize) {
        if self.settings.presentation(pane) != Presentation::Columns {
            return;
        }
        let next_id = self.id();
        let Some(browser) = self.browser_mut(pane) else {
            return;
        };
        let old_ids = browser.columns.iter().map(|d| d.id).collect();
        let reload = browser.preview(next_id);
        self.unwatch_removed_columns(old_ids);
        if let Some(id) = reload {
            self.reload(id);
        }
    }
}
