pub(crate) mod resources;
pub(crate) mod text;
pub(crate) mod watchers;
mod writer;
use crate::{
    app::{DotDir, TabContent},
    archive::{Archive, SavedLocation},
    archive_formats::ARCHIVE_FORMATS,
    cursor_history::CursorPosition,
    extension_logs::{ERROR_LOG_NAME, ExtensionLogs},
    filesystems::ProviderPath,
    hex_view::ByteViewMode,
    icon_theme::IconTheme,
    model::{Directory, DirectoryBrowser, Presentation, Settings, SortOrder, TrustState},
    state_db::StateDb,
    theme::Palette,
    vscode_theme::ImportedTheme,
};
use gpui_kit::*;
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, collections::BTreeMap, path::PathBuf, rc::Rc, sync::Arc};

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum SavedTab {
    Draft(Box<TextDraft>),
    Webview {
        path: SavedLocation,
        owner: String,
        title: String,
        view_type: String,
        state: serde_json::Value,
    },
    VirtualPanel {
        owner: String,
        title: String,
    },
    NamedCollection {
        id: i64,
    },
    Temporary {
        entries: Vec<(SavedLocation, bool)>,
    },
    Directory {
        path: SavedLocation,
        #[serde(default)]
        columns: Vec<SavedColumn>,
        #[serde(default)]
        scroll_x: f32,
    },
    File {
        path: SavedLocation,
        readonly: bool,
        byte_mode: Option<ByteViewMode>,
    },
    // An obsolete panel must not prevent restoration of other tabs or drafts.
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct SavedColumn {
    path: SavedLocation,
    cursor: Option<String>,
    first: Option<String>,
    #[serde(default)]
    sort: SortOrder,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) enum DraftTarget {
    Local(PathBuf),
    Untitled {
        path: ProviderPath,
        uri: String,
        language: String,
    },
}
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct TextDraft {
    pub id: u64,
    pub target: DraftTarget,
    pub codec: crate::encoding::Codec,
    pub saved: crate::document::ContentHash,
    pub settings_root: Option<PathBuf>,
    pub language: Option<String>,
    pub forced_text: bool,
    pub cursor: CursorPosition,
    // The text lives in a separate SQLite row so ordinary session updates
    // never serialize large buffers into the window layout.
    #[serde(skip)]
    pub text: Arc<str>,
}

impl SavedTab {
    pub fn directory(path: SavedLocation) -> Self {
        Self::Directory {
            path,
            columns: Vec::new(),
            scroll_x: 0.,
        }
    }

    pub fn from_browser(browser: &DirectoryBrowser, scroll_x: f32) -> Self {
        let columns = browser
            .columns
            .iter()
            .map(|dir| SavedColumn {
                path: (&dir.path).into(),
                cursor: dir
                    .restore_name
                    .clone()
                    .or_else(|| dir.focused().map(|e| e.name.clone())),
                first: dir
                    .restore_top
                    .clone()
                    .or_else(|| dir.entries.get(dir.top).map(|e| e.name.clone())),
                sort: dir.sort,
            })
            .collect();
        Self::Directory {
            path: (&browser.current().path).into(),
            columns,
            scroll_x,
        }
    }
}

pub(crate) fn restore_browser(
    path: SavedLocation,
    columns: Vec<SavedColumn>,
    scroll_x: f32,
    id: u64,
) -> Option<DirectoryBrowser> {
    let mut restored: Vec<Directory> = Vec::new();
    let mut active = None;
    for saved in columns {
        let current = saved.path == path;
        let Some(location) = saved.path.restore(&ARCHIVE_FORMATS) else {
            break;
        };
        if let Some(previous) = restored.last()
            && location.parent().as_ref() != Some(&previous.path)
        {
            break;
        }
        if current {
            active = Some(restored.len());
        }
        let mut dir = Directory::new(id + restored.len() as u64, location);
        dir.show_parent = restored.is_empty();
        dir.restore_name = saved.cursor;
        dir.restore_top = saved.first;
        dir.sort = saved.sort;
        restored.push(dir);
    }
    if restored.is_empty() {
        return Some(DirectoryBrowser::new(id, path.restore(&ARCHIVE_FORMATS)?));
    }
    Some(DirectoryBrowser {
        history: Default::default(),
        id,
        active: active.unwrap_or(restored.len() - 1),
        columns: restored,
        restored_scroll: scroll_x,
    })
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct SavedPane {
    pub tabs: Vec<SavedTab>,
    pub active: usize,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(crate) struct WindowPlacement {
    #[serde(default)]
    display: Option<SavedDisplay>,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    maximized: bool,
}

// macOS reports monitor-local coordinates. Other backends can use desktop
// coordinates, so retain the work area origin to handle rearranged displays.
#[derive(Clone, Copy, Serialize, Deserialize)]
struct SavedDisplay {
    uuid: [u8; 16],
    x: f32,
    y: f32,
}

impl WindowPlacement {
    pub fn capture(window: &Window, cx: &App) -> Self {
        let state = window.window_bounds();
        let bounds = state.get_bounds();
        Self {
            display: window.display(cx).and_then(|display| {
                let origin = display.visible_bounds().origin;
                Some(SavedDisplay {
                    uuid: *display.uuid().ok()?.as_bytes(),
                    x: origin.x.into(),
                    y: origin.y.into(),
                })
            }),
            x: bounds.origin.x.into(),
            y: bounds.origin.y.into(),
            width: bounds.size.width.into(),
            height: bounds.size.height.into(),
            maximized: matches!(state, WindowBounds::Maximized(_)),
        }
    }

    pub fn cascaded(self) -> Self {
        Self {
            x: self.x + 28.,
            y: self.y + 28.,
            maximized: false,
            ..self
        }
    }

    fn on_display(self, origin: Point<Pixels>) -> Bounds<Pixels> {
        let mut bounds = self.bounds();
        if let Some(previous) = self.display {
            bounds.origin += origin - point(px(previous.x), px(previous.y));
        }
        bounds
    }

    fn bounds(self) -> Bounds<Pixels> {
        Bounds::new(
            point(px(self.x), px(self.y)),
            size(px(self.width), px(self.height)),
        )
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct WindowSession {
    pub id: u64,
    pub panes: [SavedPane; 2],
    pub active: usize,
    pub presentations: [Presentation; 2],
    pub split: f32,
    pub show_hidden: bool,
    pub font_size: f32,
    pub terminal_height: f32,
    pub terminal_visible: bool,
    pub panels_visible: bool,
    pub placement: Option<WindowPlacement>,
}

impl WindowSession {
    pub fn drafts(&self) -> impl Iterator<Item = &TextDraft> {
        self.panes
            .iter()
            .flat_map(|p| &p.tabs)
            .filter_map(|t| match t {
                SavedTab::Draft(d) => Some(d.as_ref()),
                _ => None,
            })
    }
    pub fn has_drafts(&self) -> bool {
        self.drafts().next().is_some()
    }

    fn from_settings(settings: &Settings) -> Self {
        let pane = |paths: &[SavedLocation], active| SavedPane {
            tabs: paths.iter().cloned().map(SavedTab::directory).collect(),
            active,
        };
        Self {
            id: 1,
            panes: [
                pane(&settings.left, settings.left_active),
                pane(&settings.right, settings.right_active),
            ],
            active: settings.active_pane,
            presentations: [settings.presentation(0), settings.presentation(1)],
            split: settings.panel_split,
            show_hidden: settings.show_hidden,
            font_size: settings.font_size,
            terminal_height: settings.terminal_height,
            terminal_visible: false,
            panels_visible: true,
            placement: None,
        }
    }

    pub fn open_initial_path(&mut self, path: PathBuf) {
        let directory = |path| SavedPane {
            tabs: vec![SavedTab::directory(path)],
            active: 0,
        };
        if let Some(uri) = path
            .to_str()
            .and_then(|path| ProviderPath::parse(path).ok().flatten())
        {
            self.panes[0] = directory(SavedLocation::Provider { uri });
            self.active = 0;
        } else if path.is_dir() {
            self.panes = [
                directory(SavedLocation::Local(path.clone())),
                directory(SavedLocation::Local(path)),
            ];
        } else if path.is_file()
            && let Some(format) = ARCHIVE_FORMATS.for_path(&path)
        {
            let path = path.canonicalize().unwrap_or(path);
            if let Some(parent) = path.parent() {
                self.panes[1] = directory(SavedLocation::Local(parent.into()));
            }
            if let Ok(root) = Archive::mount_location(path.into(), format) {
                self.panes[0] = directory(SavedLocation::from(&root));
            }
        }
    }

    pub fn apply_layout(&self, settings: &mut Settings) {
        settings.active_pane = self.active.min(1);
        settings.presentations = self.presentations;
        settings.panel_split = self.split.clamp(0., 1.);
        settings.show_hidden = self.show_hidden;
        settings.font_size = self.font_size.clamp(10., 24.);
        settings.terminal_height = self.terminal_height;
    }
}

#[derive(Clone)]
pub(crate) struct SharedState {
    pub settings: Settings,
    pub palette: Palette,
    pub color_theme_name: Option<String>,
    pub icon_theme: Option<Arc<IconTheme>>,
    pub revision: u64,
    pub appearance_revision: u64,
    pub extensions_revision: u64,
}

#[derive(Clone)]
pub(crate) struct Workspace(Rc<RefCell<State>>);

pub(crate) enum ThemePreview {
    Font(Option<String>),
    Color(Box<ImportedTheme>),
    Icons(Option<Arc<IconTheme>>),
}

impl ThemePreview {
    fn is_color(&self) -> bool {
        matches!(self, Self::Color(_))
    }
}

struct State {
    resources: Rc<resources::Resources>,
    writer: Option<writer::Writer>,
    inventory: crate::extension_inventory::Profile,
    settings_path: PathBuf,
    updates: Rc<RefCell<crate::updates::State>>,
    db: StateDb,
    fetches: Rc<RefCell<crate::app::native_git::Schedule>>,
    shared: SharedState,
    appearance_policy: Arc<crate::policy::Snapshot>,
    committed_color: ImportedTheme,
    preview: Option<(u64, ThemePreview)>,
    logs: ExtensionLogs,
    sessions: BTreeMap<u64, WindowSession>,
    live: BTreeMap<u64, WeakEntity<DotDir>>,
    next_id: u64,
    color_request: u64,
    icon_request: u64,
}

impl Workspace {
    pub fn resources(&self) -> Rc<resources::Resources> {
        self.0.borrow().resources.clone()
    }

    pub fn discover_extensions(&self, dir: PathBuf) -> Arc<crate::extension_inventory::Discovery> {
        let mut state = self.0.borrow_mut();
        let State {
            inventory, shared, ..
        } = &mut *state;
        inventory.request(shared.extensions_revision, dir, &shared.settings.vscode)
    }
    pub fn accept_inventory(
        &self,
        snapshot: &Arc<crate::extension_inventory::Snapshot>,
    ) -> Option<bool> {
        self.0.borrow_mut().inventory.accept(snapshot)
    }
    pub fn panel_db<T>(&self, f: impl FnOnce(&StateDb) -> anyhow::Result<T>) -> anyhow::Result<T> {
        f(&self.0.borrow().db)
    }
    pub fn with_db<T>(&self, f: impl FnOnce(&StateDb) -> anyhow::Result<T>) -> Option<T> {
        let state = self.0.borrow();
        f(&state.db)
            .map_err(|e| {
                state
                    .logs
                    .source("dotdir", "DotDir")
                    .error(&format!("Panel storage: {e:#}"))
            })
            .ok()
    }
    pub fn load(settings_path: PathBuf, cx: &mut App) -> Self {
        let logs = ExtensionLogs::with_error_file(&settings_path.with_file_name(ERROR_LOG_NAME));
        let mut settings = Settings::load(&settings_path).unwrap_or_else(|e| {
            logs.source("dotdir", "Settings").error(&format!(
                "Cannot load {}: {e:#}. Using defaults. File left unchanged.",
                settings_path.display()
            ));
            Settings::default()
        });
        let locale = crate::vscode_nls::Locale::detect(settings.vscode.locale.as_deref());
        dotdir_i18n::initialize(locale.as_str());
        gpui_kit::component::set_locale(dotdir_i18n::locale());
        crate::policy::set_user(&settings.vscode);
        // Resolve installed session IDs before restoring any saved locations.
        if let Err(error) = crate::archive_registry::refresh(
            &settings_path.with_file_name("extensions"),
            &settings.vscode.enabled,
        ) {
            logs.source("dotdir", tr_static!("workspace-load-archives"))
                .error(&format!("{error:#}"));
        }
        let (palette, committed_color, icon_theme) = Self::load_appearance(&settings, &logs, cx);
        let (sessions, mut db) =
            StateDb::open(&settings_path.with_file_name(crate::state_db::FILENAME))
                .and_then(|db| Ok((db.windows()?, db)))
                .unwrap_or_else(|error| {
                    logs.source("dotdir", "DotDir").error(&format!(
                        "Opening profile state: {error:#}. This session will use memory."
                    ));
                    (
                        BTreeMap::new(),
                        StateDb::temporary().expect("create in-memory state database"),
                    )
                });
        if let Err(error) = initialize_trust(&mut db, &mut settings, crate::model::trust_now()) {
            logs.source("dotdir", tr_static!("workspace-load-workspace-trust"))
                .error(&format!("{error:#}"));
        }
        if let Ok(identity) = db.host_identity() {
            let _ = crate::extension_adapter::HOST_IDENTITY.set(identity);
        }
        let sessions = if sessions.is_empty() {
            BTreeMap::from([(1, WindowSession::from_settings(&settings))])
        } else {
            sessions
        };
        let next_id = sessions.last_key_value().map_or(1, |(id, _)| id + 1);
        Self(Rc::new(RefCell::new(State {
            resources: Rc::new(resources::Resources::new()),
            updates: Rc::new(RefCell::new(crate::updates::State::new(
                if crate::open_vsx::managed_sources() {
                    Default::default()
                } else {
                    db.updates().unwrap_or_default()
                },
            ))),
            writer: if db.durable() {
                db.writer_connection()
                    .map(writer::Writer::new)
                    .map_err(|error| {
                        logs.source("dotdir", "DotDir")
                            .error(&format!("Opening session writer: {error:#}"));
                    })
                    .ok()
            } else {
                None
            },
            db,
            fetches: Default::default(),
            inventory: Default::default(),
            settings_path,
            shared: SharedState {
                settings,
                palette,
                color_theme_name: committed_color.imported_name(),
                icon_theme,
                revision: 0,
                appearance_revision: 0,
                extensions_revision: 0,
            },
            appearance_policy: crate::policy::current(),
            committed_color,
            preview: None,
            logs,
            sessions,
            live: BTreeMap::new(),
            next_id,
            color_request: 0,
            icon_request: 0,
        })))
    }

    pub fn updates(&self) -> Rc<RefCell<crate::updates::State>> {
        self.0.borrow().updates.clone()
    }
    pub fn save_updates(&self, c: &crate::updates::Cache) -> anyhow::Result<()> {
        self.0.borrow().db.save_updates(c)
    }
    pub fn fetches(&self) -> Rc<RefCell<crate::app::native_git::Schedule>> {
        self.0.borrow().fetches.clone()
    }
    pub fn claim_fetch_prompt(&self) -> anyhow::Result<bool> {
        self.0.borrow().db.claim_fetch_prompt()
    }
    pub fn defer_fetch_prompt(&self) -> anyhow::Result<()> {
        self.0.borrow().db.defer_fetch_prompt()
    }
    pub fn settings_path(&self) -> PathBuf {
        self.0.borrow().settings_path.clone()
    }

    pub fn logs(&self) -> ExtensionLogs {
        self.0.borrow().logs.clone()
    }

    pub fn find_options(&self) -> Option<String> {
        self.0.borrow().db.find_options().ok().flatten()
    }
    pub fn save_find_options(&self, data: &str) -> anyhow::Result<()> {
        self.0.borrow().db.save_find_options(data)
    }
    pub fn path_history(&self, key: &str) -> Vec<crate::path_input::HistoryEntry> {
        let state = self.0.borrow();
        match state.db.path_history() {
            Ok(history) => history.entries(key),
            Err(error) => {
                state
                    .logs
                    .source("dotdir", "DotDir")
                    .error(&format!("Loading destination history: {error:#}"));
                Vec::new()
            }
        }
    }

    pub fn update_path_history(&self, change: impl FnOnce(&mut crate::path_input::PathHistory)) {
        let mut state = self.0.borrow_mut();
        if let Err(error) = state.db.update_path_history(change) {
            state
                .logs
                .source("dotdir", "DotDir")
                .error(&format!("Saving destination history: {error:#}"));
        }
    }

    pub fn file_language(&self, path: &SavedLocation) -> Option<String> {
        let state = self.0.borrow();
        state.db.file_language(path).unwrap_or_else(|e| {
            state
                .logs
                .source("dotdir", "DotDir")
                .error(&format!("Reading file language: {e:#}"));
            None
        })
    }
    pub fn set_file_language(&self, path: &SavedLocation, id: Option<&str>) -> anyhow::Result<()> {
        self.0.borrow().db.set_file_language(path, id)
    }

    pub fn restore_cursor(&self, path: &SavedLocation) -> Option<CursorPosition> {
        let state = self.0.borrow();
        state.db.restore_cursor(path).unwrap_or_else(|error| {
            state
                .logs
                .source("dotdir", "DotDir")
                .error(&format!("Restoring cursor: {error:#}"));
            None
        })
    }

    pub fn remember_cursor(&self, path: SavedLocation, position: CursorPosition) {
        let mut state = self.0.borrow_mut();
        if let Err(error) = state.db.remember_cursor(path, position) {
            state
                .logs
                .source("dotdir", "DotDir")
                .error(&format!("Saving cursor: {error:#}"));
        }
    }

    fn load_appearance(
        settings: &Settings,
        logs: &ExtensionLogs,
        cx: &mut App,
    ) -> (Palette, ImportedTheme, Option<Arc<IconTheme>>) {
        let committed_color =
            settings
                .color_theme
                .clone()
                .and_then(|source| match ImportedTheme::load(source) {
                    Ok(theme) => Some(theme),
                    Err(error) => {
                        logs.source("dotdir", "DotDir").error(&crate::tr!(
                            "workspace-load-appearance-color-theme",
                            error = format!("{error:#}")
                        ));
                        None
                    }
                });
        let committed_color = committed_color
            .unwrap_or_else(|| ImportedTheme::builtin(crate::theme::builtin(&settings.theme)));
        committed_color.apply(cx);
        let palette = committed_color.palette;
        let icon_theme = settings.icon_theme.as_ref().and_then(|path| {
            match IconTheme::load(path, settings.icon_theme_id.as_deref()) {
                Ok(theme) => Some(Arc::new(theme)),
                Err(error) => {
                    logs.source("dotdir", "DotDir").error(&crate::tr!(
                        "workspace-load-appearance-icon-theme",
                        error = format!("{error:#}")
                    ));
                    None
                }
            }
        });
        (palette, committed_color, icon_theme)
    }

    pub fn refresh_approved_themes(&self, logs: &ExtensionLogs, cx: &mut App) {
        // Appearance is shared by every window. Apply each policy transition once.
        let policy = crate::policy::current();
        if Arc::ptr_eq(&self.0.borrow().appearance_policy, &policy) {
            return;
        }
        let settings = self.0.borrow().shared.settings.clone();
        let (palette, color, icons) = Self::load_appearance(&settings, logs, cx);
        let mut state = self.0.borrow_mut();
        state.appearance_policy = policy;
        state.preview = None;
        state.shared.palette = palette;
        state.shared.color_theme_name = color.imported_name();
        state.committed_color = color;
        state.shared.icon_theme = icons;
        state.shared.appearance_revision += 1;
        state.shared.revision += 1;
    }

    pub fn startup_sessions(&self) -> Vec<WindowSession> {
        self.0.borrow().sessions.values().cloned().collect()
    }

    pub fn snapshot(&self) -> SharedState {
        let state = self.0.borrow();
        let mut shared = state.shared.clone();
        match state.preview.as_ref().map(|(_, preview)| preview) {
            Some(ThemePreview::Color(theme)) => {
                shared.palette = theme.palette;
                if let Some(id) = theme.builtin_id {
                    shared.settings.theme = id.into();
                }
                shared.color_theme_name = theme.imported_name();
            }
            Some(ThemePreview::Font(name)) => shared.settings.ui_font_family = name.clone(),
            Some(ThemePreview::Icons(icons)) => shared.icon_theme = icons.clone(),
            None => {}
        }
        shared
    }

    pub fn changes_since(&self, revision: u64) -> Option<SharedState> {
        let state = self.0.borrow();
        (state.shared.revision != revision).then(|| self.snapshot())
    }

    pub fn preview_theme(&self, owner: u64, preview: ThemePreview, cx: &mut App) {
        let mut state = self.0.borrow_mut();
        let had_color = state.preview.as_ref().is_some_and(|(_, p)| p.is_color());
        match &preview {
            ThemePreview::Color(theme) => theme.apply(cx),
            ThemePreview::Icons(_) | ThemePreview::Font(_) if had_color => state.restore_color(cx),
            ThemePreview::Icons(_) | ThemePreview::Font(_) => {}
        }
        if had_color || preview.is_color() {
            state.shared.appearance_revision += 1;
        }
        state.preview = Some((owner, preview));
        state.shared.revision += 1;
    }

    pub fn end_theme_preview(&self, owner: u64, cx: &mut App) {
        let mut state = self.0.borrow_mut();
        if !state.preview.as_ref().is_some_and(|(id, _)| *id == owner) {
            return;
        }
        if state.preview.take().is_some_and(|(_, p)| p.is_color()) {
            state.restore_color(cx);
            state.shared.appearance_revision += 1;
        }
        state.shared.revision += 1;
    }

    fn mutate_trust(&self, update: impl FnOnce(&mut TrustState)) -> anyhow::Result<()> {
        let mut state = self.0.borrow_mut();
        let trust = state.db.update_trust(update)?;
        if state.shared.settings.trust_state() != trust {
            state.shared.settings.set_trust_state(trust);
            state.shared.revision += 1;
        }
        Ok(())
    }

    pub fn grant_trust(&self, target: PathBuf) -> anyhow::Result<()> {
        let now = crate::model::trust_now();
        self.mutate_trust(|trust| {
            trust.maintain_trust(now, &[]);
            if trust.trust_source(&target).is_none() {
                trust.trusted_folders.push(target);
            }
            trust.maintain_trust(now, &[]);
        })
    }

    pub fn set_trust_follow_definitions(
        &self,
        root: &std::path::Path,
        enabled: bool,
    ) -> anyhow::Result<()> {
        let now = crate::model::trust_now();
        self.mutate_trust(|trust| {
            trust.maintain_trust(now, &[]);
            if let Some(entry) = trust.trust_usage.get_mut(root) {
                entry.follow_definitions = enabled;
            }
        })
    }

    pub fn remove_trust(&self, root: &std::path::Path) -> anyhow::Result<()> {
        let now = crate::model::trust_now();
        self.mutate_trust(|trust| {
            trust.maintain_trust(now, &[]);
            trust.remove_trust(root);
        })
    }

    pub fn follow_definition(
        &self,
        source: &std::path::Path,
        target: &std::path::Path,
    ) -> anyhow::Result<()> {
        let now = crate::model::trust_now();
        self.mutate_trust(|trust| trust.follow_definition(source, target, now))
    }

    pub fn record_trust_usage(&self, active: &[PathBuf]) -> anyhow::Result<()> {
        let now = crate::model::trust_now();
        self.mutate_trust(|trust| {
            trust.maintain_trust(now, active);
        })
    }

    pub fn update_settings(&self, f: impl FnOnce(&mut Settings)) -> anyhow::Result<()> {
        let mut state = self.0.borrow_mut();
        let before_trust = state.shared.settings.trust_state();
        let mut settings = state.shared.settings.clone();
        f(&mut settings);
        settings.maintain_trust(crate::model::trust_now(), &[]);
        settings.save(&state.settings_path)?;
        let trust = settings.trust_state();
        if trust != before_trust {
            state.db.save_trust(&trust)?;
        }
        crate::policy::set_user(&settings.vscode);
        state.shared.settings = settings;
        state.shared.revision += 1;
        Ok(())
    }

    pub fn reload_settings_file(&self) -> anyhow::Result<()> {
        let mut state = self.0.borrow_mut();
        let mut settings = Settings::load(&state.settings_path)?;
        let trust = match state.db.trust() {
            Ok(Some(trust)) => trust,
            Ok(None) => state.shared.settings.trust_state(),
            Err(error) => {
                state
                    .logs
                    .source(
                        "dotdir",
                        tr_static!("workspace-reload-settings-file-workspace-trust"),
                    )
                    .error(&format!("Loading trusted folders: {error:#}"));
                state.shared.settings.trust_state()
            }
        };
        settings.set_trust_state(trust);
        if settings.maintain_trust(crate::model::trust_now(), &[]) {
            state.db.save_trust(&settings.trust_state())?;
        }
        crate::policy::set_user(&settings.vscode);
        state.shared.settings = settings;
        state.shared.revision += 1;
        Ok(())
    }

    pub fn next_color_request(&self) -> u64 {
        let mut state = self.0.borrow_mut();
        state.color_request += 1;
        state.color_request
    }

    pub fn is_current_color_request(&self, request: u64) -> bool {
        self.0.borrow().color_request == request
    }

    pub fn next_icon_request(&self) -> u64 {
        let mut state = self.0.borrow_mut();
        state.icon_request += 1;
        state.icon_request
    }

    pub fn is_current_icon_request(&self, request: u64) -> bool {
        self.0.borrow().icon_request == request
    }

    pub fn refresh_icon_theme(&self, old: &Arc<IconTheme>, new: Arc<IconTheme>) {
        let mut state = self.0.borrow_mut();
        if let Some(current) = &mut state.shared.icon_theme
            && Arc::ptr_eq(current, old)
        {
            *current = new;
            state.shared.revision += 1;
        } else if let Some((_, ThemePreview::Icons(Some(current)))) = &mut state.preview
            && Arc::ptr_eq(current, old)
        {
            *current = new;
            state.shared.revision += 1;
        }
    }

    pub fn set_icon_theme(&self, theme: Option<IconTheme>) -> anyhow::Result<()> {
        self.update_settings(|settings| {
            settings.icon_theme = theme.as_ref().map(|theme| theme.root.clone());
            settings.icon_theme_id = theme.as_ref().map(|theme| theme.id.clone());
        })?;
        let mut state = self.0.borrow_mut();
        if matches!(state.preview, Some((_, ThemePreview::Icons(_)))) {
            state.preview = None;
        }
        state.shared.icon_theme = theme.map(Arc::new);
        Ok(())
    }

    pub fn use_color_theme(&self, theme: ImportedTheme, cx: &mut App) -> anyhow::Result<()> {
        self.update_settings(|settings| {
            if let Some(id) = theme.builtin_id {
                settings.theme = id.into();
            }
            settings.color_theme = theme.source.clone();
        })?;
        theme.apply(cx);
        let mut state = self.0.borrow_mut();
        state.shared.palette = theme.palette;
        state.shared.color_theme_name = theme.imported_name();
        state.committed_color = theme;
        state.clear_color_preview();
        state.shared.appearance_revision += 1;
        Ok(())
    }

    // Persist theme paths and downgrade policy together before committing a package switch.
    pub fn apply_extension_settings(
        &self,
        id: &str,
        pin: bool,
        icons: Option<IconTheme>,
        color: Option<ImportedTheme>,
        cx: &mut App,
    ) -> anyhow::Result<()> {
        if !pin && icons.is_none() && color.is_none() {
            return Ok(());
        }
        self.update_settings(|s| {
            if pin {
                s.vscode
                    .updates
                    .extensions
                    .entry(id.into())
                    .or_default()
                    .automatic = Some(false);
            }
            if let Some(t) = &icons {
                s.icon_theme = Some(t.root.clone());
                s.icon_theme_id = Some(t.id.clone());
            }
            if let Some(t) = &color {
                s.color_theme = t.source.clone();
            }
        })?;
        let mut state = self.0.borrow_mut();
        if let Some(t) = icons {
            state.shared.icon_theme = Some(Arc::new(t));
        }
        if let Some(t) = color {
            t.apply(cx);
            state.shared.palette = t.palette;
            state.shared.color_theme_name = t.imported_name();
            state.committed_color = t;
            state.clear_color_preview();
            state.shared.appearance_revision += 1;
        }
        Ok(())
    }
    pub fn extensions_changed(&self) {
        let mut state = self.0.borrow_mut();
        state.shared.revision += 1;
        state.shared.extensions_revision += 1;
    }

    pub fn new_id(&self) -> u64 {
        let mut state = self.0.borrow_mut();
        let id = state.next_id;
        state.next_id += 1;
        id
    }

    pub fn other_windows(&self, id: u64) -> Vec<WeakEntity<DotDir>> {
        self.0
            .borrow()
            .live
            .iter()
            .filter_map(|(&owner, window)| (owner != id).then(|| window.clone()))
            .collect()
    }

    pub fn save_terminals(
        &self,
        id: u64,
        tabs: &crate::terminal::session::Sessions,
    ) -> anyhow::Result<()> {
        self.0.borrow().db.save_terminals(id, tabs)
    }

    pub fn load_terminals(&self, id: u64) -> anyhow::Result<crate::terminal::session::Sessions> {
        self.0.borrow().db.load_terminals(id)
    }

    pub fn save_window(
        &self,
        session: WindowSession,
        cursors: impl Iterator<Item = (SavedLocation, CursorPosition)>,
        terminals: Option<&crate::terminal::session::Sessions>,
    ) -> anyhow::Result<()> {
        let mut state = self.0.borrow_mut();
        if let Some(writer) = &state.writer {
            if terminals.is_none() {
                return writer.schedule(session, cursors);
            }
            writer.fence(session.id)?;
            // The async writer has its own committed draft cache. Force a
            // complete synchronous checkpoint on exit, even for an old Arc.
            state.db.save_session(&session, cursors, None, terminals)?;
            state.sessions.insert(session.id, session);
            return Ok(());
        }
        let State { db, sessions, .. } = &mut *state;
        checkpoint(db, sessions, session, cursors, terminals)
    }

    pub fn durable(&self) -> bool {
        self.0.borrow().db.durable()
    }
    pub fn checkpoint_failure(&self, id: u64) -> Option<String> {
        self.0.borrow().writer.as_ref()?.failure(id)
    }

    pub fn close_window(&self, id: u64, keep: bool) -> anyhow::Result<()> {
        let mut state = self.0.borrow_mut();
        if let Some(writer) = &state.writer {
            writer.fence(id)?;
        }
        if state.live.len() > 1
            && !(keep
                && state
                    .sessions
                    .get(&id)
                    .is_some_and(WindowSession::has_drafts))
        {
            state.db.remove_window(id)?;
            state.sessions.remove(&id);
        }
        state.live.remove(&id);
        Ok(())
    }
}

impl State {
    fn clear_color_preview(&mut self) {
        if self.preview.as_ref().is_some_and(|(_, p)| p.is_color()) {
            self.preview = None;
        }
    }

    fn restore_color(&self, cx: &mut App) {
        self.committed_color.apply(cx);
    }
}

pub(crate) const WINDOW_TITLE: &str = "DotDir";

pub(crate) fn show_title_bar(window: &Window) -> bool {
    !window.is_fullscreen()
        && (!cfg!(target_os = "linux")
            || matches!(window.window_decorations(), Decorations::Client { .. }))
}

/// File panels and the terminal lay out in the space inside the frame and title bar.
pub(crate) fn content_bounds(window: &Window) -> Bounds<Pixels> {
    let mut inset = component::window_paddings(window);
    if let Decorations::Client { tiling } = window.window_decorations() {
        // WindowBorder adds a one-pixel border at each untiled edge inside the shadow.
        if !tiling.left {
            inset.left += px(1.);
        }
        if !tiling.right {
            inset.right += px(1.);
        }
        if !tiling.top {
            inset.top += px(1.);
        }
        if !tiling.bottom {
            inset.bottom += px(1.);
        }
    }
    if show_title_bar(window) {
        inset.top += component::TITLE_BAR_HEIGHT;
    }
    let viewport = window.viewport_size();
    Bounds::new(
        point(inset.left, inset.top),
        size(
            (viewport.width - inset.left - inset.right).max(px(0.)),
            (viewport.height - inset.top - inset.bottom).max(px(0.)),
        ),
    )
}

pub(crate) fn open_window(
    workspace: Workspace,
    session: WindowSession,
    extra: Option<TabContent>,
    cx: &mut App,
) -> Result<AnyWindowHandle> {
    let stored = session.placement.map(WindowPlacement::bounds);
    let displays = cx.displays();
    let display = if let Some(saved) = session.placement.and_then(|p| p.display) {
        displays
            .into_iter()
            .find(|d| d.uuid().is_ok_and(|id| id.as_bytes() == &saved.uuid))
    } else {
        stored.and_then(|bounds| {
            displays
                .into_iter()
                .find(|d| d.visible_bounds().contains(&bounds.center()))
        })
    }
    .or_else(|| cx.primary_display());
    let preferred = size(px(1200.), px(800.));
    let min = size(px(700.), px(420.));
    let bounds = if let Some(display) = &display {
        let area = display.visible_bounds();
        let stored = session.placement.map(|p| p.on_display(area.origin));
        let max_size = area.size;
        let min_size = min.min(&max_size);
        let size = stored.map_or(max_size.map(|axis| axis * 0.9).min(&preferred), |bounds| {
            bounds.size.max(&min_size).min(&max_size)
        });
        let origin = stored.map_or(Bounds::centered_at(area.center(), size).origin, |bounds| {
            point(
                bounds
                    .origin
                    .x
                    .clamp(area.left(), area.right() - size.width),
                bounds
                    .origin
                    .y
                    .clamp(area.top(), area.bottom() - size.height),
            )
        });
        Bounds::new(origin, size)
    } else {
        stored.unwrap_or_else(|| Bounds::centered(None, preferred, cx))
    };
    let placement = if session.placement.is_some_and(|saved| saved.maximized) {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    };
    let id = session.id;
    let (handle, view) = gpui_kit::open_window(
        WindowOptions {
            window_bounds: Some(placement),
            window_min_size: Some(min.min(&bounds.size)),
            display_id: display.map(|display| display.id()),
            titlebar: Some(TitlebarOptions {
                title: Some(WINDOW_TITLE.into()),
                ..component::TitleBar::title_bar_options()
            }),
            #[cfg(target_os = "linux")]
            window_decorations: Some(WindowDecorations::Client),
            #[cfg(target_os = "linux")]
            window_background: WindowBackgroundAppearance::Transparent,
            ..component::TitleBar::window_options()
        },
        cx,
        {
            let workspace = workspace.clone();
            move |window, cx| cx.new(|cx| DotDir::new(workspace, session, extra, window, cx))
        },
    )?;
    workspace.0.borrow_mut().live.insert(id, view.downgrade());
    view.update(cx, |view, cx| view.persist(cx));
    Ok(handle)
}

/// Trust lives in the state database. Import settings.json grants from older
/// profiles once, then remove the stale keys so the database remains authoritative.
fn checkpoint(
    db: &mut StateDb,
    sessions: &mut BTreeMap<u64, WindowSession>,
    session: WindowSession,
    cursors: impl Iterator<Item = (SavedLocation, CursorPosition)>,
    terminals: Option<&crate::terminal::session::Sessions>,
) -> anyhow::Result<()> {
    db.save_session(&session, cursors, sessions.get(&session.id), terminals)?;
    sessions.insert(session.id, session);
    Ok(())
}

fn initialize_trust(db: &mut StateDb, settings: &mut Settings, now: u64) -> anyhow::Result<()> {
    let mut trust = db.trust()?.unwrap_or_default();
    if trust.maintain_trust(now, &[]) && db.durable() {
        db.save_trust(&trust)?;
    }
    settings.set_trust_state(trust);
    Ok(())
}

#[cfg(test)]
mod directory_tests {
    use super::{
        Directory, DirectoryBrowser, SavedDisplay, SavedTab, WindowPlacement, point, px,
        restore_browser,
    };
    use crate::model::read_directory;
    use std::fs;

    fn list(column: &mut Directory) {
        column.apply(
            column.generation,
            read_directory(column.path.local().unwrap(), true, column.sort),
        );
    }

    #[test]
    fn placement_tracks_rearranged_displays_and_reads_legacy_sessions() {
        let mut saved: WindowPlacement = serde_json::from_str(
            r#"{"x":-1500,"y":60,"width":900,"height":600,"maximized":false}"#,
        )
        .unwrap();
        let origin = point(px(100.), px(40.));
        assert_eq!(saved.on_display(origin), saved.bounds());
        saved.display = Some(SavedDisplay {
            uuid: [7; 16],
            x: -1600.,
            y: 20.,
        });
        let restored: WindowPlacement =
            serde_json::from_value(serde_json::to_value(saved).unwrap()).unwrap();
        assert_eq!(restored.display.unwrap().uuid, [7; 16]);
        assert_eq!(restored.on_display(origin).origin, point(px(200.), px(80.)));
        assert_eq!(
            restored.cascaded().on_display(origin).origin,
            point(px(228.), px(108.))
        );
    }

    #[test]
    fn windows_and_shared_path_history_persist_independently() -> anyhow::Result<()> {
        use super::{Settings, StateDb, WindowSession};

        let temp = tempfile::tempdir()?;
        let path = temp.path().join(crate::state_db::FILENAME);
        let mut first = StateDb::open(&path)?;
        let mut second = StateDb::open(&path)?;
        let mut session = WindowSession::from_settings(&Settings::default());
        first.save_session(&session, std::iter::empty(), None, None)?;
        session.id = 2;
        session.split = 0.6;
        second.save_session(&session, std::iter::empty(), None, None)?;
        first.remove_window(1)?;

        let folder = temp.path().into();
        let file = temp.path().join("notes").into();
        first.update_path_history(|h| h.record("transfer", &folder, true))?;
        second.update_path_history(|h| h.record("transfer/rename", &file, false))?;
        assert_eq!(first.path_history()?.entries("transfer/rename").len(), 2);
        first.update_path_history(|h| h.remove("transfer/rename", &folder.input_path()))?;
        drop((first, second));

        let restored = StateDb::open(&path)?;
        let windows = restored.windows()?;
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[&2].split, 0.6);
        let history = restored.path_history()?.entries("transfer/rename");
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].value, file.input_path());
        Ok(())
    }

    #[test]
    fn restores_branch_cursor_and_viewport_after_reordered_async_reads() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let sub = root.join("nested");
        fs::create_dir(&sub).unwrap();
        for name in ["a", "b", "c", "d"] {
            fs::write(sub.join(name), "").unwrap();
        }
        let mut original = DirectoryBrowser::new(1, root.into());
        list(original.current_mut());
        original.current_mut().cursor = 1;
        assert_eq!(original.preview(2), Some(2));
        original.active = 1;
        list(original.current_mut());
        original.current_mut().cursor = 3;
        original.current_mut().top = 1;
        let saved = serde_json::to_vec(&SavedTab::from_browser(&original, -70.)).unwrap();

        fs::write(sub.join("0"), "").unwrap();
        let SavedTab::Directory {
            path,
            columns,
            scroll_x,
        } = serde_json::from_slice(&saved).unwrap()
        else {
            panic!()
        };
        let mut browser = restore_browser(path, columns, scroll_x, 10).unwrap();
        for column in &mut browser.columns {
            column.loading = true;
        }
        list(&mut browser.columns[1]);
        browser.reconcile();
        list(&mut browser.columns[0]);
        browser.reconcile();
        assert_eq!(browser.active, 1);
        assert_eq!(browser.restored_scroll, -70.);
        assert_eq!(browser.columns[0].path.local(), Some(root));
        let current = browser.current();
        assert_eq!(current.id, 11);
        assert_eq!(current.path.local(), Some(sub.as_path()));
        assert_eq!(current.focused().unwrap().name, "d");
        assert_eq!(current.entries[current.top].name, "b");
        assert!(!current.entries.iter().any(|e| e.parent));
    }

    #[test]
    fn accepts_legacy_directory_and_missing_saved_entries() {
        let temp = tempfile::tempdir().unwrap();
        let legacy = serde_json::json!({"kind":"directory","path":temp.path()});
        let SavedTab::Directory {
            path,
            columns,
            scroll_x,
        } = serde_json::from_value(legacy).unwrap()
        else {
            panic!()
        };
        let mut browser = restore_browser(path, columns, scroll_x, 1).unwrap();
        let dir = browser.current_mut();
        dir.restore_name = Some("gone".into());
        dir.restore_top = Some("gone".into());
        list(dir);
        assert!(dir.focused().unwrap().parent);
        assert_eq!(dir.top, 0);
    }
}

#[cfg(test)]
mod trust_tests {
    use super::{Settings, StateDb, initialize_trust};
    #[test]
    fn settings_cannot_grant_workspace_trust() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("settings.json");
        let raw = serde_json::to_vec(&serde_json::json!({"trusted_folders":[dir.path()]}))?;
        std::fs::write(&path, &raw)?;
        let mut settings = Settings::load(&path)?;
        let mut db = StateDb::open(&dir.path().join("test.db"))?;
        initialize_trust(&mut db, &mut settings, 20)?;
        assert!(settings.trusted_folders.is_empty());
        assert_eq!(std::fs::read(path)?, raw);
        Ok(())
    }
}
#[cfg(test)]
mod recovery_tests {
    use super::{
        DraftTarget, PathBuf, ProviderPath, SavedTab, Settings, StateDb, TextDraft, WindowSession,
    };
    use crate::{document::ContentHash, encoding::Codec};
    fn draft(path: PathBuf, text: &str) -> SavedTab {
        SavedTab::Draft(Box::new(TextDraft {
            id: 7,
            target: DraftTarget::Local(path),
            codec: Codec::named("utf8bom").unwrap(),
            saved: ContentHash::new(b"original"),
            settings_root: None,
            language: Some("rust".into()),
            forced_text: false,
            cursor: serde_json::from_str(
                r#"{"position":{"line":1,"character":2},"scroll_x":0,"scroll_y":0}"#,
            )
            .unwrap(),
            text: text.into(),
        }))
    }

    #[test]
    fn closing_one_window_preserves_other_windows_queued_draft() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("state.sqlite3");
        let mut db = StateDb::open(&path)?;
        let session = |id, text: &str| {
            let mut s = WindowSession::from_settings(&Settings::default());
            s.id = id;
            s.panes[0].tabs = vec![draft("shared.rs".into(), text)];
            s
        };
        let writer = super::writer::Writer::new(db.writer_connection()?);
        let lock = rusqlite::Connection::open(&path)?;
        lock.execute_batch("BEGIN IMMEDIATE")?;
        for id in [1, 2] {
            writer.schedule(session(id, "stale"), std::iter::empty())?;
        }
        writer.schedule(session(2, "other edit"), std::iter::empty())?;
        lock.execute_batch("ROLLBACK")?;
        writer.fence(1)?;
        db.save_session(&session(1, "closing edit"), std::iter::empty(), None, None)?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !db
            .windows()?
            .get(&2)
            .is_some_and(|s| s.drafts().any(|d| &*d.text == "other edit"))
        {
            assert!(
                std::time::Instant::now() < deadline,
                "second window checkpoint missing"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        writer.fence(2)?;
        let reopened = StateDb::open(&path)?.windows()?;
        for (id, expected) in [(1, "closing edit"), (2, "other edit")] {
            assert_eq!(&*reopened[&id].drafts().next().unwrap().text, expected);
        }
        Ok(())
    }

    #[test]
    fn busy_profile_reopens_and_preserves_exit_drafts() -> anyhow::Result<()> {
        use rusqlite::{Connection, Error, ErrorCode};
        use std::time::{Duration, Instant};
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("state.sqlite3");
        let mut db = StateDb::open(&path)?;
        let mut session = WindowSession::from_settings(&Settings::default());
        let id = session.id;
        let mut second = draft("second.rs".into(), "second");
        let SavedTab::Draft(ref mut d) = second else {
            unreachable!()
        };
        d.id = 8;
        session.panes[0].tabs = vec![draft("first.rs".into(), "initial"), second];
        db.save_session(&session, std::iter::empty(), None, None)?;
        let other = Connection::open(&path)?;
        other.execute_batch("BEGIN IMMEDIATE")?;
        let reader = StateDb::open(&path)?;
        assert!(reader.durable());
        let texts = |db: &StateDb| -> anyhow::Result<Vec<String>> {
            Ok(db.windows()?[&id]
                .drafts()
                .map(|d| d.text.to_string())
                .collect())
        };
        assert_eq!(texts(&reader)?, ["initial", "second"]);
        let writer = super::writer::Writer::new(db.writer_connection()?);
        session.panes[0].tabs[0] = draft("first.rs".into(), "queued");
        writer.schedule(session.clone(), std::iter::empty())?;
        let deadline = Instant::now() + Duration::from_secs(4);
        while writer.failure(id).is_none() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        writer.fence(id)?;
        let mut exit = db.writer_connection()?;
        session.panes[0].tabs[0] = draft("first.rs".into(), "latest");
        session.panes[0].tabs.swap(0, 1);
        let terminals = crate::terminal::session::Sessions::default();
        let start = Instant::now();
        let error = exit
            .save_session(&session, std::iter::empty(), None, Some(&terminals))
            .unwrap_err();
        assert_eq!(
            error
                .downcast_ref::<Error>()
                .and_then(Error::sqlite_error_code),
            Some(ErrorCode::DatabaseBusy)
        );
        assert!(start.elapsed() < Duration::from_secs(4));
        assert_eq!(texts(&reader)?, ["initial", "second"]);
        other.execute_batch("ROLLBACK")?;
        exit.save_session(&session, std::iter::empty(), None, Some(&terminals))?;
        writer.fence(id)?;
        assert_eq!(texts(&StateDb::open(&path)?)?, ["second", "latest"]);
        assert_eq!(
            other.query_row("SELECT count(*) FROM text_drafts", [], |r| r
                .get::<_, usize>(0))?,
            2
        );
        Ok(())
    }

    #[test]
    fn busy_profile_corruption_does_not_reset_database() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("state.sqlite3");
        let bytes = [0xab; 4096];
        std::fs::write(&path, bytes)?;
        let error = StateDb::open(&path)
            .err()
            .expect("must reject corrupt database");
        assert_eq!(
            error
                .downcast_ref::<rusqlite::Error>()
                .and_then(rusqlite::Error::sqlite_error_code),
            Some(rusqlite::ErrorCode::NotADatabase)
        );
        assert_eq!(std::fs::read(&path)?, bytes);
        Ok(())
    }
    #[test]
    fn restart_keeps_independent_drafts_and_original_conflict_baseline() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let db_path = dir.path().join("state.sqlite3");
        let file = dir.path().join("sample.rs");
        std::fs::write(&file, "original")?;
        let mut session = WindowSession::from_settings(&Settings::default());
        let mut db = StateDb::open(&db_path)?;
        assert!(db.durable());
        assert!(!StateDb::temporary()?.durable());
        session.panes[0].tabs = vec![draft(file.clone(), "first\nλ")];
        db.save_session(&session, [].into_iter(), None, None)?;
        session.id += 1;
        session.panes[0].tabs = vec![draft(file.clone(), "second")];
        db.save_session(&session, [].into_iter(), None, None)?;
        drop(db);
        assert_eq!(std::fs::read_to_string(&file)?, "original");
        std::fs::write(&file, "external")?;
        let mut db = StateDb::open(&db_path)?;
        let sessions = db.windows()?;
        let d = sessions[&1].drafts().next().unwrap();
        assert_eq!(&*d.text, "first\nλ");
        assert_eq!(d.codec.name(), "utf8bom");
        assert!(crate::operations::save_bytes(&file, Some(d.saved), d.text.as_bytes()).is_err());
        assert_eq!(std::fs::read_to_string(&file)?, "external");
        std::fs::remove_file(&file)?;
        assert_eq!(&*db.windows()?[&2].drafts().next().unwrap().text, "second");
        session.panes[0].tabs.clear();
        db.save_session(&session, [].into_iter(), None, None)?;
        db.remove_window(1)?;
        assert!(!db.windows()?[&2].has_drafts());
        Ok(())
    }
    #[test]
    fn failed_layout_write_rolls_back_draft_replacement() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("state.sqlite3");
        let mut db = StateDb::open(&path)?;
        let mut session = WindowSession::from_settings(&Settings::default());
        session.panes[0].tabs = vec![draft("a".into(), "recover me")];
        db.save_session(&session, std::iter::empty(), None, None)?;
        let sql = rusqlite::Connection::open(&path)?;
        sql.execute_batch("CREATE TRIGGER fail BEFORE INSERT ON windows BEGIN SELECT RAISE(ABORT,'simulated write failure'); END;")?;
        session.panes[0].tabs = vec![draft("b".into(), "new text")];
        assert!(
            db.save_session(&session, std::iter::empty(), None, None)
                .is_err()
        );
        assert_eq!(
            &*db.windows()?[&1].drafts().next().unwrap().text,
            "recover me"
        );
        sql.execute_batch("DROP TRIGGER fail")?;
        session.panes[0].tabs.clear();
        db.save_session(&session, std::iter::empty(), None, None)?;
        assert_eq!(
            sql.query_row("SELECT count(*) FROM text_drafts", [], |row| row
                .get::<_, i64>(0))?,
            0
        );
        Ok(())
    }
    #[test]
    fn failed_terminal_write_rolls_back_the_whole_exit_checkpoint() -> anyhow::Result<()> {
        use crate::{
            archive::SavedLocation,
            terminal::{Terminal, session::Sessions},
        };
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("exit.sqlite3");
        let mut db = StateDb::open(&path)?;
        let mut cache = std::collections::BTreeMap::new();
        let location = SavedLocation::Local("cursor".into());
        let mut tabs = Sessions {
            active: 0,
            tabs: vec![Terminal::virtual_tab(1, dir.path(), "test").save_shell()],
        };
        tabs.tabs[0].draft = "old shell".into();
        let session = |id, text| {
            let mut s = WindowSession::from_settings(&Settings::default());
            s.id = id;
            s.panes[0].tabs = vec![draft("file".into(), text)];
            s
        };
        for id in [1, 2] {
            super::checkpoint(
                &mut db,
                &mut cache,
                session(id, "old"),
                std::iter::empty(),
                Some(&tabs),
            )?;
        }
        let sql = rusqlite::Connection::open(&path)?;
        sql.execute_batch("CREATE TRIGGER fail BEFORE INSERT ON terminal_sessions BEGIN SELECT RAISE(ABORT,'full'); END;")?;
        tabs.tabs[0].draft = "new shell".into();
        let cursor = session(1, "new").drafts().next().unwrap().cursor;
        let cursors = || std::iter::once((location.clone(), cursor));
        assert!(
            super::checkpoint(
                &mut db,
                &mut cache,
                session(1, "new"),
                cursors(),
                Some(&tabs)
            )
            .is_err()
        );
        assert_eq!(&*cache[&1].drafts().next().unwrap().text, "old");
        let reopened = StateDb::open(&path)?;
        assert_eq!(
            &*reopened.windows()?[&1].drafts().next().unwrap().text,
            "old"
        );
        assert!(reopened.restore_cursor(&location)?.is_none());
        assert_eq!(reopened.load_terminals(1)?.tabs[0].draft, "old shell");
        sql.execute_batch("DROP TRIGGER fail")?;
        super::checkpoint(
            &mut db,
            &mut cache,
            session(1, "new"),
            cursors(),
            Some(&tabs),
        )?;
        assert!(reopened.restore_cursor(&location)? == Some(cursor));
        assert_eq!(
            &*reopened.windows()?[&1].drafts().next().unwrap().text,
            "new"
        );
        super::checkpoint(
            &mut db,
            &mut cache,
            session(1, "later"),
            std::iter::empty(),
            None,
        )?;
        assert_eq!(reopened.load_terminals(1)?.tabs[0].draft, "new shell");
        super::checkpoint(
            &mut db,
            &mut cache,
            session(1, "later"),
            std::iter::empty(),
            Some(&Sessions::default()),
        )?;
        assert!(reopened.load_terminals(1)?.tabs.is_empty());
        assert_eq!(reopened.load_terminals(2)?.tabs[0].draft, "old shell");
        Ok(())
    }
    #[test]
    fn untitled_draft_survives_without_a_disk_file() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("state.sqlite3");
        let mut s = WindowSession::from_settings(&Settings::default());
        let SavedTab::Draft(mut d) = draft(PathBuf::new(), "unsaved") else {
            unreachable!()
        };
        d.target = DraftTarget::Untitled {
            path: ProviderPath::root("untitled"),
            uri: "untitled:Untitled-1".into(),
            language: "typescript".into(),
        };
        s.panes[1].tabs = vec![SavedTab::Draft(d)];
        StateDb::open(&path)?.save_session(&s, [].into_iter(), None, None)?;
        let sessions = StateDb::open(&path)?.windows()?;
        let d = sessions[&1].drafts().next().unwrap();
        assert_eq!(&*d.text, "unsaved");
        assert!(matches!(&d.target,DraftTarget::Untitled{language,..} if language=="typescript"));
        Ok(())
    }
}
