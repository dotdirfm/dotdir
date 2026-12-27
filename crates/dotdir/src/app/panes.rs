use super::*;

pub(crate) enum TabContent {
    Welcome {
        id: u64,
        folder: Location,
    },
    Terminal {
        id: u64,
        focus: FocusHandle,
    },
    Webview(Box<webview_tabs::View>),
    Custom(Box<custom_editors::View>),
    GitDiff(Box<git_diff::Page>),
    SourceControl(Box<source_control::Page>),
    References(Box<references::Page>),
    Settings(Box<settings_page::Page>),
    Marketplace(u64),
    Pending {
        id: u64,
        path: Option<Location>,
        error: Option<String>,
    },
    Directory(DirectoryBrowser),
    Document(u64),
    Virtual {
        id: u64,
        uri: String,
        name: String,
        input: Entity<EditorState>,
        subscription: Option<Rc<lsp::VirtualSubscription>>,
    },
    Hex {
        id: u64,
        path: Location,
        view: Entity<HexView>,
        _subscription: Subscription,
    },
    Image {
        viewer: Option<Entity<native_viewer::View>>,
        id: u64,
        path: Location,
        image: Option<Arc<Image>>,
    },
    Media {
        id: u64,
        path: Location,
        view: Entity<MediaViewer>,
        _subscription: Subscription,
    },
    Panel {
        id: u64,
        title: String,
        extension: String,
        command: String,
        node: PanelNode,
    },
    Listing {
        id: u64,
        snapshot: crate::virtual_panel::Listing,
    },
}
impl TabContent {
    pub(crate) fn location<'a>(
        &'a self,
        documents: &'a crate::document::DocumentStore<Document>,
    ) -> Option<&'a Location> {
        match self {
            Self::Directory(browser) => Some(&browser.current().path),
            Self::Custom(v) => Some(&v.path),
            Self::Document(id) => documents.get(id).map(|doc| &doc.path),
            Self::Image { path, .. } | Self::Hex { path, .. } | Self::Media { path, .. } => {
                Some(path)
            }
            Self::Pending { path, .. } => path.as_ref(),
            _ => None,
        }
    }

    pub(super) fn closes_on_escape(&self) -> bool {
        matches!(
            self,
            Self::Document(_)
                | Self::Hex { .. }
                | Self::Image { .. }
                | Self::Media { .. }
                | Self::Virtual {
                    subscription: None,
                    ..
                }
        )
    }

    pub fn id(&self) -> u64 {
        match self {
            Self::Webview(v) => v.id,
            Self::Custom(v) => v.id,
            Self::GitDiff(page) => page.id,
            Self::SourceControl(page) => page.id,
            Self::References(page) => page.id,
            Self::Settings(page) => page.id,
            Self::Welcome { id, .. } | Self::Marketplace(id) | Self::Terminal { id, .. } => *id,
            Self::Directory(d) => d.id,
            Self::Document(id) => *id,
            Self::Virtual { id, .. }
            | Self::Panel { id, .. }
            | Self::Listing { id, .. }
            | Self::Hex { id, .. }
            | Self::Image { id, .. }
            | Self::Media { id, .. }
            | Self::Pending { id, .. } => *id,
        }
    }
}
/// Tab identity and presentation state survive replacement of preview content.
pub(crate) struct Tab {
    pub(super) navigation: navigation::NavigationHistory,
    pub content: TabContent,
    pub preview: bool,
    pub preview_source: Option<u64>,
    // Return focus survives pinning. Only preview_source follows selection.
    pub(super) opposite_file: Option<OppositeFile>,
    id: u64,
    pub(super) load_request: u64,
    pub(super) preview_path: Option<Location>,
    pub(super) source_position: Option<lsp_types::Position>,
    pub(super) draft: Option<Box<workspace::TextDraft>>,
    pub(super) pending_view: Option<(bool, Option<ByteViewMode>)>,
    pub(super) previous_preview: Option<PreviousPreview>,
}

pub(crate) struct OppositeFile {
    pub(crate) source: u64,
    pub(crate) modified: bool,
}

pub(super) struct PreviousPreview {
    pub(super) content: TabContent,
    pub(super) deadline: Instant,
}
impl Tab {
    pub fn new(content: TabContent) -> Self {
        Self {
            navigation: Default::default(),
            id: content.id(),
            content,
            preview: false,
            preview_source: None,
            opposite_file: None,
            load_request: 0,
            preview_path: None,
            source_position: None,
            draft: None,
            pending_view: None,
            previous_preview: None,
        }
    }
    pub fn id(&self) -> u64 {
        self.id
    }
    pub(super) fn with_id(id: u64, content: TabContent) -> Self {
        Self {
            id,
            ..Self::new(content)
        }
    }
    pub fn make_permanent(&mut self) {
        self.preview = false;
        self.preview_source = None;
    }
    pub(super) fn return_source(&self) -> Option<u64> {
        self.preview_source
            .or_else(|| self.opposite_file.as_ref().map(|edit| edit.source))
    }
    pub(crate) fn tab_switches_panels(&self) -> bool {
        self.preview_source.is_some()
            || self
                .opposite_file
                .as_ref()
                .is_some_and(|edit| !edit.modified)
    }
    pub(super) fn mark_edited(&mut self) {
        if let Some(edit) = &mut self.opposite_file {
            edit.modified = true;
        }
        self.make_permanent();
    }
    pub(super) fn follows_changed_file(&self, source: u64, path: &Option<Location>) -> bool {
        self.preview && self.preview_source == Some(source) && &self.preview_path != path
    }
    pub(super) fn is_definition_preview(&self) -> bool {
        self.preview && self.preview_source.is_none()
    }
    pub(super) fn begin_preview_load(
        &mut self,
        path: Option<Location>,
        request: u64,
        now: Instant,
    ) {
        self.preview_path = path.clone();
        self.load_request = request;
        let is_file_preview = self.preview_source.is_some() && path.is_some();
        let previous = std::mem::replace(
            &mut self.content,
            TabContent::Pending {
                id: self.id,
                path,
                error: None,
            },
        );
        self.previous_preview = if !is_file_preview {
            None
        } else if let Some(retained) = self.previous_preview.take() {
            (now < retained.deadline).then_some(retained)
        } else if matches!(
            previous,
            TabContent::Document(_)
                | TabContent::Hex { .. }
                | TabContent::Image { .. }
                | TabContent::Media { .. }
        ) {
            Some(PreviousPreview {
                content: previous,
                deadline: now + PREVIEW_GRACE,
            })
        } else {
            None
        };
    }
    pub(crate) fn displayed_content(&self) -> (&TabContent, bool) {
        match &self.previous_preview {
            Some(previous) => (&previous.content, true),
            None => (&self.content, false),
        }
    }
    pub(super) fn accepts_load(&self, request: u64) -> bool {
        self.load_request == request
    }
}
#[derive(Default)]
pub(super) struct Opening {
    request: u64,
    pub(super) custom_edit: Option<(u64, Location)>,
    pub(super) pending_navigation: Option<(u64, navigation::NavigationHistory)>,
    pub(super) settings_jump: Option<(u64, crate::configuration::Target)>,
    pub(super) source_jump: Option<(u64, lsp_types::Position)>,
}

pub(crate) struct Pane {
    pub(super) opening: Opening,
    pub tabs: Vec<Tab>,
    pub active: usize,
}

#[derive(Default)]
pub(crate) struct BreadcrumbScroll {
    pub path: Option<Location>,
    pub width: f32,
    pub hovered: bool,
    pub menu: Option<EntityId>,
    pub scroll: TabStripScroll,
}

#[derive(Default)]
pub(crate) struct TabStripScroll {
    pub handle: ScrollHandle,
    last_selected: Option<(usize, u64)>,
    pub manually_scrolled: bool,
    pub return_timer: Option<Task<()>>,
    return_motion: Option<(Pixels, Instant)>,
}

impl TabStripScroll {
    pub fn manual_scroll(&mut self) {
        self.manually_scrolled = true;
        self.return_timer = None;
        self.return_motion = None;
    }

    pub fn return_to_active(&mut self) {
        self.manually_scrolled = false;
        self.return_timer = None;
        self.return_motion = Some((self.handle.offset().x, Instant::now()));
    }

    pub fn follow(&mut self, index: usize, id: u64, reduce_motion: bool, window: &mut Window) {
        if self.last_selected != Some((index, id)) {
            self.last_selected = Some((index, id));
            self.manually_scrolled = false;
            self.return_timer = None;
            self.return_motion = None;
        }
        if self.manually_scrolled {
            return;
        }
        if !reduce_motion
            && let Some((from, started)) = self.return_motion
            && let Some(tab) = self.handle.bounds_for_item(index)
        {
            let viewport = self.handle.bounds();
            let mut offset = self.handle.offset();
            let x = offset.x;
            let left = viewport.left() - tab.left();
            let right = viewport.right() - tab.right();
            let target = if left > right {
                left
            } else {
                x.clamp(left, right)
            }
            .clamp(-self.handle.max_offset().x, px(0.));
            if (target - x).abs() > px(0.5) {
                let progress = (started.elapsed().as_secs_f32() / 0.22).min(1.);
                offset.x = from + (target - from) * (1. - (1. - progress).powi(3));
                self.handle.set_offset(offset);
                if progress < 1. {
                    window.request_animation_frame();
                    return;
                }
            }
        }
        self.return_motion = None;
        self.handle.scroll_to_item(index);
    }
}

impl Pane {
    pub(super) fn request(&self) -> u64 {
        self.opening.request
    }

    pub(super) fn begin_open(&mut self) {
        let request = self.request() + 1;
        // A traversal stages its history for the next open before dispatch.
        self.opening = Opening {
            request,
            pending_navigation: self
                .opening
                .pending_navigation
                .take()
                .filter(|(r, _)| *r == request),
            ..Default::default()
        };
    }

    pub(super) fn select(&mut self, index: usize) {
        self.begin_open();
        self.active = index.min(self.tabs.len().saturating_sub(1));
    }

    pub(super) fn position(panes: &[Self; 2], id: u64) -> Option<(usize, usize)> {
        panes.iter().enumerate().find_map(|(pane, tabs)| {
            tabs.tabs
                .iter()
                .position(|tab| tab.id() == id)
                .map(|index| (pane, index))
        })
    }

    pub(super) fn accept_open(
        panes: &[Self; 2],
        pane: usize,
        existing: Option<u64>,
        request: u64,
    ) -> Option<usize> {
        if let Some(id) = existing {
            let (owner, index) = Self::position(panes, id)?;
            return panes[owner].tabs[index]
                .accepts_load(request)
                .then_some(owner);
        }
        (panes[pane].request() == request).then_some(pane)
    }

    pub(super) fn insert_moved(&mut self, slot: usize, tab: Tab) {
        for preview in &mut self.tabs {
            if preview.preview_source == Some(tab.id()) {
                preview.make_permanent();
            }
        }
        self.tabs.insert(slot.min(self.tabs.len()), tab);
    }

    pub(super) fn close_origin(&self, ids: &[u64], keep: Option<u64>) -> Option<u64> {
        self.tabs
            .get(self.active)
            .filter(|tab| ids.contains(&tab.id()) && keep.is_none())
            .and_then(|tab| tab.opposite_file.as_ref().map(|file| file.source))
    }

    pub(super) fn install_history(&mut self) {
        let tab = &mut self.tabs[self.active];
        if matches!(tab.content, TabContent::Document(_)) {
            // Direct opens (including an already open F3/F4 target) start fresh.
            // Only an explicit jump or traversal carries a trail across the read.
            tab.navigation = self
                .opening
                .pending_navigation
                .take()
                .filter(|(request, _)| *request == self.opening.request)
                .map(|(_, history)| history)
                .unwrap_or_default();
        }
    }

    pub(super) fn restore_tabs(
        saved: SavedPane,
        next_id: &mut u64,
        workspace: Option<&Workspace>,
    ) -> Self {
        let mut tabs = Vec::new();
        let mut active = 0;
        for (index, tab) in saved.tabs.into_iter().enumerate() {
            let id = *next_id;
            let tab = match tab {
                SavedTab::Draft(draft) => {
                    let mut tab = Tab::new(TabContent::Pending {
                        id,
                        path: None,
                        error: None,
                    });
                    tab.draft = Some(draft);
                    tab
                }
                SavedTab::Webview {
                    path,
                    owner,
                    title,
                    view_type,
                    state,
                } => {
                    let Some(location) = path.restore(&ARCHIVE_FORMATS) else {
                        continue;
                    };
                    Tab::new(TabContent::Webview(Box::new(webview_tabs::View {
                        id,
                        location,
                        panel: webview_tabs::Panel::pending(owner, title, view_type, state),
                    })))
                }
                SavedTab::VirtualPanel { owner, title } => Tab::new(TabContent::Listing {
                    id,
                    snapshot: crate::virtual_panel::Listing::pending(owner, title),
                }),
                SavedTab::Unknown => continue,
                SavedTab::NamedCollection { id: key } => {
                    let Some(snapshot) = workspace.and_then(|ws| {
                        ws.with_db(|db| crate::virtual_panel::Listing::load_named(db, key))
                    }) else {
                        continue;
                    };
                    Tab::new(TabContent::Listing { id, snapshot })
                }
                SavedTab::Temporary { entries } => {
                    let Ok(snapshot) = crate::virtual_panel::Listing::restored_collection(entries)
                    else {
                        continue;
                    };
                    Tab::new(TabContent::Listing { id, snapshot })
                }
                SavedTab::Directory {
                    path,
                    columns,
                    scroll_x,
                } => {
                    let Some(browser) = workspace::restore_browser(path, columns, scroll_x, id)
                    else {
                        continue;
                    };
                    Tab::new(TabContent::Directory(browser))
                }
                SavedTab::File {
                    path,
                    readonly,
                    byte_mode,
                } => {
                    let Some(path) = path.restore_file(&ARCHIVE_FORMATS) else {
                        continue;
                    };
                    let mut tab = Tab::new(TabContent::Pending {
                        id,
                        path: Some(path),
                        error: None,
                    });
                    tab.pending_view = Some((readonly, byte_mode));
                    tab
                }
            };
            if index <= saved.active {
                active = tabs.len();
            }
            *next_id += match &tab.content {
                TabContent::Directory(browser) => browser.columns.len() as u64,
                _ => 1,
            };
            tabs.push(tab);
        }
        if tabs.is_empty() {
            let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/"));
            tabs.push(Tab::new(TabContent::Directory(DirectoryBrowser::new(
                *next_id,
                home.into(),
            ))));
            *next_id += 1;
        }
        Self {
            tabs,
            active,
            opening: Default::default(),
        }
    }

    #[cfg(test)]
    pub(super) fn restore(paths: &[SavedLocation], active: usize, next_id: &mut u64) -> Self {
        Self::restore_tabs(
            SavedPane {
                tabs: paths.iter().cloned().map(SavedTab::directory).collect(),
                active,
            },
            next_id,
            None,
        )
    }

    pub(super) fn insert_after_active(&mut self, tab: Tab) {
        let index = (self.active + 1).min(self.tabs.len());
        self.tabs.insert(index, tab);
        self.active = index;
    }

    pub(super) fn remove_tab(&mut self, index: usize) -> Tab {
        let closed = self.tabs.remove(index);
        let file_tab = matches!(
            closed.content,
            TabContent::Virtual { .. }
                | TabContent::Document(_)
                | TabContent::Hex { .. }
                | TabContent::Image { .. }
                | TabContent::Media { .. }
                | TabContent::Pending { .. }
        );
        if index < self.active || (index == self.active && file_tab) {
            self.active = self.active.saturating_sub(1);
        }
        self.active = self.active.min(self.tabs.len().saturating_sub(1));
        closed
    }

    pub(super) fn reorder_tab(&mut self, from: usize, slot: usize) -> usize {
        let slot = slot - usize::from(slot > from);
        let tab = self.tabs.remove(from);
        self.tabs.insert(slot, tab);
        slot
    }

    // Quick View initially leaves focus in the file list. Escape works
    // from either side, but never closes a hidden preview.
    pub(super) fn visible_opposite_file(panes: &[Pane; 2], focused: usize) -> Option<(usize, u64)> {
        let pane = &panes[focused];
        let active = pane.tabs.get(pane.active)?;
        if active.opposite_file.is_some() {
            return Some((focused, active.id()));
        }
        let other = &panes[1 - focused];
        let tab = other.tabs.get(other.active)?;
        (tab.preview
            && tab
                .opposite_file
                .as_ref()
                .is_some_and(|file| file.source == active.id()))
        .then_some((1 - focused, tab.id()))
    }

    pub(super) fn opposite_tab(&self, opposite: &Pane) -> usize {
        self.tabs
            .get(self.active)
            .and_then(Tab::return_source)
            .and_then(|source| opposite.tabs.iter().position(|tab| tab.id() == source))
            .unwrap_or(opposite.active)
    }
    pub(super) fn show_file_preview(
        &mut self,
        mut tab: Tab,
        existing: Option<usize>,
        dirty: bool,
        after: Option<u64>,
    ) {
        let index = if let Some(index) = existing {
            self.tabs[index].preview_source = None;
            self.tabs[index].opposite_file = None;
            if dirty {
                self.tabs[index].make_permanent();
            }
            index
        } else {
            // A fresh identity also invalidates outstanding reads for the old preview.
            tab.preview = !dirty;
            if after.is_none()
                && let Some(index) = self.tabs.iter().position(|t| t.preview)
            {
                self.tabs[index] = tab;
                index
            } else {
                self.insert_after_active(tab);
                self.active
            }
        };
        self.activate_preview(index, after);
    }

    pub(super) fn activate_preview(&mut self, index: usize, after: Option<u64>) {
        self.active = index;
        if self.tabs[index].preview
            && let Some(source) = after
        {
            self.tabs[index].preview_source = None;
            self.tabs[index].opposite_file = None;
            if let Some(origin) = self.tabs.iter().position(|t| t.id() == source)
                && index != origin
                && index != origin + 1
            {
                self.active = self.reorder_tab(index, origin + 1);
            }
        }
        for i in (0..self.tabs.len()).rev() {
            if i != self.active && self.tabs[i].preview {
                self.remove_tab(i);
            }
        }
    }
}
