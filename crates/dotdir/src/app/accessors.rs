use super::*;

impl DotDir {
    pub(crate) fn mount_status(
        &self,
        path: &ProviderPath,
    ) -> Option<crate::filesystems::MountStatus> {
        self.filesystems.mount_status(path)
    }

    pub(crate) fn retry_listing(&mut self, id: u64, generation: u64, cx: &mut Context<Self>) {
        let Some(d) = self
            .directory_by_id(id)
            .filter(|d| d.generation == generation)
        else {
            return;
        };
        let Location::Provider(p) = d.path.clone() else {
            return;
        };
        if p.scheme() != "sftp" {
            return;
        }
        if d.loading {
            d.cancel_listing();
            d.error = Some(tr_static!("sftp-cancelled").into());
        } else if self.filesystems.reset_mount(&p) {
            self.reload(id);
        }
        cx.notify();
    }

    pub(crate) fn extension_report(&self) -> String {
        self.vscode_host.diagnostics()
    }
    pub fn id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
    pub fn directory(&self, pane: usize) -> Option<&Directory> {
        match self.panes[pane]
            .tabs
            .get(self.panes[pane].active)
            .map(|tab| &tab.content)
        {
            Some(TabContent::Directory(d)) => Some(d.current()),
            _ => None,
        }
    }
    pub fn directory_mut(&mut self, pane: usize) -> Option<&mut Directory> {
        let active = self.panes[pane].active;
        match self.panes[pane]
            .tabs
            .get_mut(active)
            .map(|tab| &mut tab.content)
        {
            Some(TabContent::Directory(d)) => Some(d.current_mut()),
            _ => None,
        }
    }
    pub fn directory_by_id(&mut self, id: u64) -> Option<&mut Directory> {
        self.panes
            .iter_mut()
            .flat_map(|p| &mut p.tabs)
            .find_map(|t| match &mut t.content {
                TabContent::Directory(d) => d.columns.iter_mut().find(|d| d.id == id),
                _ => None,
            })
    }
    pub(crate) fn pane_location(&self, pane: usize) -> Location {
        match self.panes[pane]
            .tabs
            .get(self.panes[pane].active)
            .map(|tab| &tab.content)
        {
            Some(TabContent::Welcome { folder, .. }) => folder.clone(),
            Some(TabContent::Webview(view)) => view.location.clone(),
            Some(TabContent::Custom(v)) => v.path.parent().unwrap_or_else(|| PathBuf::new().into()),
            Some(TabContent::GitDiff(page)) => page.root.clone().into(),
            Some(TabContent::SourceControl(page)) => page.root.clone().into(),
            Some(TabContent::Settings(page)) if page.root.is_some() => {
                page.root.clone().unwrap().into()
            }
            Some(TabContent::Directory(d)) => d.current().path.clone(),
            Some(TabContent::Document(id)) => self
                .documents
                .get(id)
                .and_then(|d| d.path.parent())
                .unwrap_or_else(|| PathBuf::new().into()),
            Some(
                TabContent::Image { path, .. }
                | TabContent::Hex { path, .. }
                | TabContent::Media { path, .. },
            ) => path.parent().unwrap_or_else(|| PathBuf::new().into()),
            _ => self.panes[pane]
                .tabs
                .iter()
                .find_map(|t| match &t.content {
                    TabContent::Directory(d) => Some(d.current().path.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| dirs::home_dir().unwrap_or_default().into()),
        }
    }
    pub(super) fn opposite_archive_destination(&self) -> Option<&Location> {
        self.directory(1 - self.active)
            .map(|dir| &dir.path)
            .filter(|path| matches!(path, Location::Archive { .. }) && path.editable())
    }
    pub fn cwd(&self, pane: usize) -> PathBuf {
        let location = self.pane_location(pane);
        if let Some(local) = location.local() {
            local.into()
        } else {
            location
                .host_path()
                .and_then(Path::parent)
                .map(PathBuf::from)
                .unwrap_or_else(|| dirs::home_dir().unwrap_or_default())
        }
    }
    pub fn active_document(&self) -> Option<u64> {
        self.pane_document(self.active)
    }

    pub(crate) fn pane_document(&self, pane: usize) -> Option<u64> {
        match self.panes[pane]
            .tabs
            .get(self.panes[pane].active)
            .map(|tab| &tab.content)
        {
            Some(TabContent::Document(id)) => Some(*id),
            _ => None,
        }
    }

    pub(super) fn active_file_path(&self) -> Option<&Location> {
        let pane = &self.panes[self.active];
        match &pane.tabs.get(pane.active)?.content {
            TabContent::Custom(v) => Some(&v.path),
            TabContent::Document(id) => self.documents.get(id).map(|doc| &doc.path),
            TabContent::Image { path, .. }
            | TabContent::Hex { path, .. }
            | TabContent::Media { path, .. } => Some(path),
            _ => None,
        }
    }

    pub(crate) fn active_hex(&self) -> Option<(&Location, &Entity<HexView>)> {
        match &self.panes[self.active]
            .tabs
            .get(self.panes[self.active].active)?
            .content
        {
            TabContent::Hex { path, view, .. } => Some((path, view)),
            _ => None,
        }
    }

    pub(crate) fn file_changes<'a>(
        &'a self,
        content: &'a TabContent,
        cx: &App,
    ) -> Option<(&'a Location, bool, bool)> {
        match content {
            TabContent::Custom(v) => Some((&v.path, false, v.dirty)),
            TabContent::Document(id) => self
                .documents
                .get(id)
                .map(|doc| (&doc.path, doc.saving(), doc.dirty())),
            TabContent::Hex { path, view, .. } => {
                let buffer = view.read(cx).buffer.read(cx);
                Some((path, buffer.saving, buffer.dirty()))
            }
            _ => None,
        }
    }
}
