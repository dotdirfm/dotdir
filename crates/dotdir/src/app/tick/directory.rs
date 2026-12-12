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
        if result.is_err()
            && self
                .directory_by_id(id)
                .is_some_and(|d| d.generation == generation)
            && let Some(path) = self
                .directory(self.active)
                .filter(|d| d.id == id)
                .and_then(|d| d.path.local())
                .filter(|path| {
                    std::fs::metadata(path)
                        .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound)
                })
            && let Some(parent) = first_existing_parent(path)
        {
            self.navigate(self.active, parent.into(), window, cx);
            return;
        }
        let Some(directory) = self
            .directory_by_id(id)
            .filter(|d| d.generation == generation)
        else {
            return;
        };
        let error = result
            .as_ref()
            .err()
            .filter(|error| interactive && active && !error.is::<UnlockCancelled>())
            .map(|error| ErrorMessage::from_error("Could Not List Folder", error));
        let reveal = directory.restore_name.is_some() && directory.restore_top.is_none();
        let canonical = canonical_folder.clone();
        directory.settings_root = settings_root;
        directory.canonical_folder = canonical_folder;
        directory.apply(generation, result);
        let local = directory.path.local().map(PathBuf::from);
        if let (Some(folder), Some(dir)) = (&local, canonical) {
            self.native_git.reuse(folder, dir, git_root.as_deref());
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
        if let Some((message, details)) = error {
            self.log_error(message, &details, cx);
        }
    }
}
