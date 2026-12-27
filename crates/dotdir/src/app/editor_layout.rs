use super::*;

/// F3 and F4 share a temporary layout with its own results split.
#[derive(Clone, Copy)]
pub(super) struct EditLayout {
    pane: usize,
    origin: u64,
    entry: u64,
    results: Option<Results>,
    split: f32,
}

#[derive(Clone, Copy)]
struct Results {
    tab: u64,
    previous: u64,
}

impl DotDir {
    pub(super) fn begin_editor_layout(&mut self, pane: usize, origin: u64) {
        if self.settings.full_width_editor
            && self.active == pane
            && self.tab_position(origin).is_some_and(|(p, _)| p == pane)
        {
            let panel = &self.panes[pane];
            self.edit_layout = Some(EditLayout {
                pane,
                origin,
                entry: panel.tabs[panel.active].id(),
                results: None,
                split: if pane == 0 { 0.68 } else { 0.32 },
            });
        }
    }

    pub(crate) fn maximized_pane(&self) -> Option<usize> {
        self.edit_layout
            .filter(|e| e.results.is_none())
            .map(|e| e.pane)
    }

    pub(crate) fn pane_visible(&self, pane: usize) -> bool {
        self.panels_visible && self.maximized_pane().is_none_or(|p| p == pane)
    }

    pub(crate) fn pane_widths(&self, window: &Window) -> [f32; 2] {
        let width = f32::from(workspace::content_bounds(window).size.width);
        if let Some(pane) = self.maximized_pane() {
            let mut widths = [0.; 2];
            widths[pane] = (width - 2. * PANEL_MARGIN).max(0.);
            return widths;
        }
        panel_widths(
            width,
            self.edit_layout
                .map_or(self.settings.panel_split, |e| e.split),
        )
    }

    pub(crate) fn resize_panel_split(&mut self, split: f32) {
        if let Some(editor) = &mut self.edit_layout {
            editor.split = split;
        } else if self.settings.panel_split != split {
            self.settings.panel_split = split;
            self.checkpoints.split_changed();
        }
    }

    // A definition or reference gets its own reusable preview. Keep the
    // original viewer or editor available during cross-file navigation.
    pub(super) fn keep_entry_for_navigation(&mut self, pane: usize) {
        if let Some(layout) = self.edit_layout.filter(|e| e.pane == pane) {
            let panel = &mut self.panes[pane];
            let tab = &mut panel.tabs[panel.active];
            if tab.id() == layout.entry {
                tab.make_permanent();
            }
        }
    }

    pub(super) fn install_editor_results(&mut self, pane: usize, mut tab: Tab) {
        let panel = &mut self.panes[pane];
        if let Some(edit) = self.edit_layout.as_mut().filter(|e| e.pane != pane) {
            let previous = edit
                .results
                .map_or(panel.tabs[panel.active].id(), |r| r.previous);
            let current = &panel.tabs[panel.active];
            let replace = current.preview && edit.results.is_some_and(|r| r.tab == current.id());
            edit.results = Some(Results {
                tab: tab.id(),
                previous,
            });
            tab.preview = true;
            if replace {
                panel.tabs[panel.active] = tab;
            } else {
                panel.insert_after_active(tab);
            }
        } else {
            panel.show_file_preview(tab, None, false, None);
        }
    }

    fn restore_results_pane(&mut self, edit: EditLayout, close_pinned: bool) {
        let Some(results) = edit.results else { return };
        let panel = &mut self.panes[1 - edit.pane];
        if let Some(index) = panel
            .tabs
            .iter()
            .position(|t| t.id() == results.tab && (t.preview || close_pinned))
            && panel.tabs.len() > 1
        {
            panel.remove_tab(index);
        }
        if let Some(index) = panel.tabs.iter().position(|t| t.id() == results.previous) {
            panel.select(index);
        }
    }

    pub(crate) fn reconcile_editor_layout(&mut self) {
        let Some(edit) = self.edit_layout else { return };
        let panel = &self.panes[edit.pane];
        let showing_file = panel.tabs.get(panel.active).is_some_and(|tab| {
            matches!(
                tab.content,
                TabContent::Document(_)
                    | TabContent::Hex { .. }
                    | TabContent::Image { .. }
                    | TabContent::Media { .. }
                    | TabContent::Custom(_)
                    | TabContent::Pending { .. }
                    | TabContent::Virtual { .. }
            ) || (tab.id() == edit.entry && matches!(&tab.content,
                TabContent::Directory(browser) if browser.current().path.archive_source().is_some()
            ))
        });
        let other = &self.panes[1 - edit.pane];
        let results_visible = edit.results.is_some_and(|r| {
            other
                .tabs
                .get(other.active)
                .is_some_and(|t| t.id() == r.tab)
        });
        if !showing_file
            || (!results_visible && (self.active != edit.pane || edit.results.is_some()))
        {
            self.edit_layout = None;
            if results_visible {
                self.restore_results_pane(edit, false);
            }
        }
    }

    pub(super) fn escape_editor_layout(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(edit) = self.edit_layout.take() else {
            return false;
        };
        if edit.results.is_some() {
            self.restore_results_pane(edit, false);
            self.edit_layout = Some(EditLayout {
                results: None,
                ..edit
            });
            self.focus_pane(edit.pane, window, cx);
            self.persist(cx);
            return true;
        }
        let Some((source, index)) = self.tab_position(edit.origin) else {
            cx.notify();
            return true;
        };
        let panel = &self.panes[edit.pane];
        let current = &panel.tabs[panel.active];
        if current.preview
            && source == edit.pane
            && !matches!(current.content, TabContent::Custom(_))
            && !self
                .file_changes(&current.content, cx)
                .is_some_and(|(_, saving, dirty)| saving || dirty)
        {
            self.close_tabs(edit.pane, &[current.id()], Some(edit.origin), window, cx);
        } else {
            self.set_tab(source, index, window, cx);
        }
        true
    }

    pub(super) fn close_editor_results(
        &mut self,
        pane: usize,
        ids: &[u64],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(edit) = self.edit_layout
            && self.panes[pane].tabs.len() > 1
            && pane != edit.pane
            && edit.results.is_some_and(|r| ids == [r.tab])
        {
            self.edit_layout = Some(EditLayout {
                results: None,
                ..edit
            });
            self.restore_results_pane(edit, true);
            self.focus_pane(edit.pane, window, cx);
            self.persist(cx);
            return true;
        }
        false
    }
}
