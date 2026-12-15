use super::*;

impl DotDir {
    pub fn set_presentation(
        &mut self,
        pane: usize,
        presentation: Presentation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.listing(pane).is_some() && !self.has_dialog() {
            self.set_listing_view(pane, presentation);
            self.focus_pane(pane, window, cx);
            cx.notify();
            return;
        }
        let mut modes = [self.settings.presentation(0), self.settings.presentation(1)];
        if modes[pane] != presentation
            && let Some(directory) = self.directory_mut(pane)
        {
            directory.reset_icon_scroll();
        }
        modes[pane] = presentation;
        self.settings.presentations = modes;
        let old_ids = self
            .browser(pane)
            .map(|b| b.columns.iter().map(|d| d.id).collect())
            .unwrap_or_default();
        if presentation != Presentation::Columns
            && let Some(browser) = self.browser_mut(pane)
        {
            browser.collapse();
            let id = browser.id;
            if let Some(scroll) = self.panel_scrolls.get_mut(&id) {
                scroll.cancel();
            }
        }
        self.unwatch_removed_columns(old_ids);
        if presentation == Presentation::Columns {
            self.update_column_preview(pane);
            self.reveal_column(pane, true);
        }
        if !self.has_dialog() {
            self.focus_pane(pane, window, cx);
        }
        self.persist(cx);
        cx.notify();
        window.refresh();
    }
    pub fn select_panel_entry(
        &mut self,
        location: (usize, usize),
        expected_listing: (u64, u64),
        index: usize,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (pane, column) = location;
        let Some(browser) = self.browser_mut(pane) else {
            return;
        };
        let Some(directory) = browser.columns.get_mut(column) else {
            return;
        };
        if (directory.id, directory.generation) != expected_listing
            || index >= directory.entries.len()
        {
            return;
        }
        browser.select_column(column);
        let directory = browser.current_mut();
        let previous = directory.cursor;
        directory.cursor = index;
        let marking = event.modifiers.platform || event.modifiers.control || event.modifiers.shift;
        let press = (event.click_count == 1).then(|| crate::panels::FilePress {
            listing: expected_listing,
            index,
            before_modifier_click: marking.then(|| directory.marked.clone()),
        });
        if event.modifiers.shift {
            for entry in &directory.entries[previous.min(index)..=previous.max(index)] {
                if !entry.parent && !entry.deleted {
                    directory.marked.insert(entry.path.clone());
                }
            }
        } else if marking {
            directory.toggle_mark();
        }
        let entry = directory.cursor_entry().cloned();
        self.file_press = press;
        if !marking {
            self.update_column_preview(pane);
            self.reveal_column(pane, true);
        }
        self.focus_pane(pane, window, cx);
        if event.click_count == 2
            && !marking
            && let Some(entry) = entry
        {
            self.open_entry(pane, entry, false, window, cx);
        }
        self.persist(cx);
        cx.notify();
    }
    pub(crate) fn drop_files(
        &mut self,
        sources: &[Location],
        from: &Location,
        to: Location,
        moving: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            sources.iter().all(
                |s| std::mem::discriminant(s) == std::mem::discriminant(from)
                    && (!matches!(s, Location::Archive { .. })
                        || s.parent().as_ref() == Some(from))
            ),
            "Transfer local, remote and archive entries in separate groups."
        );
        if from == &to
            && sources.iter().all(|s| s.parent().as_ref() == Some(from))
            && self.file_listing(self.active).is_none()
        {
            return Ok(());
        }
        let remote_source = matches!(from, Location::Provider(_));
        if remote_source {
            anyhow::ensure!(
                sources.iter().all(
                    |s| matches!(s,Location::Provider(p) if self.filesystems.can_change_remote(p))
                ),
                "This provider does not support transferring these entries"
            );
        }
        anyhow::ensure!(
            !moving || remote_source || from.editable(),
            "The source folder is read-only"
        );
        match &to {
            Location::Archive { .. } => anyhow::ensure!(
                to.editable() && !remote_source,
                "This transfer into an archive is unsupported"
            ),
            Location::Provider(p) => anyhow::ensure!(
                self.filesystems.can_upload_to(p) && !matches!(from, Location::Archive { .. }),
                "This transfer to a remote folder is unsupported"
            ),
            Location::Local(_) => {}
        }
        let within_source = sources.iter().any(|source| match (&to, source) {
            (Location::Provider(dest), Location::Provider(src)) => {
                self.filesystems.remote_within(dest, src)
            }
            _ => to.is_within(source),
        });
        anyhow::ensure!(
            !within_source,
            "Choose a destination outside the dragged items"
        );
        self.prompt_file_transfer(moving, sources.to_vec(), from, Some(to), false, w, cx);
        Ok(())
    }
}
