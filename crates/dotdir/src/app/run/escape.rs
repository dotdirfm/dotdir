use super::*;

impl DotDir {
    pub(super) fn run_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.close_path_suggestions(cx) {
            return;
        }
        if !self.has_dialog() && self.workspace.resources().cancel_edit(self.window_id) {
            self.status = tr_static!("escape-run-escape-cancelling-workspace-edit").into();
            cx.notify();
            return;
        }
        if !self.has_dialog() && self.stop_visible_search(cx) {
            return;
        }
        if !self.has_dialog() && self.signature.dismiss() {
            cx.notify();
            return;
        }
        if !self.has_dialog() && self.dismiss_hover(cx) {
            return;
        }
        if self.has_dialog() {
            self.dismiss(window, cx);
        } else if let Some(path) = self
            .directory(self.active)
            .and_then(|dir| Some(dir.focused()?.path_or_current(&dir.path).clone()))
            && self.folder_sizes.cancel_for(&path)
        {
            cx.notify();
            return;
        } else if self.escape_editor_layout(window, cx) {
            return;
        } else if let Some((pane, id)) = Pane::visible_opposite_file(&self.panes, self.active) {
            self.request_close_tab(pane, id, window, cx);
        } else if let Some(tab) = self.panes[self.active]
            .tabs
            .get(self.panes[self.active].active)
            .filter(|tab| tab.content.closes_on_escape())
        {
            self.request_close_tab(self.active, tab.id(), window, cx);
        } else {
            self.typeahead.clear();
            if let Some(list) = self.listing_mut(self.active) {
                list.marked.clear();
            }
            if let Some(d) = self.directory_mut(self.active) {
                d.marked.clear();
            }
            self.focus_pane(self.active, window, cx);
        }
    }
}
