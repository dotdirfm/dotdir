use super::*;

impl DotDir {
    pub fn set_tab(
        &mut self,
        pane: usize,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_request[pane] += 1;
        self.panes[pane].active = index.min(self.panes[pane].tabs.len() - 1);
        if let Some(directory) = self.directory(pane)
            && directory.error.as_deref() == Some(PASSWORD_REQUIRED)
        {
            self.reload(directory.id);
        }
        self.focus_pane(pane, window, cx);
        self.persist(cx);
    }

    pub(crate) fn tab_position(&self, id: u64) -> Option<(usize, usize)> {
        self.panes.iter().enumerate().find_map(|(pane, tabs)| {
            tabs.tabs
                .iter()
                .position(|tab| tab.id() == id)
                .map(|index| (pane, index))
        })
    }

    pub fn drop_tab(
        &mut self,
        id: u64,
        destination: usize,
        slot: usize,
        duplicate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.has_dialog() {
            return;
        }
        let Some((source, index)) = self.tab_position(id) else {
            return;
        };
        let slot = slot.min(self.panes[destination].tabs.len());
        if source == destination {
            let index = self.panes[source].reorder_tab(index, slot);
            self.set_tab(source, index, window, cx);
            return;
        }

        if duplicate {
            self.insert_duplicated_tab(source, index, destination, slot, window, cx);
            return;
        }
        let fallback = self.pane_location(source);
        let mut tab = self.panes[source].remove_tab(index);
        tab.make_permanent();
        self.open_request[source] += 1;
        self.ensure_directory_tab(source, fallback);
        // A preview in the destination can no longer follow a source that
        // now lives beside it in the same pane.
        for preview in &mut self.panes[destination].tabs {
            if preview.preview_source == Some(id) {
                preview.make_permanent();
            }
        }
        self.panes[destination].tabs.insert(slot, tab);
        self.set_tab(destination, slot, window, cx);
        self.reveal_column(destination, false);
    }

    pub(crate) fn duplicate_panel_tab(
        &mut self,
        pane: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = &self.panes[pane];
        self.insert_duplicated_tab(pane, panel.active, pane, panel.tabs.len(), window, cx);
    }

    pub(super) fn insert_duplicated_tab(
        &mut self,
        source: usize,
        index: usize,
        destination: usize,
        slot: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            self.panes[source].tabs[index].content,
            TabContent::Webview(_) | TabContent::Marketplace(_)
        ) {
            self.set_tab(source, index, window, cx);
            return;
        }
        if let TabContent::Custom(v) = &self.panes[source].tabs[index].content {
            v.send("another");
            return;
        }
        let (tab, load) = self.duplicate_tab(source, index, window, cx);
        let tab_id = tab.id();
        let directories = match &tab.content {
            TabContent::Directory(browser) => {
                browser.columns.iter().map(|column| column.id).collect()
            }
            _ => Vec::new(),
        };
        self.panes[destination].tabs.insert(slot, tab);
        self.set_tab(destination, slot, window, cx);
        for id in directories {
            self.reload(id);
        }
        self.reveal_column(destination, false);
        if let Some(path) = load {
            self.open_document_into(
                destination,
                path,
                true,
                FileTab::Existing(tab_id),
                window,
                cx,
            );
        }
    }

    pub(super) fn focused_folder(&self, pane: usize) -> Option<&Location> {
        if let Some(d) = self.directory(pane) {
            let e = d.focused()?;
            return (e.directory && !e.parent).then_some(&e.path);
        }
        let list = self.file_listing(pane)?;
        if !list.rows.get(list.cursor)?.folder {
            return None;
        }
        list.focused_original()
    }

    pub(super) fn open_directory_tab(
        &mut self,
        pane: usize,
        path: Location,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.id();
        let panel = &mut self.panes[pane];
        panel
            .tabs
            .push(Tab::new(TabContent::Directory(DirectoryBrowser::new(
                id, path,
            ))));
        let index = panel.tabs.len() - 1;
        self.set_tab(pane, index, window, cx);
        self.reload(id);
    }

    pub(crate) fn open_panel_location(
        &mut self,
        pane: usize,
        path: Location,
        new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if new_tab {
            self.open_directory_tab(pane, path, window, cx);
            return;
        }
        let index = self.panes[pane].active;
        let tab = &self.panes[pane].tabs[index];
        match tab.content {
            TabContent::Directory(_) => self.navigate(pane, path, window, cx),
            _ if self
                .file_changes(&tab.content, cx)
                .is_some_and(|(_, saving, dirty)| saving || dirty) =>
            {
                self.open_directory_tab(pane, path, window, cx);
            }
            _ => {
                let tab_id = tab.id();
                let id = self.id();
                let browser = DirectoryBrowser::new(id, path);
                self.panes[pane].tabs[index] = Tab::with_id(tab_id, TabContent::Directory(browser));
                self.release_unused_documents(cx);
                self.set_tab(pane, index, window, cx);
                self.reload(id);
            }
        }
    }

    pub(super) fn duplicate_tab(
        &mut self,
        pane: usize,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Tab, Option<Location>) {
        let id = self.id();
        let (content, load) = match &self.panes[pane].tabs[index].content {
            TabContent::Webview(_) | TabContent::Custom(_) => {
                unreachable!("custom views are duplicated by their provider")
            }
            TabContent::GitDiff(page) => (
                TabContent::GitDiff(Box::new(page.duplicate(id, window, cx))),
                None,
            ),
            TabContent::SourceControl(page) => (
                TabContent::SourceControl(Box::new(page.duplicate(id, window, cx))),
                None,
            ),
            TabContent::References(page) => (
                TabContent::References(Box::new(page.duplicate(id, window, cx))),
                None,
            ),
            TabContent::Marketplace(_) => {
                unreachable!("Extensions is a single window-wide browser")
            }
            TabContent::Settings(page) => {
                let mut duplicate = settings_page::Page::new(id, page.root.clone(), window, cx);
                duplicate.category = page.category.clone();
                duplicate.expanded = page.expanded.clone();
                duplicate.workspace = page.workspace;
                let query = page.search.read(cx).value();
                duplicate
                    .search
                    .update(cx, |s, cx| s.set_value(query, window, cx));
                (TabContent::Settings(Box::new(duplicate)), None)
            }
            TabContent::Directory(browser) => {
                let mut browser = browser.clone();
                browser.id = id;
                for (index, column) in browser.columns.iter_mut().enumerate() {
                    column.id = if index == 0 { id } else { self.id() };
                }
                (TabContent::Directory(browser), None)
            }
            TabContent::Document(document) => (TabContent::Document(*document), None),
            TabContent::Hex { path, view, .. } => {
                let view = view.read(cx);
                (
                    self.hex_content(
                        id,
                        path.clone(),
                        view.buffer.clone(),
                        view.readonly,
                        view.mode(),
                        window,
                        cx,
                    ),
                    None,
                )
            }
            TabContent::Virtual {
                name,
                uri,
                input,
                subscription,
                ..
            } => {
                let text = input.read(cx).value();
                let input = self.virtual_editor(name, text, window, cx);
                (
                    TabContent::Virtual {
                        id,
                        uri: uri.clone(),
                        name: name.clone(),
                        input,
                        subscription: subscription.clone(),
                    },
                    None,
                )
            }
            TabContent::Listing { snapshot, .. } => (
                TabContent::Listing {
                    id,
                    snapshot: snapshot.duplicate(),
                },
                None,
            ),
            TabContent::Image {
                path,
                image,
                viewer,
                ..
            } => (
                TabContent::Image {
                    id,
                    path: path.clone(),
                    viewer: viewer.clone(),
                    image: image.clone(),
                },
                None,
            ),
            TabContent::Panel {
                title,
                extension,
                command,
                node,
                ..
            } => (
                TabContent::Panel {
                    id,
                    title: title.clone(),
                    extension: extension.clone(),
                    command: command.clone(),
                    node: node.clone(),
                },
                None,
            ),
            TabContent::Pending { path, error, .. } => (
                TabContent::Pending {
                    id,
                    path: path.clone(),
                    error: error.clone(),
                },
                path.clone(),
            ),
            TabContent::Media { path, .. } => {
                let path = Some(path.clone());
                (
                    TabContent::Pending {
                        id,
                        path: path.clone(),
                        error: None,
                    },
                    path,
                )
            }
        };
        (Tab::with_id(id, content), load)
    }
}
