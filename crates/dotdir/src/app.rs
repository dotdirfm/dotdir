use crate::{
    archive::{Archive, Location, SavedLocation},
    archive_formats::ARCHIVE_FORMATS,
    archive_passwords::{ArchivePasswords, PASSWORD_REQUIRED, PasswordRequest, UnlockCancelled},
    column_scroll::ColumnScroll,
    commands::{COMMANDS, CommandState, RunCommand},
    cursor_history::CursorPosition,
    diagnostics::{DiagnosticDecorations, DiagnosticStyles},
    document::{self, ContentHash, DiskRevision, ExternalChange, TextUpdate},
    extension_adapter,
    extension_logs::ExtensionLogs,
    filesystems::{Filesystems, LOG_SCHEME, ProviderPath, RemoteDocument},
    folder_sizes::FolderSizes,
    hex_file::{self, OpenedFile},
    hex_view::{ByteViewMode, HexBuffer, HexView},
    hover::HoverHints,
    icon_theme::IconTheme,
    keystrokes::PresentationKeystrokes,
    lsp::{self, LanguageServers},
    media::{MediaEvent, MediaFilter, MediaViewer, image_format},
    model::*,
    open_vsx,
    operations::*,
    panel_menu::{JumpStep, PanelMenu},
    path_input::{PathInput, PathMode},
    quick_actions::QuickActions,
    remote_connections::ConnectionForm,
    syntax::language_for,
    terminal::Terminal,
    theme::Palette,
    viewer_presentation::{Presentation as ViewerPresentation, ViewerMenu},
    vscode_theme::{ImportedTheme, ThemeSource},
    workspace::{self, SavedPane, SavedTab, WindowPlacement, WindowSession, Workspace},
};
use anyhow::Context as _;
use dotdir_archive_api::{ArchiveFormat, OptionKind, OptionValue, Password};
use dotdir_core::copy::{self, CancelToken, ConflictPolicy, ConflictResolution, CopyOptions};
use dotdir_extension_host::{
    ExtensionHost, LoadedExtension, PanelNode, ServiceCall, ServiceHandler,
};
use gpui_kit::{
    component::input::{
        EditorState, GoToDefinition, InputEvent, InputState, RopeExt, TextareaState,
    },
    *,
};
use serde_json::json;
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

mod accessors;
mod appearance;
mod command_line;
mod command_state;
mod context_service;
mod display_language;
mod document_format;
mod document_impl;
mod document_service;
mod file_launch;
mod filesystem_service;
use file_launch::LaunchTarget;
mod argument_picker;
mod code_lenses;
pub(crate) mod comments;
pub(crate) mod custom_editors;
mod debug_sessions;
mod desktop_update_ui;
mod dialogs;
mod directory_ops;
mod editor_assistance;
mod editor_layout;
mod errors;
mod extension_decorations;
pub(crate) mod extension_documents;
pub(crate) mod extension_host;
mod extension_listing;
mod extension_terminals;
pub(crate) mod file_rules;
mod floating;
mod focus;
pub(crate) mod git_diff;
mod guest_window;
mod inbox;
mod inlay_hints;
mod language_editing;
mod language_interactions;
mod language_setup;
mod layout;
mod messages;
pub(crate) mod native_commands;
mod notebooks;
mod service_availability;
mod task_picker;
mod test_explorer;
pub(crate) use inbox::WindowSender;
mod bisect;
mod checkpoints;
mod compare_files;
mod missing_paths;
mod modal_actions;
mod named_folders;
pub(crate) mod native_git;
pub(crate) mod native_panels;
mod navigation;
pub(crate) mod node_ui;
mod opening;
mod panel_view;
mod panes;
mod path_completion;
mod preview;
mod project_settings;
pub(crate) mod prompt_ui;
mod recovery;
mod reference_panels;
pub(crate) mod references;
pub(crate) mod resource_menus;
pub(crate) mod reviews;
mod run;
mod save_participants;
mod saving;
pub(crate) mod semantic_highlights;
pub(crate) mod settings_page;
mod settings_sync;
mod shared_text;
mod shell_prompt;
pub(crate) mod source_control;
mod source_navigation;
mod startup;
mod symbol_commands;
mod tab_content;
mod tabs;
mod terminal_commands;
mod tick;
pub(crate) mod timeline;
pub(crate) mod toolbar;
pub(crate) mod transfers;
mod trust_schedule;
mod update_ui;
mod vcs_gutter;
mod vim;
pub(crate) mod webview_tabs;
mod window_lifecycle;
mod workspace_trust;
pub(crate) use messages::{FileTab, Message, PendingExtension, PositionSource};
pub(crate) use panes::{BreadcrumbScroll, OppositeFile, Pane, Tab, TabContent, TabStripScroll};

fn vscode_running() -> &'static str {
    tr_static!("app-vscode-running-running-vs-code-extension")
}
fn operation_cancelled() -> &'static str {
    tr_static!("operation-cancelled-retained")
}
pub(crate) const COMMAND_ROWS: usize = 12;
pub(crate) const PICKER_ROWS: usize = 9;
const PREVIEW_GRACE: Duration = Duration::from_millis(100);

fn operation_was_cancelled(error: &anyhow::Error, cancelled: bool) -> bool {
    use dotdir_core::error::FsError;
    use std::io::ErrorKind::Interrupted;

    error.is::<UnlockCancelled>()
        || cancelled
            && (matches!(error.downcast_ref::<FsError>(), Some(FsError::Io(err)) if err.kind() == Interrupted)
                || matches!(
                    error.root_cause().to_string().as_str(),
                    "Archive operation cancelled"
                        | "Remote operation cancelled"
                        | "File read cancelled"
                ))
}

pub(crate) fn read_password(input: &InputState) -> Password {
    let text = input.text();
    let mut password = Password::new(Vec::with_capacity(text.len()));
    for chunk in text.chunks() {
        password.extend_from_slice(chunk.as_bytes());
    }
    password
}

fn quote_copy_destination(path: &str) -> String {
    format!("\"{}\"", path.replace('"', "\"\""))
}

fn parse_copy_destinations(value: &str) -> anyhow::Result<Vec<String>> {
    let mut rest = value.trim_start();
    let mut paths = Vec::new();
    loop {
        let path = if let Some(quoted) = rest.strip_prefix('"') {
            rest = quoted;
            let mut path = String::new();
            loop {
                let (part, tail) = rest
                    .split_once('"')
                    .context("Close the quoted destination path")?;
                path.push_str(part);
                if let Some(escaped) = tail.strip_prefix('"') {
                    path.push('"');
                    rest = escaped;
                } else {
                    rest = tail.trim_start();
                    break;
                }
            }
            path
        } else {
            let end = rest.find([',', ';']).unwrap_or(rest.len());
            let (path, tail) = rest.split_at(end);
            rest = tail;
            path.trim().to_owned()
        };
        anyhow::ensure!(!path.is_empty(), "Enter a folder for each destination");
        paths.push(path);
        if rest.is_empty() {
            return Ok(paths);
        }
        rest = rest
            .strip_prefix([',', ';'])
            .context("Separate paths with commas or semicolons")?
            .trim_start();
    }
}

fn append_terminal_warning(message: &mut String, count: usize) {
    if count == 0 {
        return;
    }
    if !message.is_empty() {
        message.push_str("\n\n")
    }
    message.push_str(&crate::tr!("terminal-close-work", count = count));
}

impl DotDir {
    pub fn resolve_path(&self, value: &str) -> PathBuf {
        if value == "~" {
            return dirs::home_dir().unwrap_or_default();
        }
        if let Some(rest) = value.strip_prefix("~/") {
            return dirs::home_dir().unwrap_or_default().join(rest);
        }
        let p = PathBuf::from(value);
        if p.is_absolute() {
            p
        } else {
            self.cwd(self.active).join(p)
        }
    }

    pub(crate) fn resolve_directory(
        &self,
        value: &str,
        allow_archive: bool,
    ) -> anyhow::Result<Location> {
        if let Some(path) = self.alias_target(value, false)? {
            return Ok(path);
        }
        if let Some(path) = ProviderPath::parse(value)? {
            self.filesystems.check(&path)?;
            return Ok(Location::Provider(path));
        }
        if let Location::Provider(path) = self.pane_location(self.active)
            && value != "~"
            && !value.starts_with("~/")
            && !Path::new(value).is_absolute()
        {
            self.filesystems.check(&path)?;
            return Ok(Location::Provider(path.resolve(value)?));
        }
        let path = self.resolve_path(value);
        if path.is_dir() {
            Ok(path.into())
        } else if allow_archive
            && path.is_file()
            && let Some(format) = ARCHIVE_FORMATS.for_path(&path)
        {
            Archive::mount_location(path.into(), format)
        } else {
            anyhow::bail!(if allow_archive {
                "Folder or supported archive does not exist"
            } else {
                "Folder does not exist"
            });
        }
    }

    pub fn search_root(&self) -> PathBuf {
        self.active_document()
            .and_then(|id| self.documents.get(&id))
            .and_then(|doc| doc.services.primary())
            .map(|buffer| buffer.workspace_root().to_owned())
            .unwrap_or_else(|| self.cwd(self.active))
    }
}
struct InactiveEditor {
    input: Entity<EditorState>,
    diagnostics: DiagnosticDecorations,
}

impl crate::document::SavingDocument for Document {
    fn save_state(&self) -> &crate::document::SaveState {
        &self.save
    }
}

impl crate::document::LiveDocument for Document {
    fn id(&self) -> u64 {
        self.id
    }
    fn saving(&self) -> bool {
        self.saving()
    }
}

pub(crate) struct Document {
    shared_text: Option<shared_text::Link>,
    gutter: vcs_gutter::Gutter,
    gutter_provider: vcs_gutter::Discovery,
    draft_cache: std::cell::RefCell<Option<(u64, std::sync::Arc<str>)>>,
    pub id: u64,
    pub path: Location,
    pub input: Entity<EditorState>,
    inactive_view: Option<InactiveEditor>,
    pub(crate) diagnostics: DiagnosticDecorations,
    vim: vim::VimState,
    codec: crate::encoding::Codec,
    save: document::SaveState,
    settings_draft_root: Option<PathBuf>,
    language_override: Option<String>,
    detected_language: Option<String>,
    untitled: Option<(String, String)>,
    remote_edit: Option<RemoteDocument>,
    version: u64,
    pub readonly: bool,
    forced_text: bool,
    line_wrap: Option<bool>,
    editor_options: extension_documents::Options,
    line_numbers: bool,
    edited: bool,
    last_disk_revision: Option<DiskRevision>,
    pub reload_error: Option<String>,
    pub services: lsp::Services,
    editing: language_editing::Editing,
    native_language: Option<crate::native_language::Selection>,
    pub lsp_status: Option<String>,
    pub restricted_folder: Option<PathBuf>,
    pub _subscription: Subscription,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ExitAction {
    Quit,
    InstallUpdate,
    Restart,
}

#[derive(Clone)]
pub(crate) enum PromptKind {
    ZedSource,
    ZedPreview(std::sync::Arc<crate::open_vsx::zed::import::Preview>),
    EditCell(notebooks::Choice, Entity<TextareaState>),
    SaveAlias(Location),
    SaveCollection,
    ForgetCollection(i64, String),
    CloseTerminal(u64),
    PanelAction(native_panels::Target),
    SaveAs(u64),
    RenameSymbol {
        id: u64,
        session: u64,
        revision: i32,
        offset: usize,
    },
    IconTheme,
    ColorTheme,
    ArchiveCache,
    SshForward(dotdir_remote::Profile),
    RemoteArchiveCache,
    Location,
    Mkdir(Location),
    Rename(PathBuf),
    NewFile(Location),
    Transfer {
        kind: OperationKind,
        sources: Vec<Location>,
    },
    RemoveLocal {
        paths: Vec<PathBuf>,
        permanent: bool,
    },
    DeleteArchive(Vec<Location>),
    DeleteRemote(Vec<Location>),
    CloseTab {
        pane: usize,
        id: u64,
    },
    CloseOtherTabs {
        pane: usize,
        keep: u64,
        ids: Vec<u64>,
    },
    QuitApplication {
        action: ExitAction,
    },
    Quit,
    OpenExternal {
        path: PathBuf,
        target: LaunchTarget,
        /// The file is a program with an ordinary name, so the user may turn
        /// these confirmations off.
        can_skip: bool,
    },
}
pub(crate) enum Modal {
    FileGroup(Box<file_rules::Form>),
    Timeline(timeline::History),
    Toolbar(Box<toolbar::Draft>),
    NodeRuntime,
    WorkspaceTrust {
        folder: Option<PathBuf>,
        trust_parent: bool,
        expanded: bool,
    },
    ExtensionPrompt(Box<prompt_ui::Form>),
    ExternalChange {
        id: u64,
        target: Location,
        observed: Option<ContentHash>,
    },
    Prompt {
        source_watch: Option<(crate::operations::SourceRevisions, Task<()>)>,
        kind: PromptKind,
        title: String,
        description: String,
    },
    Palette,
    CreateArchive(ArchiveDialog),
    SshPrompt {
        request: dotdir_remote::askpass::Prompt,
        input: Entity<InputState>,
        remember: bool,
    },
    ArchivePassword {
        request: PasswordRequest,
        input: Entity<InputState>,
    },
    QuickPick {
        request: extension_adapter::QuickPick,
        action: QuickPickAction,
    },
    PanelMenu(PanelMenu),
    RemoteConnections {
        form: Option<Box<ConnectionForm>>,
        busy: bool,
    },
    ExtensionTools,
    InstallExtensionPackage(PathBuf),
    ExtensionLogs,
    Search,
    #[cfg(windows)]
    DeleteLocked {
        path: PathBuf,
        message: String,
        lockers: Vec<crate::delete_lock::Locker>,
        reply: mpsc::Sender<crate::delete_lock::Resolution>,
        confirm: Option<usize>,
    },
    Conflict {
        source: PathBuf,
        destination: PathBuf,
        reply: mpsc::Sender<ConflictResolution>,
    },
}

pub(crate) struct ArchiveDialog {
    sources: Vec<Location>,
    pub format: &'static dyn ArchiveFormat,
    pub options: Vec<ArchiveOption>,
}

pub(crate) enum ArchiveOption {
    Choice(&'static str),
    Text(Entity<InputState>),
}

impl ArchiveDialog {
    pub fn selection_count(&self) -> usize {
        self.sources.len()
    }

    fn output_suffix(&self) -> &'static str {
        let creation = self.format.creation().unwrap();
        creation
            .fields
            .iter()
            .zip(&self.options)
            .find_map(|(field, option)| {
                let (OptionKind::Choice(choices), ArchiveOption::Choice(value)) =
                    (&field.kind, option)
                else {
                    return None;
                };
                choices.iter().find(|choice| choice.value == *value)?.suffix
            })
            .unwrap_or(creation.suffix)
    }

    fn clear_secrets(&self, window: &mut Window, cx: &mut Context<DotDir>) {
        for (field, option) in self
            .format
            .creation()
            .unwrap()
            .fields
            .iter()
            .zip(&self.options)
        {
            if let (OptionKind::Secret, ArchiveOption::Text(input)) = (&field.kind, option) {
                input.update(cx, |input, cx| input.set_value("", window, cx));
            }
        }
    }

    fn fields(
        format: &'static dyn ArchiveFormat,
        window: &mut Window,
        cx: &mut Context<DotDir>,
    ) -> Vec<ArchiveOption> {
        format
            .creation()
            .unwrap()
            .fields
            .iter()
            .map(|field| match field.kind {
                OptionKind::Choice(_) => ArchiveOption::Choice(field.default),
                OptionKind::Text | OptionKind::Secret => ArchiveOption::Text(cx.new(|cx| {
                    InputState::new(window, cx)
                        .masked(matches!(field.kind, OptionKind::Secret))
                        .default_value(field.default)
                })),
            })
            .collect()
    }
}

fn strip_archive_suffix<'a>(name: &'a str, suffix: &str) -> Option<&'a str> {
    let dot = name.len().checked_sub(suffix.len() + 1)?;
    (name.as_bytes()[dot] == b'.'
        && name.as_bytes()[dot + 1..].eq_ignore_ascii_case(suffix.as_bytes()))
    .then(|| &name[..dot])
}
pub(crate) enum QuickPickAction {
    Arguments(Box<argument_picker::Picker>),
    CopyOutput(String, Vec<dotdir_provider_api::component::OutputSection>),
    Notebook(Vec<notebooks::Choice>),
    Debug(Vec<debug_sessions::Choice>),
    Task(task_picker::Pending),
    Tests(Vec<test_explorer::Choice>),
    Formatter(u64, Vec<u64>),
    FileLanguage(u64, Vec<String>),
    TerminalProfile(Vec<extension_terminals::Choice>),
    Transfer,
    Collections(Vec<i64>),
    Symbols(editor_assistance::SymbolSearch),
    Preferences(Vec<appearance::PreferenceChoice>),
    Locations(u64, Vec<lsp_types::Location>),
}
#[derive(PartialEq, Eq)]
pub(crate) struct ErrorMessage {
    pub title: String,
    pub message: String,
}

impl ErrorMessage {
    fn new(title: impl Into<String>, message: String) -> Self {
        Self {
            title: title.into(),
            message,
        }
    }

    fn from_error(title: impl Into<String>, error: &anyhow::Error) -> (Self, String) {
        let details = format!("{error:#}");
        let message = if details.len() <= 400 && !details.contains('\n') {
            details.clone()
        } else {
            error.to_string()
        };
        (Self::new(title, message), details)
    }
}

struct ActivationScan {
    document: Option<(u64, bool)>,
    trusted_location: bool,
    directory: Option<PathBuf>,
    cancel: CancelToken,
    generation: u64,
}

impl Drop for ActivationScan {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

pub(crate) struct DotDir {
    pub mnemonics: crate::mnemonics::DialogMnemonics,
    pub focus: FocusHandle,
    pub terminal_focus: FocusHandle,
    pub modal_focus: FocusHandle,
    pub overlay_focus: FocusHandle,
    pub panes: [Pane; 2],
    pub breadcrumb_scrolls: [std::cell::RefCell<BreadcrumbScroll>; 2],
    pub tab_strip_scrolls: [TabStripScroll; 2],
    pub(crate) file_press: Option<crate::panels::FilePress>,
    pub(crate) file_tab_hover: Option<crate::panels::TabHover>,
    pub panel_scrolls: HashMap<u64, ColumnScroll>,
    redraw_deadline: Option<Instant>,
    pub(crate) checkpoints: checkpoints::Schedule,
    pub(crate) workspace: Workspace,
    window_id: u64,
    window_handle: AnyWindowHandle,
    placement: WindowPlacement,
    shared_revision: u64,
    appearance_revision: u64,
    extension_policy: std::sync::Arc<crate::policy::Snapshot>,
    extensions_revision: u64,
    pub folder_sizes: FolderSizes,
    pub active: usize,
    pub documents: crate::document::DocumentStore<Document>,
    pub settings: Settings,
    pub settings_path: PathBuf,
    pub last_window_activity: std::rc::Rc<std::cell::Cell<Instant>>,
    pub palette: Palette,
    pub color_theme_name: Option<String>,
    pub icon_theme: Option<Arc<IconTheme>>,
    pub icon_styles: std::cell::RefCell<crate::icon_theme::Cache>,
    command_owner: Option<u64>,
    pub command_line: Entity<TextareaState>,
    pub dialog_input: Entity<InputState>,
    pub jump_input: Entity<InputState>,
    pub search_content: Entity<InputState>,
    pub modal: Option<Modal>,
    pub(crate) floating: floating::Floating,
    pub(crate) market_input: Entity<InputState>,
    pub error_messages: VecDeque<ErrorMessage>,
    pub output_channels: crate::extension_window::Registrations<crate::extension_window::Channel>,
    pub output_view: Option<(crate::extension_window::Peer, u64, Entity<EditorState>)>,
    transfers: transfers::Transfers,
    reviews: Vec<reviews::Review>,
    extension_documents: extension_documents::Requests,
    command_router: crate::extension_commands::Router,
    interactions: language_interactions::State,
    decorations: Vec<extension_decorations::Layer>,
    pub native_git: native_git::NativeGit,
    pub file_decorations: crate::file_decorations::State,
    pub extension_status: crate::extension_window::Items,
    pub extension_progress: crate::extension_progress::WindowProgress,
    pub notifications: Entity<gpui_kit::component::notification::NotificationList>,
    pub palette_cursor: usize,
    pub(crate) command_scroll: UniformListScrollHandle,
    theme_preview_task: Option<Task<()>>,
    pub mounted_roots: Vec<crate::mounts::Drive>,
    pub panel_menu_scroll: ScrollHandle,
    pub operation: crate::operations::TransferManager,
    pub saving_file: Option<String>,
    pub copy_options: CopyOptions,
    pub update_imports: bool,
    pub move_options: CopyOptions,
    pub copy_multiple: bool,
    pub mkdir_multiple: bool,
    /// "Don't ask again" state of the run-program confirmation.
    pub skip_run_confirmation: bool,
    trust_schedule: trust_schedule::TrustSchedule,
    pub copy_use_filter: bool,
    pub copy_filter: Entity<InputState>,
    pub modal_dropdown_open: Option<&'static str>,
    pub(crate) path_input: Option<PathInput>,
    pub terminals: crate::terminal::TerminalTabs,
    terminal_bridge: extension_terminals::Bridge,
    #[cfg(any(windows, target_os = "macos"))]
    taskbar: crate::taskbar::Taskbar,
    pub terminal_scroll: TabStripScroll,
    pub terminal_visible: bool,
    pub panels_visible: bool,
    edit_layout: Option<editor_layout::EditLayout>,
    pub extensions: Vec<LoadedExtension>,
    declared_aliases: named_folders::Aliases,
    pub(crate) terminal_cursor_hidden: bool,
    terminal_cursor_since: Instant,
    pub(crate) line_state: command_line::State,
    bisect: Option<bisect::Trial>,
    extension_generation: u64,
    guest_lifetime: Arc<()>,
    native_commands: native_commands::Commands,
    notebooks: notebooks::Books,
    debug_sessions: debug_sessions::Sessions,
    test_explorer: test_explorer::Explorer,
    guest_progress: HashMap<String, crate::extension_progress::Host>,
    extension_host: Option<ExtensionHost>,
    guest_endpoints: HashMap<String, Arc<crate::extension_window::Endpoint>>,
    grammars: crate::textmate::Grammars,
    viewer_hints: HashMap<Location, crate::detection::Hint>,
    pub config_catalog: Arc<crate::configuration::Catalog>,
    native_services: Arc<crate::native_package::Services>,
    pub remote_protocols: std::collections::BTreeMap<String, crate::native_package::RemoteProtocol>,
    pub node_ui: node_ui::State,
    pub vscode_extensions: Arc<[extension_adapter::Extension]>,
    keymaps: crate::keymaps::Keymaps,
    palette_editor_focus: bool,
    pub(crate) palette_bindings: HashMap<String, KeyBinding>,
    shortcut_editor_state: (bool, bool),
    activation_scan: Option<ActivationScan>,
    vscode_host: extension_adapter::Host,
    vscode_language_command: Option<(u64, u64)>,
    language_servers: LanguageServers,
    pub hover: HoverHints,
    pub(crate) keystrokes: PresentationKeystrokes,
    signature: editor_assistance::SignatureState,
    semantic_views: HashMap<EntityId, semantic_highlights::View>,
    lens_views: HashMap<EntityId, code_lenses::View>,
    inlay_views: HashMap<EntityId, inlay_hints::View>,
    pub(crate) quick_actions: QuickActions,
    project_revisions: HashMap<PathBuf, DiskRevision>,
    project_writes: HashMap<PathBuf, usize>,
    next_project_poll: Option<Instant>,
    pub extension_errors: Vec<String>,
    pub extension_logs: ExtensionLogs,
    filesystems: Filesystems,
    ssh_forward: Option<dotdir_remote::forward::Forward>,
    ssh_requests: VecDeque<dotdir_remote::askpass::Prompt>,
    password_requests: VecDeque<PasswordRequest>,
    pub extension_log_scroll: ScrollHandle,
    extension_log_revision: u64,
    editor_snippets: std::collections::BTreeMap<String, crate::editor_snippets::Snippet>,
    pub(crate) market: open_vsx::Market,
    pub(crate) market_search_task: Option<Task<()>>,
    pub find: references::text_search::Form,
    pub status: String,
    pub tx: WindowSender,
    pub watcher: Option<workspace::watchers::WindowWatches>,
    pub pending_watch: HashMap<u64, Instant>,
    pub next_id: u64,
    pending_extensions: std::collections::VecDeque<PendingExtension>,
    native_panels: native_panels::Sessions,
    pub last_typeahead: Instant,
    pub typeahead: String,
    shift_selection: Option<ShiftSelection>,
    pub _subscriptions: Vec<Subscription>,
    pub shutting_down: bool,
    pub quit_pending: bool,
    exit_focus: Option<FocusHandle>,
}

fn schema_language(json: &crate::json_language::Associations, path: &Path) -> Option<&'static str> {
    if crate::syntax::configuration_language(path).is_some() {
        return None;
    }
    // The native JSON provider owns files it recognizes. VS Code extensions
    // still attach as companions afterwards for formatting and extra features.
    json.language(path)
}
impl DotDir {
    /// A GPUI editor's layout and focus handle belong to one mounted surface.
    /// When a buffer is visible in both panes, the focused pane owns the editor
    /// and the other pane paints a separate view of the same text.
    pub fn editor_for_pane(
        &mut self,
        pane: usize,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<EditorState>, bool) {
        let (_, retained) = self.panes[pane].tabs[self.panes[pane].active].displayed_content();
        let opposite = &self.panes[1 - pane];
        let (other_content, other_retained) = opposite.tabs[opposite.active].displayed_content();
        let shared = matches!(other_content, TabContent::Document(document) if *document == id);
        let doc = self.documents.get_mut(&id).expect("document tab");
        if !shared {
            doc.inactive_view = None;
        }
        if !shared
            || (retained == other_retained && self.active == pane)
            || (other_retained && !retained)
        {
            return (doc.input.clone(), doc.readonly);
        }
        if doc.inactive_view.is_none() {
            let text = doc.input.read(cx).value();
            let language = language_for(doc.path.name_path());
            let input = cx.new(|cx| {
                EditorState::new(window, cx)
                    .language(language)
                    .soft_wrap(doc.line_wrap.unwrap_or(false))
                    .line_number(doc.line_numbers)
                    .default_value(text)
            });
            input.update(cx, |state, cx| {
                self.grammars.configure_as(
                    doc.path.name_path(),
                    doc.requested_language(),
                    state,
                    cx,
                )
            });
            let mut diagnostics = DiagnosticDecorations::default();
            diagnostics.set(&input, doc.diagnostic_styles(cx), cx);
            doc.gutter.attach(&input, cx);
            doc.inactive_view = Some(InactiveEditor { input, diagnostics });
        }
        let view = doc.inactive_view.as_ref().unwrap();
        (view.input.clone(), true)
    }
    pub(crate) fn end_shift_selection(&mut self) {
        self.shift_selection = None;
    }

    pub fn on_command(
        &mut self,
        command: &RunCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Media actions now bubble to this shared dispatcher. Resolve the pane
        // owning focus, including a native video view, before validating it.
        if !self.has_dialog() && self.panels_visible {
            for (pane, panel) in self.panes.iter().enumerate() {
                if let Some(TabContent::Media { view, .. }) =
                    panel.tabs.get(panel.active).map(|tab| &tab.content)
                    && view.read(cx).focus_handle(cx).contains_focused(window, cx)
                {
                    self.active = pane;
                    break;
                }
            }
        }
        self.run(&command.id, window, cx);
    }
    /// Prefer the focused preview, otherwise the one following this source tab.

    fn monitor_text_files(window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(400))
                    .await;
                let Ok((files, filesystems, tx)) = this.update_in(cx, |this, _, _| {
                    let files: Vec<_> = this
                        .documents
                        .values()
                        .filter(|doc| doc.path.host_path().is_some())
                        .map(|doc| {
                            (
                                doc.id,
                                doc.path.clone(),
                                doc.last_disk_revision,
                                doc.can_reload(),
                                doc.saved(),
                                doc.readonly,
                                doc.forced_text,
                                doc.codec,
                            )
                        })
                        .collect();
                    (files, this.filesystems.clone(), this.tx.clone())
                }) else {
                    break;
                };
                if files.is_empty() {
                    continue;
                }
                // Some filesystem notification backends coalesce writes until
                // the writer closes the file. Check metadata so open logs follow too.
                cx.background_executor()
                    .spawn(async move {
                        for (
                            id,
                            path,
                            last_revision,
                            reloadable,
                            previous,
                            readonly,
                            forced_text,
                            codec,
                        ) in files
                        {
                            // Dirty buffers still need presence checks, but never read or
                            // acknowledge a new content revision until reload is safe.
                            if !reloadable {
                                if let Some(local) = path.local() {
                                    let missing = matches!(
                                        document::disk_revision(local),
                                        Err(std::io::ErrorKind::NotFound)
                                    );
                                    if missing
                                        != matches!(
                                            last_revision,
                                            Some(Err(std::io::ErrorKind::NotFound))
                                        )
                                    {
                                        let _ =
                                            tx.send(Message::FilePresence { id, path, missing });
                                    }
                                }
                                continue;
                            }
                            if let Some((revision, result)) = document::check_for_update(
                                &path,
                                last_revision,
                                previous,
                                &filesystems,
                                readonly,
                                forced_text,
                                codec,
                            ) {
                                let _ = tx.send(Message::Reloaded {
                                    id,
                                    previous,
                                    revision,
                                    result,
                                });
                            }
                        }
                    })
                    .await;
            }
        })
        .detach();
    }

    pub(crate) fn file_suggestions(&self, path: &Location, document: Option<u64>) -> Vec<String> {
        let policy = crate::policy::current();
        if policy.error.is_some() || policy.policy.distribution.extensions().is_err() {
            return vec![];
        }
        let doc = document.and_then(|id| self.documents.get(&id));
        let requested = doc.and_then(Document::requested_language);
        if matches!(requested, Some("text" | "plaintext")) {
            return vec![];
        }
        let name = path.name_path();
        let file = crate::recommendations::File {
            path: name,
            language: requested
                .or_else(|| self.config_catalog.languages.language(name))
                .or_else(|| Some(extension_adapter::language_id(name))),
            mime: self.viewer_hints.get(path).map(|h| h.mime),
            archive: self.viewer_archive(path).is_some(),
            viewer: self.provider(path).is_some(),
            highlight: doc.is_some() && self.grammars.highlighted(name, requested),
            language_service: doc.is_some_and(|d| !d.services.buffers.is_empty()),
            formatter: doc.is_some_and(|d| self.formatter(d, false).is_some()),
            binary_only: doc.is_none(),
        };
        let shared = self.workspace.updates();
        let state = shared.borrow();
        let mut packages = state.cache.recommendations.matches(&file, &policy);
        if doc.is_some()
            && !policy.restricts_packages()
            && !open_vsx::managed_sources()
            && let Some(id) = self.grammars.recommendation(name, requested)
            && !packages.iter().any(|p| p == id)
        {
            packages.push(id.into());
        }
        packages.retain(|id| {
            !self.grammars.installed.contains(id)
                && !state.cache.dismissed.contains(id)
                && !self.market.dismissed_suggestions.contains(id)
        });
        packages.dedup();
        packages
    }
    pub(crate) fn dismiss_recommendation(&mut self, id: String, cx: &mut Context<Self>) {
        let shared = self.workspace.updates();
        let mut state = shared.borrow_mut();
        state.cache.dismissed.insert(id);
        state.revision += 1;
        if let Err(e) = self.workspace.save_updates(&state.cache) {
            drop(state);
            self.error(e, cx);
        }
        cx.notify();
    }

    pub(crate) fn language_label(&self, id: u64) -> String {
        let doc = &self.documents[&id];
        let language = doc
            .requested_language()
            .or_else(|| self.config_catalog.languages.language(doc.path.name_path()))
            .unwrap_or_else(|| doc.editor_language());
        Self::language_title(language)
    }

    fn language_title(id: &str) -> String {
        match id {
            "plaintext" => tr_static!("app-language-title-plain-text"),
            "xml" => "XML",
            "html" => "HTML",
            "css" => "CSS",
            "json" => "JSON",
            "jsonc" => tr_static!("app-language-title-json-with-comments"),
            "yaml" => "YAML",
            "toml" => "TOML",
            "sql" => "SQL",
            "javascript" => "JavaScript",
            "typescript" => "TypeScript",
            "javascriptreact" => "JavaScript React (JSX)",
            "typescriptreact" => "TypeScript React (TSX)",
            "cpp" => "C++",
            "csharp" => "C#",
            "php" => "PHP",
            "ini" => "INI",
            _ => {
                return id
                    .chars()
                    .take(1)
                    .flat_map(char::to_uppercase)
                    .chain(id.chars().skip(1))
                    .collect();
            }
        }
        .into()
    }

    pub(crate) fn pick_file_language(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self.documents.get(&id) else {
            return;
        };
        let mut languages = self.config_catalog.languages.languages();
        languages.extend(self.grammars.selectable_languages().map(str::to_owned));
        let mut ids: Vec<_> = languages.into_iter().collect();
        ids.sort_by_cached_key(|s| Self::language_title(s).to_lowercase());
        let items = std::iter::once(extension_adapter::QuickPickItem {
            label: tr_static!("app-pick-file-language-automatic").into(),
            description: Some(tr_static!("app-pick-file-language-use-language-detection").into()),
            detail: None,
            separator: false,
        })
        .chain(ids.iter().map(|s| extension_adapter::QuickPickItem {
            label: Self::language_title(s),
            description: Some(s.clone()),
            detail: None,
            separator: false,
        }))
        .collect();
        let title = if doc.untitled.is_some() {
            tr_static!("app-pick-file-language-select-language")
        } else {
            tr_static!("app-pick-file-language-select-language-for-this-file")
        };
        self.show_modal(
            Modal::QuickPick {
                request: extension_adapter::QuickPick {
                    title: Some(title.into()),
                    place_holder: Some(
                        tr_static!("app-pick-file-language-search-languages").into(),
                    ),
                    items,
                    match_on_description: true,
                    match_on_detail: false,
                },
                action: QuickPickAction::FileLanguage(id, ids),
            },
            window,
            cx,
        )
    }

    fn detect_language(&self, path: &Location, text: &str) -> Option<String> {
        if let Some(language) = self.workspace.file_language(&SavedLocation::from(path)) {
            return Some(language);
        }
        let name = path.name_path();
        path.local()
            .and_then(|p| {
                crate::detection::user_language(p, &self.resource_setting(p, "files.associations")?)
            })
            .or_else(|| {
                let parser = self.grammars.parser_name(name, None);
                if self.native_services.grammars.contains_key(parser) {
                    return Some(parser.to_owned());
                }
                if self.config_catalog.languages.language(name).is_some()
                    || extension_adapter::language_id(name) != "plaintext"
                    || self.config_catalog.json.language(name).is_some()
                {
                    return None;
                }
                self.grammars
                    .fallback_language(name)
                    .map(str::to_owned)
                    .or_else(|| self.config_catalog.associations.language(name, text))
            })
    }

    fn refresh_detected_language(&mut self, id: u64, cx: &mut App) -> bool {
        let Some(doc) = self.documents.get(&id) else {
            return false;
        };
        if doc.language_override.is_some() || doc.untitled.is_some() {
            return false;
        }
        let detected = self.detect_language(&doc.path, &doc.input.read(cx).value());
        let doc = self.documents.get_mut(&id).unwrap();
        let changed = detected != doc.detected_language;
        doc.detected_language = detected;
        if changed {
            self.configure_document(id, cx);
        }
        changed
    }

    fn has_other_hex_editor(&self, id: u64, buffer: &Entity<HexBuffer>, cx: &App) -> bool {
        self.panes.iter().flat_map(|pane| &pane.tabs).any(|tab| {
            if tab.id() == id {
                return false;
            }
            if let TabContent::Hex { view, .. } = &tab.content {
                let view = view.read(cx);
                !view.readonly && view.buffer == *buffer
            } else {
                false
            }
        })
    }
}

#[cfg(test)]
mod tab_tests {
    use super::{
        ByteViewMode, PREVIEW_GRACE, Pane, SavedLocation, SavedPane, SavedTab, Tab, TabContent,
        missing_paths::missing_parent, parse_copy_destinations, quote_copy_destination,
    };
    use std::path::PathBuf;
    use std::time::Instant;

    #[test]
    fn removed_directories_recover_to_the_nearest_existing_parent() {
        let folder = tempfile::tempdir().unwrap();
        let missing = folder.path().join("one").join("two");
        assert_eq!(missing_parent(&missing), Some(folder.path().to_owned()));
    }

    #[test]
    fn copy_destination_paths_allow_quoted_separators_and_quotes() {
        let path = "/tmp/has; a \"quote\"";
        let value = format!("folder one; {}", quote_copy_destination(path));
        assert_eq!(
            parse_copy_destinations(&value).unwrap(),
            ["folder one", path]
        );
        assert_eq!(
            parse_copy_destinations(r#"/Foo1;"/foo,2;";/foo3,hello"#).unwrap(),
            ["/Foo1", "/foo,2;", "/foo3", "hello"]
        );
        assert!(parse_copy_destinations("one; ;three").is_err());
        assert!(parse_copy_destinations("\"one;two").is_err());
    }

    fn preview() -> Tab {
        let mut tab = Tab::new(TabContent::Pending {
            id: 10,
            path: None,
            error: None,
        });
        tab.preview = true;
        tab.preview_source = Some(3);
        tab
    }

    #[test]
    fn stale_opens_are_rejected_and_in_flight_tabs_follow_their_owner() {
        let mut panes = [3, 4].map(|id| Pane {
            opening: Default::default(),
            tabs: vec![Tab::new(TabContent::Document(id))],
            active: 0,
        });
        panes[0].begin_open();
        let request = panes[0].request();
        assert_eq!(Pane::accept_open(&panes, 0, None, request), Some(0));
        panes[0].select(0);
        assert_eq!(Pane::accept_open(&panes, 0, None, request), None);
        let mut tab = preview();
        tab.load_request = 17;
        panes[0].insert_after_active(tab);
        let moved = panes[0].remove_tab(1);
        panes[1].insert_moved(0, moved);
        assert_eq!(Pane::accept_open(&panes, 0, Some(10), 17), Some(1));
        assert_eq!(Pane::accept_open(&panes, 0, Some(10), 16), None);
        panes[1].remove_tab(0);
        assert_eq!(Pane::accept_open(&panes, 0, Some(10), 17), None);
    }

    #[test]
    fn file_tabs_open_next_to_the_active_tab_and_close_back_to_it() {
        let file = |id| Tab::new(TabContent::Document(id));
        let mut pane = Pane {
            opening: Default::default(),
            tabs: vec![file(1), file(2), file(3)],
            active: 1,
        };
        pane.insert_after_active(file(4));
        assert_eq!(
            pane.tabs.iter().map(Tab::id).collect::<Vec<_>>(),
            [1, 2, 4, 3]
        );
        assert_eq!(pane.tabs[pane.active].id(), 4);
        pane.remove_tab(pane.active);
        assert_eq!(pane.tabs[pane.active].id(), 2);
        pane.remove_tab(0);
        assert_eq!(pane.tabs[pane.active].id(), 2);
        pane.remove_tab(pane.active);
        assert_eq!(pane.tabs[pane.active].id(), 3);
    }

    #[test]
    fn restored_tab_selection_skips_missing_directories_without_shifting_forward() {
        let temp = tempfile::tempdir().unwrap();
        let first = temp.path().join("first");
        let selected = temp.path().join("selected");
        let last = temp.path().join("last");
        for path in [&first, &selected, &last] {
            std::fs::create_dir(path).unwrap();
        }
        let paths = [
            first.clone(),
            temp.path().join("missing"),
            selected.clone(),
            last,
        ]
        .map(SavedLocation::Local);
        let mut next_id = 1;
        let pane = Pane::restore(&paths, 2, &mut next_id);
        assert_eq!(pane.tabs.len(), 3);
        let active_path = |pane: &Pane| match &pane.tabs[pane.active].content {
            TabContent::Directory(browser) => browser.current().path.local().unwrap().to_path_buf(),
            _ => panic!("Expected a directory tab"),
        };
        assert_eq!(active_path(&pane), selected);
        let pane = Pane::restore(&paths, 1, &mut next_id);
        assert_eq!(active_path(&pane), first);
    }

    #[test]
    fn restored_panels_keep_owner_and_discard_unknown_tabs_without_losing_neighbors() {
        let saved: SavedPane = serde_json::from_value(serde_json::json!({"active":1,"tabs":[
            {"kind":"retiredPanel"},
            {"kind":"virtualPanel","owner":"example.one","title":"Jobs"},
            {"kind":"virtualPanel","owner":"example.two","title":"Jobs"}
        ]}))
        .unwrap();
        let pane = Pane::restore_tabs(saved, &mut 1, None);
        assert_eq!(pane.tabs.len(), 2);
        assert_eq!(pane.active, 0);
        for (tab, owner) in pane.tabs.iter().zip(["example.one", "example.two"]) {
            let TabContent::Listing { snapshot, .. } = &tab.content else {
                panic!()
            };
            assert_eq!(snapshot.native_owner.as_deref(), Some(owner));
            assert!(snapshot.rows.is_empty());
            assert!(snapshot.guest.is_none());
        }
    }

    #[test]
    fn restores_the_active_file_and_its_view_mode() {
        let scratch = tempfile::tempdir().unwrap();
        let file = scratch.path().join("data.bin");
        std::fs::write(&file, b"test").unwrap();
        let pane = Pane::restore_tabs(
            SavedPane {
                tabs: vec![
                    SavedTab::directory(SavedLocation::Local(scratch.path().into())),
                    SavedTab::File {
                        path: SavedLocation::Local(file.clone()),
                        readonly: true,
                        byte_mode: Some(ByteViewMode::Dump),
                    },
                ],
                active: 1,
            },
            &mut 1,
            None,
        );
        assert_eq!(pane.active, 1);
        let tab = &pane.tabs[1];
        assert_eq!(tab.pending_view, Some((true, Some(ByteViewMode::Dump))));
        assert!(
            matches!(&tab.content, TabContent::Pending { path: Some(path), .. } if path.local() == Some(file.as_path()))
        );
    }

    #[test]
    fn drag_reorder_resolves_slots_on_both_sides_of_the_original_tab() {
        let mut pane = Pane {
            opening: Default::default(),
            tabs: [1, 2, 3, 4]
                .map(|id| Tab::new(TabContent::Document(id)))
                .into(),
            active: 1,
        };
        assert_eq!(pane.reorder_tab(1, 4), 3);
        assert_eq!(pane.reorder_tab(3, 0), 0);
        assert_eq!(pane.reorder_tab(0, 1), 0);
        assert_eq!(
            pane.tabs.iter().map(Tab::id).collect::<Vec<_>>(),
            [2, 1, 3, 4]
        );
    }

    #[test]
    fn switching_from_a_preview_restores_its_source_tab_and_handles_a_closed_source() {
        let source = |id| Tab::new(TabContent::Document(id));
        let mut origin = Pane {
            opening: Default::default(),
            tabs: vec![source(3), source(4)],
            active: 1,
        };
        let mut opposite = Pane {
            opening: Default::default(),
            tabs: vec![preview()],
            active: 0,
        };
        assert_eq!(opposite.opposite_tab(&origin), 0);
        origin.tabs.remove(0);
        origin.active = 0;
        assert_eq!(opposite.opposite_tab(&origin), 0);
        opposite.tabs[0].make_permanent();
        origin.tabs.push(source(5));
        origin.active = 1;
        assert_eq!(opposite.opposite_tab(&origin), 1);
    }

    #[test]
    fn escape_closes_graphical_file_tabs() {
        // Native extension viewers share the image tab type. The viewer entity
        // is optional and must not affect Escape handling.
        for name in ["sample.pdf", "sample.ttf", "sample.png"] {
            let content = TabContent::Image {
                id: 1,
                path: super::Location::Local(name.into()),
                image: None,
                viewer: None,
            };
            assert!(content.closes_on_escape());
        }
    }

    #[test]
    fn escape_targets_only_the_visible_opposite_file_from_either_side() {
        let mut viewer = preview();
        viewer.opposite_file = Some(super::OppositeFile {
            source: 3,
            modified: false,
        });
        let mut panes = [
            Pane {
                opening: Default::default(),
                tabs: vec![Tab::new(TabContent::Document(3))],
                active: 0,
            },
            Pane {
                opening: Default::default(),
                tabs: vec![viewer, Tab::new(TabContent::Document(4))],
                active: 0,
            },
        ];
        assert_eq!(panes[1].close_origin(&[10], None), Some(3));
        assert_eq!(panes[1].close_origin(&[4], None), None);
        assert_eq!(panes[1].close_origin(&[10], Some(4)), None);
        for focused in 0..2 {
            assert_eq!(Pane::visible_opposite_file(&panes, focused), Some((1, 10)));
        }
        panes[1].tabs[0].make_permanent();
        assert_eq!(Pane::visible_opposite_file(&panes, 0), None);
        assert_eq!(Pane::visible_opposite_file(&panes, 1), Some((1, 10)));
        panes[1].active = 1;
        for focused in 0..2 {
            assert_eq!(Pane::visible_opposite_file(&panes, focused), None);
        }
    }

    #[test]
    fn opposite_edit_keeps_its_return_target_after_editing_but_never_follows_selection() {
        let origin = Pane {
            opening: Default::default(),
            tabs: vec![
                Tab::new(TabContent::Document(1)),
                Tab::new(TabContent::Document(2)),
            ],
            active: 1,
        };
        let mut tab = Tab::new(TabContent::Document(3));
        tab.preview = true;
        tab.opposite_file = Some(super::OppositeFile {
            source: 1,
            modified: false,
        });
        assert!(tab.tab_switches_panels());
        assert!(!tab.follows_changed_file(1, &Some(PathBuf::from("/other").into())));
        tab.make_permanent();
        assert!(tab.tab_switches_panels());
        tab.mark_edited();
        assert!(!tab.tab_switches_panels());
        let mut panel = Pane {
            opening: Default::default(),
            tabs: vec![tab],
            active: 0,
        };
        assert_eq!(panel.opposite_tab(&origin), 0);
        panel.show_file_preview(Tab::new(TabContent::Document(3)), Some(0), false, Some(3));
        assert_eq!(panel.tabs[0].return_source(), None);
    }

    #[test]
    fn editable_previews_reuse_the_slot_until_pinned() {
        let file = |id| Tab::new(TabContent::Document(id));
        let mut pane = Pane {
            opening: Default::default(),
            tabs: vec![file(1), preview(), file(3)],
            active: 0,
        };
        pane.show_file_preview(file(4), None, false, Some(1));
        assert_eq!(pane.tabs.iter().map(Tab::id).collect::<Vec<_>>(), [1, 4, 3]);
        assert!(pane.tabs[pane.active].is_definition_preview());
        pane.show_file_preview(file(5), None, false, Some(4));
        pane.tabs[pane.active].make_permanent();
        pane.show_file_preview(file(6), None, false, Some(5));
        assert_eq!(
            pane.tabs.iter().map(Tab::id).collect::<Vec<_>>(),
            [1, 5, 6, 3]
        );
        pane.show_file_preview(file(1), Some(0), false, Some(6));
        assert!(!pane.tabs[pane.active].preview);
        assert_eq!(pane.tabs.len(), 3);
        pane.show_file_preview(file(7), None, true, Some(1));
        assert!(!pane.tabs[pane.active].preview);
    }

    #[test]
    fn same_panel_preview_follows_its_origin_from_either_side() {
        let file = |id| Tab::new(TabContent::Document(id));
        for slot in [0, 3] {
            for reuse in [true, false] {
                let mut pane = Pane {
                    opening: Default::default(),
                    tabs: vec![file(1), file(2), file(3)],
                    active: 0,
                };
                let old = preview();
                let old_id = old.id();
                pane.tabs.insert(slot, old);
                pane.active = pane.tabs.iter().position(|t| t.id() == 2).unwrap();
                pane.show_file_preview(file(4), reuse.then_some(slot), false, Some(2));
                assert_eq!(
                    pane.tabs.iter().map(Tab::id).collect::<Vec<_>>(),
                    [1, 2, if reuse { old_id } else { 4 }, 3]
                );
                assert_eq!(pane.active, 2);
                assert!(pane.tabs[2].is_definition_preview());
                pane.remove_tab(2);
                assert_eq!(pane.tabs[pane.active].id(), 2);
            }
        }
    }

    #[test]
    fn opening_an_opposite_panel_preview_reuses_its_existing_slot() {
        let file = |id| Tab::new(TabContent::Document(id));
        let mut pane = Pane {
            opening: Default::default(),
            tabs: vec![preview(), file(1), file(2)],
            active: 2,
        };
        pane.show_file_preview(file(3), None, false, None);
        assert_eq!(pane.tabs.iter().map(Tab::id).collect::<Vec<_>>(), [3, 1, 2]);
        assert_eq!(pane.active, 0);
    }

    #[test]
    fn preview_tracks_only_its_source_and_preserves_identity_across_files() {
        let mut tab = preview();
        let first = Some(PathBuf::from("/tmp/first.txt").into());
        assert!(tab.follows_changed_file(3, &first));
        assert!(!tab.follows_changed_file(4, &first));
        tab.begin_preview_load(first.clone(), 20, Instant::now());
        tab.content = TabContent::Document(30);
        assert!(tab.preview);
        assert_eq!(tab.id(), 10);
        assert!(!tab.follows_changed_file(3, &first));
        let next = Some(PathBuf::from("/tmp/next.png").into());
        assert!(tab.follows_changed_file(3, &next));
        tab.begin_preview_load(next.clone(), 21, Instant::now());
        tab.content = TabContent::Image {
            id: 31,
            path: next.unwrap(),
            viewer: None,
            image: None,
        };
        assert_eq!(tab.id(), 10);
        assert!(tab.preview);
        assert!(!tab.accepts_load(20));
        assert!(tab.accepts_load(21));
        assert!(tab.follows_changed_file(3, &None));
        tab.begin_preview_load(None, 22, Instant::now());
        assert!(!tab.accepts_load(21));
    }

    #[test]
    fn repeated_quick_preview_requests_keep_the_original_display_deadline() {
        let mut tab = preview();
        let now = Instant::now();
        tab.content = TabContent::Document(30);
        tab.begin_preview_load(Some(PathBuf::from("/tmp/next.txt").into()), 20, now);
        assert!(matches!(tab.content, TabContent::Pending { .. }));
        assert!(matches!(
            tab.displayed_content(),
            (TabContent::Document(30), true)
        ));

        tab.begin_preview_load(
            Some(PathBuf::from("/tmp/another.txt").into()),
            21,
            now + PREVIEW_GRACE / 2,
        );
        assert_eq!(
            tab.previous_preview.as_ref().unwrap().deadline,
            now + PREVIEW_GRACE
        );
        assert!(!tab.accepts_load(20));
        assert!(tab.accepts_load(21));

        tab.begin_preview_load(
            Some(PathBuf::from("/tmp/last.txt").into()),
            22,
            now + PREVIEW_GRACE,
        );
        assert!(matches!(
            tab.displayed_content(),
            (TabContent::Pending { .. }, false)
        ));
    }

    #[test]
    fn switching_to_a_folder_clears_the_previous_file_immediately() {
        let mut tab = preview();
        let now = Instant::now();
        tab.content = TabContent::Document(30);
        tab.begin_preview_load(Some(PathBuf::from("/tmp/next.txt").into()), 20, now);
        tab.begin_preview_load(None, 21, now);
        assert!(matches!(
            tab.displayed_content(),
            (TabContent::Pending { path: None, .. }, false)
        ));
        assert!(!tab.accepts_load(20));
    }

    #[test]
    fn keeping_a_pending_preview_freezes_its_file_without_cancelling_its_load() {
        let mut firm = preview();
        let file = Some(PathBuf::from("/tmp/first.txt").into());
        firm.begin_preview_load(file.clone(), 20, Instant::now());
        firm.make_permanent();
        assert!(!firm.preview);
        assert_eq!(firm.preview_source, None);
        assert_eq!(firm.preview_path, file);
        assert!(firm.accepts_load(20));
        assert!(!firm.follows_changed_file(3, &Some(PathBuf::from("/tmp/next.txt").into())));
        // A new preview has independent request state; it cannot cancel the firm tab.
        let mut next = preview();
        next.begin_preview_load(
            Some(PathBuf::from("/tmp/next.txt").into()),
            21,
            Instant::now(),
        );
        assert!(firm.accepts_load(20));
        assert!(!firm.accepts_load(21));
        assert!(next.preview);
    }
}

pub(crate) mod native_viewer;

#[cfg(test)]
mod schema_tests {
    use super::schema_language;
    use std::path::Path;

    #[test]
    fn native_json_provider_owns_files_it_recognizes() {
        let json = crate::json_language::Associations::with_test_provider(&[
            ("json", "json"),
            ("jsonc", "jsonc"),
            ("jsonl", "json"),
            ("ndjson", "json"),
        ]);
        assert_eq!(
            schema_language(&json, Path::new("/tmp/111.json")),
            Some("json")
        );
        assert_eq!(
            schema_language(&json, Path::new("/tmp/settings.jsonc")),
            Some("jsonc")
        );
        assert_eq!(
            schema_language(&json, Path::new("/tmp/data.jsonl")),
            Some("json")
        );
        assert_eq!(schema_language(&json, Path::new("/tmp/notes.yaml")), None);
    }
}

#[cfg(test)]
mod interaction_tests;
