use super::*;

impl DotDir {
    pub(super) fn handle_directory_message(
        &mut self,
        id: u64,
        generation: u64,
        interactive: bool,
        canonical_folder: Option<PathBuf>,
        git_root: Option<PathBuf>,
        settings_root: Option<PathBuf>,
        result: anyhow::Result<Vec<Entry>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active = self.directory(self.active).is_some_and(|d| d.id == id);
        let Some(directory) = self
            .directory_by_id(id)
            .filter(|d| d.generation == generation)
        else {
            return;
        };
        let ssh_failure = result.is_err()
            && active
            && interactive
            && matches!(&directory.path, Location::Provider(p) if p.scheme() == "sftp");
        let error = result
            .as_ref()
            .err()
            .filter(|error| interactive && active && !error.is::<UnlockCancelled>())
            .map(|error| {
                ErrorMessage::from_error(
                    tr_static!("directory-handle-directory-message-could-not-list-folder"),
                    error,
                )
            });
        let reveal = directory.restore_name.is_some() && directory.restore_top.is_none();
        let canonical = canonical_folder.clone();
        directory.is_workspace_root = canonical_folder.as_ref().is_some_and(|path| {
            path.parent().is_none()
                || Some(path) == settings_root.as_ref()
                || Some(path) == git_root.as_ref()
        });
        directory.settings_root = settings_root.or_else(|| canonical.clone());
        directory.canonical_folder = canonical_folder;
        let was_deleted = directory
            .restore_name
            .is_none()
            .then(|| directory.cursor_entry())
            .flatten()
            .filter(|e| e.deleted)
            .map(|e| e.path.clone());
        directory.apply(generation, result);
        let local = directory.path.local().map(PathBuf::from);
        if let (Some(folder), Some(dir)) = (&local, canonical) {
            self.native_git.reuse(folder, dir, git_root.as_deref());
            self.sync_deleted_entries(Some(id));
            if let Some(path) = was_deleted
                && let Some(dir) = self.directory_by_id(id)
                && let Some(index) = dir.entries.iter().position(|e| e.path == path)
            {
                dir.cursor = index;
            }
        }
        if reveal && let Some(pane) = self.panes.iter().position(|pane| pane.tabs.iter().any(|tab|
            matches!(&tab.content,TabContent::Directory(browser) if browser.columns.iter().any(|d| d.id == id))
        )) {
            let layout = self.layout_for(pane,window);
            if let Some(d) = self.directory_by_id(id) {layout.ensure_visible(d);}
        }
        if let Some(w) = &self.watcher {
            w.remove(&id.to_string());
            if let Some(path) = local {
                w.add(&id.to_string(), &path.to_string_lossy());
            }
        }
        let mut old_ids = vec![];
        for pane in &mut self.panes {
            for tab in &mut pane.tabs {
                if let TabContent::Directory(browser) = &mut tab.content {
                    old_ids.extend(browser.columns.iter().map(|d| d.id));
                    browser.reconcile();
                }
            }
        }
        self.unwatch_removed_columns(old_ids);
        if ssh_failure
            && self.modal.is_none()
            && self.error_messages.is_empty()
            && self.offer_ssh_update(window, cx)
        {
            return;
        }
        if let Some((message, details)) = error {
            self.log_error(message, &details, cx);
        }
    }
}
