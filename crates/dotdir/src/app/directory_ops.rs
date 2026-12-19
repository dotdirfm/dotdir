use super::*;

impl DotDir {
    pub fn reload(&mut self, id: u64) {
        self.reload_directory(id, true);
    }

    pub(super) fn reload_directory(&mut self, id: u64, interactive: bool) {
        let git_enabled = crate::git_client::available()
            && self
                .settings
                .vscode
                .configuration
                .get("dotdir.git.enabled")
                .and_then(|v| v.as_bool())
                != Some(false);
        let prefs = self.settings.vscode.clone();
        let catalog = self.config_catalog.clone();
        let hidden = self.settings.show_hidden;
        let filesystems = if interactive {
            self.filesystems.archive_operation()
        } else {
            self.filesystems
                .without_password_prompts()
                .archive_operation()
        };
        if let Some(d) = self.directory_by_id(id) {
            d.generation += 1;
            d.begin_loading();
            let generation = d.generation;
            let path = d.path.clone();
            let sort = d.sort;
            let cancel = d.loading_cancel();
            self.folder_sizes.invalidate_unwatched(|folder| {
                folder == &path || folder.parent().as_ref() == Some(&path)
            });
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                let canonical = path.local().and_then(|folder| folder.canonicalize().ok());
                let root = canonical
                    .as_deref()
                    .filter(|_| git_enabled)
                    .and_then(crate::git_client::discover);
                let settings_root = canonical
                    .as_deref()
                    .and_then(crate::activation::settings_workspace)
                    .map(Path::to_owned);
                let rules = file_rules::load(
                    &catalog,
                    &prefs,
                    settings_root.as_deref().or(canonical.as_deref()),
                );
                #[cfg(feature = "workflow-bench")]
                let started = Instant::now();
                let result = read_location_sorted_cancellable(
                    &path,
                    &filesystems,
                    hidden,
                    sort,
                    &rules,
                    &cancel,
                );
                #[cfg(feature = "workflow-bench")]
                if crate::workflow_bench() {
                    eprintln!("workflow worker {}", started.elapsed().as_micros());
                }
                if cancel.is_cancelled() {
                    return;
                }
                if result.is_err()
                    && let Some(parent) = path.local().and_then(missing_paths::missing_parent)
                {
                    let _ = tx.send(Message::MissingDirectory {
                        id,
                        generation,
                        parent,
                    });
                    return;
                }
                let _ = tx.send(Message::Directory(
                    id,
                    generation,
                    interactive,
                    canonical,
                    root,
                    settings_root,
                    result,
                ));
            });
        }
    }
    pub fn refresh_all(&mut self) {
        self.folder_sizes.invalidate_unwatched(|_| true);
        self.refresh_directories(|_| true);
    }

    pub fn refresh_provider_directories(&mut self) {
        self.folder_sizes
            .invalidate_unwatched(|path| matches!(path, Location::Provider(_)));
        self.refresh_directories(|path| matches!(path, Location::Provider(_)));
    }

    pub(crate) fn has_remote_provider(&self) -> bool {
        self.filesystems.has_remote_provider()
    }
    pub(crate) fn refresh_remote_connections(&mut self) {
        self.filesystems.configure_remote(
            &self.settings.remote_connections,
            &self.settings_path,
            self.native_services.remote_packages(),
        );
        self.refresh_provider_directories();
    }

    pub(super) fn refresh_directories(&mut self, matches: impl Fn(&Location) -> bool) {
        let ids = self
            .panes
            .iter()
            .flat_map(|p| &p.tabs)
            .filter_map(|tab| {
                if let TabContent::Directory(browser) = &tab.content {
                    Some(&browser.columns)
                } else {
                    None
                }
            })
            .flatten()
            .filter(|d| matches(&d.path))
            .map(|d| d.id)
            .collect::<Vec<_>>();
        for id in ids {
            self.reload_directory(id, false);
        }
    }
    pub(super) fn navigate_preserving_columns(
        &mut self,
        pane: usize,
        path: Location,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.presentation(pane) == Presentation::Columns
            && let Some(browser) = self.browser(pane)
        {
            // Find the deepest existing ancestor of a path that may not be listed yet.
            let mut missing = Vec::new();
            let mut ancestor = Some(path.clone());
            while let Some(location) = ancestor {
                if let Some(depth) = browser.columns.iter().position(|dir| dir.path == location) {
                    if !missing.is_empty() {
                        let children: Vec<_> = missing
                            .into_iter()
                            .rev()
                            .map(|child| Directory::new(self.id(), child))
                            .collect();
                        let browser = self.browser_mut(pane).unwrap();
                        browser.record_destination(&path);
                        let removed = browser.columns.drain(depth + 1..).map(|d| d.id).collect();
                        for mut child in children {
                            let parent = browser.columns.last_mut().unwrap();
                            parent.restore_name = Some(child.path.label());
                            child.sort = parent.sort;
                            child.show_parent = false;
                            browser.columns.push(child);
                        }
                        browser.active = browser.columns.len() - 1;
                        let reload = browser.columns[depth..]
                            .iter()
                            .map(|d| d.id)
                            .collect::<Vec<_>>();
                        self.unwatch_removed_columns(removed);
                        // Mark all ancestors loading before any reply can reconcile the chain.
                        for id in reload {
                            self.reload(id);
                        }
                    }
                    break;
                }
                ancestor = location.parent();
                missing.push(location);
            }
        }
        self.navigate(pane, path, window, cx);
    }

    pub(super) fn follow_operation(
        &mut self,
        kind: OperationKind,
        target: Location,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let folder = matches!(kind, OperationKind::CreateFolder);
        let location = if folder {
            target.clone()
        } else if let Some(parent) = target.parent() {
            parent
        } else {
            return;
        };
        let source = self.active;
        let pane = if matches!(kind, OperationKind::Move)
            && !self.directory(source).is_some_and(|d| d.path == location)
            && self
                .directory(1 - source)
                .is_some_and(|d| d.path == location)
        {
            1 - source
        } else {
            source
        };
        if !self.directory(pane).is_some_and(|d| d.path == location) {
            self.navigate_preserving_columns(pane, location, window, cx);
        }
        if !folder && let Some(directory) = self.directory_mut(pane) {
            directory.restore_name = Some(target.label());
            directory.restore_top = None;
        }
        if matches!(kind, OperationKind::CreateFile) {
            self.open_document_into(pane, target, false, FileTab::Permanent, window, cx);
        }
    }

    pub fn navigate(
        &mut self,
        pane: usize,
        path: Location,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.navigate_with_focus(pane, path, true, window, cx);
    }

    pub(super) fn navigate_with_focus(
        &mut self,
        pane: usize,
        path: Location,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.panes[pane].begin_open();
        self.active = pane;
        let columns = self.settings.presentation(pane) == Presentation::Columns;
        let next_id = self.id();
        let old_ids = self
            .browser(pane)
            .map(|b| b.columns.iter().map(|d| d.id).collect::<Vec<_>>())
            .unwrap_or_default();
        let mut reload = None;
        if let Some(browser) = self.browser_mut(pane) {
            browser.record_destination(&path);
            if columns && let Some(index) = browser.columns.iter().position(|d| d.path == path) {
                browser.active = index;
            } else if columns
                && let Some(index) =
                    if path.archive_member() == Some(Path::new("")) {
                        browser
                            .current()
                            .focused()
                            .filter(|e| !e.parent && path.matches_listing_entry(&e.path))
                            .map(|_| browser.current().cursor)
                    } else {
                        browser.current().entries.iter().position(|entry| {
                            entry.directory && !entry.parent && entry.path == path
                        })
                    }
            {
                browser.current_mut().cursor = index;
                reload = browser.preview_path(next_id, Some(path.clone()));
                if browser
                    .columns
                    .get(browser.active + 1)
                    .is_some_and(|d| d.path == path)
                {
                    browser.active += 1;
                }
            } else {
                browser.collapse();
                browser.current_mut().navigate(path);
                reload = Some(browser.current().id);
            }
        } else {
            self.panes[pane]
                .tabs
                .push(Tab::new(TabContent::Directory(DirectoryBrowser::new(
                    next_id, path,
                ))));
            self.panes[pane].active = self.panes[pane].tabs.len() - 1;
            reload = Some(next_id);
        }
        self.unwatch_removed_columns(old_ids);
        if let Some(id) = reload {
            self.reload(id);
        }
        self.reveal_column(pane, false);
        if focus {
            self.focus_pane(pane, window, cx);
        }
        self.persist(cx);
        cx.notify();
    }
}
