use crate::{
    archive::{Archive, Location, SavedLocation},
    archive_extensions::BUNDLED as ARCHIVE_FORMATS,
    archive_passwords::{ArchivePasswords, PASSWORD_REQUIRED, PasswordRequest, UnlockCancelled},
    archive_typescript,
    column_scroll::ColumnScroll,
    commands::{COMMANDS, CommandState, RunCommand},
    cursor_history::CursorPosition,
    diagnostics::{DiagnosticDecorations, DiagnosticStyles},
    extension_logs::ExtensionLogs,
    filesystems::{Filesystems, LOG_SCHEME, ProviderPath, RemoteDocument},
    folder_sizes::{FolderSizeEvent, FolderSizes},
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
    text_file::{self, ContentHash, DiskRevision, ExternalChange, TextUpdate},
    theme::Palette,
    viewer_presentation::{Presentation as ViewerPresentation, ViewerMenu},
    vscode,
    vscode_theme::{ImportedTheme, ThemeSource},
    workspace::{self, SavedPane, SavedTab, WindowPlacement, WindowSession, Workspace},
};
use anyhow::Context as _;
use dotdir_archive_api::{ArchiveFormat, OptionKind, OptionValue, Password};
use dotdir_core::{
    copy::{self, CancelToken, ConflictPolicy, ConflictResolution, CopyOptions},
    watch::FsWatcher,
};
use dotdir_extension_host::{ExtensionHost, ExtensionReply, LoadedExtension, PanelNode};
use gpui_kit::{
    component::input::{
        EditorState, GoToDefinition, InputEvent, InputState, RopeExt, ShowCompletions,
        TextareaState,
    },
    *,
};
use serde_json::json;
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, atomic::Ordering, mpsc},
    time::{Duration, Instant},
};

#[path = "appearance.rs"]
mod appearance;
#[path = "command_line.rs"]
mod command_line;
#[path = "file_launch.rs"]
mod file_launch;
use file_launch::LaunchTarget;
#[path = "code_lenses.rs"]
mod code_lenses;
#[path = "comments.rs"]
pub(crate) mod comments;
#[path = "custom_editors.rs"]
pub(crate) mod custom_editors;
#[path = "desktop_update_ui.rs"]
mod desktop_update_ui;
#[path = "editor_assistance.rs"]
mod editor_assistance;
#[path = "extension_decorations.rs"]
mod extension_decorations;
#[path = "extension_documents.rs"]
pub(crate) mod extension_documents;
#[path = "extension_terminals.rs"]
mod extension_terminals;
#[path = "file_rules.rs"]
pub(crate) mod file_rules;
#[path = "floating.rs"]
mod floating;
#[path = "git_diff.rs"]
pub(crate) mod git_diff;
#[path = "inlay_hints.rs"]
mod inlay_hints;
#[path = "language_editing.rs"]
mod language_editing;
#[path = "language_interactions.rs"]
mod language_interactions;
#[path = "named_folders.rs"]
mod named_folders;
#[path = "native_git.rs"]
pub(crate) mod native_git;
#[path = "navigation.rs"]
mod navigation;
#[path = "node_ui.rs"]
pub(crate) mod node_ui;
#[path = "path_completion.rs"]
mod path_completion;
#[path = "prompt_ui.rs"]
pub(crate) mod prompt_ui;
#[path = "references.rs"]
pub(crate) mod references;
#[path = "resource_menus.rs"]
pub(crate) mod resource_menus;
#[path = "reviews.rs"]
pub(crate) mod reviews;
#[path = "save_participants.rs"]
mod save_participants;
#[path = "semantic_highlights.rs"]
pub(crate) mod semantic_highlights;
#[path = "settings_page.rs"]
pub(crate) mod settings_page;
#[path = "shell_prompt.rs"]
mod shell_prompt;
#[path = "source_control.rs"]
pub(crate) mod source_control;
#[path = "symbol_commands.rs"]
mod symbol_commands;
#[path = "timeline.rs"]
pub(crate) mod timeline;
#[path = "toolbar.rs"]
pub(crate) mod toolbar;
#[path = "transfers.rs"]
pub(crate) mod transfers;
#[path = "update_ui.rs"]
mod update_ui;
#[path = "vcs_gutter.rs"]
mod vcs_gutter;
#[path = "vim.rs"]
mod vim;
#[path = "webview_tabs.rs"]
pub(crate) mod webview_tabs;
#[path = "workspace_trust.rs"]
mod workspace_trust;

const VSCODE_RUNNING: &str = "Running VS Code extension…";
const OPERATION_CANCELLED: &str = "Operation cancelled. Completed changes are retained.";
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

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileTab {
    Permanent,
    Preview { after: Option<u64> },
    ByteMatch(u64),
    EncodedPreview(u64, &'static str),
    OppositeEdit { source: u64 },
    Existing(u64),
}

enum PositionSource {
    Definition,
    Result(Option<&'static str>),
}

impl FileTab {
    fn existing(self) -> Option<u64> {
        match self {
            Self::Existing(id) | Self::EncodedPreview(id, _) => Some(id),
            _ => None,
        }
    }
}

struct PendingExtension {
    origin: Option<(u64, Location)>,
    extension: String,
    command: String,
    title: String,
    target: Option<u64>,
    notify: bool,
    opening: bool,
    files: crate::virtual_panel::FileRefs,
    rx: std::sync::mpsc::Receiver<anyhow::Result<ExtensionReply>>,
}
pub(crate) enum Message {
    ExtensionActivation(u64, crate::activation::Event),
    Market(open_vsx::Event),
    IconTheme(u64, anyhow::Result<Box<IconTheme>>),
    ColorTheme(u64, anyhow::Result<Box<ImportedTheme>>),
    Lsp(lsp::Notice),
    ProjectSettings(Vec<crate::project_settings::Change>),
    IconThemeChanged(Arc<IconTheme>, Arc<IconTheme>),
    MountedRoots(Vec<crate::mounts::Drive>),
    Directory(
        u64,
        u64,
        bool,
        Option<PathBuf>,
        Option<PathBuf>,
        Option<PathBuf>,
        anyhow::Result<Vec<Entry>>,
    ),
    FolderSize(FolderSizeEvent),
    Watch(u64),
    Reloaded {
        id: u64,
        previous: ContentHash,
        revision: DiskRevision,
        result: anyhow::Result<Option<TextUpdate>>,
    },
    ArchivePassword(PasswordRequest),
    Opened {
        request: u64,
        pane: usize,
        path: Location,
        readonly: bool,
        target: FileTab,
        byte_mode: ByteViewMode,
        hint: Option<crate::detection::Hint>,
        result: anyhow::Result<OpenedFile>,
    },
    Saved {
        id: u64,
        target: Location,
        version: u64,
        hash: ContentHash,
        result: anyhow::Result<Option<RemoteDocument>>,
    },
    HexSaved(anyhow::Result<()>),

    Extension(u64, anyhow::Result<LoadedExtension>),
    VsCode(vscode::Event),
    ExtensionReply {
        origin: Option<(u64, Location)>,
        notify: bool,
        opening: bool,
        files: crate::virtual_panel::FileRefs,
        target: Option<u64>,
        extension: String,
        command: String,
        title: String,
        result: anyhow::Result<ExtensionReply>,
    },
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
    let subject = if count == 1 {
        "1 terminal has".to_owned()
    } else {
        format!("{count} terminals have")
    };
    message.push_str(&format!("{subject} running or pending work. Closing may interrupt it. Commands will not resume after restart. Continue?"));
}

impl DotDir {
    pub fn accept_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.error_messages.is_empty() {
            self.dismiss(window, cx);
            return;
        }
        if let Some(Modal::ExtensionPrompt(form)) = &mut self.modal {
            form.accept(cx);
            return;
        }
        if matches!(self.modal, Some(Modal::RemoteConnections { .. })) {
            self.save_remote_connection(window, cx);
            return;
        }
        if matches!(self.modal, Some(Modal::ArchivePassword { .. })) {
            if let Some(Modal::ArchivePassword { request, input }) = self.modal.take() {
                let password = read_password(input.read(cx));
                input.update(cx, |input, cx| input.set_value("", window, cx));
                let _ = request.reply.send(password);
                self.focus_pane(self.active, window, cx);
                cx.notify();
            }
            return;
        }
        let value = self.dialog_input.read(cx).value().to_string();
        if matches!(self.modal, Some(Modal::CreateArchive(_))) {
            self.accept_create_archive(&value, window, cx);
            return;
        }
        if matches!(self.modal, Some(Modal::NodeRuntime)) {
            self.list_node_versions(cx);
            return;
        }
        if let Some(Modal::QuickPick { request, action }) = &self.modal {
            if let Some(&index) = action.matches(request, &value).get(self.palette_cursor) {
                self.accept_quick_pick(index, window, cx);
            }
            return;
        }
        if matches!(self.modal, Some(Modal::Toolbar(_))) {
            self.apply_toolbar(window, cx);
            return;
        }
        if matches!(self.modal, Some(Modal::Palette)) {
            let commands = self.filtered_commands(window, cx);
            if let Some((id, _, _)) = commands.get(self.palette_cursor).cloned() {
                self.run_palette_command(&id, window, cx);
            }
            return;
        }
        if matches!(self.modal, Some(Modal::FileGroup(_))) {
            self.apply_group(window, cx);
            return;
        }
        if matches!(self.modal, Some(Modal::Search)) {
            self.begin_search(window, cx);
            return;
        }
        if matches!(self.modal, Some(Modal::ExternalChange { .. })) {
            self.resolve_external_change(self.palette_cursor, window, cx);
            return;
        }
        if matches!(self.modal, Some(Modal::Conflict { .. })) {
            let choice = match self.palette_cursor {
                0 => ConflictResolution::Overwrite,
                1 => ConflictResolution::Skip,
                2 => ConflictResolution::OverwriteAll,
                3 => ConflictResolution::SkipAll,
                _ => ConflictResolution::Cancel,
            };
            if let Some(Modal::Conflict { reply, .. }) = self.modal.take() {
                let _ = reply.send(choice);
            }
            self.focus_pane(self.active, window, cx);
            return;
        }
        #[cfg(windows)]
        if matches!(self.modal, Some(Modal::DeleteLocked { confirm: None, .. })) {
            if let Some(Modal::DeleteLocked { reply, .. }) = self.modal.take() {
                let _ = reply.send(crate::delete_lock::Resolution::Retry);
            }
            self.focus_pane(self.active, window, cx);
            return;
        }
        if !matches!(self.modal, Some(Modal::Prompt { .. })) {
            return;
        }
        let Some(Modal::Prompt {
            kind,
            title,
            description,
        }) = self.modal.take()
        else {
            return;
        };
        let result = (|| -> anyhow::Result<()> {
            match kind.clone() {
                PromptKind::RenameSymbol {
                    id,
                    session,
                    revision,
                    offset,
                } => {
                    anyhow::ensure!(!value.trim().is_empty(), "Enter a symbol name");
                    let doc = self.documents.get(&id).context("Editor closed")?;
                    let buffer = doc
                        .services
                        .session(session)
                        .context("Language server disconnected")?;
                    buffer.change(doc.input.read(cx).text().clone());
                    anyhow::ensure!(
                        buffer.session() == session && buffer.revision() == revision,
                        "Document changed. Start Rename Symbol again."
                    );
                    self.request_symbol(
                        id,
                        offset,
                        "dotdir/renameSymbol",
                        Some(&value),
                        Some(session),
                        window,
                        cx,
                    );
                }
                PromptKind::SaveAs(id) => {
                    anyhow::ensure!(!value.trim().is_empty(), "Enter a destination filename");
                    let document = self.documents.get(&id).context("The editor was closed")?;
                    let base = document
                        .path
                        .host_path()
                        .and_then(Path::parent)
                        .map(Path::to_owned)
                        .unwrap_or_else(|| self.cwd(self.active));
                    let path = base.join(value.trim());
                    let path = if path.exists() {
                        path.canonicalize()?
                    } else {
                        path.parent()
                            .context("Missing destination folder")?
                            .canonicalize()?
                            .join(path.file_name().context("Enter a filename")?)
                    };
                    let target = Location::Local(path);
                    anyhow::ensure!(
                        !self
                            .documents
                            .values()
                            .any(|d| d.id != id && d.path == target),
                        "The destination is already open in this window"
                    );
                    self.write_document(id, target, None, window, cx);
                }
                PromptKind::SaveCollection => self.name_collection(value.trim(), cx)?,
                PromptKind::ForgetCollection(id, name) => {
                    anyhow::ensure!(value.trim() == name, "Enter the collection name to confirm");
                    self.workspace.panel_db(|db| db.delete_collection(id))?;
                    self.sync_collection(id, None, cx);
                }
                PromptKind::IconTheme => {
                    self.choose_icon_theme(self.resolve_path(value.trim()), window, cx)?;
                }
                PromptKind::ColorTheme => {
                    anyhow::ensure!(
                        !value.trim().is_empty(),
                        "Enter a theme file or extension folder"
                    );
                    self.choose_color_theme(self.resolve_path(value.trim()), window, cx)?;
                }
                PromptKind::ArchiveCache => {
                    let minutes = value
                        .trim()
                        .parse::<u64>()
                        .map_err(|_| anyhow::anyhow!("Enter a whole number of minutes, or 0"))?;
                    self.update_shared_settings(
                        |settings| settings.archive_password_cache_minutes = minutes,
                        cx,
                    )?;
                }
                PromptKind::SaveAlias(path) => self.save_alias(value.trim(), path, cx)?,
                PromptKind::Location => {
                    let location = self.resolve_directory(&value, true)?;
                    self.navigate(self.active, location, window, cx);
                }
                PromptKind::Mkdir(directory) | PromptKind::NewFile(directory) => {
                    let name = value.trim();
                    anyhow::ensure!(!name.is_empty(), "Enter a file or folder path");
                    let folder = matches!(kind, PromptKind::Mkdir(_));
                    let names = if folder && self.mkdir_multiple {
                        parse_copy_destinations(name)?
                    } else {
                        vec![name.to_owned()]
                    };
                    let mut targets = Vec::new();
                    for name in &names {
                        let expanded = crate::path_input::expand_variables(name);
                        let name = expanded.as_ref();
                        anyhow::ensure!(!name.is_empty(), "Enter a file or folder path");
                        let target = if let Some(target) = self.alias_target(name, false)? {
                            target
                        } else {
                            match &directory {
                                Location::Archive { archive, member } => archive
                                    .location(member.join(crate::archive_ops::entry_path(name)?)),
                                Location::Provider(base) => {
                                    let mut path = base.clone();
                                    for part in std::path::Path::new(name).components() {
                                        let std::path::Component::Normal(part) = part else {
                                            anyhow::bail!(
                                                "Enter a relative path inside this folder"
                                            )
                                        };
                                        path = path.checked_child(
                                            part.to_str().context("Invalid path component")?,
                                        )?;
                                    }
                                    Location::Provider(path)
                                }
                                Location::Local(_) => self.resolve_path(name).into(),
                            }
                        };
                        if !targets.contains(&target) {
                            targets.push(target);
                        }
                    }
                    let id = self.id();
                    self.operation.start(|| {
                        Operation::create_entry(
                            id,
                            directory,
                            targets,
                            folder,
                            self.filesystems.clone(),
                        )
                    })?;
                }
                PromptKind::Rename(source) => {
                    if !valid_name(&value) {
                        anyhow::bail!("Enter one valid file name");
                    }
                    let id = self.id();
                    self.operation
                        .start(|| Operation::rename(id, source, value.clone()))?;
                }
                PromptKind::Transfer { kind, sources, .. } => {
                    anyhow::ensure!(
                        self.operation.active().is_none(),
                        "Wait for the current operation to finish"
                    );
                    if value.trim().is_empty() {
                        anyhow::bail!("Enter a destination path");
                    }
                    let local_copy = matches!(kind, OperationKind::Copy)
                        && sources.iter().all(|source| source.local().is_some());
                    let input = self
                        .path_input
                        .as_ref()
                        .context("Missing destination input")?;
                    if input.mode == PathMode::File
                        && sources.first().is_some_and(|s| s.label() == value)
                    {
                        self.path_input = None;
                        return Ok(());
                    }
                    let key = input.history_key;
                    let values = if self.copy_multiple {
                        parse_copy_destinations(&value)?
                    } else if input.mode == PathMode::File {
                        vec![value.clone()]
                    } else {
                        vec![value.trim().to_owned()]
                    };
                    let values: Vec<_> = values
                        .iter()
                        .map(|v| crate::path_input::expand_variables(v))
                        .collect();
                    anyhow::ensure!(
                        values.iter().all(|v| !v.is_empty()),
                        "Enter a destination path"
                    );
                    let filename = sources.len() == 1
                        && !self.copy_multiple
                        && !values[0].ends_with(std::path::is_separator);
                    let destinations = values
                        .iter()
                        .map(|v| match self.alias_target(v, false)? {
                            Some(path) => Ok(path),
                            None => input.resolve(v),
                        })
                        .collect::<anyhow::Result<Vec<_>>>()?;
                    let virtual_destination = destinations
                        .first()
                        .filter(|path| path.local().is_none())
                        .cloned();
                    anyhow::ensure!(
                        !self.copy_multiple || destinations.iter().all(|d| d.local().is_some()),
                        "Multiple destinations require local folders"
                    );
                    if let Some(Location::Provider(path)) = &virtual_destination {
                        anyhow::ensure!(sources.iter().all(|source| source.local().is_some() || matches!(source, Location::Provider(path) if self.filesystems.can_change_remote(path))), "Choose local files or entries inside a remote connection");
                        anyhow::ensure!(
                            self.filesystems.can_upload_to(path),
                            "Choose a remote connection or folder"
                        );
                    }
                    let mut options = if matches!(kind, OperationKind::Move) {
                        self.move_options.clone()
                    } else {
                        self.copy_options.clone()
                    };
                    if local_copy && virtual_destination.is_none() {
                        if self.copy_use_filter {
                            let pattern = self.copy_filter.read(cx).value();
                            anyhow::ensure!(
                                !pattern.trim().is_empty(),
                                "Enter a file filter pattern"
                            );
                            copy::validate_copy_filter(pattern.trim())?;
                            options.filter = Some(pattern.trim().to_owned());
                        }
                    }
                    let target_folder = !filename
                        || destinations.first().is_some_and(|target| {
                            input.listing.as_ref().is_some_and(|(_, _, entries)| {
                                let path = target.input_path();
                                entries
                                    .iter()
                                    .any(|entry| entry.folder && entry.value == path)
                            }) || (0..2).filter_map(|pane| self.directory(pane)).any(|dir| {
                                dir.path.input_path() == target.input_path()
                                    || dir.entries.iter().any(|entry| {
                                        entry.directory
                                            && (entry.path == *target
                                                || sources.first() == Some(&entry.path))
                                    })
                            })
                        });
                    let id = self.id();
                    if self.copy_multiple {
                        anyhow::ensure!(local_copy, "Multiple destinations require a local copy");
                        let local_destinations = destinations
                            .iter()
                            .map(|d| d.local().unwrap().to_owned())
                            .collect();
                        let sources = sources
                            .into_iter()
                            .map(|s| s.local().unwrap().to_owned())
                            .collect();
                        self.operation
                            .start(|| Operation::copy(id, sources, local_destinations, options))?;
                    } else {
                        let destination = destinations[0].clone();
                        if !self.transfer_supports_policy(
                            kind,
                            &sources,
                            Some(&destination),
                            options.conflict_policy,
                        ) {
                            options.conflict_policy = ConflictPolicy::Ask;
                        }
                        self.operation.start(|| {
                            Operation::transfer(
                                id,
                                kind,
                                sources,
                                destination,
                                options,
                                self.filesystems.clone(),
                                filename,
                            )
                        })?;
                    }
                    self.workspace.update_path_history(|history| {
                        for path in &destinations {
                            history.record(key, path, target_folder);
                        }
                    });
                    self.path_input = None;
                }
                PromptKind::DeleteArchive(sources) => {
                    anyhow::ensure!(
                        self.operation.active().is_none(),
                        "Wait for the current operation to finish"
                    );
                    let id = self.id();
                    self.operation.start(|| {
                        Operation::delete_entries(id, sources, self.filesystems.clone())
                    })?;
                }
                PromptKind::DeleteRemote(sources) => {
                    anyhow::ensure!(
                        self.operation.active().is_none(),
                        "Wait for the current operation to finish"
                    );
                    let id = self.id();
                    self.operation.start(|| {
                        Operation::delete_remote(id, sources, self.filesystems.clone())
                    })?;
                }
                PromptKind::CloseTerminal(id) => {
                    if let Some(i) = self.terminals.iter().position(|t| t.id == id) {
                        self.remove_terminal(i, window, cx)
                    }
                }
                PromptKind::Terminate { identity, force } => {
                    self.terminate_process(identity, force)?;
                    self.processes.last = None;
                }
                PromptKind::RemoveLocal { paths, permanent } => {
                    let id = self.id();
                    self.operation.start(|| {
                        Operation::start(
                            id,
                            if permanent {
                                OperationKind::DeletePermanently
                            } else {
                                OperationKind::Trash
                            },
                            paths,
                            PathBuf::new(),
                            CopyOptions::default(),
                        )
                    })?;
                }
                PromptKind::CloseTab { pane, id } => self.close_tab(pane, id, window, cx),
                PromptKind::CloseOtherTabs { pane, keep, ids } => {
                    self.close_tabs(pane, &ids, Some(keep), window, cx);
                }
                PromptKind::OpenExternal {
                    path,
                    target,
                    can_skip,
                } => {
                    if can_skip && self.skip_run_confirmation {
                        self.update_shared_settings(
                            |settings| settings.confirm_run_programs = false,
                            cx,
                        )?;
                    }
                    self.launch_target(path, target, window, cx)?;
                }
                PromptKind::QuitApplication { install } => {
                    self.quit_with_update(true, install, window, cx)
                }
                PromptKind::Quit => {
                    if let Some(op) = self.operation.active() {
                        op.token.cancel();
                        self.quit_pending = true;
                        self.status = "Cancelling the operation before closing…".into();
                    } else {
                        self.finish_close_window(window, cx);
                    }
                }
            }
            Ok(())
        })();
        if let Err(e) = result {
            self.modal = Some(Modal::Prompt {
                kind,
                title,
                description,
            });
            self.report_error("Error", &e, cx);
            self.focus_modal(window, cx);
        } else if !self.shutting_down && self.modal.is_none() {
            self.path_input = None;
            if !matches!(
                kind,
                PromptKind::OpenExternal {
                    target: LaunchTarget::Shell { .. },
                    ..
                }
            ) {
                self.focus_pane(self.active, window, cx);
            }
        }
        cx.notify();
    }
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

    pub fn filtered_commands(
        &self,
        window: &Window,
        cx: &App,
    ) -> Vec<(String, String, &'static str)> {
        let query = self.dialog_input.read(cx).value().to_lowercase();
        let state = self.command_state(cx);
        let values = self.vscode_context(window, cx);
        COMMANDS
            .iter()
            .filter(|command| command.available(&state))
            .filter(|c| {
                !matches!(
                    c.id,
                    "up" | "down"
                        | "left-panel-menu"
                        | "right-panel-menu"
                        | "left"
                        | "right"
                        | "first"
                        | "last"
                        | "mark-down"
                        | "mark-up"
                        | "mark-left"
                        | "mark-right"
                        | "mark-first"
                        | "mark-last"
                        | "mark-page-up"
                        | "mark-page-down"
                        | "escape"
                )
            })
            .map(|c| (c.id.to_string(), c.title(&state).to_string(), "", None))
            .chain(
                self.script_commands()
                    .filter(|(_, cmd)| cmd.in_palette(&values))
                    .map(|(_, cmd)| {
                        (
                            cmd.id.clone(),
                            cmd.title.clone(),
                            "Extension",
                            cmd.original_title.as_deref(),
                        )
                    }),
            )
            .chain(self.extensions.iter().flat_map(|e| {
                e.contributions
                    .iter()
                    .filter(move |c| {
                        c.viewer.is_none() && !self.declared_script_command(&e.manifest.id, &c.id)
                    })
                    .map(|c| (c.id.clone(), c.title.clone(), "Extension", None))
            }))
            .chain(
                self.vscode_commands()
                    .filter(|(_, cmd)| cmd.in_palette(&values))
                    .map(|(_, command)| {
                        (
                            command.id.clone(),
                            command.title.clone(),
                            "VS Code",
                            command.original_title.as_deref(),
                        )
                    }),
            )
            .filter(|(id, title, _, original)| {
                let id = id.to_lowercase();
                let title = title.to_lowercase();
                let original = original.map(str::to_lowercase);
                query.split_whitespace().all(|q| {
                    title.contains(q)
                        || id.contains(q)
                        || original.as_ref().is_some_and(|title| title.contains(q))
                })
            })
            .map(|(id, title, source, _)| (id, title, source))
            .collect()
    }
    pub fn command_state(&self, cx: &App) -> CommandState {
        let tab = self.panes[self.active]
            .tabs
            .get(self.panes[self.active].active)
            .map(|tab| &tab.content);
        let directory = self.directory(self.active).filter(|_| self.panels_visible);
        let entry = directory.and_then(Directory::focused);
        let document = self
            .active_document()
            .and_then(|id| self.documents.get(&id));
        let supports = |test: fn(&lsp::EditorProviders) -> bool| {
            document.is_some_and(|d| {
                d.services
                    .buffers
                    .iter()
                    .any(|b| test(&b.providers.borrow()))
            })
        };
        let editable = document.filter(|d| !d.readonly && !d.saving);
        let location = self.pane_location(self.active);
        CommandState {
            processes: self.process_list(self.active).is_some(),
            process_entry: self.current_process().is_some(),
            can_stop: self.current_process().is_some_and(|p| p.id.can_stop()),
            collect_results: matches!(tab,Some(TabContent::References(page)) if page.has_results()),
            temp: self.temp(self.active).is_some(),
            file_listing: self.file_listing(self.active).is_some(),
            temp_entry: self
                .file_listing(self.active)
                .and_then(|l| l.focused_original())
                .is_some(),
            temp_destination: self.temp(1 - self.active).is_some(),
            real_destination: self.directory(1 - self.active).is_some(),
            temp_editable: self.file_listing(self.active).is_some_and(|l| {
                let Some(p) = l.focused_original() else {
                    return false;
                };
                !l.rows[l.cursor].folder
                    && (p.local().is_some() || p.editable() || self.can_edit_remote_document(p))
            }),
            panels_visible: self.panels_visible,
            directory: directory.is_some(),
            archive: matches!(location, Location::Archive { .. }),
            archive_editable: entry.is_some_and(|entry| {
                entry.path.archive_member().is_some() && entry.path.editable() && !entry.symlink
            }),
            archive_writable: matches!(location, Location::Archive { .. }) && location.editable(),
            opposite_archive_writable: self.opposite_archive_destination().is_some(),
            archive_creation: ARCHIVE_FORMATS.creators().next().is_some(),
            provider: matches!(location, Location::Provider(_)),
            remote_download: matches!(&location, Location::Provider(path)
                if self.filesystems.can_upload_to(path)),
            remote_editable: entry.is_some_and(|entry| self.can_edit_remote_document(&entry.path)),
            remote_create_file: matches!(&location, Location::Provider(path)
                if self.filesystems.can_create_remote_file(path)),
            entry: entry.is_some(),
            previous_column: self.settings.presentation(self.active) == Presentation::Columns
                && self
                    .browser(self.active)
                    .is_some_and(|browser| browser.active > 0),
            real_entry: entry.is_some_and(|entry| !entry.parent),
            shell_file: self.selected_shell_file().is_some(),
            folder_entry: self.focused_folder(self.active).is_some(),
            file: entry.is_some_and(|entry| !entry.directory && !entry.parent),
            byte_viewer: self.panels_visible
                && self
                    .active_hex()
                    .is_some_and(|(_, view)| view.read(cx).readonly),
            items: directory.is_some_and(|d| d.entries.iter().any(|e| !e.parent)),
            selection: directory
                .is_some_and(|d| !d.marked.is_empty() || d.focused().is_some_and(|e| !e.parent)),
            file_tab: self.active_file_path().is_some(),
            parent: directory.is_some_and(|d| d.path.parent().is_some()),
            can_save: self.panels_visible
                && (matches!(self.panes[self.active].tabs.get(self.panes[self.active].active).map(|t| &t.content),Some(TabContent::Custom(v)) if v.editable)
                    || document.is_some_and(|d| !d.readonly && !d.saving)
                    || self.active_hex().is_some_and(|(_, view)| {
                        let view = view.read(cx);
                        !view.readonly && !view.buffer.read(cx).saving
                    })),
            navigate_back: self.can_navigate(true),
            navigate_forward: self.can_navigate(false),
            line_wrap: document.and_then(|doc| doc.line_wrap),
            show_keystrokes: self.keystrokes.enabled,
            inlay_hints: supports(|p| p.inlay_hints),
            signature_help: supports(|p| p.signature_help) && editable.is_some(),
            document_symbols: supports(|p| p.document_symbols),
            workspace_symbols: supports(|p| p.workspace_symbols),
            document_colors: supports(|p| p.document_colors),
            call_hierarchy: supports(|p| p.call_hierarchy),
            type_hierarchy: supports(|p| p.type_hierarchy),
            references: supports(|p| p.references),
            implementation: supports(|p| p.implementation),
            declaration: supports(|p| p.declaration),
            type_definition: supports(|p| p.type_definition),
            rename_symbol: supports(|p| p.rename) && document.is_some_and(|d| !d.readonly),
            native_typescript: document.is_some_and(|d| {
                d.services
                    .buffers
                    .iter()
                    .any(|b| b.extension_id() == crate::typescript::ID)
            }),
            organize_imports: editable.is_some_and(|d| {
                d.services
                    .buffers
                    .iter()
                    .any(|b| b.supports_source("source.organizeImports"))
            }),
            sort_imports: editable.is_some_and(|d| {
                d.services
                    .buffers
                    .iter()
                    .any(|b| b.supports_source("source.sortImports"))
            }),
            remove_unused_imports: editable.is_some_and(|d| {
                d.services
                    .buffers
                    .iter()
                    .any(|b| b.supports_source("source.removeUnusedImports"))
            }),
            format_document: editable.is_some_and(|d| self.formatter(d, false).is_some()),
            format_selection: editable.is_some_and(|d| {
                !d.input.read(cx).selected_range().is_empty() && self.formatter(d, true).is_some()
            }),
            language_server: document.is_some_and(|d| d.services.primary().is_some()),
            has_tab: self.panels_visible && tab.is_some(),
            multiple_tabs: self.panels_visible && self.panes[self.active].tabs.len() > 1,
            preview: self.preview_target().is_some(),
            operation_idle: self.operation.active().is_none() && self.saving_file.is_none(),
            media: match tab {
                Some(TabContent::Media { view, .. }) if self.panels_visible => {
                    Some(view.read(cx).command_state())
                }
                _ => None,
            },
        }
    }
    pub fn command_available(&self, id: &str, window: &Window, cx: &App) -> bool {
        if let Some(command) = COMMANDS.iter().find(|command| command.id == id) {
            return command.available(&self.command_state(cx));
        }
        if id.starts_with("quickjs:") {
            let values = self.vscode_context(window, cx);
            return self
                .script_commands()
                .any(|(_, cmd)| cmd.id == id && cmd.enabled.test(&values));
        }
        if id.starts_with("vscode:") {
            let values = self.vscode_context(window, cx);
            return self
                .vscode_commands()
                .any(|(_, cmd)| cmd.id == id && cmd.enabled.test(&values));
        }
        // API v1 extension commands are global; viewer registrations aren't
        // executable commands. They still obey the shared modal execution gate.
        self.extensions.iter().any(|extension| {
            extension.contributions.iter().any(|command| {
                command.id == id
                    && command.viewer.is_none()
                    && !self.declared_script_command(&extension.manifest.id, id)
            })
        })
    }
    pub fn search_root(&self) -> PathBuf {
        self.active_document()
            .and_then(|id| self.documents.get(&id))
            .and_then(|doc| doc.services.primary())
            .map(|buffer| buffer.workspace_root().to_owned())
            .unwrap_or_else(|| self.cwd(self.active))
    }
    pub fn load_extensions(&mut self, cx: &mut Context<Self>) {
        self.line_state.invalidate();
        self.declared_aliases.clear();
        let mut filesystems = self
            .filesystems
            .rebuild_providers(self.extension_logs.clone());
        filesystems.configure_remote(
            &self.settings.remote_connections,
            &self.settings_path,
            crate::native_package::remote_services(
                &self.extensions_directory(),
                &self.settings.vscode.enabled,
            ),
        );
        let directory = self.settings_path.with_file_name("extensions");
        self.processes
            .configure(crate::native_package::process_service(
                &directory,
                &self.settings.vscode.enabled,
            ));
        crate::git_client::configure(&directory, &self.settings.vscode.enabled);
        for pane in &mut self.panes {
            for tab in &mut pane.tabs {
                if let TabContent::SourceControl(page) = &mut tab.content {
                    page.features = crate::git_client::features(&page.root);
                }
            }
        }
        self.native_git.invalidate();
        self.load_vscode_extensions(&directory, cx);
        self.keymaps = crate::keymaps::Keymaps::bundled();
        self.language_servers.workspace_markers = crate::lsp::WorkspaceMarkers::bundled();
        self.extension_generation += 1;
        let generation = self.extension_generation;
        self.extensions.clear();
        self.pending_extensions.clear();
        self.extension_host = None;
        // Legacy extension.yaml packages lack a VSIX publisher identity. Built-in
        // providers and bundled workspace markers are initialized separately.
        if crate::policy::current().restricts_packages() {
            self.filesystems = filesystems;
            self.reset_vscode_host();
            return;
        }
        for declaration in self.config_catalog.declarations.clone() {
            if let Err(error) = self.register_declarations(declaration) {
                self.report_extension_error(error.to_string());
            }
        }
        let mut paths = std::fs::read_dir(directory)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect::<Vec<_>>();
        paths.sort_unstable();
        let mut scripts = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for path in paths {
            let manifest_path = path.join("extension.yaml");
            if !manifest_path.is_file() || !seen.insert(path.canonicalize().unwrap_or(path.clone()))
            {
                continue;
            }
            if let Some(manifest) = std::fs::read(manifest_path)
                .ok()
                .and_then(|bytes| dotdir_extension_api::manifest_bytes(&bytes).ok())
            {
                if let Some(id) = manifest["id"].as_str()
                    && let Err(error) = crate::bundled::check_external(id)
                {
                    self.report_extension_error(error.to_string());
                    continue;
                }
                if let Some(id) = manifest["id"].as_str()
                    && self
                        .config_catalog
                        .packaged_script_ids
                        .contains(&id.to_ascii_lowercase())
                {
                    continue;
                }
                let result = match manifest["runtime"].as_str() {
                    Some("declarative") => Some(self.register_declarations(manifest)),
                    Some("node") => Some(
                        serde_json::from_value(manifest)
                            .map_err(Into::into)
                            .and_then(|package| {
                                filesystems.register(
                                    package,
                                    &path,
                                    self.settings.vscode.node.clone(),
                                    self.extension_logs.clone(),
                                )
                            }),
                    ),
                    _ => None,
                };
                if let Some(result) = result {
                    if let Err(error) = result {
                        self.report_extension_error(format!("{}: {error:#}", path.display()));
                    }
                    continue;
                }
            }
            scripts.push((path, None));
        }
        scripts.extend(
            self.config_catalog
                .portable_scripts
                .iter()
                .map(|(id, path)| (path.clone(), Some(id.clone()))),
        );
        for (path, expected) in scripts {
            let rx = self
                .extension_host
                .get_or_insert_with(|| {
                    ExtensionHost::with_storage(
                        crate::profile::cache().join("quickjs"),
                        Some(Arc::new(crate::extension_storage::native)),
                    )
                })
                .load_for(path, expected);
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                if let Ok(result) = rx.recv() {
                    let _ = tx.send(Message::Extension(generation, result));
                }
            });
        }
        self.filesystems = filesystems;
        self.bind_extension_shortcuts(cx);
        self.reset_vscode_host();
    }

    fn register_declarations(&mut self, manifest: serde_json::Value) -> anyhow::Result<()> {
        let manifest = crate::bundled::service_data(manifest)?;
        if !manifest["locationAliases"].is_null() {
            let hooks: dotdir_extension_host::CommandLineContributions =
                serde_json::from_value(manifest.clone())?;
            hooks.validate()?;
            self.declared_aliases.extend(hooks.location_aliases);
        }
        if !manifest["keymaps"].is_null() {
            self.keymaps.register(manifest.clone())?;
        }
        if !manifest["workspaceRootMarkers"].is_null() {
            self.language_servers.workspace_markers.register(manifest)?;
        }
        Ok(())
    }

    fn bind_extension_shortcuts(&self, cx: &mut App) {
        let profile = self.keymaps.bindings(self.settings.keymap.as_deref(), cx);
        let commands = self
            .vscode_extensions
            .iter()
            .map(|e| e.commands.as_slice())
            .chain(
                self.config_catalog
                    .script_actions
                    .values()
                    .map(|a| a.commands.as_slice()),
            );
        crate::commands::bind_extensions(commands, profile, cx);
    }

    fn report_extension_error(&mut self, error: String) {
        self.extension_logs
            .source("dotdir", "DotDir extensions")
            .error(&error);
        self.extension_errors.push(error);
    }

    pub(crate) fn load_vscode_extensions(&mut self, directory: &Path, cx: &mut Context<Self>) {
        if let Err(error) =
            crate::archive_registry::refresh(directory, &self.settings.vscode.enabled)
        {
            self.report_extension_error(format!("Cannot load archive providers: {error:#}"));
        }
        if let Err(error) = crate::syntax::register(directory, &self.settings.vscode.enabled) {
            self.report_extension_error(format!("Cannot load syntax parsers: {error:#}"));
        }
        self.grammars = crate::textmate::Grammars::discover(directory, |error| {
            self.report_extension_error(error);
        });
        (self.vscode_extensions, self.config_catalog) =
            vscode::discover_with_catalog(directory, &self.settings.vscode);
        for id in self.documents.keys().copied().collect::<Vec<_>>() {
            self.refresh_detected_language(id, cx);
        }
        self.refresh_grammar_highlighters(cx);
        for error in self
            .language_servers
            .load_projections(&self.config_catalog, &self.settings.vscode)
        {
            self.report_extension_error(error);
        }
        self.retiring_registry();
        if !self.vscode_extensions.is_empty() || crate::node_runtime::has_downloads() {
            self.scan_runtimes(cx);
        }
        for extension in &self.vscode_extensions {
            self.extension_logs.register(&extension.id);
        }
    }

    fn refresh_grammar_highlighters(&self, cx: &mut App) {
        for id in self.documents.keys() {
            self.configure_document(*id, cx);
        }
    }
    fn configure_document(&self, id: u64, cx: &mut App) {
        let doc = &self.documents[&id];
        for editor in std::iter::once(&doc.input).chain(doc.inactive_editor()) {
            editor.update(cx, |state, cx| {
                self.grammars.configure_as(
                    doc.path.name_path(),
                    doc.requested_language(),
                    state,
                    cx,
                )
            });
        }
    }

    pub fn browse_extension_logs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_to_workspace(window, cx);
        self.navigate(
            self.active,
            Location::Provider(ProviderPath::root(LOG_SCHEME)),
            window,
            cx,
        );
    }

    fn script_commands(
        &self,
    ) -> impl Iterator<Item = (&str, &crate::extension_actions::ExtensionCommand)> {
        self.extensions.iter().flat_map(|guest| {
            let owner = guest.manifest.id.as_str();
            self.config_catalog
                .script_actions
                .get(owner)
                .into_iter()
                .flat_map(|a| a.commands.iter())
                .filter(move |cmd| {
                    guest
                        .contributions
                        .iter()
                        .any(|c| c.viewer.is_none() && c.id == cmd.command)
                })
                .map(move |cmd| (owner, cmd))
        })
    }

    fn declared_script_command(&self, owner: &str, command: &str) -> bool {
        self.config_catalog
            .script_actions
            .get(owner)
            .is_some_and(|a| a.commands.iter().any(|c| c.command == command))
    }

    fn run_script_action(
        &mut self,
        id: &str,
        args: Option<serde_json::Value>,
        values: &serde_json::Map<String, serde_json::Value>,
        cx: &mut Context<Self>,
    ) {
        let Some((owner, command, title)) = self
            .script_commands()
            .find(|(_, cmd)| cmd.id == id && cmd.enabled.test(values))
            .map(|(owner, cmd)| (owner.to_owned(), cmd.command.clone(), cmd.title.clone()))
        else {
            return;
        };
        let event = args
            .map(|args| json!({"type":"command","arguments":args}))
            .unwrap_or_default();
        self.invoke_extension(owner, command, title, event, cx);
    }

    fn vscode_commands(
        &self,
    ) -> impl Iterator<
        Item = (
            &vscode::Extension,
            &crate::extension_actions::ExtensionCommand,
        ),
    > {
        self.commands_for_document(self.vscode_document())
    }

    fn commands_for_document<'a>(
        &'a self,
        document: Option<&'a Document>,
    ) -> impl Iterator<
        Item = (
            &'a vscode::Extension,
            &'a crate::extension_actions::ExtensionCommand,
        ),
    > {
        let idle = self.vscode_host.pending.is_none() && self.vscode_language_command.is_none();
        self.vscode_extensions
            .iter()
            .filter(move |extension| {
                idle && self.settings.vscode.enabled(&extension.id)
                    && (extension.provides_language()
                        || extension.available(self.vscode_host.trusted))
            })
            .flat_map(move |extension| {
                let language_session =
                    document.and_then(|document| document.services.extension(&extension.id));
                extension
                    .commands
                    .iter()
                    .filter(move |command| {
                        !extension.provides_language()
                            || language_session
                                .is_some_and(|buffer| buffer.command_available(&command.command))
                    })
                    .map(move |command| (extension, command))
            })
    }

    fn vscode_context(
        &self,
        window: &Window,
        cx: &App,
    ) -> serde_json::Map<String, serde_json::Value> {
        let doc = self
            .active_document()
            .and_then(|id| self.documents.get(&id));
        self.document_context(doc, None, window, cx)
    }

    fn document_context(
        &self,
        doc: Option<&Document>,
        resource: Option<&Path>,
        window: &Window,
        cx: &App,
    ) -> serde_json::Map<String, serde_json::Value> {
        let mut values = self.vscode_host.context();
        if let Some(doc) = doc {
            for buffer in doc.services.buffers.iter().rev() {
                buffer.extend_context(&mut values);
            }
            values.insert(
                "supportedCodeAction".into(),
                json!(
                    doc.services
                        .buffers
                        .iter()
                        .map(|b| b.providers.borrow().supported_code_action.clone())
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
            );
        }
        let focused = if matches!(self.modal, Some(Modal::Palette)) {
            self.palette_editor_focus
        } else {
            self.panels_visible
                && !self.has_dialog()
                && doc.is_some_and(|d| d.input.read(cx).focus_handle(cx).is_focused(window))
        };
        for (key, value) in [
            ("isMac", cfg!(target_os = "macos")),
            ("isLinux", cfg!(target_os = "linux")),
            ("isWindows", cfg!(target_os = "windows")),
            ("isWeb", false),
            ("shellExecutionSupported", true),
            ("processExecutionSupported", true),
            ("editorTextFocus", focused),
            ("editorFocus", focused),
            ("textInputFocus", focused),
            (
                "editorHasSelection",
                doc.is_some_and(|d| !d.input.read(cx).selected_range().is_empty()),
            ),
            ("editorReadonly", doc.is_some_and(|d| d.readonly)),
        ] {
            values.insert(key.into(), value.into());
        }
        if let Some(path) = resource.or_else(|| doc.and_then(|d| d.path.local())) {
            let language = doc
                .and_then(|d| d.requested_language())
                .or_else(|| {
                    doc.and_then(|doc| doc.services.primary())
                        .map(|b| b.language.as_str())
                })
                .or_else(|| {
                    vscode::language_extension(&self.vscode_extensions, &self.settings.vscode, path)
                        .map(|(_, lang)| lang)
                })
                .unwrap_or_else(|| vscode::language_id(path));
            if doc.is_some() {
                values.insert("editorLangId".into(), json!(language));
            }
            resource_menus::path_context(&mut values, path, language);
        }
        let directory = resource.and_then(|path| {
            if path.is_dir() {
                Some(path)
            } else {
                path.parent()
            }
        });
        let root = doc
            .and_then(|doc| doc.services.primary())
            .map(|buffer| buffer.workspace_root())
            .or_else(|| {
                directory.map(|dir| crate::activation::settings_workspace(dir).unwrap_or(dir))
            })
            .or_else(|| self.vscode_host.workspace());
        let trusted = doc.is_none_or(|doc| doc.restricted_folder.is_none())
            && resource.map_or(self.vscode_host.trusted, |p| self.settings.trusts(p));
        values.insert("isWorkspaceTrusted".into(), trusted.into());
        let language = values
            .get("resourceLangId")
            .and_then(|v| v.as_str())
            .map(str::to_owned);
        for keys in self
            .vscode_extensions
            .iter()
            .map(|e| &e.configuration_context_keys)
            .chain(
                self.config_catalog
                    .script_actions
                    .values()
                    .map(|a| &a.configuration_context_keys),
            )
        {
            for key in keys {
                if let Some(value) = self.config_catalog.runtime_value(
                    key,
                    &self.settings.vscode,
                    root,
                    language.as_deref(),
                    trusted,
                ) {
                    values.insert(format!("config.{key}"), value);
                }
            }
        }
        values
    }

    pub(crate) fn extension_key_context(&self, window: &Window, cx: &App) -> KeyContext {
        let mut context = KeyContext::default();
        context.add("DotDir");
        if !self.has_dialog() {
            let values = self.vscode_context(window, cx);
            for cmd in self
                .vscode_commands()
                .map(|(_, c)| c)
                .chain(self.script_commands().map(|(_, c)| c))
                .filter(|cmd| !cmd.shortcuts.is_empty() && cmd.enabled.test(&values))
            {
                for shortcut in cmd.shortcuts.iter().filter(|s| s.when.test(&values)) {
                    context.add(shortcut.marker.clone());
                }
            }
        }
        context
    }

    pub(crate) fn on_extension_shortcut(
        &mut self,
        action: &crate::commands::ExtensionShortcut,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.has_dialog() {
            let values = self.vscode_context(window, cx);
            let binding = self
                .vscode_commands()
                .map(|(_, c)| c)
                .chain(self.script_commands().map(|(_, c)| c))
                .find(|cmd| cmd.id == action.command && cmd.enabled.test(&values))
                .and_then(|cmd| {
                    cmd.shortcuts
                        .iter()
                        .find(|s| s.marker == action.marker && s.when.test(&values))
                })
                .map(|s| s.args.clone());
            if let Some(args) = binding {
                if action.command.starts_with("quickjs:") {
                    self.run_script_action(&action.command, args, &values, cx);
                } else {
                    self.invoke_vscode(&action.command, args, window, cx);
                }
                return;
            }
        }
        cx.propagate();
    }

    fn refresh_vscode_language_servers(&mut self, cx: &mut Context<Self>) {
        self.language_servers.forget_extension_sessions();
        // Re-evaluate eligibility even for editors with no current server (disabled,
        // restricted, or waiting for an extension). Keep routing in one place.
        let documents = self
            .documents
            .values()
            .filter(|doc| self.language_document(doc))
            .map(|doc| doc.id)
            .collect::<Vec<_>>();
        if !documents.is_empty() {
            self.dismiss_hover(cx);
        }
        for &id in &documents {
            self.documents
                .get_mut(&id)
                .unwrap()
                .clear_language_server(None, cx);
        }
        for id in documents {
            self.enable_language_server(id, cx);
        }
    }

    fn vscode_document(&self) -> Option<&Document> {
        if !self.panels_visible {
            return None;
        }
        self.documents
            .get(&self.active_document()?)
            .filter(|document| !document.readonly && document.path.local().is_some())
    }

    pub(crate) fn extension_workspace_trusted(&self) -> bool {
        self.vscode_host.trusted
    }

    pub fn toggle_vscode_extension(&mut self, id: &str, cx: &mut Context<Self>) {
        let result = self.update_shared_settings(
            |settings| {
                if settings.vscode.enabled(id) {
                    settings
                        .vscode
                        .enabled
                        .retain(|entry| !entry.eq_ignore_ascii_case(id));
                } else {
                    settings.vscode.enabled.push(id.into());
                }
            },
            cx,
        );
        if let Err(error) = result {
            self.report_error("Could Not Update Extension Settings", &error, cx);
        }
        if self.settings.vscode.enabled(id) && self.vscode_extensions.iter().any(|e| e.id == id) {
            self.node_ui.pending = Some(id.to_owned());
        }
        cx.notify();
    }

    pub(crate) fn check_extension_workspace(&mut self, cx: &mut Context<Self>) {
        let location = self.pane_location(self.active);
        let directory = location.local().filter(|p| p.is_absolute());
        let document = self.active_document().map(|id| {
            (
                id,
                self.documents
                    .get(&id)
                    .is_some_and(|doc| doc.restricted_folder.is_some()),
            )
        });
        if self
            .activation_scan
            .as_ref()
            .is_some_and(|scan| scan.directory.as_deref() == directory && scan.document == document)
        {
            return;
        }
        let directory = directory.map(Path::to_owned);
        let trusted_location = directory
            .as_deref()
            .is_some_and(|dir| self.settings.trusts(dir))
            && document
                .and_then(|(id, _)| self.documents.get(&id))
                .is_none_or(|doc| {
                    doc.restricted_folder.is_none()
                        && doc
                            .path
                            .local()
                            .is_some_and(|path| self.settings.trusts(path))
                });
        if let Some(scan) = self.activation_scan.as_mut()
            && scan.directory == directory
            && scan.trusted_location == trusted_location
        {
            scan.document = document;
            return;
        }
        self.language_servers.leave_workspace();
        let root = self
            .active_document()
            .and_then(|id| self.documents.get(&id))
            .and_then(|doc| doc.path.local().and(doc.services.primary()))
            .map(|buffer| buffer.workspace_root().to_owned())
            .or_else(|| {
                directory
                    .as_deref()
                    .and_then(crate::activation::settings_workspace)
                    .map(Path::to_owned)
            })
            .or_else(|| directory.clone());
        self.set_command_workspace(root, trusted_location);
        let rules: Vec<_> = self
            .vscode_extensions
            .iter()
            .filter(|ext| {
                self.settings.vscode.enabled(&ext.id)
                    && (ext.on_startup() || (directory.is_some() && !ext.markers.is_empty()))
            })
            .map(|ext| crate::activation::Rule {
                id: ext.id.clone(),
                markers: ext.markers.clone(),
                startup: ext.on_startup(),
            })
            .collect();
        let generation = self.id();
        let scan = ActivationScan {
            document,
            trusted_location,
            directory: directory.clone(),
            cancel: CancelToken::new(),
            generation,
        };
        let cancel = scan.cancel.clone();
        self.activation_scan = Some(scan);
        if rules.is_empty() {
            return;
        }
        let tx = self.tx.clone();
        let timer = cx.background_executor().timer(Duration::from_millis(100));
        cx.background_executor()
            .spawn(async move {
                // Wait for the first frame and coalesce rapid folder navigation.
                timer.await;
                if cancel.is_cancelled() {
                    return;
                }
                crate::activation::discover(directory.as_deref(), rules, &cancel, |event| {
                    let _ = tx.send(Message::ExtensionActivation(generation, event));
                });
            })
            .detach();
    }

    pub(crate) fn reset_vscode_host(&mut self) {
        self.activation_scan = None;
        self.vscode_language_command = None;
        self.vscode_host.reset();
        if self.status == VSCODE_RUNNING {
            self.status.clear();
        }
    }

    fn set_command_workspace(&mut self, root: Option<PathBuf>, trusted_location: bool) {
        let root = root.and_then(|path| path.canonicalize().ok());
        let trusted = trusted_location
            && root
                .as_ref()
                .is_some_and(|dir| self.settings.trust_source(dir).is_some());
        let changed = self.vscode_host.trusted != trusted;
        if let Err(error) = self
            .vscode_host
            .set_workspace(root, trusted, &self.settings.vscode)
        {
            self.report_extension_error(format!("{error:#}"));
        }
        if changed || self.activation_scan.is_none() {
            self.mount_workspace_filesystems();
        }
    }

    fn mount_workspace_filesystems(&mut self) {
        let schemes: Vec<_> = self
            .vscode_extensions
            .iter()
            .filter(|e| {
                self.settings.vscode.enabled(&e.id)
                    && e.available(self.vscode_host.trusted)
                    && !e.provides_language()
            })
            .flat_map(|e| {
                e.filesystem_schemes()
                    .map(move |s| (e.id.clone(), s.to_owned()))
            })
            .collect();
        if !schemes.is_empty() {
            let mounted = self
                .vscode_host
                .start(&self.settings.vscode, &self.vscode_extensions)
                .and_then(|_| {
                    for (id, scheme) in schemes {
                        if let Err(e) = self.vscode_host.select_extension(&id) {
                            self.report_extension_error(format!("{e:#}"));
                            continue;
                        }
                        let endpoint = self
                            .vscode_host
                            .filesystem()
                            .context("Filesystem host exited")?;
                        self.filesystems.mount_vscode(&scheme, &endpoint, false)?;
                    }
                    Ok(())
                });
            if let Err(error) = mounted {
                self.report_extension_error(format!("{error:#}"));
            }
        }
        if self.status == VSCODE_RUNNING {
            self.status.clear();
        }
    }

    fn invoke_vscode(
        &mut self,
        command_id: &str,
        args: Option<serde_json::Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.check_extension_workspace(cx);
        let args = if args.is_none() && command_id.contains(":dotdir.custom.") {
            let Some(path) = self
                .directory(self.active)
                .and_then(Directory::focused)
                .filter(|e| !e.directory)
                .and_then(|e| e.path.local())
                .or_else(|| self.active_file_path().and_then(Location::local))
            else {
                self.error("Select a local file first", cx);
                return;
            };
            Some(json!({"path":path,"column":self.active+1,"preview":true}))
        } else {
            args
        };
        let doc = self.vscode_document().map(|d| d.id);
        let values = self.vscode_context(window, cx);
        self.invoke_targeted(command_id, args, doc, values, window, cx);
    }

    fn invoke_targeted(
        &mut self,
        command_id: &str,
        args: Option<serde_json::Value>,
        doc: Option<u64>,
        values: serde_json::Map<String, serde_json::Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.id();
        let document = doc.and_then(|id| self.documents.get(&id));
        let Some((extension, command)) = self
            .commands_for_document(document)
            .find(|(_, command)| command.id == command_id && command.enabled.test(&values))
        else {
            return;
        };
        let trusted_file = document.is_none_or(|doc| {
            doc.restricted_folder.is_none()
                && doc
                    .path
                    .local()
                    .is_some_and(|path| self.settings.trusts(path))
        });
        if !extension
            .available(trusted_file && (extension.provides_language() || self.vscode_host.trusted))
        {
            let folder = self.active_trust_folder();
            self.open_workspace_trust(folder, window, cx);
            return;
        }
        let command_name = command.command.clone();
        if extension.provides_language() {
            let Some(document) = document else { return };
            let editor = document.input.read(cx);
            let text = editor.text().clone();
            let selection = editor.selected_range();
            let reversed = editor.is_selection_reversed();
            let Some(buffer) = document.services.extension(&extension.id) else {
                return;
            };
            let (anchor, active) = if reversed {
                (selection.end, selection.start)
            } else {
                (selection.start, selection.end)
            };
            let result =
                buffer.execute_command_with_args(&command.command, &text, anchor, active, args);
            self.finish_language_command(
                id,
                document.id,
                buffer.session(),
                command_name,
                result,
                window,
                cx,
            );
            return;
        }
        let snapshot = document.map(|doc| {
            let editor = doc.input.read(cx);
            vscode::editor_snapshot(
                doc.path.local().expect("local editor"),
                doc.version,
                editor.text(),
                editor.selected_range(),
                editor.is_selection_reversed(),
            )
        });
        let document_id = document.map(|doc| doc.id);
        let text = document
            .map(|doc| doc.input.read(cx).text().clone())
            .unwrap_or_default();
        let extension_id = extension.id.clone();
        let mut invocation = extension.invocation(command, id, snapshot);
        invocation.args = args;
        match self.vscode_host.run(
            &self.settings.vscode,
            &self.vscode_extensions,
            invocation,
            document_id,
            text,
        ) {
            Ok(()) => self.status = VSCODE_RUNNING.into(),
            Err(error) => self.report_vscode_error(&extension_id, &command_name, error, cx),
        }
        cx.notify();
    }

    fn finish_language_command(
        &mut self,
        id: u64,
        origin: u64,
        session: u64,
        command_name: String,
        result: anyhow::Result<async_channel::Receiver<anyhow::Result<serde_json::Value>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.active;
        let doc = &self.documents[&origin];
        let buffer = doc
            .services
            .session(session)
            .expect("active language command");
        let revision = i64::from(buffer.revision());
        let extension_id = buffer.extension_id().to_owned();
        let invocation = (id, session);
        match result {
            Ok(reply) => {
                self.vscode_language_command = Some(invocation);
                self.status = VSCODE_RUNNING.into();
                cx.spawn_in(window, async move |this, cx| {
                    let result = reply
                        .recv()
                        .await
                        .map_err(|_| anyhow::anyhow!("Language server disconnected"))
                        .and_then(|result| result)
                        .and_then(|value| {
                            let revision = value["documentVersion"].as_i64().unwrap_or(revision);
                            let action = serde_json::from_value::<
                                Option<vscode::LanguageCommandResult>,
                            >(value)?;
                            Ok((action, revision))
                        });
                    let _ = this.update_in(cx, |this, window, cx| {
                        if this.vscode_language_command != Some(invocation) {
                            return;
                        }
                        this.vscode_language_command = None;
                        if let Some(buffer) = this
                            .documents
                            .get(&origin)
                            .and_then(|doc| doc.services.session(session))
                        {
                            buffer.invalidate_code_actions();
                        }
                        if this.status == VSCODE_RUNNING {
                            this.status.clear();
                        }
                        match result {
                            Err(error) => {
                                this.report_vscode_error(&extension_id, &command_name, error, cx)
                            }
                            Ok((Some(action), revision))
                                if !this.has_dialog()
                                    && this.active == pane
                                    && this.active_document() == Some(origin)
                                    && this.documents[&origin]
                                        .services
                                        .session(session)
                                        .is_some_and(|b| {
                                            b.session() == session
                                                && i64::from(b.revision()) == revision
                                        }) =>
                            {
                                match action {
                                    vscode::LanguageCommandResult::GoToLocation { location } => {
                                        if let Some(path) = this.documents[&origin]
                                            .services
                                            .session(session)
                                            .and_then(|buffer| {
                                                buffer.source_location(&location.uri)
                                            })
                                        {
                                            this.open_source_at(
                                                pane,
                                                path,
                                                Some(location.range.start),
                                                window,
                                                cx,
                                            );
                                        } else {
                                            this.report_vscode_error(
                                                &extension_id,
                                                &command_name,
                                                anyhow::anyhow!(
                                                    "Cannot open source location {}",
                                                    location.uri.as_str()
                                                ),
                                                cx,
                                            );
                                        }
                                    }
                                    vscode::LanguageCommandResult::Status { message } => {
                                        this.status = message
                                    }
                                }
                            }
                            Ok(_) => {}
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Err(error) => self.report_vscode_error(&extension_id, &command_name, error, cx),
        }
        cx.notify();
    }

    fn report_vscode_error(
        &mut self,
        extension: &str,
        command: &str,
        error: anyhow::Error,
        cx: &mut Context<Self>,
    ) {
        self.extension_logs
            .source(extension, "VS Code commands")
            .error(&format!("{command}: {error:#}"));
        self.queue_error(
            ErrorMessage::new("VS Code Extension", error.to_string()),
            cx,
        );
    }

    fn handle_extension_window(
        &mut self,
        peer: crate::extension_window::Peer,
        event: crate::extension_window::Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(endpoint) = peer.upgrade() else {
            return;
        };
        if !endpoint.is_adapter() {
            return;
        }
        match event {
            crate::extension_window::Event::Marketplace {
                id,
                action,
                query,
                owner,
            } => {
                self.extension_marketplace(
                    crate::extension_window::Reply { peer, id },
                    action,
                    query,
                    owner,
                    window,
                    cx,
                );
            }
            crate::extension_window::Event::OptionalPackage {
                id,
                extension,
                node,
            } => {
                let trust = self
                    .command_router
                    .editor_peers()
                    .find(|(p, _)| p.ptr_eq(&peer))
                    .and_then(|(_, c)| c.language_trust());
                let reply = crate::extension_window::Reply { peer, id };
                let Some(trusted) = trust else {
                    return reply.error("No active language host");
                };
                match vscode::optional_packages(
                    &self.vscode_extensions,
                    &self.settings.vscode,
                    &extension,
                    trusted,
                    &node,
                ) {
                    Ok(packages) => {
                        // The host approved the complete dependency closure above.
                        for package in packages.as_array().into_iter().flatten() {
                            if let Some(id) = package["extension"].as_str() {
                                endpoint.allow_dependency(id)
                            }
                        }
                        reply.send(packages)
                    }
                    Err(error) => reply.error(error),
                }
            }
            crate::extension_window::Event::EditorRegistrations { docs } => {
                self.register_editor_providers(peer, docs)
            }
            crate::extension_window::Event::FileEdits { id, files } => {
                if let Some(endpoint) = peer.upgrade() {
                    endpoint.3.finish(&id, files)
                }
            }
            crate::extension_window::Event::EditorResult { id, result, error } => {
                for doc in self.documents.values() {
                    if doc
                        .services
                        .buffers
                        .iter()
                        .any(|b| b.command_reply(&peer, &id, &result, error.as_deref()))
                    {
                        break;
                    }
                }
            }
            crate::extension_window::Event::TransferProviders { docs } => {
                self.transfer_register(peer, docs)
            }
            crate::extension_window::Event::TransferOffers { id, offers } => {
                self.transfer_offers(peer, id, offers, window, cx)
            }
            crate::extension_window::Event::TransferResult { id, files, error } => {
                self.transfer_result(peer, id, files, error, window, cx)
            }
            crate::extension_window::Event::Review { handle, value } => {
                self.review_update(peer, handle, value, window, cx)
            }
            crate::extension_window::Event::ReviewSent { handle, text } => {
                self.review_sent(peer, handle, text, window, cx)
            }
            crate::extension_window::Event::Timeline { page } => {
                if let Some(Modal::Timeline(view)) = &mut self.modal {
                    view.update(peer, page);
                    cx.notify()
                }
            }
            crate::extension_window::Event::FileDecorations {
                handle,
                generation,
                action,
                roots,
                items,
            } => {
                self.file_decorations
                    .event(peer, handle, generation, &action, roots, items);
                cx.notify();
            }
            crate::extension_window::Event::Webview { host, action, data } => {
                self.webview_event(peer, host, action, data, window, cx)
            }
            crate::extension_window::Event::Custom {
                handle,
                action,
                data,
            } => self.custom_event(peer, handle, &action, data, window, cx),
            crate::extension_window::Event::Storage { .. } => {
                unreachable!("handled on transport thread")
            }
            crate::extension_window::Event::Secret {
                id,
                extension,
                key,
                action,
                value,
            } => {
                let allowed = self.settings.vscode.enabled(&extension)
                    && self
                        .command_router
                        .editor_peers()
                        .any(|(p, c)| p.ptr_eq(&peer) && c.extensions.contains(&extension));
                crate::extension_secrets::request(peer, id, extension, key, action, value, allowed);
            }
            crate::extension_window::Event::Terminal { action, data } => {
                self.terminal_event(peer, action, data, window, cx)
            }
            crate::extension_window::Event::Diagnostics { uri, items } => {
                self.command_router.diagnostics(peer, uri, items)
            }
            crate::extension_window::Event::Folds {
                uri,
                revision,
                ranges,
            } => self.update_folds(peer, &uri, revision, ranges, cx),
            crate::extension_window::Event::Decorations { key, uri, data } => {
                self.set_extension_decorations(peer, key, uri, data, cx)
            }
            crate::extension_window::Event::Document { id, owner, request } => {
                // Finalizers release peer-scoped leases outside an extension callback.
                if !matches!(request, extension_documents::Request::Release { .. })
                    && !owner
                        .as_deref()
                        .is_some_and(|id| endpoint.owns(id) && self.settings.vscode.enabled(id))
                {
                    return crate::extension_window::Reply { peer, id }
                        .error("Document request has no enabled owner in this host");
                }
                self.extension_document_request(peer, id, request, window, cx)
            }
            crate::extension_window::Event::Catalog { catalog } => {
                if catalog.authorized_by(&endpoint) {
                    self.command_router.publish(peer, catalog)
                }
            }
            crate::extension_window::Event::Route {
                id,
                command,
                args,
                uri,
                path,
            } => self
                .command_router
                .route(peer, id, command, args, uri, path),
            crate::extension_window::Event::Result { id, value, error } => {
                self.command_router.result(&peer, id, value, error)
            }
            crate::extension_window::Event::Output { handle, action } => {
                self.handle_output(peer, handle, action, window, cx)
            }
            crate::extension_window::Event::Status { handle, value } => {
                self.extension_status.status(peer, handle, value)
            }
        }
        cx.notify();
    }

    pub fn hide_output(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, _, editor)) = self.output_view.take()
            && editor
                .read(cx)
                .focus_handle(cx)
                .contains_focused(window, cx)
        {
            self.focus_active_content(window, cx);
        }
        cx.notify();
    }

    pub fn handle_output(
        &mut self,
        peer: crate::extension_window::Peer,
        handle: u64,
        action: crate::extension_window::OutputAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::extension_window::{Channel, OutputAction::*};
        if let Create { name, owner } = action {
            self.output_channels.update(
                peer,
                handle,
                Some(Channel {
                    name,
                    owner,
                    dirty: false,
                    text: String::new(),
                }),
            );
            return;
        }
        let Some(channel) = self.output_channels.get_mut(&peer, handle) else {
            return;
        };
        let visible = self
            .output_view
            .as_ref()
            .filter(|(p, h, _)| p.ptr_eq(&peer) && *h == handle)
            .map(|(_, _, e)| e.clone());

        let replace = matches!(action, Replace { .. });
        match action {
            Show { preserve_focus } => {
                let editor = if let Some(editor) = visible {
                    editor
                } else {
                    let text = channel.text.clone();
                    self.virtual_editor("output.log", text.into(), window, cx)
                };
                if !preserve_focus {
                    editor.update(cx, |e, cx| e.focus(window, cx));
                }
                self.output_view = Some((peer, handle, editor));
            }
            Append { text } | Replace { text } => {
                if replace {
                    channel.text.clear();
                }
                channel.append(&text);
                channel.dirty = true;
            }
            Hide | Dispose => {
                if matches!(action, Dispose) {
                    self.output_channels.update(peer, handle, None);
                }
                if visible.is_some() {
                    self.hide_output(window, cx);
                }
            }
            Create { .. } => unreachable!(),
        }
    }

    fn handle_vscode_fs(
        &mut self,
        endpoint: Arc<crate::filesystems::vscode_fs::Endpoint>,
        message: serde_json::Value,
    ) {
        match self.filesystems.handle_vscode_fs(endpoint, message) {
            Ok(Some(scheme)) => self.refresh_directories(
                |location| matches!(location, Location::Provider(p) if p.scheme() == scheme),
            ),
            Ok(None) => {}
            Err(error) => self.report_extension_error(format!("{error:#}")),
        }
    }

    fn update_user_configuration(
        &mut self,
        update: crate::project_settings::Update,
        trusted: bool,
        cx: &mut Context<Self>,
    ) -> serde_json::Value {
        let key = update.key;
        if key.is_empty()
            || key.starts_with('[')
            || update
                .language
                .as_ref()
                .is_some_and(|s| s.is_empty() || s.contains(['[', ']']))
        {
            return json!({"error":"Invalid setting key or language"});
        }
        if !trusted
            && self.config_catalog.restricted.iter().any(|id| {
                key == *id
                    || key.starts_with(&format!("{id}."))
                    || id.starts_with(&format!("{key}."))
            })
        {
            return json!({"error":"This setting requires a trusted workspace"});
        }
        let target = crate::configuration::Target {
            key,
            language: update.language,
            workspace: None,
        };
        match self.save_setting(target, (!update.remove).then_some(update.value), cx) {
            Ok(()) => json!({"values":self.settings.vscode.configuration}),
            Err(error) => json!({"error":format!("{error:#}")}),
        }
    }

    fn handle_vscode(&mut self, event: vscode::Event, window: &mut Window, cx: &mut Context<Self>) {
        if !self.vscode_host.select_process(event.process) {
            return;
        }
        let reply = match event.reply {
            Ok(reply) => reply,
            Err(error) => {
                let pending = self.vscode_host.disconnect(event.process);
                if let Some(pending) = pending {
                    self.report_vscode_error(&pending.extension, &pending.command, error, cx);
                } else {
                    self.extension_logs
                        .source("dotdir", "VS Code commands")
                        .error(&format!("{error:#}"));
                }
                return;
            }
        };
        match reply {
            vscode::Reply::SaveListeners { active } => self.vscode_host.save_listener(active),
            vscode::Reply::SaveEdits { id, batches } => {
                self.vscode_host.receive_save_edits(id, batches)
            }
            vscode::Reply::UpdateUserConfiguration { id, update } => {
                let result = self.update_user_configuration(update, self.vscode_host.trusted, cx);
                if let Err(error) = self.vscode_host.configuration_result(id, result) {
                    self.report_error("User Settings", &error, cx);
                }
            }
            vscode::Reply::UpdateConfiguration {
                id,
                directory,
                update,
            } => {
                if let Err(e) = self.vscode_host.update_configuration(
                    id,
                    &directory,
                    update,
                    &self.settings.vscode,
                ) {
                    self.report_error("Workspace Settings", &e, cx);
                }
            }
            vscode::Reply::Prompt { request } => {
                if let Some(update) = self.vscode_host.prompt(request) {
                    self.extension_prompt(update, window, cx);
                }
            }
            vscode::Reply::Window { event } => {
                if let Some(peer) = self.vscode_host.window_peer() {
                    self.handle_extension_window(peer, event, window, cx);
                }
            }
            vscode::Reply::Progress { request } => {
                if let Some(task) = self.vscode_host.progress(request) {
                    self.extension_progress
                        .open(task, &self.notifications, window, cx);
                }
            }
            vscode::Reply::ShowMessage { request } => {
                if let Some(toast) = self.vscode_host.notification(request) {
                    toast.present(&self.notifications, window, cx);
                }
            }
            vscode::Reply::Filesystem { message } => {
                if let Some(endpoint) = self.vscode_host.filesystem() {
                    self.handle_vscode_fs(endpoint, message);
                }
            }
            vscode::Reply::Context { key, value } => {
                self.vscode_host.set_context(key, value);
            }
            vscode::Reply::Log { extension, message } => {
                self.extension_logs
                    .source(&extension, "VS Code commands")
                    .append(&message);
            }
            vscode::Reply::Edit {
                id,
                serial,
                version,
                edits,
            } => {
                let updated = self.apply_vscode_edit(id, version, edits, window, cx);
                if updated.is_none() && self.status == VSCODE_RUNNING {
                    self.status = "VS Code extension edit rejected because the buffer changed or the edit was invalid".into();
                }
                if let Err(error) = self.vscode_host.acknowledge(id, serial, updated) {
                    self.error(error, cx);
                }
            }
            vscode::Reply::WorkspaceEdit {
                id,
                serial,
                version,
                files,
            } => {
                let result = (|| -> anyhow::Result<_> {
                    let pending = self
                        .vscode_host
                        .pending
                        .as_ref()
                        .filter(|p| p.id == id && p.version == version)
                        .context("The originating command changed")?;
                    let document = pending
                        .document
                        .context("This operation requires an editor")?;
                    let doc = self.documents.get(&document).context("Editor closed")?;
                    anyhow::ensure!(
                        !doc.readonly && !doc.saving && doc.input.read(cx).text() == &pending.text,
                        "The source document changed"
                    );
                    self.apply_workspace_edits(files, window, cx)?;
                    let doc = &self.documents[&document];
                    let editor = doc.input.read(cx);
                    let pending = self.vscode_host.pending.as_mut().unwrap();
                    if editor.text() != &pending.text {
                        pending.version += 1;
                        pending.text = editor.text().clone();
                    }
                    Ok(vscode::editor_snapshot(
                        doc.path.local().unwrap(),
                        pending.version,
                        editor.text(),
                        editor.selected_range(),
                        editor.is_selection_reversed(),
                    ))
                })();
                if let Err(error) = &result {
                    self.status = format!("Workspace edit rejected: {error:#}");
                    self.extension_logs
                        .source("dotdir", "VS Code commands")
                        .error(&self.status);
                }
                if let Err(error) = self.vscode_host.acknowledge(id, serial, result.ok()) {
                    self.error(error, cx);
                }
            }
            vscode::Reply::Done { id, error } => {
                if let Some(pending) = self.vscode_host.pending.take_if(|pending| pending.id == id)
                {
                    if let Some(error) = error {
                        self.report_vscode_error(
                            &pending.extension,
                            &pending.command,
                            error.into(),
                            cx,
                        );
                    } else if self.status == VSCODE_RUNNING {
                        self.status.clear();
                    }
                }
            }
        }
    }

    fn preferred_formatter(&self, doc: &Document) -> Option<String> {
        let primary = doc.services.primary()?;
        self.config_catalog
            .runtime_value(
                "editor.defaultFormatter",
                &self.settings.vscode,
                Some(primary.workspace_root()),
                Some(doc.requested_language().unwrap_or(&primary.language)),
                doc.restricted_folder.is_none(),
            )?
            .as_str()
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
    }

    fn formatter(&self, doc: &Document, selection: bool) -> Option<Rc<lsp::Buffer>> {
        let preferred = self.preferred_formatter(doc);
        doc.services
            .buffers
            .iter()
            .find(|b| {
                let p = b.providers.borrow();
                preferred
                    .as_deref()
                    .is_none_or(|id| b.extension_id().eq_ignore_ascii_case(id))
                    && if selection {
                        p.range_formatting
                    } else {
                        p.formatting
                    }
            })
            .cloned()
    }

    pub(crate) fn format_from_menu(
        &mut self,
        pane: usize,
        id: u64,
        choose: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = &self.panes[pane];
        if !panel
            .tabs
            .get(panel.active)
            .is_some_and(|t| matches!(t.content,TabContent::Document(d) if d==id))
        {
            return;
        }
        self.focus_pane(pane, window, cx);
        if !choose {
            return self.format_active_document(false, None, window, cx);
        }
        let doc = &self.documents[&id];
        let preferred = self.preferred_formatter(doc);
        let (sessions, items) = doc
            .services
            .buffers
            .iter()
            .filter(|b| b.providers.borrow().formatting)
            .map(|b| {
                let default = preferred
                    .as_deref()
                    .is_some_and(|v| v.eq_ignore_ascii_case(b.extension_id()));
                (
                    b.session(),
                    vscode::QuickPickItem {
                        label: b.server_name().to_owned(),
                        description: Some(format!(
                            "{}{}",
                            b.extension_id(),
                            if default { " (default)" } else { "" }
                        )),
                        detail: None,
                        separator: false,
                    },
                )
            })
            .unzip();
        self.show_modal(
            Modal::QuickPick {
                request: vscode::QuickPick {
                    title: Some("Format Code With".into()),
                    place_holder: Some("Choose a formatter for this operation".into()),
                    items,
                    match_on_description: true,
                    match_on_detail: false,
                },
                action: QuickPickAction::Formatter(id, sessions),
            },
            window,
            cx,
        )
    }

    fn run_native_source_action(
        &mut self,
        kind: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(doc) = self
            .active_document()
            .and_then(|id| self.documents.get(&id))
            .filter(|doc| !doc.readonly)
        else {
            return;
        };
        let Some(buffer) = doc
            .services
            .buffers
            .iter()
            .find(|b| b.supports_source(kind))
            .cloned()
        else {
            return;
        };
        let document = doc.id;
        let text = doc.input.read(cx).text();
        let range = lsp_types::Range::new(
            lsp_types::Position::new(0, 0),
            lsp::wire_position(text, text.len()),
        );
        let Some(params) = buffer.native_action_params(range, kind) else {
            return;
        };
        let request = buffer.query(text, "textDocument/codeAction", params, cx);
        let revision = buffer.revision();
        let kind = kind.to_owned();
        cx.spawn_in(window, async move |this, cx| {
            let result = request.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.active_document() != Some(document) {
                    return;
                }
                let result = (|| -> anyhow::Result<String> {
                    let doc = &this.documents[&document];
                    anyhow::ensure!(
                        !doc.readonly
                            && doc
                                .services
                                .session(buffer.session())
                                .is_some_and(|b| Rc::ptr_eq(b, &buffer)),
                        "Language provider changed"
                    );
                    buffer.change(doc.input.read(cx).text().clone());
                    anyhow::ensure!(
                        buffer.revision() == revision,
                        "Document changed. Run the command again."
                    );
                    let actions: Vec<lsp_types::CodeAction> = serde_json::from_value(result?)?;
                    let Some(action) = actions.into_iter().find(|a| {
                        a.kind
                            .as_ref()
                            .is_some_and(|k| lsp::kind_matches(k.as_str(), &kind))
                    }) else {
                        return Ok("No import changes".into());
                    };
                    let files =
                        serde_json::from_value(action.data.context("Missing workspace edits")?)?;
                    this.apply_workspace_edits(files, window, cx)?;
                    Ok(action.title)
                })();
                match result {
                    Ok(status) => this.status = status,
                    Err(error) => this.report_error("Source Action", &error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn format_active_document(
        &mut self,
        selection_only: bool,
        session: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(doc) = self
            .active_document()
            .and_then(|id| self.documents.get(&id))
            && !doc.readonly
            && !doc.saving
            && let Some(buffer) = (match session {
                Some(session) => doc
                    .services
                    .session(session)
                    .filter(|b| b.providers.borrow().formatting)
                    .cloned(),
                None => self.formatter(doc, selection_only),
            })
        {
            let input = doc.input.clone();
            let document = doc.id;
            let editor = input.read(cx);
            let selection = selection_only.then(|| editor.selected_range());
            let request = buffer.formatting(editor.text(), selection, cx);
            let revision = buffer.revision();
            cx.spawn_in(window, async move |this, cx| {
                let result = request.await;
                let _ = this.update_in(cx, |this, window, cx| {
                    let Some(doc) = this.documents.get(&document) else {
                        return;
                    };
                    if !doc
                        .services
                        .session(buffer.session())
                        .is_some_and(|b| Rc::ptr_eq(b, &buffer))
                    {
                        return;
                    }
                    buffer.change(input.read(cx).text().clone());
                    let result = result.and_then(|batch| {
                        anyhow::ensure!(
                            !doc.readonly && !doc.saving && buffer.revision() == revision,
                            "The document changed. Run the formatter again."
                        );
                        let changed = batch.is_some_and(|batch| {
                            input.update(cx, |editor, cx| batch.apply(editor, window, cx))
                        });
                        this.status = if changed {
                            "Formatting applied"
                        } else {
                            "Formatter returned no changes"
                        }
                        .into();
                        Ok(())
                    });
                    if let Err(error) = result {
                        this.report_error("Formatting", &error, cx);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn apply_vscode_edit(
        &mut self,
        id: u64,
        version: u64,
        edits: Vec<vscode::Edit>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<vscode::Snapshot> {
        let pending = self.vscode_host.pending.as_mut()?;
        if id != pending.id || version != pending.version {
            return None;
        }
        let document = self
            .documents
            .get(&pending.document?)
            .filter(|doc| !doc.readonly)?;
        let path = document.path.local()?;
        document.input.update(cx, |editor, cx| {
            if editor.text() != &pending.text {
                return None;
            }
            let batch = vscode::EditBatch::prepare(editor.text(), edits)?;
            if batch.apply(editor, window, cx) {
                pending.version += 1;
                pending.text = editor.text().clone();
            }
            Some(vscode::editor_snapshot(
                path,
                pending.version,
                editor.text(),
                editor.selected_range(),
                editor.is_selection_reversed(),
            ))
        })
    }
    pub(crate) fn extension_selection(&self) -> (usize, Vec<Entry>) {
        let source = if self.directory(self.active).is_some() {
            self.active
        } else {
            1 - self.active
        };
        let selected = self
            .directory(source)
            .map(Directory::selected)
            .unwrap_or_default();
        (source, selected)
    }
    fn guest_context(&self, id: &str, mut context: serde_json::Value) -> serde_json::Value {
        let root = self.vscode_host.workspace();
        context["__workspace"] = json!(root);
        let mut settings = serde_json::Map::new();
        if let Some((_, package)) = self
            .config_catalog
            .registry
            .iter()
            .find(|(blocked, p)| !*blocked && p["id"] == id)
        {
            let config = &package["packageJSON"]["contributes"]["configuration"];
            for group in config
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or(std::slice::from_ref(config))
            {
                for key in group["properties"]
                    .as_object()
                    .into_iter()
                    .flat_map(|o| o.keys())
                {
                    if let Some(value) = self.config_catalog.runtime_value(
                        key,
                        &self.settings.vscode,
                        root,
                        None,
                        self.vscode_host.trusted,
                    ) {
                        settings.insert(key.clone(), value);
                    }
                }
            }
        }
        context["configuration"] = settings.into();
        context
    }
    fn extension_context(
        &self,
        target: Option<u64>,
    ) -> (serde_json::Value, crate::virtual_panel::FileRefs) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let mut files = crate::virtual_panel::FileRefs::default();
        if let Some((p, i)) = target.and_then(|id| self.tab_position(id))
            && let TabContent::Listing { snapshot, .. } = &self.panes[p].tabs[i].content
            && let Some(g) = &snapshot.guest
        {
            for (token, path, folder) in g.files.values() {
                files.insert(token.clone(), (path.clone(), *folder));
            }
        }
        let (source, selected) = self.extension_selection();
        let entries=selected.into_iter().map(|e|{
            let token=NEXT.fetch_add(1,Ordering::Relaxed).to_string();
            let value=json!({"name":e.name,"path":e.path.display(),"size":e.size,"directory":e.directory,"fileRef":token});
            files.insert(token,(e.path,e.directory));
            value
        }).collect::<Vec<_>>();
        (
            json!({"path":self.pane_location(source).display(),"oppositePath":self.pane_location(1-source).display(),"selected":entries}),
            files,
        )
    }
    pub fn invoke_extension(
        &mut self,
        extension: String,
        command: String,
        title: String,
        event: serde_json::Value,
        _cx: &mut Context<Self>,
    ) {
        let target = (!event.is_null())
            .then(|| {
                let pane = &self.panes[self.active];
                let tab = &pane.tabs[pane.active];
                matches!(&tab.content, TabContent::Panel { extension: e, command: c, .. }
                if e == &extension && c == &command)
                .then(|| tab.id())
            })
            .flatten();
        self.queue_extension(extension, command, title, event, target, true)
    }
    fn queue_extension(
        &mut self,
        extension: String,
        command: String,
        title: String,
        event: serde_json::Value,
        target: Option<u64>,
        notify: bool,
    ) {
        let Some(host) = &self.extension_host else {
            return;
        };
        let opening = event.is_null();
        let target = if opening {
            self.guest_tabs(&extension, &command).first().copied()
        } else {
            target
        };
        let (context, files) = self.extension_context(target);
        let origin = (event["type"] == "commandLine").then(|| {
            let pane = &self.panes[self.active];
            (pane.tabs[pane.active].id(), self.pane_location(self.active))
        });
        let context = self.guest_context(&extension, context);
        let rx = host.invoke(extension.clone(), command.clone(), context, event);
        self.pending_extensions.push_back(PendingExtension {
            origin,
            extension,
            command,
            title,
            target,
            notify,
            opening,
            files,
            rx,
        });
    }
    pub(crate) fn invoke_listing(&mut self, id: u64, action: Option<&str>, notify: bool) {
        let Some((p, i)) = self.tab_position(id) else {
            return;
        };
        let TabContent::Listing { snapshot, .. } = &self.panes[p].tabs[i].content else {
            return;
        };
        self.invoke_listing_event(id, snapshot.event(action), notify)
    }
    pub(crate) fn invoke_listing_event(&mut self, id: u64, event: serde_json::Value, notify: bool) {
        let Some((p, i)) = self.tab_position(id) else {
            return;
        };
        let TabContent::Listing { snapshot, .. } = &self.panes[p].tabs[i].content else {
            return;
        };
        let Some(g) = &snapshot.guest else { return };
        self.queue_extension(
            g.extension.clone(),
            g.command.clone(),
            snapshot.title.clone(),
            event,
            Some(id),
            notify,
        )
    }
    fn guest_tabs(&self, e: &str, c: &str) -> Vec<u64> {
        self.panes
            .iter()
            .flat_map(|p| p.tabs.iter())
            .filter_map(|t| match &t.content {
                TabContent::Listing { id, snapshot } if snapshot.belongs_to(e, c) => Some(*id),
                _ => None,
            })
            .collect()
    }
    // Preserve order within each guest while allowing other guests to finish.
    fn poll_extensions(&mut self) {
        let mut waiting = std::collections::HashSet::new();
        for _ in 0..self.pending_extensions.len() {
            let pending = self.pending_extensions.pop_front().unwrap();
            if pending
                .target
                .is_some_and(|id| self.tab_position(id).is_none())
            {
                continue;
            }
            if waiting.contains(&pending.extension) {
                self.pending_extensions.push_back(pending);
                continue;
            }
            let result = match pending.rx.try_recv() {
                Ok(r) => r,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    waiting.insert(pending.extension.clone());
                    self.pending_extensions.push_back(pending);
                    continue;
                }
                Err(e) => Err(e.into()),
            };
            let PendingExtension {
                origin,
                extension,
                command,
                title,
                target,
                notify,
                opening,
                files,
                ..
            } = pending;
            let _ = self.tx.send(Message::ExtensionReply {
                origin,
                extension,
                command,
                title,
                target,
                notify,
                opening,
                files,
                result,
            });
        }
    }

    fn refresh_visible_listings(&mut self) {
        if !self.panels_visible {
            return;
        }
        let now = Instant::now();
        for pane in 0..self.panes.len() {
            let panel = &mut self.panes[pane];
            let Some(TabContent::Listing { id, snapshot }) =
                panel.tabs.get_mut(panel.active).map(|t| &mut t.content)
            else {
                continue;
            };
            let Some(guest) = &mut snapshot.guest else {
                continue;
            };
            if guest.next_refresh.is_none_or(|due| now < due)
                || self
                    .pending_extensions
                    .iter()
                    .any(|p| p.target == Some(*id))
            {
                continue;
            }
            // Only a successful snapshot arms the next timer. A failed provider
            // leaves the old rows visible and can be retried with Refresh.
            guest.next_refresh = None;
            let id = *id;
            self.invoke_listing(id, None, true);
        }
    }
    pub(crate) fn clear_terminal(&mut self, cx: &mut Context<Self>) {
        if let Some(t) = self.terminals.get_mut(self.terminal_active) {
            t.clear_screen();
            if let Err(e) = self.save_shells(cx) {
                self.report_error("Could not clear saved terminal output", &e, cx);
            }
            cx.notify();
        }
    }

    pub(crate) fn remove_terminal(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.terminals.remove(index);
        self.terminal_active = self
            .terminal_active
            .saturating_sub(usize::from(index < self.terminal_active))
            .min(self.terminals.len().saturating_sub(1));
        if self.terminals.is_empty() && self.terminal_visible {
            self.terminal_visible = false;
            self.panels_visible = true;
            if self.terminal_focus.is_focused(window) {
                self.focus_pane(self.active, window, cx);
            }
            self.persist(cx);
        }
        self.sync_command_owner(window, cx);
        if let Err(e) = self.save_shells(cx) {
            self.report_error("Could not update saved terminals", &e, cx);
        }
        cx.notify();
    }

    fn ensure_terminal(&mut self, cx: &mut Context<Self>) -> bool {
        !self.terminals.is_empty() || self.new_terminal(cx)
    }
    pub(crate) fn new_terminal(&mut self, cx: &mut Context<Self>) -> bool {
        self.new_terminal_with(None, cx)
    }
    fn new_terminal_with(&mut self, shell: Option<String>, cx: &mut Context<Self>) -> bool {
        let id = self.id();
        let options = shell
            .as_ref()
            .map(|path| json!({"shell":path}))
            .unwrap_or_default();
        match self.spawn_shell(id, &self.cwd(self.active), &options) {
            Ok(mut t) => {
                t.picked_shell = shell;
                self.terminals.push(t);
                self.terminal_active = self.terminals.len() - 1;
                true
            }
            Err(e) => {
                self.error(e, cx);
                false
            }
        }
    }
    fn sync_shell_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.terminal_visible
            || self.has_dialog()
            || !self.terminal_focus.is_focused(window)
            || self.shell_busy()
        {
            return;
        }
        let Some(t) = self.terminals.get_mut(self.terminal_active) else {
            return;
        };
        let Some(cwd) = t.prompt_directory() else {
            return;
        };
        // Only follow an explicitly submitted command in the original local panel.
        // Never use a reported path to grant trust or send another command.
        if let Some(origin) = t.submitted_from.take()
            && cwd != origin
            && cwd.is_absolute()
            && self.directory(self.active).is_some()
            && self.pane_location(self.active).local() == Some(origin.as_path())
            && cwd.is_dir()
            && cwd.canonicalize().ok() != origin.canonicalize().ok()
        {
            self.navigate_with_focus(self.active, Location::Local(cwd), false, window, cx);
        }
        self.command_line
            .update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    pub(crate) fn shell_busy(&self) -> bool {
        self.terminals
            .get(self.terminal_active)
            .is_some_and(Terminal::command_running)
    }
    // An idle integrated shell transfers keyboard focus from its output to the prompt.
    pub(crate) fn terminal_has_focus(&self, window: &Window, cx: &App) -> bool {
        self.terminal_focus.is_focused(window)
            || self
                .command_line
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
    }

    fn focus_terminal_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = self.terminals.get_mut(self.terminal_active)
            && t.prompt_directory().is_some()
            && !t.command_running()
        {
            t.scroll_to_bottom();
            self.command_line.update(cx, |s, cx| s.focus(window, cx));
        } else {
            self.terminal_focus.focus(window, cx);
        }
        cx.notify();
    }

    fn focus_running_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.terminal_visible = true;
        self.terminal_focus.focus(window, cx);
        cx.notify();
    }
    pub fn execute_shell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let command = self.command_line.read(cx).value().to_string();
        if command.trim().is_empty() {
            return;
        }
        match self.dispatch_line(command.trim_start(), window, cx) {
            Ok(true) => return,
            Ok(false) => {}
            Err(e) => {
                self.error(e, cx);
                return;
            }
        }
        if self.shell_busy() {
            if matches!(self.pane_location(self.active), Location::Provider(_)) {
                self.error("Shell commands require a local folder", cx);
                return;
            }
            let t = &self.terminals[self.terminal_active];
            let id = t.id;
            let cwd = self.cwd(self.active);
            let can_wait = t.can_wait();
            let choices: &[&str] = if can_wait {
                &["New Session", "Cancel", "Wait"]
            } else {
                &["New Session", "Cancel"]
            };
            let detail = if can_wait {
                "Start another session now, or wait to run this command automatically when the current shell is ready."
            } else {
                "This session cannot queue another command. Start another session to run it now."
            };
            let answer = window.prompt(
                PromptLevel::Info,
                "Terminal is busy",
                Some(detail),
                choices,
                cx,
            );
            cx.spawn_in(window, async move |this, cx| {
                let Ok(choice @ (0 | 2)) = answer.await else {
                    return;
                };
                let _ = this.update_in(cx, |this, window, cx| {
                    if this.terminals.get(this.terminal_active).map(|t| t.id) != Some(id)
                        || this.command_line.read(cx).value().as_str() != command.as_str()
                        || this.cwd(this.active) != cwd
                    {
                        return;
                    }
                    if choice == 0 {
                        let shell = this.terminals[this.terminal_active].picked_shell.clone();
                        if !this.new_terminal_with(shell, cx) {
                            return;
                        }
                        this.run_shell_line(&command, window, cx);
                    } else {
                        if let Err(e) =
                            this.terminals[this.terminal_active].run_when_ready(cwd, command)
                        {
                            this.error(e, cx);
                            return;
                        }
                        this.terminal_visible = true;
                        this.persist(cx);
                        this.terminal_focus.focus(window, cx);
                        this.command_line
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        cx.notify();
                    }
                });
            })
            .detach();
            return;
        }
        let integrated = self
            .terminals
            .get(self.terminal_active)
            .and_then(Terminal::prompt_directory)
            .is_some();
        if !integrated && !command.contains('\n') && (command == "cd" || command.starts_with("cd "))
        {
            let path = if command == "cd" {
                "~"
            } else {
                command[3..].trim()
            };
            match self.resolve_directory(path, false) {
                Ok(path) => self.navigate(self.active, path, window, cx),
                Err(error) => {
                    self.error(error, cx);
                    return;
                }
            }
        } else {
            return self.run_shell_line(&command, window, cx);
        }
        self.command_line
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }

    fn submit_shell_line(
        &mut self,
        index: usize,
        cwd: &Path,
        command: &str,
        window: &mut Window,
    ) -> anyhow::Result<()> {
        let (cols, rows) = self.terminal_grid_size(window);
        let t = &mut self.terminals[index];
        t.resize(cols, rows);
        t.submit_in(
            cwd,
            command,
            &self.settings.vscode.configuration,
            &self.config_catalog.prompts,
            self.native_git.displayed_repository(cwd),
        )
    }

    fn run_shell_line(&mut self, command: &str, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.pane_location(self.active), Location::Provider(_)) {
            self.error("Shell commands require a local folder", cx);
            return;
        }
        if !self.ensure_terminal(cx) {
            return;
        }
        self.terminal_visible = true;
        self.persist(cx);
        if let Err(error) = self.submit_shell_line(
            self.terminal_active,
            &self.cwd(self.active),
            command,
            window,
        ) {
            self.error(error, cx);
            return;
        }
        self.terminal_focus.focus(window, cx);
        self.command_line
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }
    pub fn terminal_key(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke.key;
        let m = event.keystroke.modifiers;
        if m.platform && key == "v" {
            if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text())
                && let Some(t) = self.terminals.get_mut(self.terminal_active)
            {
                let _ = t.paste(&text);
            }
            cx.stop_propagation();
            return;
        }
        if m.platform {
            return;
        }
        if self.send_terminal_key(&event.keystroke, cx) {
            cx.stop_propagation();
        }
    }
    fn send_terminal_key(&mut self, stroke: &gpui_kit::Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(t) = self.terminals.get_mut(self.terminal_active) else {
            return false;
        };
        let Some(text) = t.key_sequence(stroke) else {
            return false;
        };
        self.terminal_cursor_since = Instant::now();
        self.terminal_cursor_hidden = false;
        if let Err(e) = t.write(text.as_bytes()) {
            self.error(e, cx);
        }
        true
    }
    pub fn pane_key(&mut self, event: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        if let Some(text) = &event.keystroke.key_char {
            if text.chars().any(char::is_control) || text == " " {
                return;
            }
            if self.last_typeahead.elapsed() > Duration::from_millis(900) {
                self.typeahead.clear();
            }
            self.last_typeahead = Instant::now();
            self.typeahead.push_str(text);
            let query = self.typeahead.to_lowercase();
            if let Some(list) = self.listing_mut(self.active) {
                list.find_prefix(&query);
                cx.notify();
                return;
            }
            if let Some(d) = self.directory_mut(self.active)
                && let Some(index) = d
                    .entries
                    .iter()
                    .position(|e| e.name.to_lowercase().starts_with(&query))
            {
                d.cursor = index;
            }
            self.update_column_preview(self.active);
            self.reveal_column(self.active, true);
            cx.notify();
        }
    }
    fn native_typescript_command(
        &mut self,
        command: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.active_document() else {
            return;
        };
        let Some(buffer) = self.documents[&id]
            .services
            .buffers
            .iter()
            .find(|b| b.extension_id() == crate::typescript::ID)
            .cloned()
        else {
            return;
        };
        let session = buffer.session();
        let ids: Vec<_> = self
            .documents
            .iter()
            .filter_map(|(&id, d)| d.services.session(session).map(|_| id))
            .collect();
        if command == "typescript.restart" {
            self.dismiss_hover(cx);
            self.language_servers.restart_session(session);
            for id in ids {
                self.documents
                    .get_mut(&id)
                    .unwrap()
                    .clear_language_server(None, cx);
                self.enable_language_server(id, cx);
            }
            self.status = "Native TypeScript restart requested".into();
            cx.notify();
            return;
        }
        let request = buffer.query(
            self.documents[&id].input.read(cx).text(),
            "custom/projectInfo",
            json!({"textDocument":{"uri":buffer.uri()}}),
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |this, cx| {
                if this.active_document() != Some(id)
                    || this.documents[&id].services.session(session).is_none()
                {
                    return;
                }
                match result {
                    Ok(value) => {
                        let config = value["configFilePath"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .unwrap_or("Inferred project");
                        this.status = format!(
                            "Native TypeScript #{} · {} · {} open · {}",
                            session,
                            config,
                            ids.len(),
                            buffer.workspace_root().display()
                        );
                    }
                    Err(error) => this.report_error("TypeScript project", &error, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // A read-only remote protocol has no separate editable buffer that could
    // be shadowed by opening the same file in the viewer.
    fn language_document(&self, d: &Document) -> bool {
        !d.readonly
            || matches!(&d.path,Location::Provider(p) if self.filesystems.connected_mount(p)&&!self.filesystems.can_edit_remote(p))
    }
    fn virtual_workspace(&self, path: &Location) -> bool {
        path.archive_member().is_some()
            || matches!(path,Location::Provider(p) if self.filesystems.connected_mount(p))
    }
    fn reconnect_remote_editors(&mut self, cx: &mut Context<Self>) {
        self.language_servers.disconnect_remote();
        let ids = self
            .documents
            .values()
            .filter(|d| matches!(&d.path,Location::Provider(p) if self.filesystems.is_remote(p)))
            .map(|d| d.id)
            .collect::<Vec<_>>();
        for id in &ids {
            let d = self.documents.get_mut(id).unwrap();
            d.clear_language_server(None, cx);
            if d.readonly
                || !matches!(&d.path,Location::Provider(p) if self.filesystems.connected_mount(p))
            {
                continue;
            }
            self.language_servers
                .virtual_text(&d.path, Some(d.input.read(cx).text().clone()));
        }
        for id in ids {
            self.enable_language_server(id, cx);
        }
    }
    fn virtual_typescript<'a>(
        path: &Location,
        extensions: &'a [vscode::Extension],
        catalog: &crate::configuration::Catalog,
        settings: &vscode::Settings,
    ) -> Option<(Option<&'a vscode::Extension>, &'a str)> {
        let external = archive_typescript::extension(path, extensions, settings);
        let mode = catalog.runtime_value(crate::typescript::SETTING, settings, None, None, false);
        let extension = match mode.as_ref().and_then(|v| v.as_str()) {
            Some("disabled") => return None,
            Some("external") if external.is_none() => return None,
            Some("bundled") => None,
            _ => external,
        };
        let Some(language) = extension
            .map(|(_, lang)| lang)
            .or_else(|| crate::typescript::language(path.name_path()))
        else {
            return None;
        };
        Some((extension.map(|(ext, _)| ext), language))
    }

    fn refresh_typescript_modes(&mut self, cx: &mut Context<Self>) {
        let changed: Vec<_> = self
            .documents
            .values()
            .filter_map(|doc| {
                if self.language_document(doc) && self.virtual_workspace(&doc.path) {
                    let wanted = Self::virtual_typescript(
                        &doc.path,
                        &self.vscode_extensions,
                        &self.config_catalog,
                        &self.settings.vscode,
                    )
                    .map(|(ext, _)| ext.map_or(crate::typescript::ID, |e| e.id.as_str()));
                    return (wanted != doc.services.primary().map(|b| b.extension_id()))
                        .then_some(doc.id);
                }
                let selection = doc.typescript.as_ref()?;
                (selection.configured(&self.config_catalog, &self.settings.vscode)
                    != selection.mode)
                    .then_some(doc.id)
            })
            .collect();
        if changed.is_empty() {
            return;
        }
        self.dismiss_hover(cx);
        for id in changed {
            let doc = self.documents.get_mut(&id).unwrap();
            let previous = doc
                .services
                .buffers
                .iter()
                .map(|b| b.session())
                .collect::<Vec<_>>();
            doc.clear_language_server(None, cx);
            self.enable_language_server(id, cx);
            for session in previous {
                self.language_servers.retire_unused(session);
            }
        }
        cx.notify();
    }

    fn apply_project_settings(
        &mut self,
        root: &Path,
        project: &crate::configuration::Values,
        cx: &mut Context<Self>,
    ) {
        let prefs = &mut self.settings.vscode;
        if prefs.project_layers.get(root) == Some(project) {
            return;
        }
        let sorting_changed = file_rules::KEYS
            .iter()
            .any(|k| prefs.project_layers.get(root).and_then(|v| v.get(*k)) != project.get(*k));
        let associations_changed = prefs
            .project_layers
            .get(root)
            .and_then(|v| v.get("files.associations"))
            != project.get("files.associations");
        prefs
            .project_layers
            .insert(root.to_owned(), project.clone());
        let values = crate::project_settings::layer(prefs.workspaces.get(root), project);
        if sorting_changed {
            self.refresh_directories(|_| true)
        }
        if associations_changed {
            for id in self.documents.keys().copied().collect::<Vec<_>>() {
                if self.refresh_detected_language(id, cx) {
                    self.documents
                        .get_mut(&id)
                        .unwrap()
                        .clear_language_server(None, cx);
                    self.enable_language_server(id, cx);
                }
            }
        }
        self.language_servers.configuration_changed(root, &values);
        self.invalidate_semantic_highlights(cx);
        self.language_servers
            .configure_typescript(&self.config_catalog, &self.settings.vscode);
        self.refresh_typescript_modes(cx);
        if self.vscode_host.workspace() == Some(root) {
            let _ = self.vscode_host.refresh_configuration(values.clone());
        }
    }

    fn poll_project_settings(&mut self, cx: &mut Context<Self>) {
        if self
            .next_project_poll
            .is_none_or(|due| Instant::now() < due)
        {
            return;
        }
        let mut roots: std::collections::BTreeSet<_> = self
            .language_servers
            .configuration_roots()
            .cloned()
            .collect();
        roots.extend(
            self.documents
                .values()
                .filter_map(|doc| doc.typescript.as_ref().map(|s| s.root.clone())),
        );
        roots.extend(self.vscode_host.workspace().map(Path::to_owned));
        if let Some(TabContent::Settings(page)) = &self.floating.page {
            roots.extend(page.root.clone());
        }
        for pane in &self.panes {
            for tab in &pane.tabs {
                if let TabContent::Directory(b) = &tab.content {
                    roots.extend(b.columns.iter().filter_map(|d| d.settings_root.clone()));
                }
                if let TabContent::Settings(page) = &tab.content {
                    roots.extend(page.root.clone());
                }
            }
        }
        roots.extend(
            self.native_git
                .remote_roots()
                .filter(|p| self.settings.trust_source(p).is_some())
                .cloned(),
        );
        self.settings
            .vscode
            .project_layers
            .retain(|p, _| roots.contains(p));
        self.project_revisions.retain(|p, _| roots.contains(p));
        let paths: Vec<_> = roots
            .into_iter()
            .map(|p| {
                let revision = self.project_revisions.get(&p).copied();
                (p, revision)
            })
            .collect();
        self.next_project_poll = None;
        let icons = self.icon_theme.clone();
        let tx = self.tx.clone();
        cx.background_executor()
            .spawn(async move {
                let changes = paths
                    .into_iter()
                    .filter_map(|(p, prev)| crate::project_settings::poll(p, prev))
                    .collect();
                if let Some(old) = icons
                    && let Some(new) = old.reload_if_changed()
                {
                    let _ = tx.send(Message::IconThemeChanged(old, Arc::new(new)));
                }
                let _ = tx.send(Message::ProjectSettings(changes));
            })
            .detach();
    }

    pub fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.draft_due.is_some_and(|due| Instant::now() >= due) {
            self.draft_due = None;
            if let Err(e) = self.persist_checked(cx) {
                self.draft_due = Some(Instant::now() + Duration::from_secs(15));
                self.status = format!("Draft recovery unavailable: {e}");
                cx.notify();
            }
        }
        let mut changed = self.sync_workspace(cx);
        changed |= self.prompt_clock_due();
        if self.terminal_visible
            && self.terminal_focus.is_focused(window)
            && window.is_window_active()
            && self.terminal_caret().blink
        {
            if self.terminal_cursor_since.elapsed() >= Duration::from_millis(500) {
                self.terminal_cursor_hidden = !self.terminal_cursor_hidden;
                self.terminal_cursor_since = Instant::now();
                changed = true;
            }
        } else {
            self.terminal_cursor_since = Instant::now();
            changed |= std::mem::take(&mut self.terminal_cursor_hidden);
        }
        let policy = crate::policy::current();
        if !std::sync::Arc::ptr_eq(&self.extension_policy, &policy) {
            let old = &self.extension_policy.policy.distribution;
            let new = &policy.policy.distribution;
            if old.marketplace != new.marketplace
                || old.allowed_marketplaces != new.allowed_marketplaces
            {
                self.close_market_media(cx);
                self.market_search_task = None;
                let installing = self.market.installing.take();
                self.market = open_vsx::Market::default();
                self.market.installing = installing;
                *self.workspace.updates().borrow_mut() =
                    crate::updates::State::new(Default::default());
            }
            self.extension_policy = policy;
            self.workspace
                .refresh_approved_themes(&self.extension_logs, cx);
            self.sync_workspace(cx);
            self.load_extensions(cx);
            self.refresh_market_installed();
            self.refresh_provider_directories();
            self.refresh_vscode_language_servers(cx);
            changed = true;
        }
        self.poll_desktop_update(window, cx);
        self.restore_listing_layouts(cx);
        self.poll_extensions();
        self.poll_extension_package(self.window_id, window, cx);
        self.poll_callback(window, cx);
        self.poll_transfers(window, cx);
        let before = self.reviews.len();
        self.reviews.retain(reviews::Review::live);
        if before != self.reviews.len() {
            cx.notify()
        }
        self.sample_processes(cx);
        if !self.settings.trusted_folders.is_empty() {
            let pane = &self.panes[self.active];
            let path = window
                .is_window_active()
                .then(|| pane.tabs.get(pane.active))
                .flatten()
                .and_then(|tab| self.tab_location(&tab.content))
                .and_then(Location::local);
            if Instant::now() >= self.next_trust_check || self.last_trust_path.as_deref() != path {
                self.last_trust_path = path.map(Path::to_owned);
                self.next_trust_check = Instant::now() + Duration::from_secs(60);
                let active = self
                    .last_trust_path
                    .as_ref()
                    .and_then(|p| p.canonicalize().ok());
                if let Err(e) = self.workspace.record_trust_usage(active.as_slice()) {
                    self.report_error("Workspace Trust", &e, cx);
                }
            }
        }
        self.output_channels.refresh();
        if self
            .output_view
            .as_ref()
            .is_some_and(|(p, _, _)| p.strong_count() == 0)
        {
            self.hide_output(window, cx);
        }
        if let Some((peer, handle, editor)) = &self.output_view
            && let Some(channel) = self
                .output_channels
                .get_mut(peer, *handle)
                .filter(|c| c.dirty)
        {
            channel.dirty = false;
            editor.update(cx, |e, cx| {
                let cursor = CursorPosition::capture(e);
                e.set_value(channel.text.clone(), window, cx);
                cursor.restore(e, cx);
            });
        }
        self.poll_extension_documents(cx);
        self.command_router.refresh();
        self.command_router.retain_native(|session, uri, revision| {
            self.documents.values().any(|doc| {
                doc.services
                    .session(session)
                    .is_some_and(|b| b.uri() == uri && b.revision() == revision)
            })
        });
        self.sync_editor_options(window, cx);
        self.publish_editors(window.is_window_active(), cx);
        self.sync_custom(window, cx);
        self.poll_webview_tabs(window, cx);
        // Dispatch queued commands before an idle prompt returns focus to the command line.
        for i in 0..self.terminals.len() {
            match self.terminals[i].take_ready_command() {
                Ok(Some((cwd, command))) => {
                    if let Err(e) = self.submit_shell_line(i, &cwd, &command, window) {
                        self.error(e, cx);
                    }
                    changed = true;
                }
                Ok(None) => {}
                Err(e) => self.error(e, cx),
            }
            match self.terminals[i].poll_pending_command() {
                Ok(submitted) => changed |= submitted,
                Err(e) => self.error(e, cx),
            }
        }
        self.sync_shell_prompt(window, cx);
        // A shell can exit without its tab being closed. Keep its final output
        // visible until dismissal, but remove it from the restart snapshot.
        let mut exited = false;
        #[cfg(target_os = "macos")]
        let foreground = crate::taskbar::dock::active();
        #[cfg(not(target_os = "macos"))]
        let foreground = window.is_window_active();
        for (i, t) in self.terminals.iter_mut().enumerate() {
            changed |= t.update_result(
                foreground,
                window.is_window_active() && self.terminal_visible && i == self.terminal_active,
            );
            if !t.exit_observed && t.closed.load(Ordering::Relaxed) {
                t.exit_observed = true;
                exited = true;
            }
        }
        if exited {
            changed = true;
            if let Err(e) = self.save_shells(cx) {
                self.report_error("Could not update saved terminals", &e, cx);
            }
        }
        self.publish_terminals();
        self.refresh_extension_decorations(cx);
        self.prune_interactions(cx);
        changed |= self.sync_history();
        changed |= self.file_decorations.sync();
        changed |= self.extension_status.refresh();
        changed |= self.poll_native_git(cx);
        self.poll_gutters(cx);
        self.poll_auto_fetch(window, cx);
        changed |= self.poll_git_diffs(cx);
        changed |= self.extension_progress.refresh(window, cx);
        self.poll_project_settings(cx);
        if self.modal.is_none()
            && let Some(folder) = self.trust_prompt.take()
            && let Ok(folder) = folder.canonicalize()
            && !self.settings.trusts(&folder)
        {
            self.open_workspace_trust(Some(folder), window, cx);
        }
        if matches!(&self.modal,Some(Modal::ExtensionPrompt(form)) if form.route.closed()) {
            self.close_modal(window, cx);
        }
        if self.theme_preview_task.is_some()
            && !matches!(
                self.modal,
                Some(Modal::QuickPick {
                    action: QuickPickAction::Preferences(_),
                    ..
                })
            )
        {
            self.end_picker_preview(cx);
        }
        self.check_extension_workspace(cx);
        self.language_servers.expire_idle(Instant::now());
        // Editor selection and native focus can change without a pane redraw.
        let editor_state = self
            .vscode_document()
            .map(|d| {
                let input = d.input.read(cx);
                (
                    input.focus_handle(cx).is_focused(window),
                    !input.selected_range().is_empty(),
                )
            })
            .unwrap_or_default();
        changed |= self.shortcut_editor_state != editor_state;
        self.shortcut_editor_state = editor_state;
        let positions = std::array::from_fn(|pane| {
            let browser = self.browser(pane)?;
            let dir = browser.current();
            Some(PanelPosition {
                directory: dir.id,
                cursor: dir.cursor,
                first: dir.top,
                columns: browser.columns.len(),
                scroll_x: self
                    .panel_scrolls
                    .get(&browser.id)
                    .map_or(browser.restored_scroll, ColumnScroll::saved_offset),
            })
        });
        if self.last_panel_positions != positions {
            self.last_panel_positions = positions;
            self.session_changed_at = Some(Instant::now());
        }
        if self
            .session_changed_at
            .is_some_and(|changed| changed.elapsed() >= Duration::from_millis(200))
        {
            self.session_changed_at = None;
            self.persist(cx);
        }
        if self.split_unsaved && !cx.has_active_drag() {
            self.split_unsaved = false;
            self.persist(cx);
        }
        for _ in 0..200 {
            let Ok(message) = self.rx.try_recv() else {
                break;
            };
            changed = true;
            match message {
                Message::Market(event) => self.handle_marketplace(event, cx),
                Message::MountedRoots(roots) => self.mounted_roots = roots,
                Message::IconTheme(request, result) => {
                    if !self.workspace.is_current_icon_request(request) {
                        continue;
                    }
                    match result {
                        Ok(theme) => {
                            self.status = format!("File icons: {} {}", theme.name, theme.version);
                            if let Err(error) = self.workspace.set_icon_theme(Some(*theme)) {
                                self.report_error("Could Not Set File Icons", &error, cx);
                            } else {
                                self.sync_workspace(cx);
                            }
                        }
                        Err(error) => self.error(format!("Icon theme: {error:#}"), cx),
                    }
                }
                Message::ColorTheme(request, result) => {
                    if !self.workspace.is_current_color_request(request) {
                        continue;
                    }
                    match result {
                        Ok(theme) => {
                            self.status = format!("Color theme: {}", theme.name);
                            if let Err(error) = self.workspace.use_color_theme(*theme, cx) {
                                self.report_error("Could Not Set Color Theme", &error, cx);
                            } else {
                                self.sync_workspace(cx);
                            }
                        }
                        Err(error) => self.error(format!("Color theme: {error:#}"), cx),
                    }
                }
                Message::Lsp(notice) => match notice {
                    lsp::Notice::ShowVirtualDocument {
                        source,
                        document,
                        subscription,
                        respond,
                    } => {
                        respond(self.show_virtual_document(
                            source,
                            document,
                            subscription,
                            window,
                            cx,
                        ));
                    }
                    lsp::Notice::VirtualDocumentChanged {
                        session,
                        view,
                        text,
                    } => {
                        for tab in self.panes.iter().flat_map(|pane| &pane.tabs) {
                            if let TabContent::Virtual {
                                subscription: Some(subscription),
                                input,
                                ..
                            } = &tab.content
                                && subscription.session == session
                                && subscription.view == view
                            {
                                input.update(cx, |editor, cx| {
                                    let cursor = CursorPosition::capture(editor);
                                    editor.set_value(text.clone(), window, cx);
                                    cursor.restore(editor, cx);
                                });
                            }
                        }
                    }
                    lsp::Notice::Filesystem { endpoint, message } => {
                        self.handle_vscode_fs(endpoint, message)
                    }
                    lsp::Notice::CommandsChanged => {}
                    lsp::Notice::EditorEdit {
                        document,
                        session,
                        revision,
                        edits,
                        respond,
                    } => {
                        let accepted = self.active_document() == Some(document)
                            && self
                                .vscode_language_command
                                .is_some_and(|(_, owner)| owner == session)
                            && self.documents.get(&document).is_some_and(|doc| {
                                let Some(buffer) = doc.services.session(session) else {
                                    return false;
                                };
                                if doc.readonly {
                                    return false;
                                }
                                doc.input.update(cx, |editor, cx| {
                                    buffer.change(editor.text().clone());
                                    if buffer.revision() != revision {
                                        return false;
                                    }
                                    let Some(batch) =
                                        vscode::EditBatch::prepare(editor.text(), edits)
                                    else {
                                        return false;
                                    };
                                    batch.apply(editor, window, cx);
                                    true
                                })
                            });
                        respond(accepted);
                    }
                    lsp::Notice::Window(peer, event) => {
                        self.handle_extension_window(peer, event, window, cx)
                    }
                    lsp::Notice::Progress(task) => {
                        self.extension_progress
                            .open(task, &self.notifications, window, cx)
                    }
                    lsp::Notice::Notification(toast) => {
                        toast.present(&self.notifications, window, cx)
                    }
                    lsp::Notice::Prompt(update) => self.extension_prompt(update, window, cx),
                    lsp::Notice::EditorProviders {
                        session,
                        document,
                        providers,
                    } => {
                        if let Some(buffer) = self
                            .documents
                            .get(&document)
                            .and_then(|doc| doc.services.session(session))
                        {
                            let changed = {
                                let old = buffer.providers.borrow();
                                old.language_configuration != providers.language_configuration
                                    || old.linked_editing != providers.linked_editing
                                    || old.editing_generation != providers.editing_generation
                            };
                            buffer.providers.replace(providers);
                            if changed {
                                self.documents
                                    .get_mut(&document)
                                    .unwrap()
                                    .refresh_editing(cx);
                                self.poll_linked_editing(cx);
                            }
                        }
                    }
                    lsp::Notice::Ready { session, document } => {
                        if let Some(doc) = self.documents.get_mut(&document)
                            && let Some(buffer) = doc.services.session(session)
                        {
                            buffer.ready.set(true);
                            doc.lsp_status = Some(doc.services.status());
                        }
                    }
                    lsp::Notice::Diagnostics {
                        session,
                        document,
                        revision,
                        items,
                    } => {
                        if let Some(doc) = self.documents.get_mut(&document)
                            && let Some(buffer) = doc
                                .services
                                .session(session)
                                .filter(|b| b.revision() == revision)
                        {
                            if buffer.standard_lsp() {
                                let text = doc.input.read(cx).text();
                                let reports = items
                                    .iter()
                                    .cloned()
                                    .map(|mut item| {
                                        item.range.start = lsp::wire_position(
                                            text,
                                            text.position_to_offset(&item.range.start),
                                        );
                                        item.range.end = lsp::wire_position(
                                            text,
                                            text.position_to_offset(&item.range.end),
                                        );
                                        let mut value = json!(item);
                                        value["severity"] = json!(
                                            value["severity"]
                                                .as_u64()
                                                .unwrap_or(1)
                                                .saturating_sub(1)
                                        );
                                        value
                                    })
                                    .collect();
                                self.command_router.native_report(
                                    session,
                                    buffer.uri().to_owned(),
                                    revision,
                                    doc.restricted_folder.is_none(),
                                    reports,
                                );
                            }
                            buffer.report.replace(items);
                            buffer.invalidate_code_actions();
                            doc.services.merge_diagnostics();
                            doc.lsp_status = Some(doc.services.status());
                            doc.refresh_diagnostic_decorations(cx);
                            self.refresh_hover_diagnostics(document);
                        }
                    }
                    lsp::Notice::Failed { session, error } => {
                        let ids = self
                            .documents
                            .values()
                            .filter(|d| d.services.session(session).is_some())
                            .map(|d| d.id)
                            .collect::<Vec<_>>();
                        for id in ids {
                            let doc = self.documents.get_mut(&id).unwrap();
                            doc.services.remove(session, &error);
                            doc.refresh_editing(cx);
                            doc.services.merge_diagnostics();
                            doc.refresh_diagnostic_decorations(cx);
                            self.bind_language_services(id, cx);
                            self.refresh_hover_diagnostics(id);
                        }
                    }
                    lsp::Notice::PerformCodeAction {
                        session,
                        document,
                        action,
                    } => {
                        if self.active_document() != Some(document)
                            || self.vscode_language_command.is_some()
                            || self.has_dialog()
                        {
                            continue;
                        }
                        let id = self.id();
                        let Some(doc) = self.documents.get(&document).filter(|doc| !doc.readonly)
                        else {
                            continue;
                        };
                        let Some(buffer) = doc.services.session(session) else {
                            continue;
                        };
                        let editor = doc.input.read(cx);
                        buffer.change(editor.text().clone());
                        let data = action.data.unwrap_or_default();
                        if data["revision"].as_i64() != Some(i64::from(buffer.revision())) {
                            self.error("The document changed. Open Code Actions again.", cx);
                            continue;
                        }
                        if buffer.standard_lsp() {
                            let result = serde_json::from_value(data["wire"].clone())
                                .map_err(anyhow::Error::from)
                                .and_then(|files| self.apply_workspace_edits(files, window, cx));
                            match result {
                                Ok(_) => self.status = action.title,
                                Err(error) => self.report_error("Code Action", &error, cx),
                            }
                            continue;
                        }
                        let range = editor.selected_range();
                        let (anchor, active) = if editor.is_selection_reversed() {
                            (range.end, range.start)
                        } else {
                            (range.start, range.end)
                        };
                        let mut params = buffer.command_params(editor.text(), anchor, active);
                        params["action"] = data["wire"].clone();
                        let result = buffer.request("dotdir/performCodeAction", params);
                        self.finish_language_command(
                            id,
                            document,
                            session,
                            action.title,
                            result,
                            window,
                            cx,
                        );
                    }
                    lsp::Notice::UserConfiguration {
                        session,
                        update,
                        respond,
                    } => {
                        let result = match self.language_servers.extension_session_trust(session) {
                            Some(trusted) => self.update_user_configuration(update, trusted, cx),
                            None => json!({"error":"Extension session closed"}),
                        };
                        respond(result);
                    }
                    lsp::Notice::WorkspaceEdit {
                        session,
                        origin,
                        files,
                        respond,
                    } => {
                        let result = (|| -> anyhow::Result<_> {
                            match origin {
                                lsp::WorkspaceEditOrigin::FileRename => self
                                    .language_servers
                                    .validate_rename_edits(session, &files)?,
                                lsp::WorkspaceEditOrigin::Command { document, revision } => {
                                    anyhow::ensure!(
                                        self.active_document() == Some(document)
                                            && self
                                                .vscode_language_command
                                                .is_some_and(|(_, owner)| owner == session),
                                        "The originating command is no longer active"
                                    );
                                    let doc =
                                        self.documents.get(&document).context("Editor closed")?;
                                    let buffer = doc
                                        .services
                                        .session(session)
                                        .context("Language server changed")?;
                                    buffer.change(doc.input.read(cx).text().clone());
                                    anyhow::ensure!(
                                        !doc.readonly && buffer.revision() == revision,
                                        "The source document changed"
                                    );
                                }
                            }
                            let uris: std::collections::HashSet<_> = files
                                .iter()
                                .filter_map(|f| match f {
                                    vscode::WorkspaceChange::Text(f) => {
                                        Some(f.uri.as_str().to_owned())
                                    }
                                    _ => None,
                                })
                                .collect();
                            self.apply_workspace_edits(files, window, cx)?;
                            let mut updated = Vec::new();
                            for doc in self.documents.values() {
                                if let Some(buffer) = doc
                                    .services
                                    .session(session)
                                    .filter(|b| uris.contains(b.uri()))
                                {
                                    let text = doc.input.read(cx).text();
                                    updated.push(buffer.acknowledge_workspace_text(text)?);
                                }
                            }
                            Ok(serde_json::Value::Array(updated))
                        })();
                        respond(result.unwrap_or_else(|error| {
                            if matches!(origin, lsp::WorkspaceEditOrigin::FileRename) {
                                self.report_error("Could Not Update Imports", &error, cx);
                            }
                            serde_json::json!({"error":format!("{error:#}")})
                        }));
                    }
                },
                Message::Directory(
                    id,
                    generation,
                    interactive,
                    canonical_folder,
                    git_root,
                    settings_root,
                    result,
                ) => {
                    let active = self.directory(self.active).is_some_and(|d| d.id == id);
                    let Some(directory) = self
                        .directory_by_id(id)
                        .filter(|d| d.generation == generation)
                    else {
                        continue;
                    };
                    let error = result
                        .as_ref()
                        .err()
                        .filter(|error| interactive && active && !error.is::<UnlockCancelled>())
                        .map(|error| ErrorMessage::from_error("Could Not List Folder", error));
                    let reveal =
                        directory.restore_name.is_some() && directory.restore_top.is_none();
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
                Message::IconThemeChanged(old, new) => {
                    self.workspace.refresh_icon_theme(&old, new);
                    changed |= self.sync_workspace(cx);
                }
                Message::ProjectSettings(changes) => {
                    self.next_project_poll = Some(Instant::now() + Duration::from_millis(450));
                    for change in changes {
                        if self.project_revisions.get(&change.root).copied() != change.previous {
                            continue;
                        }
                        self.project_revisions
                            .insert(change.root.clone(), change.revision);
                        match change.values {
                            Ok(values) => self.apply_project_settings(&change.root, &values, cx),
                            Err(e) => self.report_error("Invalid Workspace Settings", &e, cx),
                        }
                        changed = true;
                    }
                }
                Message::Watch(id) => {
                    self.pending_watch.entry(id).or_insert_with(Instant::now);
                }
                Message::Reloaded {
                    id,
                    previous,
                    revision,
                    result,
                } => {
                    if let Some(doc) = self.documents.get_mut(&id)
                        && doc.can_reload()
                        && doc.saved == previous
                    {
                        doc.last_disk_revision = Some(revision);
                        match result {
                            Ok(update) => {
                                doc.reload_error = None;
                                if let Some(update) = update {
                                    doc.reload(update, window, cx);
                                    if doc.path.local().is_none() && !doc.readonly {
                                        let text = doc.input.read(cx).text().clone();
                                        self.language_servers.virtual_text(&doc.path, Some(text));
                                    }
                                    for buffer in &doc.services.buffers {
                                        buffer.change(doc.input.read(cx).text().clone());
                                    }
                                    if self.hover.is_for_document(id) {
                                        self.hover.clear();
                                    }
                                }
                            }
                            Err(error) => doc.reload_error = Some(error.to_string()),
                        }
                    }
                }
                Message::FolderSize(event) => {
                    if let Err(error) = self.folder_sizes.update(event)
                        && !error.is::<UnlockCancelled>()
                    {
                        self.error(format!("{error:#}"), cx);
                    }
                }
                Message::ArchivePassword(request) => self.password_requests.push_back(request),
                Message::Opened {
                    request,
                    pane,
                    path,
                    readonly,
                    target,
                    byte_mode,
                    hint,
                    result,
                } => {
                    let tab = target.existing();
                    let pane = match tab {
                        Some(id) => {
                            let Some((pane, index)) = self.tab_position(id) else {
                                continue;
                            };
                            if !self.panes[pane].tabs[index].accepts_load(request) {
                                continue;
                            }
                            pane
                        }
                        None if self.open_request[pane] == request => pane,
                        None => continue,
                    };
                    let source_position = if tab.is_none() {
                        self.source_jump[pane]
                            .take()
                            .and_then(|(reply, position)| (request == reply).then_some(position))
                    } else {
                        None
                    };
                    if let Some(hint) = hint {
                        if self.viewer_hints.len() >= 256 {
                            self.viewer_hints.retain(|path, _| {
                                self.panes
                                    .iter()
                                    .flat_map(|p| &p.tabs)
                                    .any(|t| match &t.content {
                                        TabContent::Image { path: p, .. }
                                        | TabContent::Hex { path: p, .. }
                                        | TabContent::Media { path: p, .. } => p == path,
                                        TabContent::Document(id) => {
                                            self.documents.get(id).is_some_and(|d| &d.path == path)
                                        }
                                        TabContent::Directory(d) => {
                                            d.current().path.archive_source() == Some(path)
                                        }
                                        _ => false,
                                    })
                            });
                        }
                        self.viewer_hints.insert(path.clone(), hint);
                    }
                    if tab.is_none() && !matches!(&result, Ok(OpenedFile::Text { .. })) {
                        self.pending_navigation[pane] = None;
                    }
                    match result {
                        Err(e) => {
                            if let Some(id) = tab {
                                if let Some(tab) =
                                    self.panes[pane].tabs.iter_mut().find(|tab| tab.id() == id)
                                    && let TabContent::Pending { error, .. } = &mut tab.content
                                {
                                    *error = Some(e.to_string());
                                    tab.previous_preview = None;
                                    self.release_unused_documents(cx);
                                } else if !e.is::<UnlockCancelled>() {
                                    self.report_error("Could Not Open File", &e, cx);
                                }
                            } else if e.is::<UnlockCancelled>() {
                                self.status = e.to_string();
                            } else {
                                self.report_error("Could Not Open File", &e, cx);
                            }
                        }
                        Ok(OpenedFile::Presentation(mode)) => {
                            self.status.clear();
                            self.install_presentation(pane, path, target, mode, window, cx);
                        }
                        Ok(OpenedFile::Image(format, bytes)) => {
                            let id = self.id();
                            self.install_content(
                                pane,
                                TabContent::Image {
                                    id,
                                    path,
                                    viewer: None,
                                    image: Some(Arc::new(Image::from_bytes(format, bytes))),
                                },
                                target,
                                window,
                                cx,
                            );
                            if tab.is_none() {
                                self.status.clear();
                            }
                        }
                        Ok(OpenedFile::Hex(file)) => {
                            let buffer = self
                                .panes
                                .iter()
                                .flat_map(|pane| &pane.tabs)
                                .find_map(|tab| match &tab.content {
                                    TabContent::Hex {
                                        path: existing,
                                        view,
                                        ..
                                    } if *existing == path => Some(view.read(cx).buffer.clone()),
                                    _ => None,
                                })
                                .unwrap_or_else(|| cx.new(|_| HexBuffer::new(file)));
                            let id = tab.unwrap_or_else(|| self.id());
                            let content =
                                self.hex_content(id, path, buffer, readonly, byte_mode, window, cx);
                            if let (FileTab::ByteMatch(offset), TabContent::Hex { view, .. }) =
                                (target, &content)
                            {
                                view.update(cx, |v, cx| v.select(offset, window, cx));
                            }
                            self.install_content(pane, content, target, window, cx);
                            if tab.is_none() {
                                self.status.clear();
                            }
                        }
                        Ok(OpenedFile::Text {
                            codec,
                            forced_text,
                            text,
                            hash,
                            disk_revision,
                            remote_edit,
                        }) => {
                            // A second pane may have completed the same canonical path first.
                            let id = if let Some(document) = self.documents.values_mut().find(|d| {
                                d.path == path
                                    && d.forced_text == forced_text
                                    && d.readonly == readonly
                            }) {
                                if !readonly && let Err(error) = document.enable_editing() {
                                    self.error(error, cx);
                                    continue;
                                }
                                document.id
                            } else {
                                let settings_draft_root = self.settings_jump[pane]
                                    .as_ref()
                                    .filter(|(r, _)| {
                                        *r == request
                                            && disk_revision
                                                == Some(Err(std::io::ErrorKind::NotFound))
                                    })
                                    .and_then(|(_, target)| target.workspace.clone());
                                self.create_text_document(
                                    codec,
                                    path,
                                    text,
                                    hash,
                                    disk_revision,
                                    remote_edit,
                                    readonly,
                                    forced_text,
                                    settings_draft_root,
                                    window,
                                    cx,
                                )
                            };
                            self.enable_language_server(id, cx);
                            self.install_content(
                                pane,
                                TabContent::Document(id),
                                target,
                                window,
                                cx,
                            );
                            if tab.is_none()
                                && let Some((reply, target)) = self.settings_jump[pane].take()
                                && reply == request
                            {
                                self.reveal_json_setting(id, target, window, cx);
                            }
                            if let Some(position) = source_position {
                                self.reveal_source_position(id, position, window, cx);
                            }
                            if tab.is_none() {
                                self.status.clear();
                            }
                        }
                    }
                }
                Message::Saved {
                    id,
                    target,
                    version,
                    hash,
                    result,
                } => {
                    self.saving_file = None;
                    let saved = result.is_ok();
                    let saved_settings = result.is_ok() && self.is_settings_file(&target);
                    let mut retargeted = false;
                    if let Some(d) = self.documents.get_mut(&id) {
                        d.saving = false;
                        match result {
                            Ok(remote_edit) => {
                                retargeted = d.path != target;
                                if retargeted {
                                    self.language_servers.virtual_text(&d.path, None);
                                    d.clear_language_server(None, cx);
                                    d.path = target.clone();
                                    d.untitled = None;
                                }
                                for buffer in &d.services.buffers {
                                    buffer.save();
                                }
                                d.settings_draft_root = None;
                                d.draft_cache.replace(None);
                                d.saved = hash;
                                d.saved_version = version;
                                d.remote_edit = remote_edit;
                                // An edit and its Undo can both finish while a save is pending.
                                d.reconcile_saved_text(cx);
                                d.edited = d.dirty();
                                d.last_disk_revision = None;
                                self.status = format!("Saved {}", d.path.display());
                                if d.path.archive_member().is_some()
                                    && let Some(host) = d.path.host_path().map(Path::to_path_buf)
                                {
                                    self.refresh_directories(|path| {
                                        path.host_path() == Some(host.as_path())
                                            || path.local() == host.parent()
                                    });
                                } else if d.remote_edit.is_some()
                                    && let Some(parent) = d.path.parent()
                                {
                                    self.refresh_directories(|directory| directory == &parent);
                                }
                            }
                            Err(error) if error.is::<UnlockCancelled>() => {
                                self.status = "Save cancelled. Your edits are still open.".into();
                            }
                            Err(error) if error.is::<ExternalChange>() => {
                                d.edited = true;
                                let observed = error.downcast::<ExternalChange>().unwrap().0;
                                self.show_modal(
                                    Modal::ExternalChange {
                                        id,
                                        target,
                                        observed,
                                    },
                                    window,
                                    cx,
                                );
                            }
                            Err(error) => self.report_error("Could Not Save File", &error, cx),
                        }
                    }
                    self.finish_extension_save(id, saved, cx);
                    if saved_settings {
                        match self.workspace.reload_settings_file() {
                            Ok(()) => {
                                self.sync_workspace(cx);
                            }
                            Err(e) => self.report_error("Could Not Reload Settings", &e, cx),
                        }
                    }
                    if retargeted {
                        if !self.refresh_detected_language(id, cx) {
                            self.configure_document(id, cx);
                        }
                        self.enable_language_server(id, cx);
                    }
                    if saved {
                        self.persist(cx);
                    }
                    self.focus_pane(self.active, window, cx);
                }
                Message::HexSaved(result) => {
                    if let Some(path) = self.saving_file.take() {
                        match result {
                            Ok(()) => self.status = format!("Saved {path}"),
                            Err(error) => self.report_error("Could Not Save File", &error, cx),
                        }
                    }
                    self.focus_pane(self.active, window, cx);
                }
                Message::Extension(generation, result) => {
                    if generation != self.extension_generation
                        || crate::policy::current().restricts_packages()
                    {
                        continue;
                    }
                    match result {
                        Ok(e) => {
                            self.line_state.invalidate();
                            self.extension_logs.register(&e.manifest.id);
                            if let Some(i) = self
                                .extensions
                                .iter()
                                .position(|x| x.manifest.id == e.manifest.id)
                            {
                                self.extensions[i] = e;
                            } else {
                                self.extensions.push(e);
                            }
                            self.refresh_directories(|path| matches!(path, Location::Provider(address) if address.is_log()));
                        }
                        Err(e) => self.report_extension_error(e.to_string()),
                    }
                }
                Message::ExtensionActivation(generation, event) => {
                    if !self
                        .activation_scan
                        .as_ref()
                        .is_some_and(|scan| scan.generation == generation)
                    {
                        continue;
                    }
                    let trusted_location = self.activation_scan.as_ref().unwrap().trusted_location;
                    let (extension, root) = match event {
                        crate::activation::Event::Workspace(root) => {
                            self.set_command_workspace(root, trusted_location);
                            continue;
                        }
                        crate::activation::Event::Activate(id, root) => (id, root),
                    };
                    let root = root.and_then(|p| p.canonicalize().ok());
                    let trusted = trusted_location
                        && root
                            .as_ref()
                            .is_some_and(|p| self.settings.trust_source(p).is_some());
                    if let Some(ext) = self.vscode_extensions.iter().find(|e| {
                        e.id == extension
                            && self.settings.vscode.enabled(&e.id)
                            && e.available(trusted)
                    }) {
                        if ext.provides_language() {
                            let Some(root) = root else {
                                continue;
                            };
                            let detached = self.language_servers.activate_extension(
                                ext,
                                root,
                                trusted,
                                &self.settings.vscode,
                            );
                            if !detached.is_empty() {
                                let mut reopen = Vec::new();
                                for doc in self.documents.values_mut().filter(|doc| {
                                    doc.services
                                        .buffers
                                        .iter()
                                        .any(|buffer| detached.contains(&buffer.session()))
                                }) {
                                    doc.clear_language_server(None, cx);
                                    reopen.push(doc.id);
                                }
                                for id in reopen {
                                    self.enable_language_server(id, cx);
                                }
                            }
                        } else if (trusted || !self.vscode_host.trusted)
                            && ext.available(self.vscode_host.trusted)
                            && let Err(error) = self.vscode_host.activate(
                                &self.settings.vscode,
                                &self.vscode_extensions,
                                &extension,
                            )
                        {
                            self.report_extension_error(format!("{extension}: {error:#}"));
                        }
                    }
                }
                Message::VsCode(event) => self.handle_vscode(event, window, cx),
                Message::ExtensionReply {
                    target: Some(id), ..
                } if self.tab_position(id).is_none() => continue,
                Message::ExtensionReply {
                    origin,
                    notify,
                    opening,
                    files,
                    target,
                    extension,
                    command,
                    title,
                    result,
                } => match result {
                    Err(e) => {
                        self.extension_logs.append(&extension, &e.to_string());
                        self.error(format!("Extension: {e}"), cx);
                    }
                    Ok(reply) => {
                        if let (Some((id, location)), Some(path)) = (origin, reply.navigate) {
                            let pane = &self.panes[self.active];
                            if pane.tabs[pane.active].id() == id
                                && self.pane_location(self.active) == location
                            {
                                match self.resolve_directory(&path, true) {
                                    Ok(path) => self.open_panel_location(
                                        self.active,
                                        path,
                                        false,
                                        window,
                                        cx,
                                    ),
                                    Err(error) => self.error(error, cx),
                                }
                            }
                        }
                        if let Some(message) = reply.message {
                            self.extension_logs.append(&extension, &message);
                            self.status = message;
                        }
                        if notify {
                            for c in reply.refresh {
                                for id in self.guest_tabs(&extension, &c) {
                                    if reply.listing.is_some() && target == Some(id) {
                                        continue;
                                    }
                                    self.invoke_listing(id, None, false);
                                }
                            }
                        }
                        if let Some(v) = reply.listing {
                            let existing = target
                                .or_else(|| self.guest_tabs(&extension, &command).first().copied());
                            let next = match crate::virtual_panel::Listing::from_guest(
                                extension, command, title, v, &files,
                            ) {
                                Ok(list) => list,
                                Err(e) => {
                                    self.error(format!("Extension: {e}"), cx);
                                    continue;
                                }
                            };
                            if let Some(id) = existing {
                                if let Some((p, i)) = self.tab_position(id)
                                    && let TabContent::Listing { snapshot, .. } =
                                        &mut self.panes[p].tabs[i].content
                                {
                                    snapshot.update_guest(next);
                                    if opening {
                                        self.set_tab(p, i, window, cx);
                                    }
                                }
                            } else {
                                let p = 1 - self.active;
                                let id = self.id();
                                let i = self.panes[p].tabs.len();
                                self.panes[p]
                                    .tabs
                                    .push(Tab::new(TabContent::Listing { id, snapshot: next }));
                                self.set_tab(p, i, window, cx);
                            }
                            cx.notify();
                            continue;
                        }
                        if let Some(node) = reply.panel {
                            let existing = if let Some(target) = target {
                                let Some(position) = self.tab_position(target) else {
                                    continue;
                                };
                                Some(position)
                            } else {
                                self.panes.iter().enumerate().find_map(|(pane, tabs)| {
                                    tabs.tabs
                                        .iter()
                                        .position(|tab| {
                                            matches!(&tab.content, TabContent::Panel {
                                                extension: e, command: c, ..
                                            } if e == &extension && c == &command)
                                        })
                                        .map(|index| (pane, index))
                                })
                            };
                            if let Some((p, i)) = existing {
                                if let TabContent::Panel { node: n, .. } =
                                    &mut self.panes[p].tabs[i].content
                                {
                                    *n = node;
                                }
                                self.panes[p].active = i;
                                self.focus_pane(p, window, cx);
                            } else {
                                let id = self.id();
                                let pane = 1 - self.active;
                                self.panes[pane].tabs.push(Tab::new(TabContent::Panel {
                                    id,
                                    title,
                                    extension,
                                    command,
                                    node,
                                }));
                                self.panes[pane].active = self.panes[pane].tabs.len() - 1;
                                self.focus_pane(pane, window, cx);
                            }
                        }
                    }
                },
            }
        }
        self.refresh_visible_listings();
        let ready = self
            .pending_watch
            .iter()
            .filter(|(_, t)| t.elapsed() > Duration::from_millis(100))
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        for id in ready {
            self.pending_watch.remove(&id);
            self.reload_directory(id, false);
            changed = true;
        }
        let mut settled = None;
        let mut focus_conflict = false;
        let mut removed = vec![];
        let mut moves = Vec::new();
        let mut preparation = None;
        let mut changes = vec![];
        let mut prepare_change = None;
        if self.modal.is_none() && self.error_messages.is_empty() {
            for _ in 0..100 {
                let Some((operation_id, event)) = self.operation.poll() else {
                    break;
                };
                changed = true;
                match event {
                    OperationEvent::RemovedSource(path) => removed.push(path),
                    OperationEvent::PrepareChange(kind, path, ready) => {
                        prepare_change = Some((kind, path, ready));
                        break;
                    }
                    OperationEvent::Committed(kind, path, edits) => {
                        changes.push((kind, path, edits))
                    }
                    OperationEvent::PrepareLocalMove {
                        source,
                        destination,
                        ready,
                    } => {
                        preparation = Some((source, destination, ready));
                        break;
                    }
                    OperationEvent::LocalMoveCommitted {
                        source,
                        destination,
                        edits,
                    } => moves.push((source, destination, edits)),
                    OperationEvent::Conflict {
                        source,
                        destination,
                        reply,
                    } => {
                        if self
                            .operation
                            .active()
                            .is_some_and(|op| op.token.is_cancelled())
                        {
                            let _ = reply.send(ConflictResolution::Cancel);
                            continue;
                        }
                        self.palette_cursor = 0;
                        self.modal = Some(Modal::Conflict {
                            source,
                            destination,
                            reply,
                        });
                        focus_conflict = true;
                        break;
                    }
                    #[cfg(windows)]
                    OperationEvent::DeleteLocked {
                        path,
                        message,
                        lockers,
                        reply,
                    } => {
                        if self
                            .operation
                            .active()
                            .is_some_and(|op| op.token.is_cancelled())
                        {
                            continue;
                        }
                        self.modal = Some(Modal::DeleteLocked {
                            path,
                            message,
                            lockers,
                            reply,
                            confirm: None,
                        });
                        focus_conflict = true;
                        break;
                    }
                    OperationEvent::Settled(result) => {
                        settled = Some((operation_id, result));
                        break;
                    }
                    _ => {}
                }
            }
        }
        for (kind, path, edits) in changes {
            self.committed_change(kind, &path, edits, window, cx);
        }
        if let Some((kind, path, ready)) = prepare_change {
            self.prepare_change(kind, &path, ready, cx);
        }
        for (source, destination, edits) in moves {
            removed.push(Location::from(source.as_path()));
            self.local_file_moved(&source, &destination, edits, window, cx);
        }
        self.forget_moved(&removed, cx);
        if let Some((source, destination, ready)) = preparation {
            self.prepare_local_move(&source, &destination, ready, cx);
        }
        if focus_conflict {
            self.focus_modal(window, cx);
        }
        if let Some((id, result)) = settled
            && let Some(operation) = self.operation.settle(id)
        {
            let cancelled = operation.token.is_cancelled();
            match result {
                Ok(_) if cancelled => self.status = OPERATION_CANCELLED.into(),
                Ok(target) => {
                    self.status = "Operation completed".into();
                    if let Some(target) = target {
                        self.follow_operation(operation.kind, target, window, cx);
                    }
                }
                Err(error) if operation_was_cancelled(&error, cancelled) => {
                    self.status = OPERATION_CANCELLED.into();
                }
                Err(error) => {
                    #[cfg(any(windows, target_os = "macos"))]
                    self.taskbar.failed();
                    self.report_error(format!("{} Failed", operation.kind.title()), &error, cx)
                }
            }
            self.refresh_all();
            self.reconnect_remote_editors(cx);
            if self.quit_pending && self.error_messages.is_empty() {
                self.finish_close_window(window, cx);
                return;
            }
            self.quit_pending = false;
            self.focus_pane(self.active, window, cx);
        }
        #[cfg(any(windows, target_os = "macos"))]
        {
            let waiting = matches!(
                self.modal,
                Some(Modal::Conflict { .. } | Modal::ArchivePassword { .. })
            );
            #[cfg(windows)]
            let waiting = waiting || matches!(self.modal, Some(Modal::DeleteLocked { .. }));
            let file = self
                .operation
                .active()
                .filter(|op| !op.token.is_cancelled())
                .map(|op| crate::taskbar::FileProgress {
                    fraction: op.fraction,
                    waiting,
                });
            let jobs = self.taskbar.jobs(foreground, &self.terminals, file);
            #[cfg(windows)]
            self.taskbar.sync(window, jobs);
            #[cfg(target_os = "macos")]
            crate::taskbar::dock::update(self.window_id, Some(jobs));
        }
        self.poll_updates(window, cx);
        self.poll_linked_editing(cx);
        self.check_node_prompt(window, cx);
        if let Some(pending) = self.vscode_host.expire() {
            self.report_vscode_error(
                &pending.extension,
                &pending.command,
                anyhow::anyhow!("Command timed out"),
                cx,
            );
        }
        self.filesystems.archive_passwords.expire();
        if matches!(self.modal.as_ref(), Some(Modal::ArchivePassword { request, .. }) if request.cancel.is_cancelled())
        {
            self.close_modal(window, cx);
            changed = true;
        }
        if self.modal.is_none() && self.error_messages.is_empty() && !self.quit_pending {
            while let Some(request) = self.password_requests.pop_front() {
                if request.cancel.is_cancelled() {
                    continue;
                }
                let input = cx.new(|cx| InputState::new(window, cx).masked(true));
                self.modal = Some(Modal::ArchivePassword { request, input });
                self.focus_modal(window, cx);
                changed = true;
                break;
            }
        }
        if self.overlay_visible() && !self.overlay_focus.contains_focused(window, cx) {
            self.focus_modal(window, cx);
        }
        self.sync_previews(window, cx);
        if self
            .terminals
            .iter()
            .any(|t| t.dirty.swap(false, Ordering::Relaxed))
        {
            changed = true;
        }
        let logs_changed = if matches!(self.modal, Some(Modal::ExtensionLogs)) {
            let revision = self.extension_logs.revision();
            let changed = self.extension_log_revision != revision;
            self.extension_log_revision = revision;
            changed
        } else {
            false
        };
        if logs_changed
            && self.extension_log_scroll.offset().y + self.extension_log_scroll.max_offset().y
                <= px(4.)
        {
            self.extension_log_scroll.scroll_to_bottom();
        }
        self.update_semantic_highlights(window, cx);
        self.update_inlay_hints(window, cx);
        self.update_lenses(window, cx);
        changed |= self.update_signature(false, window, cx);
        changed |= self.update_quick_actions(window, cx);
        if changed || logs_changed {
            cx.notify();
            window.refresh();
        }
    }
}
struct InactiveEditor {
    input: Entity<EditorState>,
    diagnostics: DiagnosticDecorations,
}

pub(crate) struct Document {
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
    saved: ContentHash,
    settings_draft_root: Option<PathBuf>,
    language_override: Option<String>,
    detected_language: Option<String>,
    untitled: Option<(String, String)>,
    remote_edit: Option<RemoteDocument>,
    version: u64,
    saved_version: u64,
    pub readonly: bool,
    forced_text: bool,
    line_wrap: Option<bool>,
    editor_options: extension_documents::Options,
    line_numbers: bool,
    pub saving: bool,
    edited: bool,
    last_disk_revision: Option<DiskRevision>,
    pub reload_error: Option<String>,
    pub services: lsp::Services,
    editing: language_editing::Editing,
    typescript: Option<crate::typescript::Selection>,
    pub lsp_status: Option<String>,
    pub restricted_folder: Option<PathBuf>,
    pub _subscription: Subscription,
}

impl Document {
    pub(crate) fn requested_language(&self) -> Option<&str> {
        self.language_override
            .as_deref()
            .or(self.detected_language.as_deref())
    }
    pub(crate) fn vim_label(&self) -> &'static str {
        self.vim.label()
    }

    fn can_reload(&self) -> bool {
        !self.edited && !self.saving
    }

    fn reload(&mut self, update: TextUpdate, window: &mut Window, cx: &mut App) {
        let TextUpdate {
            text,
            hash,
            appended_lines,
        } = update;
        let text: SharedString = text.into();
        for editor in std::iter::once(&self.input).chain(self.inactive_editor()) {
            editor.update(cx, |editor, cx| {
                let cursor = CursorPosition::capture(editor);
                let last = editor.text().offset_to_position(editor.text().len()).line;
                let last_content_line = if editor.text().line_len(last as usize) == 0 {
                    last.saturating_sub(1)
                } else {
                    last
                };
                let follow = appended_lines
                    && editor.selected_range().is_empty()
                    && editor.cursor_position().line >= last_content_line;
                editor.set_value(text.clone(), window, cx);
                if follow {
                    let end = editor.text().len();
                    editor.set_selected_range(end..end, cx);
                    cursor.restore_scroll(editor, cx);
                    editor.set_scroll_y_f64(-f64::from(f32::MAX), cx);
                } else {
                    cursor.restore(editor, cx);
                }
            });
        }
        self.saved = hash;
        self.clear_diagnostic_decorations(cx);
    }

    fn enable_editing(&mut self) -> anyhow::Result<()> {
        anyhow::ensure!(
            self.untitled.is_some() || self.path.editable() || self.remote_edit.is_some(),
            "The S3 server did not provide a usable ETag for editing."
        );
        self.readonly = false;
        Ok(())
    }

    pub(crate) fn inactive_editor(&self) -> Option<&Entity<EditorState>> {
        self.inactive_view.as_ref().map(|view| &view.input)
    }

    fn diagnostic_styles(&self, cx: &App) -> DiagnosticStyles {
        self.services
            .primary()
            .and_then(|buffer| {
                let diagnostics = buffer.diagnostics();
                diagnostics
                    .as_ref()
                    .map(|set| DiagnosticStyles::new(self.input.read(cx).text(), set, cx))
            })
            .unwrap_or_default()
    }

    fn refresh_diagnostic_decorations(&mut self, cx: &mut App) {
        let styles = self.diagnostic_styles(cx);
        if let Some(view) = &mut self.inactive_view {
            view.diagnostics.set(&view.input, styles.clone(), cx);
        }
        self.diagnostics.set(&self.input, styles, cx);
    }

    fn clear_diagnostic_decorations(&mut self, cx: &mut App) {
        self.diagnostics.clear(cx);
        if let Some(view) = &mut self.inactive_view {
            view.diagnostics.clear(cx);
        }
    }

    fn clear_language_server(&mut self, status: Option<String>, cx: &mut App) {
        self.services.clear();
        self.refresh_editing(cx);
        self.restricted_folder = None;
        self.lsp_status = status;
        self.input.update(cx, |state, cx| {
            state.dismiss_lsp_overlays(cx);
            let lsp = state.lsp_mut();
            lsp.completion_provider = None;
            lsp.hover_provider = None;
            lsp.definition_provider = None;
            lsp.code_action_providers.clear();
            lsp.show_definition = None;
            cx.notify();
        });
        self.clear_diagnostic_decorations(cx);
    }

    pub fn dirty(&self) -> bool {
        !self.readonly && self.version != self.saved_version
    }

    fn reconcile_saved_text(&mut self, cx: &App) -> bool {
        if !self.dirty() {
            return false;
        }
        let text = self.input.read(cx).text();
        let matches = if self.codec == Default::default() {
            self.saved.matches_chunks(text.len(), text.chunks())
        } else {
            self.codec
                .encode(&text.to_string())
                .is_ok_and(|bytes| ContentHash::new(&bytes) == self.saved)
        };
        if !matches {
            return false;
        }
        self.saved_version = self.version;
        true
    }
}
pub(crate) enum TabContent {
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
    fn closes_on_escape(&self) -> bool {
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
            Self::Marketplace(id) => *id,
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
    navigation: navigation::NavigationHistory,
    pub content: TabContent,
    pub preview: bool,
    pub preview_source: Option<u64>,
    // Return focus survives pinning. Only preview_source follows selection.
    opposite_file: Option<OppositeFile>,
    id: u64,
    load_request: u64,
    preview_path: Option<Location>,
    source_position: Option<lsp_types::Position>,
    draft: Option<Box<workspace::TextDraft>>,
    pending_view: Option<(bool, Option<ByteViewMode>)>,
    previous_preview: Option<PreviousPreview>,
}

struct OppositeFile {
    source: u64,
    modified: bool,
}

struct PreviousPreview {
    content: TabContent,
    deadline: Instant,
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
    fn with_id(id: u64, content: TabContent) -> Self {
        Self {
            id,
            ..Self::new(content)
        }
    }
    pub fn make_permanent(&mut self) {
        self.preview = false;
        self.preview_source = None;
    }
    fn return_source(&self) -> Option<u64> {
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
    fn mark_edited(&mut self) {
        if let Some(edit) = &mut self.opposite_file {
            edit.modified = true;
        }
        self.make_permanent();
    }
    fn follows_changed_file(&self, source: u64, path: &Option<Location>) -> bool {
        self.preview && self.preview_source == Some(source) && &self.preview_path != path
    }
    fn is_definition_preview(&self) -> bool {
        self.preview && self.preview_source.is_none()
    }
    fn begin_preview_load(&mut self, path: Option<Location>, request: u64, now: Instant) {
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
    fn accepts_load(&self, request: u64) -> bool {
        self.load_request == request
    }
}
pub(crate) struct Pane {
    pub tabs: Vec<Tab>,
    pub active: usize,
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

#[path = "processes.rs"]
mod processes;
#[path = "recovery.rs"]
mod recovery;
#[path = "temporary.rs"]
mod temporary;
impl Pane {
    fn restore_tabs(saved: SavedPane, next_id: &mut u64, workspace: Option<&Workspace>) -> Self {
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
                SavedTab::Processes => Tab::new(TabContent::Listing {
                    id,
                    snapshot: crate::virtual_panel::Listing::process_table(),
                }),
                SavedTab::NamedCollection { id: key } => {
                    let Some(snapshot) = workspace.and_then(|ws| {
                        ws.with_db(|db| crate::virtual_panel::Listing::load_named(db, key))
                    }) else {
                        continue;
                    };
                    Tab::new(TabContent::Listing { id, snapshot })
                }
                SavedTab::Temporary { entries } => Tab::new(TabContent::Listing {
                    id,
                    snapshot: crate::virtual_panel::Listing::restored_collection(entries),
                }),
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
        Self { tabs, active }
    }

    #[cfg(test)]
    fn restore(paths: &[SavedLocation], active: usize, next_id: &mut u64) -> Self {
        Self::restore_tabs(
            SavedPane {
                tabs: paths.iter().cloned().map(SavedTab::directory).collect(),
                active,
            },
            next_id,
            None,
        )
    }

    fn insert_after_active(&mut self, tab: Tab) {
        let index = (self.active + 1).min(self.tabs.len());
        self.tabs.insert(index, tab);
        self.active = index;
    }

    fn remove_tab(&mut self, index: usize) -> Tab {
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

    fn reorder_tab(&mut self, from: usize, slot: usize) -> usize {
        let slot = slot - usize::from(slot > from);
        let tab = self.tabs.remove(from);
        self.tabs.insert(slot, tab);
        slot
    }

    // Quick View initially leaves focus in the file list. Escape works
    // from either side, but never closes a hidden preview.
    fn visible_opposite_file(panes: &[Pane; 2], focused: usize) -> Option<(usize, u64)> {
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

    fn opposite_tab(&self, opposite: &Pane) -> usize {
        self.tabs
            .get(self.active)
            .and_then(Tab::return_source)
            .and_then(|source| opposite.tabs.iter().position(|tab| tab.id() == source))
            .unwrap_or(opposite.active)
    }
    fn show_file_preview(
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

    fn activate_preview(&mut self, index: usize, after: Option<u64>) {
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
#[derive(Clone)]
pub(crate) enum PromptKind {
    SaveAlias(Location),
    SaveCollection,
    ForgetCollection(i64, String),
    CloseTerminal(u64),
    Terminate {
        identity: dotdir_provider_api::processes::Identity,
        force: bool,
    },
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
        install: bool,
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
        kind: PromptKind,
        title: String,
        description: String,
    },
    Palette,
    CreateArchive(ArchiveDialog),
    ArchivePassword {
        request: PasswordRequest,
        input: Entity<InputState>,
    },
    QuickPick {
        request: vscode::QuickPick,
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

#[derive(PartialEq)]
struct PanelPosition {
    directory: u64,
    cursor: usize,
    first: usize,
    columns: usize,
    scroll_x: f32,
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

#[path = "document_store.rs"]
mod document_store;

pub(crate) struct DotDir {
    pub mnemonics: crate::mnemonics::DialogMnemonics,
    pub focus: FocusHandle,
    pub terminal_focus: FocusHandle,
    pub modal_focus: FocusHandle,
    pub overlay_focus: FocusHandle,
    pub panes: [Pane; 2],
    pub tab_strip_scrolls: [TabStripScroll; 2],
    pub(crate) file_press: Option<crate::panels::FilePress>,
    pub(crate) file_tab_hover: Option<crate::panels::TabHover>,
    pub panel_scrolls: HashMap<u64, ColumnScroll>,
    redraw_deadline: Option<Instant>,
    pub(crate) split_unsaved: bool,
    pub(crate) workspace: Workspace,
    window_id: u64,
    window_handle: AnyWindowHandle,
    placement: WindowPlacement,
    draft_due: Option<Instant>,
    session_changed_at: Option<Instant>,
    last_panel_positions: [Option<PanelPosition>; 2],
    shared_revision: u64,
    appearance_revision: u64,
    extension_policy: std::sync::Arc<crate::policy::Snapshot>,
    extensions_revision: u64,
    pub folder_sizes: FolderSizes,
    pub active: usize,
    pub documents: document_store::DocumentStore<Document>,
    pub settings: Settings,
    pub settings_path: PathBuf,
    pub last_window_activity: std::rc::Rc<std::cell::Cell<Instant>>,
    pub palette: Palette,
    pub color_theme_name: Option<String>,
    pub icon_theme: Option<Arc<IconTheme>>,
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
    pub move_options: CopyOptions,
    pub copy_multiple: bool,
    pub mkdir_multiple: bool,
    /// "Don't ask again" state of the run-program confirmation.
    pub skip_run_confirmation: bool,
    /// Folders the user chose not to trust in this session; not asked again.
    last_trust_path: Option<PathBuf>,
    next_trust_check: Instant,
    declined_trust: std::collections::HashSet<PathBuf>,
    /// A folder to ask about trusting once the window can show a dialog.
    trust_prompt: Option<PathBuf>,
    pub copy_use_filter: bool,
    pub copy_filter: Entity<InputState>,
    pub modal_dropdown_open: Option<&'static str>,
    pub(crate) path_input: Option<PathInput>,
    pub terminals: Vec<Terminal>,
    terminal_bridge: extension_terminals::Bridge,
    #[cfg(any(windows, target_os = "macos"))]
    taskbar: crate::taskbar::Taskbar,
    pub terminal_active: usize,
    pub terminal_scroll: TabStripScroll,
    pub terminal_visible: bool,
    pub panels_visible: bool,
    pub extensions: Vec<LoadedExtension>,
    declared_aliases: named_folders::Aliases,
    pub(crate) terminal_cursor_hidden: bool,
    terminal_cursor_since: Instant,
    pub(crate) line_state: command_line::State,
    extension_generation: u64,
    extension_host: Option<ExtensionHost>,
    grammars: crate::textmate::Grammars,
    viewer_hints: HashMap<Location, crate::detection::Hint>,
    pub config_catalog: Arc<crate::configuration::Catalog>,
    pub node_ui: node_ui::State,
    pub vscode_extensions: Vec<vscode::Extension>,
    keymaps: crate::keymaps::Keymaps,
    palette_editor_focus: bool,
    pub(crate) palette_bindings: HashMap<String, KeyBinding>,
    shortcut_editor_state: (bool, bool),
    activation_scan: Option<ActivationScan>,
    vscode_host: vscode::Host,
    vscode_language_command: Option<(u64, u64)>,
    language_servers: LanguageServers,
    pub hover: HoverHints,
    pub(crate) keystrokes: PresentationKeystrokes,
    signature: editor_assistance::SignatureState,
    semantic_views: HashMap<EntityId, semantic_highlights::View>,
    lens_views: HashMap<EntityId, code_lenses::View>,
    inlay_views: HashMap<EntityId, inlay_hints::View>,
    pub(crate) quick_actions: QuickActions,
    pending_navigation: [Option<(u64, navigation::NavigationHistory)>; 2],
    project_revisions: HashMap<PathBuf, DiskRevision>,
    next_project_poll: Option<Instant>,
    settings_jump: [Option<(u64, crate::configuration::Target)>; 2],
    source_jump: [Option<(u64, lsp_types::Position)>; 2],
    pub extension_errors: Vec<String>,
    pub extension_logs: ExtensionLogs,
    filesystems: Filesystems,
    password_requests: VecDeque<PasswordRequest>,
    pub extension_log_scroll: ScrollHandle,
    extension_log_revision: u64,
    pub(crate) market: open_vsx::Market,
    pub(crate) market_search_task: Option<Task<()>>,
    pub find: references::text_search::Form,
    pub status: String,
    pub tx: mpsc::Sender<Message>,
    rx: mpsc::Receiver<Message>,
    pub watcher: Option<FsWatcher>,
    pub pending_watch: HashMap<u64, Instant>,
    pub next_id: u64,
    pub open_request: [u64; 2],
    pending_extensions: std::collections::VecDeque<PendingExtension>,
    processes: processes::State,
    pub last_typeahead: Instant,
    pub typeahead: String,
    shift_selection: Option<ShiftSelection>,
    pub _subscriptions: Vec<Subscription>,
    pub shutting_down: bool,
    pub quit_pending: bool,
    exit_focus: Option<FocusHandle>,
}
impl DotDir {
    pub fn new(
        workspace: Workspace,
        session: WindowSession,
        extra: Option<TabContent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let shared = workspace.snapshot();
        let mut settings = shared.settings;
        session.apply_layout(&mut settings);
        let placement = WindowPlacement::capture(window, cx);
        let (tx, rx) = mpsc::channel();
        let password_tx = tx.clone();
        let passwords =
            ArchivePasswords::new(settings.archive_password_cache_minutes, move |request| {
                let _ = password_tx.send(Message::ArchivePassword(request));
            });
        let lsp_tx = tx.clone();
        let settings_path = workspace.settings_path();
        let extension_logs = workspace.logs();
        let language_servers = LanguageServers::new(
            settings_path
                .parent()
                .unwrap_or(Path::new("."))
                .to_path_buf(),
            extension_logs.clone(),
            move |notice| {
                let _ = lsp_tx.send(Message::Lsp(notice));
            },
        );
        let watch_tx = tx.clone();
        let watcher = FsWatcher::new(Arc::new(move |id, _, _| {
            if let Ok(id) = id.parse() {
                let _ = watch_tx.send(Message::Watch(id));
            }
        }))
        .ok();
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let command_line = cx.new(|cx| {
            TextareaState::new(window, cx)
                .soft_wrap(false)
                .submit_on_enter(true)
        });
        let market_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search extensions"));
        let dialog_input = cx.new(|cx| InputState::new(window, cx));
        let copy_filter =
            cx.new(|cx| InputState::new(window, cx).placeholder("e.g. *.rs or src/**/*.rs"));
        let jump_input = cx.new(|cx| InputState::new(window, cx).placeholder("Type filename…"));
        let search_content = cx.new(|cx| InputState::new(window, cx).placeholder("Search text"));
        let subscriptions = vec![
            Self::observe_presentation_keystrokes(window, cx),
            cx.subscribe_in(&market_input, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Change) && this.market_open() {
                    this.schedule_market_search(cx);
                    cx.notify();
                }
            }),
            Self::observe_prompt_keys(window,cx),
            Self::observe_vim_keys(window, cx),
            cx.subscribe_in(&command_line, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::Change | InputEvent::Blur) {
                    if let Some(t) = this.terminals.get_mut(this.terminal_active) {
                        t.prompt.edited();
                    }
                    cx.notify();
                }
                if matches!(event, InputEvent::PressEnter { shift: false, .. }) {
                    this.execute_shell(window, cx);
                }
            }),
            cx.subscribe_in(
                &dialog_input,
                window,
                |this, _, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => {}
                    InputEvent::Blur => {
                        if let Some(input) = &mut this.path_input { input.close(); cx.notify(); }
                    }
                    InputEvent::Change => {
                        let suggest = match &this.modal {
                            Some(Modal::Search) => this.dialog_input.read(cx).focus_handle(cx).is_focused(window),
                            Some(Modal::Prompt { kind: PromptKind::Transfer { .. } | PromptKind::Location
                                | PromptKind::Mkdir(_) | PromptKind::NewFile(_), .. }) => true,
                            _ => false,
                        };
                        if suggest && this.path_input.is_some() {
                            this.refresh_path_suggestions(false, false, window, cx);
                        }
                        this.palette_cursor = 0;
                        if matches!(this.modal, Some(Modal::Palette)) {
                            this.command_scroll = UniformListScrollHandle::new();
                        }
                        this.preview_highlighted_theme(cx);
                        this.update_symbol_search(window, cx);
                        cx.notify();
                        window.refresh();
                    }
                    _ => {}
                },
            ),
            cx.subscribe_in(&jump_input, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.select_jump_match(JumpStep::First, window, cx);
                }
            }),
            cx.subscribe_in(
                &search_content,
                window,
                |_, _, _: &InputEvent, window, cx| {
                    cx.notify();
                    window.refresh();
                },
            ),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    if matches!(&this.modal,Some(Modal::ExtensionPrompt(form)) if !form.state.ignore_focus_out) {this.close_modal(window,cx);}
                    this.end_shift_selection();
                    this.keystrokes.clear();
                }
                cx.notify();
            }),
            cx.observe_window_bounds(window, Self::remember_placement),
            cx.observe_window_display(window, Self::remember_placement),
            cx.on_release(|this, cx| {
                #[cfg(target_os = "macos")]
                crate::taskbar::dock::update(this.window_id, None);
                this.workspace.end_theme_preview(this.window_id, cx);
            }),
        ];
        let mut next_id = 1;
        let panes = session
            .panes
            .map(|pane| Pane::restore_tabs(pane, &mut next_id, Some(&workspace)));
        let cache = crate::profile::cache();
        let vscode_tx = tx.clone();
        let vscode_host = vscode::Host::new(
            cache.join("node"),
            settings_path.with_file_name(crate::state_db::FILENAME),
            extension_logs.clone(),
            move |event| {
                let _ = vscode_tx.send(Message::VsCode(event));
            },
        );
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |this, cx| {
                if this.shutting_down {
                    return true;
                }
                this.request_close_window(window, cx);
                false
            })
            .unwrap_or(true)
        });
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(33))
                    .await;
                if this
                    .update_in(cx, |this, window, cx| this.tick(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        Self::monitor_text_files(window, cx);
        let mut this = Self {
            mnemonics: Default::default(),
            focus,
            terminal_focus: cx.focus_handle(),
            modal_focus: cx.focus_handle(),
            overlay_focus: cx.focus_handle(),
            panes,
            tab_strip_scrolls: Default::default(),
            file_press: None,
            file_tab_hover: None,
            panel_scrolls: HashMap::new(),
            redraw_deadline: None,
            split_unsaved: false,
            window_id: session.id,
            window_handle: window.window_handle(),
            find: references::text_search::Form::new(&workspace, settings.show_hidden, window, cx),
            workspace,
            placement,
            draft_due: None,
            session_changed_at: None,
            last_panel_positions: [None, None],
            shared_revision: shared.revision,
            appearance_revision: shared.appearance_revision,
            extension_policy: crate::policy::current(),
            extensions_revision: shared.extensions_revision,
            active: settings.active_pane,
            documents: Default::default(),
            palette: shared.palette,
            last_window_activity: std::rc::Rc::new(std::cell::Cell::new(Instant::now())),
            color_theme_name: shared.color_theme_name,
            icon_theme: shared.icon_theme,
            command_owner: None,
            command_line,
            dialog_input,
            jump_input,
            search_content,
            modal: None,
            floating: Default::default(),
            market_input,
            error_messages: VecDeque::new(),
            output_channels: Default::default(),
            output_view: None,
            transfers: Default::default(),
            reviews: vec![],
            extension_documents: Default::default(),
            command_router: Default::default(),
            interactions: Default::default(),
            decorations: vec![],
            native_git: Default::default(),
            file_decorations: Default::default(),
            extension_status: Default::default(),
            extension_progress: Default::default(),
            notifications: cx
                .new(|cx| gpui_kit::component::notification::NotificationList::new(window, cx)),
            palette_cursor: 0,
            command_scroll: UniformListScrollHandle::new(),
            theme_preview_task: None,
            mounted_roots: vec![],
            panel_menu_scroll: ScrollHandle::new(),
            operation: Default::default(),
            saving_file: None,
            copy_options: CopyOptions::default(),
            move_options: CopyOptions {
                copy_xattrs: true,
                ..Default::default()
            },
            copy_multiple: false,
            mkdir_multiple: false,
            skip_run_confirmation: false,
            last_trust_path: None,
            next_trust_check: Instant::now(),
            declined_trust: std::collections::HashSet::new(),
            trust_prompt: None,
            copy_use_filter: false,
            copy_filter,
            modal_dropdown_open: None,
            path_input: None,
            terminals: vec![],
            terminal_bridge: Default::default(),
            #[cfg(any(windows, target_os = "macos"))]
            taskbar: Default::default(),
            terminal_active: 0,
            terminal_scroll: Default::default(),
            terminal_visible: session.terminal_visible,
            panels_visible: session.panels_visible,
            extensions: vec![],
            declared_aliases: Default::default(),
            terminal_cursor_hidden: false,
            terminal_cursor_since: Instant::now(),
            line_state: Default::default(),
            extension_generation: 0,
            extension_host: None,
            grammars: Default::default(),
            viewer_hints: Default::default(),
            config_catalog: Default::default(),
            node_ui: Default::default(),
            vscode_extensions: vec![],
            keymaps: Default::default(),
            palette_editor_focus: false,
            palette_bindings: HashMap::new(),
            shortcut_editor_state: (false, false),
            activation_scan: None,
            vscode_host,
            vscode_language_command: None,
            language_servers,
            hover: HoverHints::default(),
            keystrokes: PresentationKeystrokes::default(),
            signature: Default::default(),
            semantic_views: HashMap::new(),
            lens_views: HashMap::new(),
            inlay_views: HashMap::new(),
            quick_actions: QuickActions::default(),
            pending_navigation: Default::default(),
            project_revisions: HashMap::new(),
            next_project_poll: Some(Instant::now()),
            settings_jump: [None, None],
            source_jump: [None, None],
            extension_errors: vec![],
            filesystems: {
                let mut filesystems = Filesystems::new(extension_logs.clone());
                filesystems.archive_passwords = Arc::new(passwords);
                filesystems
            },
            password_requests: VecDeque::new(),
            folder_sizes: FolderSizes::default(),
            extension_logs,
            extension_log_scroll: ScrollHandle::new(),
            extension_log_revision: 0,
            market: open_vsx::Market::default(),
            market_search_task: None,

            status: String::new(),
            tx,
            rx,
            watcher,
            pending_watch: HashMap::new(),
            next_id,
            open_request: [0; 2],
            pending_extensions: Default::default(),
            processes: Default::default(),
            last_typeahead: Instant::now(),
            typeahead: String::new(),
            shift_selection: None,
            settings_path,
            settings,
            _subscriptions: subscriptions,
            shutting_down: false,
            quit_pending: false,
            exit_focus: None,
        };
        this.restore_drafts(window, cx);
        this.load_extensions(cx);
        for id in this.documents.keys().copied().collect::<Vec<_>>() {
            this.enable_language_server(id, cx);
        }
        let ids = this
            .panes
            .iter()
            .flat_map(|p| &p.tabs)
            .filter_map(|tab| match &tab.content {
                TabContent::Directory(b) => Some(&b.columns),
                _ => None,
            })
            .flatten()
            .map(|d| d.id)
            .collect::<Vec<_>>();
        let active_directory = this.directory(this.active).map(|dir| dir.id);
        for id in ids {
            this.reload_directory(id, Some(id) == active_directory);
        }
        let files: Vec<_> = this
            .panes
            .iter()
            .enumerate()
            .flat_map(|(pane, panel)| {
                panel.tabs.iter().filter_map(move |tab| {
                    let TabContent::Pending {
                        path: Some(path), ..
                    } = &tab.content
                    else {
                        return None;
                    };
                    let (readonly, byte_mode) = tab.pending_view?;
                    Some((pane, tab.id(), path.clone(), readonly, byte_mode))
                })
            })
            .collect();
        for (pane, id, path, readonly, byte_mode) in files {
            this.open_file_into(
                pane,
                path,
                readonly,
                FileTab::Existing(id),
                byte_mode,
                window,
                cx,
            );
        }
        if let Some(content) = extra {
            let id = this.id();
            this.panes[this.active].insert_after_active(Tab::with_id(id, content));
        }
        this.restore_shells(window, cx);
        if this.terminal_visible && !this.ensure_terminal(cx) {
            this.terminal_visible = false;
            this.panels_visible = true;
        }
        this.focus_pane(this.active, window, cx);
        this
    }

    fn load_icon_choice(&mut self, path: PathBuf, id: Option<String>, cx: &mut Context<Self>) {
        let request = self.workspace.next_icon_request();
        self.status = "Loading file icon theme…".into();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Message::IconTheme(
                request,
                IconTheme::load(&path, id.as_deref()).map(Box::new),
            ));
        });
        cx.notify();
    }
    pub fn prompt_icon_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self
            .settings
            .icon_theme
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.prompt(
            PromptKind::IconTheme,
            "Load file icon theme",
            "Enter the extension folder containing package.json and its icon assets.".into(),
            value,
            window,
            cx,
        );
    }
    pub fn clear_icon_theme(&mut self, cx: &mut Context<Self>) {
        self.workspace.next_icon_request();
        if let Err(error) = self.workspace.set_icon_theme(None) {
            self.report_error("Could Not Set File Icons", &error, cx);
            return;
        }
        self.sync_workspace(cx);
        self.status = "Using built-in file icons".into();
        cx.notify();
    }

    pub fn prompt_color_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self
            .settings
            .color_theme
            .as_ref()
            .map(|source| source.path.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.prompt(
            PromptKind::ColorTheme,
            "Load VS Code Color Theme",
            "Enter a theme file or an unpacked VS Code extension folder.".into(),
            value,
            window,
            cx,
        );
    }

    pub(crate) fn choose_color_theme(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let mut sources = match &self.settings.color_theme {
            Some(source) if source.path == path => vec![source.clone()],
            _ => ThemeSource::discover(&path, self.settings.vscode.locale.as_deref())?,
        };
        if sources.len() == 1 {
            self.load_color_theme(sources.pop().unwrap(), cx);
        } else {
            self.show_preference_choices(
                "VS Code Color Themes",
                sources
                    .into_iter()
                    .map(appearance::PreferenceChoice::Color)
                    .collect(),
                window,
                cx,
            );
        }
        Ok(())
    }

    fn load_color_theme(&mut self, source: ThemeSource, cx: &mut Context<Self>) {
        let request = self.workspace.next_color_request();
        self.status = "Loading color theme…".into();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Message::ColorTheme(
                request,
                ImportedTheme::load(source).map(Box::new),
            ));
        });
        cx.notify();
    }

    pub fn use_builtin_theme(&mut self, builtin: crate::theme::Builtin, cx: &mut Context<Self>) {
        self.workspace.next_color_request();
        if let Err(error) = self
            .workspace
            .use_color_theme(ImportedTheme::builtin(builtin), cx)
        {
            self.report_error("Could Not Set Color Theme", &error, cx);
            return;
        }
        self.sync_workspace(cx);
        cx.notify();
    }

    pub(crate) fn update_shared_settings(
        &mut self,
        update: impl FnOnce(&mut Settings),
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        self.workspace.update_settings(update)?;
        self.sync_workspace(cx);
        Ok(())
    }

    pub(crate) fn reload_shared_extensions(&mut self, cx: &mut Context<Self>) {
        self.workspace.extensions_changed();
        self.sync_workspace(cx);
        cx.notify();
    }

    fn sync_workspace(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(shared) = self.workspace.changes_since(self.shared_revision) else {
            return false;
        };
        self.shared_revision = shared.revision;
        let profiles_changed =
            self.settings.remote_connections != shared.settings.remote_connections;
        let vscode_changed = self
            .settings
            .vscode
            .requires_host_reload(&shared.settings.vscode);
        let cache_changed = self.settings.archive_password_cache_minutes
            != shared.settings.archive_password_cache_minutes;
        let revoked = self
            .settings
            .trusted_folders
            .iter()
            .any(|root| !shared.settings.trusted_folders.contains(root));
        // Recency changes reorder grants without changing permissions.
        let trust_changed =
            revoked || self.settings.trusted_folders.len() != shared.settings.trusted_folders.len();
        if trust_changed {
            self.trust_transition(&shared.settings, revoked);
        }
        self.settings.ui_font_family = shared.settings.ui_font_family;
        self.settings.toolbar = shared.settings.toolbar;
        self.settings.panel_wheel_sensitivity = shared.settings.panel_wheel_sensitivity;
        self.settings.viewer_presentations = shared.settings.viewer_presentations;
        self.settings.theme = shared.settings.theme;
        let keymap_changed = self.settings.keymap != shared.settings.keymap;
        self.settings.keymap = shared.settings.keymap;
        if self.settings.vim_mode != shared.settings.vim_mode {
            self.settings.vim_mode = shared.settings.vim_mode;
            for doc in self.documents.values_mut() {
                doc.vim = Default::default();
            }
        }
        self.settings.color_theme = shared.settings.color_theme;
        self.settings.icon_theme = shared.settings.icon_theme;
        self.settings.icon_theme_id = shared.settings.icon_theme_id;
        self.settings.archive_password_cache_minutes =
            shared.settings.archive_password_cache_minutes;
        self.settings.confirm_run_programs = shared.settings.confirm_run_programs;
        self.settings.trusted_folders = shared.settings.trusted_folders;
        self.settings.trust_usage = shared.settings.trust_usage;
        if self.settings.path_aliases != shared.settings.path_aliases {
            self.line_state.invalidate();
        }
        self.settings.path_aliases = shared.settings.path_aliases;
        self.settings.remote_connections = shared.settings.remote_connections;
        let script_enablement_changed = self
            .config_catalog
            .packaged_script_ids
            .iter()
            .any(|id| self.settings.vscode.enabled(id) != shared.settings.vscode.enabled(id));
        let rediscover = self.settings.vscode.locale != shared.settings.vscode.locale
            || self.settings.vscode.enabled != shared.settings.vscode.enabled
            || self.settings.vscode.node != shared.settings.vscode.node;
        let user_settings_changed =
            self.settings.vscode.configuration != shared.settings.vscode.configuration;
        let command_runtime_changed = rediscover;
        let layers = std::mem::take(&mut self.settings.vscode.project_layers);
        if user_settings_changed
            || trust_changed
            || self.settings.vscode.workspaces != shared.settings.vscode.workspaces
        {
            self.invalidate_semantic_highlights(cx);
        }
        if self.settings.vscode.workspaces != shared.settings.vscode.workspaces {
            self.project_revisions.clear();
        }
        if self.settings.vscode.configuration.get("files.hotExit")
            != shared.settings.vscode.configuration.get("files.hotExit")
        {
            self.draft_due = Some(Instant::now());
        }
        let resort = self.settings.vscode.workspaces != shared.settings.vscode.workspaces
            || file_rules::KEYS.iter().any(|k| {
                self.settings.vscode.configuration.get(*k)
                    != shared.settings.vscode.configuration.get(*k)
            });
        self.settings.vscode = shared.settings.vscode;
        self.settings.vscode.project_layers = layers;
        if resort {
            self.refresh_directories(|_| true)
        }
        self.icon_theme = shared.icon_theme;
        if self.appearance_revision != shared.appearance_revision {
            self.appearance_revision = shared.appearance_revision;
            self.palette = shared.palette;
            self.color_theme_name = shared.color_theme_name;
            self.refresh_diagnostic_decorations(cx);
            self.refresh_grammar_highlighters(cx);
            self.dismiss_hover(cx);
        }
        if cache_changed {
            self.filesystems
                .archive_passwords
                .set_minutes(self.settings.archive_password_cache_minutes);
        }
        if self.extensions_revision != shared.extensions_revision || script_enablement_changed {
            self.extensions_revision = shared.extensions_revision;
            self.extension_errors.clear();
            self.load_extensions(cx);
            self.refresh_provider_directories();
            self.refresh_market_installed();
            self.refresh_vscode_language_servers(cx);
        } else {
            if profiles_changed {
                self.refresh_remote_connections();
                self.reconnect_remote_editors(cx);
            }
            if vscode_changed || trust_changed {
                if rediscover {
                    self.load_vscode_extensions(
                        &self.settings_path.with_file_name("extensions"),
                        cx,
                    );
                }
                if !rediscover && user_settings_changed {
                    for id in self.documents.keys().copied().collect::<Vec<_>>() {
                        self.refresh_detected_language(id, cx);
                    }
                }
                if command_runtime_changed || trust_changed {
                    self.reset_vscode_host();
                } else if let Some(root) = self.vscode_host.workspace() {
                    let values = self.settings.vscode.initial_layer(root);
                    let _ = self.vscode_host.refresh_configuration(values);
                }
                self.refresh_vscode_language_servers(cx);
            }
            if keymap_changed || rediscover {
                self.bind_extension_shortcuts(cx);
            }
        }
        if user_settings_changed {
            self.language_servers
                .user_configuration_changed(&self.settings.vscode.configuration);
            self.language_servers
                .configure_typescript(&self.config_catalog, &self.settings.vscode);
            self.refresh_typescript_modes(cx);
        }
        if user_settings_changed
            && let Err(error) = self
                .vscode_host
                .refresh_user_configuration(&self.settings.vscode)
        {
            self.report_extension_error(format!("{error:#}"));
        }
        if trust_changed {
            self.activation_scan = None;
            self.check_extension_workspace(cx);
        }
        if revoked {
            self.trust_prompt = None;
        }
        true
    }

    fn refresh_diagnostic_decorations(&mut self, cx: &mut App) {
        for doc in self.documents.values_mut() {
            doc.refresh_diagnostic_decorations(cx);
        }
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
    fn opposite_archive_destination(&self) -> Option<&Location> {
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
        match self.panes[self.active]
            .tabs
            .get(self.panes[self.active].active)
            .map(|tab| &tab.content)
        {
            Some(TabContent::Document(id)) => Some(*id),
            _ => None,
        }
    }

    fn active_file_path(&self) -> Option<&Location> {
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
                .map(|doc| (&doc.path, doc.saving, doc.dirty())),
            TabContent::Hex { path, view, .. } => {
                let buffer = view.read(cx).buffer.read(cx);
                Some((path, buffer.saving, buffer.dirty()))
            }
            _ => None,
        }
    }
    pub fn reload(&mut self, id: u64) {
        self.reload_directory(id, true);
    }

    fn reload_directory(&mut self, id: u64, interactive: bool) {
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
            d.loading = true;
            let generation = d.generation;
            let path = d.path.clone();
            let sort = d.sort;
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
                let settings_root = canonical.as_deref().map(|dir| {
                    crate::activation::settings_workspace(dir)
                        .unwrap_or(dir)
                        .to_owned()
                });
                let rules = file_rules::load(&catalog, &prefs, settings_root.as_deref());
                let _ = tx.send(Message::Directory(
                    id,
                    generation,
                    interactive,
                    canonical,
                    root,
                    settings_root,
                    read_location_sorted(&path, &filesystems, hidden, sort, &rules),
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
            crate::native_package::remote_services(
                &self.extensions_directory(),
                &self.settings.vscode.enabled,
            ),
        );
        self.refresh_provider_directories();
    }

    fn refresh_directories(&mut self, matches: impl Fn(&Location) -> bool) {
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
    fn navigate_preserving_columns(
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

    fn follow_operation(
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

    fn navigate_with_focus(
        &mut self,
        pane: usize,
        path: Location,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_request[pane] += 1;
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
    pub fn focus_pane(&mut self, pane: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.end_shift_selection();
        self.active = pane;
        if self.has_dialog() {
            self.focus_modal(window, cx);
            cx.notify();
            return;
        }
        self.focus_active_content(window, cx);
        // A newly mounted pane/editor is not in the dispatch tree until the
        // next frame. Restore focus after that tree replaces a closed dialog.
        let view = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = view.update(cx, |this, cx| {
                if this.active != pane
                    || this.has_dialog()
                    || this.reviews.iter().any(|r| r.focused(window, cx))
                {
                    return;
                }
                this.focus_active_content(window, cx);
            });
        });
        cx.notify();
    }

    fn focus_active_content(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.floating.page.is_some() {
            self.focus_floating(window, cx);
            return;
        }
        let pane = &mut self.panes[self.active];
        let Some(tab) = pane.tabs.get_mut(pane.active) else {
            self.focus.focus(window, cx);
            return;
        };
        if tab.previous_preview.is_some() {
            self.focus.focus(window, cx);
            return;
        }
        match tab.content {
            TabContent::Document(id) => {
                let position = tab.source_position.take();
                if let Some(saved) = self.visit_document(id, cx) {
                    self.documents.get_mut(&id).unwrap().editor_options.reveal = None;
                    self.documents[&id].input.update(cx, |editor, cx| {
                        saved.restore(editor, cx);
                        editor.focus(window, cx);
                    });
                } else if let Some(position) = position {
                    self.reveal_source_position(id, position, window, cx);
                } else if let Some(d) = self.documents.get(&id) {
                    d.input.update(cx, |s, cx| s.focus(window, cx));
                }
            }
            TabContent::Custom(ref v) if v.webview.is_none() => v.send("show"),
            TabContent::SourceControl(ref page) => {
                page.message.update(cx, |s, cx| s.focus(window, cx))
            }
            TabContent::References(ref page) if !page.counting() => {
                page.search.update(cx, |s, cx| s.focus(window, cx))
            }
            TabContent::Marketplace(_) => self.market_input.update(cx, |s, cx| s.focus(window, cx)),
            TabContent::Settings(ref page) => page.search.update(cx, |s, cx| s.focus(window, cx)),
            TabContent::Virtual { ref input, .. } => {
                input.update(cx, |state, cx| state.focus(window, cx))
            }
            TabContent::Media { ref view, .. } => {
                window.focus(&view.read(cx).focus_handle(cx), cx);
            }
            TabContent::Hex { ref view, .. } => {
                let focus = view.read(cx).focus_handle().clone();
                if !focus.contains_focused(window, cx) {
                    focus.focus(window, cx);
                }
            }
            _ => self.focus.focus(window, cx),
        }
    }

    pub fn focus_pane_from_click(
        &mut self,
        pane: usize,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left || self.active == pane || self.has_dialog() {
            return;
        }
        let mirror = self.active_document().and_then(|id| {
            if !matches!(self.panes[pane].tabs[self.panes[pane].active].content,
                TabContent::Document(document) if document == id)
            {
                return None;
            }
            self.documents[&id]
                .inactive_editor()
                .filter(|mirror| mirror.read(cx).input_bounds().contains(&event.position))
                .map(|mirror| (id, mirror.clone()))
        });
        self.focus_pane(pane, window, cx);
        if let Some((id, mirror)) = mirror {
            let app = cx.weak_entity();
            // Let the editor under the pointer place its caret before the
            // editable view takes over this pane.
            window.defer(cx, move |window, cx| {
                let _ = app.update(cx, |this, cx| {
                    if this.active == pane && this.active_document() == Some(id) {
                        let position = mirror.read(cx).cursor_position();
                        this.documents[&id].input.update(cx, |editor, cx| {
                            editor.set_cursor_position(position, window, cx);
                        });
                    }
                });
            });
        }
    }
    pub(crate) fn focus_modal(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay_visible() {
            self.overlay_focus.focus(window, cx);
            return;
        }
        self.modal_focus.focus(window, cx);
        let view = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = view.update(cx, |this, cx| {
                if this.overlay_visible() {
                    this.overlay_focus.focus(window, cx);
                    return;
                }
                if matches!(&this.modal, Some(Modal::PanelMenu(menu)) if menu.is_jump()) {
                    this.jump_input.update(cx, |s, cx| s.focus(window, cx));
                    return;
                }
                if let Some(Modal::ExtensionPrompt(form)) = &this.modal {
                    form.input.update(cx, |s, cx| s.focus(window, cx));
                    return;
                }
                if let Some(Modal::ArchivePassword { input, .. }) = &this.modal {
                    input.update(cx, |input, cx| input.focus(window, cx));
                    return;
                }
                if let Some(Modal::RemoteConnections {
                    form: Some(form), ..
                }) = &this.modal
                {
                    form.focus(window, cx);
                    return;
                }
                let input = match &this.modal {
                    Some(
                        Modal::Palette
                        | Modal::Toolbar(_)
                        | Modal::FileGroup(_)
                        | Modal::Search
                        | Modal::NodeRuntime
                        | Modal::CreateArchive(_)
                        | Modal::QuickPick { .. },
                    ) => true,
                    Some(Modal::Prompt { kind, .. }) => !matches!(
                        kind,
                        PromptKind::CloseTerminal(_)
                            | PromptKind::Terminate { .. }
                            | PromptKind::RemoveLocal { .. }
                            | PromptKind::DeleteArchive(_)
                            | PromptKind::DeleteRemote(_)
                            | PromptKind::CloseTab { .. }
                            | PromptKind::CloseOtherTabs { .. }
                            | PromptKind::QuitApplication { .. }
                            | PromptKind::Quit
                            | PromptKind::OpenExternal { .. }
                    ),
                    None => return,
                    _ => false,
                };
                if input {
                    this.dialog_input.update(cx, |s, cx| s.focus(window, cx));
                } else {
                    this.modal_focus.focus(window, cx);
                }
            });
        });
    }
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

    fn insert_duplicated_tab(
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

    fn focused_folder(&self, pane: usize) -> Option<&Location> {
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

    fn open_directory_tab(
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

    fn duplicate_tab(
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
    pub(crate) fn pane_widths(&self, window: &Window) -> [f32; 2] {
        panel_widths(
            workspace::content_bounds(window).size.width.into(),
            self.settings.panel_split,
        )
    }
    fn panel_content_height(&self, window: &Window) -> f32 {
        let prompt_height = if self.terminal_visible {
            COMMAND_LINE_HEIGHT
        } else {
            self.line_state.rows() as f32 * TERMINAL_ROW_HEIGHT
                + 2. * TERMINAL_PADDING
                + PANEL_MARGIN
        };
        f32::from(workspace::content_bounds(window).size.height)
            - 138.
            - PANEL_MARGIN
            - prompt_height
            - self.toolbar_extra_height(window)
            - if self.operation.active().is_some() {
                30.
            } else {
                0.
            }
            - if self.output_view.is_some() {
                OUTPUT_HEIGHT
            } else {
                0.
            }
    }

    pub(crate) fn terminal_height_for(&self, window: &Window, requested: f32) -> f32 {
        // Keep some file rows visible even at the top of the drag range.
        let available = self.panel_content_height(window) - 60. - PANEL_SPLITTER_WIDTH;
        snapped_terminal_height(requested, available)
    }

    pub fn layout_for(&self, pane: usize, window: &Window) -> PanelLayout {
        let terminal = if self.terminal_visible {
            self.terminal_height_for(window, self.settings.terminal_height) + PANEL_SPLITTER_WIDTH
        } else {
            0.
        };
        PanelLayout::new(
            self.settings.presentation(pane),
            self.pane_widths(window)[pane] - 8.,
            self.panel_content_height(window) - terminal,
        )
    }
    pub fn layout(&self, window: &Window) -> (usize, usize) {
        let layout = self.layout_for(self.active, window);
        (layout.rows, layout.columns)
    }
    pub fn browser(&self, pane: usize) -> Option<&DirectoryBrowser> {
        match self.panes[pane]
            .tabs
            .get(self.panes[pane].active)
            .map(|tab| &tab.content)
        {
            Some(TabContent::Directory(browser)) => Some(browser),
            _ => None,
        }
    }
    pub fn browser_mut(&mut self, pane: usize) -> Option<&mut DirectoryBrowser> {
        let index = self.panes[pane].active;
        match self.panes[pane]
            .tabs
            .get_mut(index)
            .map(|tab| &mut tab.content)
        {
            Some(TabContent::Directory(browser)) => Some(browser),
            _ => None,
        }
    }
    pub(crate) fn leave_unmounted_drive(&mut self, path: &std::path::Path, cx: &App) {
        let mut old = vec![];
        let mut reload = vec![];
        for tab in self.panes.iter_mut().flat_map(|p| &mut p.tabs) {
            let TabContent::Directory(b) = &mut tab.content else {
                continue;
            };
            let Some(i) = b
                .columns
                .iter()
                .position(|d| d.path.host_path().is_some_and(|p| p.starts_with(path)))
            else {
                continue;
            };
            old.extend(b.columns[i..].iter().map(|d| d.id));
            if i == 0 {
                let fallback = dirs::home_dir()
                    .filter(|p| !p.starts_with(path))
                    .or_else(|| path.parent().map(ToOwned::to_owned))
                    .unwrap_or_default();
                *b = DirectoryBrowser::new(b.id, fallback.into());
            } else {
                b.columns.truncate(i);
                b.active = b.active.min(i - 1);
            }
            reload.push(b.current().id);
        }
        self.unwatch_removed_columns(old);
        for id in reload {
            self.reload(id);
        }
        self.persist(cx);
    }
    fn unwatch_removed_columns(&mut self, ids: Vec<u64>) {
        for id in ids {
            if self.directory_by_id(id).is_none()
                && let Some(w) = &self.watcher
            {
                w.remove(&id.to_string());
            }
        }
    }
    pub(crate) fn redraw_at(&mut self, deadline: Instant, window: &Window, cx: &Context<Self>) {
        if self
            .redraw_deadline
            .is_some_and(|scheduled| scheduled <= deadline)
        {
            return;
        }
        self.redraw_deadline = Some(deadline);
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(deadline.saturating_duration_since(Instant::now()))
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.redraw_deadline == Some(deadline) {
                    this.redraw_deadline = None;
                    cx.notify();
                    window.refresh();
                }
            });
        })
        .detach();
    }
    pub fn reveal_column(&mut self, pane: usize, preview: bool) {
        if self.settings.presentation(pane) != Presentation::Columns {
            return;
        }
        if let Some(browser) = self.browser(pane) {
            let id = browser.id;
            let index = (browser.active + usize::from(preview)).min(browser.columns.len() - 1);
            self.panel_scrolls.entry(id).or_default().reveal(index);
        }
    }
    pub fn update_column_preview(&mut self, pane: usize) {
        if self.settings.presentation(pane) != Presentation::Columns {
            return;
        }
        let next_id = self.id();
        let Some(browser) = self.browser_mut(pane) else {
            return;
        };
        let old_ids = browser.columns.iter().map(|d| d.id).collect();
        let reload = browser.preview(next_id);
        self.unwatch_removed_columns(old_ids);
        if let Some(id) = reload {
            self.reload(id);
        }
    }
    pub fn set_presentation(
        &mut self,
        pane: usize,
        presentation: Presentation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut modes = [self.settings.presentation(0), self.settings.presentation(1)];
        if modes[pane] != presentation
            && let Some(directory) = self.directory_mut(pane)
        {
            directory.reset_icon_scroll();
        }
        modes[pane] = presentation;
        self.settings.presentations = Some(modes);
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
                if !entry.parent {
                    directory.marked.insert(entry.path.clone());
                }
            }
        } else if marking {
            directory.toggle_mark();
        }
        let entry = directory.focused().cloned();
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
    fn prompt_file_transfer(
        &mut self,
        moving: bool,
        sources: Vec<Location>,
        from: &Location,
        destination: Option<Location>,
        rename: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let verb = if rename {
            "Rename or move"
        } else if moving {
            "Move"
        } else {
            "Copy"
        };
        let description = if sources.len() == 1 {
            format!("{verb} {}", sources[0].label())
        } else {
            format!("{verb} {} items", sources.len())
        };
        let mode = if rename {
            PathMode::File
        } else {
            PathMode::Directory
        };
        let key = if rename {
            "transfer/rename"
        } else {
            "transfer"
        };
        self.path_input = Some(PathInput::new(
            mode,
            key,
            from.clone(),
            destination.as_ref(),
            &self.workspace.path_history(key),
        ));
        let value = if rename {
            sources[0].label()
        } else {
            destination
                .as_ref()
                .map(Location::input_path)
                .unwrap_or_default()
        };
        let virtual_destination = destination.filter(|path| path.local().is_none());
        let kind = match sources.first() {
            _ if moving => OperationKind::Move,
            Some(Location::Provider(_)) if virtual_destination.is_none() => OperationKind::Download,
            Some(Location::Archive { .. }) if virtual_destination.is_none() => {
                OperationKind::Extract
            }
            _ => OperationKind::Copy,
        };
        self.prompt(
            PromptKind::Transfer { kind, sources },
            if rename { "Rename/Move" } else { kind.title() },
            description,
            value,
            window,
            cx,
        );
        if rename {
            self.dialog_input
                .update(cx, |input, cx| input.select_all(window, cx));
        }
    }

    pub fn prompt(
        &mut self,
        kind: PromptKind,
        title: &str,
        description: String,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            &kind,
            PromptKind::CloseTerminal(_) | PromptKind::Quit | PromptKind::QuitApplication { .. }
        ) {
            self.exit_focus = window.focused(cx);
        }
        if matches!(&kind, PromptKind::Mkdir(_)) {
            self.mkdir_multiple = false;
        }
        if matches!(&kind, PromptKind::Transfer { .. }) {
            self.modal_dropdown_open = None;
            self.copy_multiple = false;
            self.copy_options.remove_quarantine = false;
            self.copy_use_filter = false;
            self.copy_options.conflict_policy = ConflictPolicy::Ask;
            self.move_options.conflict_policy = ConflictPolicy::Ask;
            self.copy_filter
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
        if matches!(
            kind,
            PromptKind::Location | PromptKind::Mkdir(_) | PromptKind::NewFile(_)
        ) {
            let mode = if matches!(kind, PromptKind::NewFile(_)) {
                PathMode::File
            } else {
                PathMode::Directory
            };
            self.path_input = Some(PathInput::new(
                mode,
                "location",
                self.pane_location(self.active),
                None,
                &[],
            ));
        }
        let has_input = !matches!(
            &kind,
            PromptKind::CloseTerminal(_)
                | PromptKind::Terminate { .. }
                | PromptKind::RemoveLocal { .. }
                | PromptKind::DeleteArchive(_)
                | PromptKind::DeleteRemote(_)
                | PromptKind::CloseTab { .. }
                | PromptKind::CloseOtherTabs { .. }
                | PromptKind::QuitApplication { .. }
                | PromptKind::Quit
                | PromptKind::OpenExternal { .. }
        );
        self.modal = Some(Modal::Prompt {
            kind,
            title: title.into(),
            description,
        });
        self.dialog_input.update(cx, |s, cx| {
            s.set_placeholder("", window, cx);
            s.set_value(value, window, cx);
            if has_input {
                s.set_scroll_offset(point(px(f32::MIN), px(0.)), cx);
                s.focus(window, cx);
            }
        });
        if !has_input {
            self.focus_modal(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn dialog_transfer_options_mut(&mut self) -> &mut CopyOptions {
        if matches!(
            self.modal,
            Some(Modal::Prompt {
                kind: PromptKind::Transfer {
                    kind: OperationKind::Move,
                    ..
                },
                ..
            })
        ) {
            &mut self.move_options
        } else {
            &mut self.copy_options
        }
    }

    pub(crate) fn transfer_supports_policy(
        &self,
        kind: OperationKind,
        sources: &[Location],
        destination: Option<&Location>,
        policy: ConflictPolicy,
    ) -> bool {
        match policy {
            ConflictPolicy::Append => {
                !matches!(
                    kind,
                    OperationKind::Move | OperationKind::Download | OperationKind::Upload
                ) && sources
                    .iter()
                    .all(|source| !matches!(source, Location::Provider(_)))
                    && !matches!(destination, Some(Location::Provider(_)))
            }
            ConflictPolicy::Resume => {
                matches!(kind, OperationKind::Copy)
                    && destination.is_none_or(|path| path.local().is_some())
                    && sources.iter().all(|source| source.local().is_some())
            }
            _ => true,
        }
    }

    pub(crate) fn set_copy_multiple(
        &mut self,
        multiple: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = self.dialog_input.read(cx).value();
        let value = if multiple && value.contains([',', ';', '"']) {
            quote_copy_destination(&value)
        } else if !multiple {
            parse_copy_destinations(&value)
                .ok()
                .and_then(|paths| paths.into_iter().next())
                .unwrap_or_else(|| value.to_string())
        } else {
            value.to_string()
        };
        if let Some(input) = &mut self.path_input {
            input.close();
        }
        self.copy_multiple = multiple;
        self.dialog_input
            .update(cx, |input, cx| input.set_value(value, window, cx));
        cx.notify();
    }

    fn prompt_create_archive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(directory) = self.directory(self.active) else {
            return;
        };
        let Some(format) = ARCHIVE_FORMATS.creators().next() else {
            return;
        };
        let sources: Vec<_> = directory
            .selected()
            .into_iter()
            .map(|entry| entry.path)
            .collect();
        if sources.is_empty() {
            return;
        }
        let name = if sources.len() == 1 {
            sources[0].label()
        } else {
            directory.path.label()
        };
        let name = if valid_name(&name) {
            name
        } else {
            "Archive".into()
        };
        let filename = format!("{name}.{}", format.creation().unwrap().suffix);
        let path = self.cwd(self.active).join(filename);
        self.show_modal(
            Modal::CreateArchive(ArchiveDialog {
                sources,
                format,
                options: ArchiveDialog::fields(format, window, cx),
            }),
            window,
            cx,
        );
        self.dialog_input.update(cx, |input, cx| {
            input.set_value(path.to_string_lossy().into_owned(), window, cx);
        });
    }

    pub(crate) fn select_archive_format(
        &mut self,
        format: &'static dyn ArchiveFormat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Modal::CreateArchive(dialog)) = &mut self.modal else {
            return;
        };
        if dialog.format.info().id == format.info().id {
            return;
        }
        let old_suffix = dialog.output_suffix();
        dialog.clear_secrets(window, cx);
        dialog.format = format;
        dialog.options = ArchiveDialog::fields(format, window, cx);
        let new_suffix = dialog.output_suffix();
        self.update_archive_suffix(old_suffix, new_suffix, window, cx);
        cx.notify();
    }

    pub(crate) fn select_archive_option(
        &mut self,
        index: usize,
        value: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Modal::CreateArchive(dialog)) = &mut self.modal else {
            return;
        };
        let old_suffix = dialog.output_suffix();
        let Some(option @ ArchiveOption::Choice(_)) = dialog.options.get_mut(index) else {
            return;
        };
        *option = ArchiveOption::Choice(value);
        let new_suffix = dialog.output_suffix();
        self.update_archive_suffix(old_suffix, new_suffix, window, cx);
        cx.notify();
    }

    fn update_archive_suffix(
        &self,
        old: &str,
        new: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if old != new
            && let Some(stem) = strip_archive_suffix(&self.dialog_input.read(cx).value(), old)
        {
            let path = format!("{stem}.{new}");
            self.dialog_input.update(cx, |input, cx| {
                input.set_value(path, window, cx);
            });
        }
    }

    fn accept_create_archive(&mut self, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::CreateArchive(dialog)) = &self.modal else {
            return;
        };
        let result = (|| -> anyhow::Result<_> {
            anyhow::ensure!(
                self.operation.active().is_none(),
                "Wait for the current operation to finish"
            );
            let mut path = self.resolve_path(value.trim());
            anyhow::ensure!(
                !value.trim().is_empty()
                    && !value.trim().ends_with(std::path::is_separator)
                    && path.file_name().is_some()
                    && !path.is_dir(),
                "Enter a file name or path for the archive"
            );
            let creation = dialog.format.creation().unwrap();
            let suffix = dialog.output_suffix();
            let name = path.file_name().unwrap().to_string_lossy();
            let stem = dialog
                .format
                .info()
                .suffixes
                .iter()
                .filter_map(|ending| strip_archive_suffix(&name, ending))
                .min_by_key(|stem| stem.len())
                .unwrap_or(&name);
            anyhow::ensure!(!stem.is_empty(), "Enter a name before the .{suffix} suffix");
            if strip_archive_suffix(&name, suffix).is_none() {
                path.set_file_name(format!("{stem}.{suffix}"));
            }
            anyhow::ensure!(
                path.parent().is_some_and(Path::is_dir),
                "Destination folder does not exist"
            );
            match path.symlink_metadata() {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
                Ok(_) => anyhow::bail!("Archive already exists: {}", path.display()),
            }
            let options = creation
                .fields
                .iter()
                .zip(&dialog.options)
                .map(|(field, value)| {
                    let value = match value {
                        ArchiveOption::Choice(value) => (*value).into(),
                        ArchiveOption::Text(input) if matches!(field.kind, OptionKind::Secret) => {
                            OptionValue::Secret(read_password(input.read(cx)))
                        }
                        ArchiveOption::Text(input) => {
                            OptionValue::Text(input.read(cx).value().to_string())
                        }
                    };
                    (field.id, value)
                })
                .collect();
            Ok((path, dialog.format, dialog.sources.clone(), options))
        })();
        match result {
            Ok((path, format, sources, options)) => {
                self.dismiss(window, cx);
                let id = self.id();
                if let Err(error) = self.operation.start(|| {
                    Operation::create_archive(
                        id,
                        sources,
                        path,
                        format,
                        options,
                        self.filesystems.clone(),
                    )
                }) {
                    self.report_error("File operation", &error, cx);
                };
            }
            Err(error) => self.report_error("Create Archive", &error, cx),
        }
        cx.notify();
    }

    pub fn show_modal(&mut self, modal: Modal, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = if matches!(&modal, Modal::Toolbar(_)) {
            "Search commands to add"
        } else {
            ""
        };
        let has_input = matches!(
            &modal,
            Modal::Palette
                | Modal::Toolbar(_)
                | Modal::FileGroup(_)
                | Modal::Search
                | Modal::NodeRuntime
                | Modal::QuickPick { .. }
                | Modal::CreateArchive(_)
        );
        if matches!(modal, Modal::Palette) {
            self.command_scroll = UniformListScrollHandle::new();
            self.palette_bindings = crate::commands::palette_bindings(
                &cx.key_bindings().borrow(),
                &window.context_stack(),
            );
            self.palette_editor_focus = self
                .vscode_document()
                .is_some_and(|doc| doc.input.read(cx).focus_handle(cx).is_focused(window));
        }
        self.end_picker_preview(cx);
        self.modal = Some(modal);
        self.palette_cursor = 0;
        self.dialog_input.update(cx, |s, cx| {
            s.set_placeholder(placeholder, window, cx);
            s.set_value("", window, cx);
            if has_input {
                s.focus(window, cx);
            }
        });
        if matches!(self.modal, Some(Modal::Search)) {
            self.init_find(window, cx);
        }
        if !has_input {
            self.focus_modal(window, cx);
        }
        cx.notify();
    }

    pub fn accept_quick_pick(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.modal, Some(Modal::QuickPick { .. })) {
            return;
        }
        let Some(Modal::QuickPick { action, .. }) = self.modal.take() else {
            return;
        };
        self.dismiss(window, cx);
        match action {
            QuickPickAction::TerminalProfile(items) => {
                if let Some(choice) = items.into_iter().nth(index) {
                    self.select_terminal(choice, window, cx)
                }
            }
            QuickPickAction::Formatter(id, sessions) => {
                if self.active_document() == Some(id)
                    && let Some(&session) = sessions.get(index)
                {
                    self.format_active_document(false, Some(session), window, cx)
                }
            }
            QuickPickAction::FileLanguage(id, ids) => {
                let Some(doc) = self.documents.get(&id) else {
                    return;
                };
                let choice = index.checked_sub(1).and_then(|i| ids.get(i)).cloned();
                if doc.untitled.is_none() {
                    if let Err(e) = self
                        .workspace
                        .set_file_language(&SavedLocation::from(&doc.path), choice.as_deref())
                    {
                        self.error(e, cx);
                        return;
                    }
                }
                let doc = self.documents.get_mut(&id).unwrap();
                doc.clear_language_server(None, cx);
                doc.language_override = doc.untitled.is_some().then_some(choice).flatten();
                if !self.refresh_detected_language(id, cx) {
                    self.configure_document(id, cx);
                }
                self.enable_language_server(id, cx);
                cx.notify();
            }
            QuickPickAction::Transfer => self.transfer_choose(index, window, cx),
            QuickPickAction::Collections(ids) => {
                if let Some(&id) = ids.get(index) {
                    self.open_collection(id, window, cx)
                }
            }
            QuickPickAction::Locations(id, locations) => {
                if let Some(target) = locations.into_iter().nth(index) {
                    self.open_symbol_target(id, target, window, cx);
                }
            }
            QuickPickAction::Symbols(search) => self.jump_to_symbol(search, index, window, cx),
            QuickPickAction::Preferences(choices) => {
                if let Some(choice) = choices.into_iter().nth(index) {
                    self.apply_preference_choice(choice, window, cx);
                }
            }
        }
    }

    pub(crate) fn run_palette_command(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(id, "settings" | "extensions") {
            self.dismiss(window, cx);
        } else {
            self.dismiss_to_workspace(window, cx);
        }
        self.run(id, window, cx);
    }

    pub(crate) fn dismiss_to_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_floating(cx);
        self.dismiss(window, cx);
    }

    pub fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.error_messages.pop_front().is_some() {
            self.focus_pane(self.active, window, cx);
            return;
        }
        if self.modal.is_none()
            && let Some(operation) = self.operation.active()
        {
            operation.token.cancel();
            cx.notify();
            window.refresh();
            return;
        }
        if self.modal.is_none() && self.saving_file.is_some() {
            return;
        }
        self.close_modal(window, cx);
    }
    pub(crate) fn close_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(
            self.modal,
            Some(Modal::RemoteConnections { busy: true, .. })
        ) {
            return;
        }
        self.end_picker_preview(cx);
        self.modal_dropdown_open = None;
        self.path_input = None;
        match self.modal.take() {
            Some(Modal::Prompt {
                kind:
                    PromptKind::CloseTerminal(_) | PromptKind::Quit | PromptKind::QuitApplication { .. },
                ..
            }) => {
                if let Some(focus) = self.exit_focus.take().filter(|f| f.is_rendered(window)) {
                    focus.focus(window, cx);
                    cx.notify();
                    return;
                }
            }

            #[cfg(windows)]
            Some(Modal::DeleteLocked { .. }) => {
                if let Some(op) = self.operation.active() {
                    op.token.cancel();
                }
            }
            Some(Modal::Conflict { reply, .. }) => {
                let _ = reply.send(ConflictResolution::Cancel);
                if let Some(op) = self.operation.active() {
                    op.token.cancel();
                }
            }
            Some(Modal::ArchivePassword { request, input }) => {
                request.cancel.cancel();
                input.update(cx, |input, cx| input.set_value("", window, cx));
            }
            Some(Modal::CreateArchive(dialog)) => dialog.clear_secrets(window, cx),
            Some(Modal::NodeRuntime) if std::mem::take(&mut self.node_ui.return_to_tools) => {
                self.show_modal(Modal::ExtensionTools, window, cx);
                return;
            }
            _ => {}
        }
        self.focus_pane(self.active, window, cx);
    }
    pub fn error(&mut self, e: impl ToString, cx: &mut Context<Self>) {
        let message = e.to_string();
        self.log_error(ErrorMessage::new("Error", message.clone()), &message, cx);
    }
    pub(crate) fn report_error(
        &mut self,
        title: impl Into<String>,
        error: &anyhow::Error,
        cx: &mut Context<Self>,
    ) {
        let (message, details) = ErrorMessage::from_error(title, error);
        self.log_error(message, &details, cx);
    }
    fn log_error(&mut self, message: ErrorMessage, details: &str, cx: &mut Context<Self>) {
        self.extension_logs
            .source("dotdir", "DotDir")
            .error(details);
        self.queue_error(message, cx);
    }
    fn queue_error(&mut self, error: ErrorMessage, cx: &mut Context<Self>) {
        self.status.clear();
        if !self.error_messages.contains(&error) {
            self.dismiss_hover(cx);
            self.error_messages.push_back(error);
        }
        cx.notify();
    }
    pub(crate) fn overlay_visible(&self) -> bool {
        !self.error_messages.is_empty()
            || self.modal.is_none()
                && (self.operation.active().is_some() || self.saving_file.is_some())
    }
    pub(crate) fn has_dialog(&self) -> bool {
        self.modal.is_some() || self.overlay_visible()
    }
    pub(crate) fn end_shift_selection(&mut self) {
        self.shift_selection = None;
    }

    pub fn run(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.floating.page.is_some() && !self.has_dialog() {
            match id {
                "escape" | "close-tab" => return self.close_floating(window, cx),
                "settings" | "extensions" | "quit" | "quit-app" | "palette" => {}
                _ => return,
            }
        }
        let switches_panel_menu = matches!(self.modal, Some(Modal::PanelMenu(_)))
            && matches!(id, "left-panel-menu" | "right-panel-menu");
        if self.has_dialog()
            && !matches!(id, "escape" | "quit" | "quit-app")
            && (self.overlay_visible() || !switches_panel_menu && id != "palette")
        {
            return;
        }
        if !self.has_dialog()
            && let Some(list) = self.listing_mut(self.active)
            && list.move_cursor(id)
        {
            cx.notify();
            return;
        }
        if !self.command_available(id, window, cx) {
            return;
        }
        if !self.has_dialog()
            && let Some(TabContent::Media { view, .. }) = self.panes[self.active]
                .tabs
                .get(self.panes[self.active].active)
                .map(|tab| &tab.content)
        {
            let view = view.clone();
            if view.update(cx, |view, cx| view.command(id, window, cx)) {
                return;
            }
        }
        if self.process_command(id, window, cx) || self.temp_command(id, window, cx) {
            return;
        }
        let movement = id.strip_prefix("mark-").unwrap_or(id);
        let is_movement = matches!(
            movement,
            "up" | "down" | "left" | "right" | "page-up" | "page-down" | "first" | "last"
        );
        let selecting = is_movement && movement != id;
        if !selecting {
            self.end_shift_selection();
        }
        match id {
            "navigate-back" | "navigate-forward" => {
                self.navigate_history(id == "navigate-back", window, cx)
            }
            "selection.summary" => {
                let (pane, entries) = self.extension_selection();
                let location = self.pane_location(pane);
                let path = location
                    .local()
                    .map_or_else(|| location.display(), crate::archive::display_local_path);
                self.status = format!("{} item(s) selected in {}", entries.len(), path);
            }
            "jump-to" => self.open_jump(window, cx),
            "duplicate-panel-tab" => self.duplicate_panel_tab(self.active, window, cx),
            "left-panel-menu" => self.open_panel_menu(0, window, cx),
            "right-panel-menu" => self.open_panel_menu(1, window, cx),
            "remote-connections" => self.open_remote_connections(window, cx),
            "keep-preview" => {
                if let Some((pane, index)) = self.preview_target() {
                    self.panes[pane].tabs[index].make_permanent();
                }
            }
            _ if is_movement => {
                let layout = self.layout_for(self.active, window);
                let horizontal = matches!(movement, "left" | "right");
                if selecting
                    && horizontal
                    && matches!(
                        layout.presentation,
                        Presentation::Columns | Presentation::Details
                    )
                {
                    return;
                }
                if layout.presentation == Presentation::Columns && horizontal {
                    let pane = self.active;
                    if id == "right" {
                        if let Some(entry) = self
                            .directory(pane)
                            .and_then(Directory::focused)
                            .filter(|e| !e.directory)
                            .cloned()
                        {
                            self.enter_possible_archive(pane, entry, None, window, cx);
                            return;
                        }
                        self.update_column_preview(pane);
                    }
                    if let Some(browser) = self.browser_mut(pane) {
                        let next = if id == "left" {
                            browser.active.saturating_sub(1)
                        } else {
                            (browser.active + 1).min(browser.columns.len() - 1)
                        };
                        browser.select_column(next);
                    }
                    self.reveal_column(pane, false);
                    self.persist(cx);
                } else {
                    let selection = self.shift_selection;
                    if let Some(directory) = self.directory_mut(self.active) {
                        if selecting {
                            self.shift_selection =
                                layout.extend_selection(directory, movement, selection);
                        } else {
                            layout.move_cursor(directory, movement);
                        }
                    }
                    self.update_column_preview(self.active);
                    self.reveal_column(self.active, true);
                }
            }
            "switch" => {
                let pane = 1 - self.active;
                let index = self.panes[self.active].opposite_tab(&self.panes[pane]);
                self.set_tab(pane, index, window, cx);
            }
            "open-folder-tab" | "open-folder-opposite-tab" => {
                if let Some(path) = self.focused_folder(self.active).cloned() {
                    let pane = if id == "open-folder-opposite-tab" {
                        1 - self.active
                    } else {
                        self.active
                    };
                    self.open_directory_tab(pane, path, window, cx);
                }
            }
            "new-terminal" => self.pick_terminal(window, cx),
            "select-default-shell" => self.pick_default_shell(window, cx),
            "run-in-terminal" | "source-in-current-shell" => {
                if let Some(path) = self.selected_shell_file().map(Path::to_owned) {
                    self.request_shell_file(path, id == "source-in-current-shell", window, cx);
                }
            }
            "open-system" => {
                if let Some((path, current_folder)) = self
                    .directory(self.active)
                    .and_then(Directory::system_open_target)
                {
                    self.open_system_location(&path, current_folder, window, cx);
                }
            }
            "open" => {
                if let Some(e) = self
                    .directory(self.active)
                    .and_then(Directory::focused)
                    .cloned()
                {
                    self.open_entry(self.active, e, true, window, cx);
                }
            }
            "parent" => {
                if let Some(path) = self.directory(self.active).and_then(|d| d.path.parent()) {
                    self.navigate(self.active, path, window, cx);
                }
            }
            "home" => {
                if let Some(p) = dirs::home_dir() {
                    self.navigate(self.active, p.into(), window, cx);
                }
            }
            "refresh" => {
                self.reconnect_remote_editors(cx);
                if let Some(d) = self.directory(self.active) {
                    self.reload(d.id);
                }
            }
            "hidden" => {
                self.settings.show_hidden = !self.settings.show_hidden;
                self.refresh_all();
                self.persist(cx);
            }
            "brief" | "view-brief" | "view-icons" | "view-details" | "view-columns" => {
                let mode = match id {
                    "view-icons" => Presentation::Icons,
                    "view-details" => Presentation::Details,
                    "view-columns" => Presentation::Columns,
                    "brief" if self.settings.presentation(self.active) == Presentation::Brief => {
                        Presentation::Details
                    }
                    _ => Presentation::Brief,
                };
                self.set_presentation(self.active, mode, window, cx);
            }
            "sort-name" | "sort-size" | "sort-date" | "sort-extension" => {
                if let Some(d) = self.directory_mut(self.active) {
                    d.sort = match id {
                        "sort-size" => SortOrder::Size,
                        "sort-date" => SortOrder::Modified,
                        "sort-extension" => SortOrder::Extension,
                        _ => SortOrder::Name,
                    };
                    let id = d.id;
                    self.reload(id);
                }
            }
            "mark" | "mark-next" => {
                let layout = self.layout_for(self.active, window);
                if let Some(d) = self.directory_mut(self.active) {
                    d.toggle_mark();
                    if id == "mark-next" {
                        d.move_cursor(1);
                        layout.ensure_visible(d);
                    }
                }
            }
            "select-group" | "unselect-group" => self.open_group(id == "select-group", window, cx),
            "select-all" => {
                if let Some(d) = self.directory_mut(self.active) {
                    d.select_all();
                }
            }
            "new-tab" => {
                let path = self.pane_location(self.active);
                self.open_directory_tab(self.active, path, window, cx);
            }
            "next-tab" => {
                let p = &self.panes[self.active];
                let i = (p.active + 1) % p.tabs.len();
                self.set_tab(self.active, i, window, cx);
            }
            "close-tab" => {
                let p = &self.panes[self.active];
                let id = p.tabs[p.active].id();
                self.request_close_tab(self.active, id, window, cx);
            }
            "location" => {
                let location = self.pane_location(self.active);
                let path = if matches!(location, Location::Provider(_)) {
                    location.display()
                } else {
                    self.cwd(self.active).display().to_string()
                };
                self.prompt(
                    PromptKind::Location,
                    "Go to Folder",
                    "Enter a folder, archive, or filesystem URI.".into(),
                    path,
                    window,
                    cx,
                );
            }
            "mkdir" => self.prompt(
                PromptKind::Mkdir(self.pane_location(self.active)),
                "New Folder",
                String::new(),
                String::new(),
                window,
                cx,
            ),
            "new-file" => self.prompt(
                PromptKind::NewFile(self.pane_location(self.active)),
                "Open / Create File",
                self.pane_location(self.active).input_path(),
                String::new(),
                window,
                cx,
            ),
            "create-archive" => self.prompt_create_archive(window, cx),
            "rename" if self.directory(self.active).is_some() => {
                if let Some(e) = self
                    .directory(self.active)
                    .and_then(Directory::focused)
                    .filter(|e| !e.parent)
                    .and_then(|e| Some((e.path.local()?.to_path_buf(), e.name.clone())))
                {
                    self.prompt(
                        PromptKind::Rename(e.0),
                        "Rename",
                        e.1.clone(),
                        e.1,
                        window,
                        cx,
                    );
                }
            }
            "rename" | "save" => {
                if let Some(TabContent::Custom(v)) = self.panes[self.active]
                    .tabs
                    .get(self.panes[self.active].active)
                    .map(|t| &t.content)
                {
                    v.send("save");
                } else if let Some(id) = self.active_document() {
                    self.save(id, window, cx);
                } else if let Some((path, view)) = self.active_hex()
                    && let Some(local) = path.local().map(Path::to_path_buf)
                    && !view.read(cx).readonly
                {
                    let buffer = view.read(cx).buffer.clone();
                    let tx = self.tx.clone();
                    let started = buffer.update(cx, |buffer, cx| {
                        buffer.save(
                            local,
                            move |result| {
                                let _ = tx.send(Message::HexSaved(result));
                            },
                            cx,
                        )
                    });
                    if started {
                        self.saving_file = Some(path.display());
                        self.focus_modal(window, cx);
                        cx.notify();
                    }
                }
            }
            "toggle-inlay-hints" => {
                let enabled = !self.settings.vscode.show_inlay_hints();
                if let Err(error) = self.update_shared_settings(
                    |settings| settings.vscode.set_show_inlay_hints(enabled),
                    cx,
                ) {
                    self.report_error("Could Not Save Inlay Hint Preference", &error, cx);
                }
                self.update_inlay_hints(window, cx);
            }
            "signature-help" => {
                self.update_signature(true, window, cx);
            }
            "document-symbols" | "workspace-symbols" => {
                self.open_symbols(id == "workspace-symbols", window, cx)
            }
            "typescript.projectStatus" | "typescript.restart" => {
                self.native_typescript_command(id, window, cx)
            }
            "source.organizeImports" | "source.sortImports" | "source.removeUnusedImports" => {
                self.run_native_source_action(id, window, cx)
            }
            "expand-selection" | "shrink-selection" => {
                self.resize_selection(id == "expand-selection", cx)
            }
            "file-history" | "workspace-history" => {
                self.open_history(id == "workspace-history", window, cx)
            }
            "editor.action.commentLine" | "editor.action.blockComment" => {
                self.toggle_comment(id == "editor.action.blockComment", window, cx)
            }
            "format-document" | "format-selection" => {
                self.format_active_document(id == "format-selection", None, window, cx)
            }
            "color-presentation" | "incoming-calls" | "outgoing-calls" | "supertypes"
            | "subtypes" => {
                let request = self.id();
                if let Some(origin) = self.active_document() {
                    let doc = &self.documents[&origin];
                    if let Some(buffer) = doc.services.buffers.iter().find(|b| {
                        let p = b.providers.borrow();
                        if id == "color-presentation" {
                            p.document_colors
                        } else if id.ends_with("-calls") {
                            p.call_hierarchy
                        } else {
                            p.type_hierarchy
                        }
                    }) {
                        let editor = doc.input.read(cx);
                        let command = if id == "color-presentation" {
                            "dotdir.colorPresentation".to_owned()
                        } else {
                            format!("dotdir.hierarchy.{id}")
                        };
                        let result = buffer.execute_command(
                            &command,
                            editor.text(),
                            editor.cursor(),
                            editor.cursor(),
                        );
                        self.finish_language_command(
                            request,
                            origin,
                            buffer.session(),
                            command,
                            result,
                            window,
                            cx,
                        );
                    }
                }
            }
            "references" | "rename-symbol" | "implementation" | "declaration"
            | "type-definition" => {
                if let Some(document) = self.active_document() {
                    let editor = self.documents[&document].input.read(cx);
                    let selection = editor.selected_range();
                    let offset = if editor.is_selection_reversed() {
                        selection.start
                    } else {
                        selection.end
                    };
                    let method = match id {
                        "implementation" => "textDocument/implementation",
                        "declaration" => "textDocument/declaration",
                        "type-definition" => "textDocument/typeDefinition",
                        "references" => "textDocument/references",
                        _ => "textDocument/prepareRename",
                    };
                    self.request_symbol(document, offset, method, None, None, window, cx);
                }
            }
            "inline-trigger" | "inline-next" | "inline-previous" => {
                if let Some(doc) = self
                    .active_document()
                    .and_then(|id| self.documents.get(&id))
                {
                    doc.input.update(cx, |s, cx| {
                        s.focus(window, cx);
                        if id == "inline-trigger" {
                            s.trigger_inline(window, cx)
                        } else {
                            s.cycle_inline(id == "inline-previous", window, cx)
                        }
                    });
                }
            }
            "definition" | "completions" => {
                if let Some(doc) = self
                    .active_document()
                    .and_then(|id| self.documents.get(&id))
                {
                    let focus = doc.input.read(cx).focus_handle(cx);
                    if id == "definition" {
                        focus.dispatch_action(&GoToDefinition, window, cx);
                    } else {
                        focus.dispatch_action(&ShowCompletions, window, cx);
                    }
                }
            }
            "view-hex" | "view-dump" | "edit-hex" => {
                let mode = if id == "view-dump" {
                    ByteViewMode::Dump
                } else {
                    ByteViewMode::Hex
                };
                if let Some((_, view)) =
                    self.active_hex().filter(|(_, view)| view.read(cx).readonly)
                {
                    view.clone()
                        .update(cx, |view, cx| view.set_mode(mode, window, cx));
                }
                if let Some(path) = self
                    .directory(self.active)
                    .and_then(Directory::focused)
                    .filter(|entry| !entry.directory)
                    .map(|entry| entry.path.clone())
                {
                    self.open_file_into(
                        self.active,
                        path,
                        id != "edit-hex",
                        FileTab::Permanent,
                        Some(mode),
                        window,
                        cx,
                    );
                }
            }
            "view" | "edit" | "quick-view" | "quick-edit" => {
                if let Some(dir) = self.directory(self.active)
                    && let Some(e) = dir.focused()
                {
                    if e.directory {
                        if id == "view" {
                            let path = e.path_or_current(&dir.path).clone();
                            let request = self.id();
                            self.folder_sizes.start(
                                request,
                                path,
                                self.filesystems.archive_operation(),
                                self.tx.clone(),
                            );
                        }
                        cx.notify();
                        return;
                    }
                    let e = e.clone();
                    let pane = if id.starts_with("quick-") {
                        1 - self.active
                    } else {
                        self.active
                    };
                    if id == "quick-view" {
                        self.start_preview(self.active, window, cx);
                        return;
                    }
                    let origin = &self.panes[self.active];
                    let source = origin.tabs[origin.active].id();
                    let opposite = pane != self.active;
                    self.check_extension_workspace(cx);
                    if matches!(id, "edit" | "quick-edit")
                        && let Some(path) = e.path.local()
                        && let Some(command) = self.associated_editor(path)
                    {
                        self.invoke_vscode(
                            &command,
                            Some(json!({"path":path,"column":pane+1,"preview":true,
                                "oppositeSource": opposite.then_some(source)
                            })),
                            window,
                            cx,
                        );
                        return;
                    }
                    self.open_document_into(
                        pane,
                        e.path,
                        id == "view",
                        if opposite {
                            FileTab::OppositeEdit { source }
                        } else {
                            FileTab::Preview {
                                after: Some(source),
                            }
                        },
                        window,
                        cx,
                    );
                }
            }
            #[cfg(target_os = "macos")]
            "remove-quarantine" => {
                if let Some(directory) = self.directory(self.active) {
                    let paths = directory
                        .selected()
                        .into_iter()
                        .filter_map(|entry| entry.path.local().map(Path::to_owned))
                        .collect();
                    let id = self.id();
                    if let Err(error) = self
                        .operation
                        .start(|| Operation::remove_quarantine(id, paths))
                    {
                        self.report_error("File operation", &error, cx);
                    };
                }
            }
            "insert-file-name" | "insert-file-path" => {
                if let Err(error) = self.insert_prompt_file(id == "insert-file-path", window, cx) {
                    self.error(error, cx);
                }
            }
            "copy-path" => {
                let paths = if let Some(directory) = self.directory(self.active) {
                    directory
                        .selected()
                        .into_iter()
                        .map(|entry| entry.path.display())
                        .collect::<Vec<_>>()
                } else {
                    self.active_file_path()
                        .map(Location::display)
                        .into_iter()
                        .collect()
                };
                if paths.is_empty() {
                    return;
                }
                self.status = if paths.len() == 1 {
                    "Path copied".into()
                } else {
                    format!("{} paths copied", paths.len())
                };
                cx.write_to_clipboard(ClipboardItem::new_string(paths.join("\n")));
            }
            "copy" | "copy-cursor" | "move" | "rename-move" | "trash" | "delete-permanently" => {
                let Some(directory) = self.directory(self.active) else {
                    return;
                };
                let sources: Vec<_> = if matches!(id, "copy-cursor" | "rename-move") {
                    directory
                        .focused()
                        .filter(|e| !e.parent)
                        .map(|e| e.path.clone())
                        .into_iter()
                        .collect()
                } else {
                    directory.selected().into_iter().map(|e| e.path).collect()
                };
                if sources.is_empty() {
                    return;
                }
                let from_archive = matches!(directory.path, Location::Archive { .. });
                let from_remote = matches!(&directory.path, Location::Provider(path)
                    if self.filesystems.is_remote(path));
                if matches!(id, "trash" | "delete-permanently") {
                    let description = format!(
                        "{} item(s) from {}",
                        sources.len(),
                        directory.path.display()
                    );
                    let (kind, title, description) = if from_archive {
                        (
                            PromptKind::DeleteArchive(sources),
                            "Delete Archive Entries",
                            format!(
                                "{description}
Selected entries will be permanently removed from the archive."
                            ),
                        )
                    } else if from_remote {
                        (
                            PromptKind::DeleteRemote(sources),
                            "Delete Remote Entries",
                            format!(
                                "{description}\nSelected entries and their contents will be deleted from the server."
                            ),
                        )
                    } else {
                        let permanent = id == "delete-permanently";
                        let description = if permanent {
                            let target = if sources.len() == 1 {
                                sources[0].display()
                            } else {
                                description
                            };
                            format!(
                                "Permanently delete {target}? This bypasses the Trash. Selected folders and their contents will be removed."
                            )
                        } else {
                            description
                        };
                        let paths = sources
                            .into_iter()
                            .filter_map(|path| path.local().map(Path::to_path_buf))
                            .collect();
                        (
                            PromptKind::RemoveLocal { paths, permanent },
                            if permanent {
                                "Delete Permanently"
                            } else {
                                "Move to Trash"
                            },
                            description,
                        )
                    };
                    self.prompt(kind, title, description, String::new(), window, cx);
                } else {
                    let archive_destination = self
                        .opposite_archive_destination()
                        .cloned()
                        .filter(|_| !from_remote);
                    let opposite = self.pane_location(1 - self.active);
                    let upload_destination = match &opposite {
                        Location::Provider(path)
                            if !from_archive && self.filesystems.can_upload_to(path) =>
                        {
                            Some(opposite.clone())
                        }
                        _ => None,
                    };
                    let destination = archive_destination
                        .or(upload_destination)
                        .or_else(|| opposite.local().map(Location::from));
                    let from = directory.path.clone();
                    self.prompt_file_transfer(
                        matches!(id, "move" | "rename-move"),
                        sources,
                        &from,
                        if id == "rename-move" {
                            Some(from.clone())
                        } else {
                            destination
                        },
                        id == "rename-move",
                        window,
                        cx,
                    );
                }
            }
            "sync" => {
                if let Some(path) = self.directory(self.active).map(|d| d.path.clone()) {
                    self.navigate(1 - self.active, path, window, cx);
                }
            }
            "toggle-line-wrap" => {
                let Some(doc) = self
                    .active_document()
                    .and_then(|id| self.documents.get_mut(&id))
                else {
                    return;
                };
                let Some(wrapped) = doc.line_wrap else {
                    return;
                };
                doc.line_wrap = Some(!wrapped);
                for editor in std::iter::once(&doc.input).chain(doc.inactive_editor()) {
                    editor.update(cx, |state, cx| state.set_soft_wrap(!wrapped, window, cx));
                }
                self.dismiss_hover(cx);
            }
            "toggle-line-numbers" => {
                let Some(doc) = self
                    .active_document()
                    .and_then(|id| self.documents.get_mut(&id))
                else {
                    return;
                };
                doc.line_numbers = !doc.line_numbers;
                doc.editor_options.lines = Some(doc.line_numbers);
                let shown = doc.line_numbers;
                for editor in std::iter::once(&doc.input).chain(doc.inactive_editor()) {
                    editor.update(cx, |state, cx| state.set_line_number(shown, window, cx));
                }
                self.dismiss_hover(cx);
            }
            "toggle-keystrokes" => {
                self.keystrokes.enabled = !self.keystrokes.enabled;
                self.keystrokes.clear();
            }
            "customize-toolbar" => self.customize_toolbar(window, cx),
            "palette" => self.show_modal(Modal::Palette, window, cx),
            "select-color-theme" => self.pick_appearance(false, window, cx),
            "select-keymap" => self.choose_keymap(window, cx),
            "toggle-vim-mode" => {
                let enabled = !self.settings.vim_mode;
                if let Err(error) =
                    self.update_shared_settings(|settings| settings.vim_mode = enabled, cx)
                {
                    self.report_error("Change Vim Mode", &error, cx);
                }
            }
            "select-file-icon-theme" => self.pick_appearance(true, window, cx),
            "source-control" => self.open_source_control(window, cx),
            "manage-workspace-trust" => {
                let folder = self.active_trust_folder();
                self.open_workspace_trust(folder, window, cx);
            }
            "organization-policies" => {
                let mut details = crate::policy::report();
                let chains = self
                    .config_catalog
                    .policy_blocks
                    .values()
                    .cloned()
                    .collect::<Vec<_>>();
                if !chains.is_empty() {
                    details.push_str("\n\nBlocked dependencies\n");
                    details.push_str(&chains.join("\n"));
                }
                let dismissed = window.prompt(
                    PromptLevel::Info,
                    "Organization Policies",
                    Some(&details),
                    &["OK"],
                    cx,
                );
                cx.spawn(async move |_, _| {
                    let _ = dismissed.await;
                })
                .detach();
            }
            "about" => {
                let build = if cfg!(debug_assertions) {
                    "Debug build"
                } else {
                    "Release build"
                };
                let details = format!(
                    "{build} · {} · {}",
                    std::env::consts::OS,
                    std::env::consts::ARCH
                );
                let dismissed = window.prompt(
                    PromptLevel::Info,
                    concat!("DotDir ", env!("CARGO_PKG_VERSION")),
                    Some(&details),
                    &["OK"],
                    cx,
                );
                cx.spawn(async move |_, _| {
                    let _ = dismissed.await;
                })
                .detach();
            }
            "desktop-check" | "desktop-download" | "desktop-restart" | "desktop-notes" => {
                self.desktop_action(id, window, cx)
            }
            "check-extension-updates" | "update-all-extensions" => {
                self.open_marketplace(window, cx);
                self.show_updates(window, cx);
                self.check_updates(id == "update-all-extensions", cx);
            }
            "manage-node-runtimes" => self.manage_node(window, cx),
            "git-auto-fetch" => self.open_auto_fetch_settings(window, cx),
            "settings" => self.open_settings(None, window, cx),
            "extensions" => self.open_marketplace(window, cx),
            "find-in-files" | "replace-in-files" => {
                self.find.replace = id == "replace-in-files";
                self.show_modal(Modal::Search, window, cx);
                self.search_content.update(cx, |s, cx| s.focus(window, cx));
            }
            "find" => {
                self.find.replace = false;
                self.show_modal(Modal::Search, window, cx)
            }
            "focus-terminal" => {
                if self.terminal_has_focus(window, cx) || !self.panels_visible {
                    if !self.panels_visible {
                        self.panels_visible = true;
                        self.persist(cx);
                    }
                    self.focus_pane(self.active, window, cx);
                } else if self.terminal_visible {
                    self.focus_terminal_input(window, cx);
                } else {
                    self.command_line.update(cx, |s, cx| s.focus(window, cx));
                }
            }
            "terminal" => {
                if self.terminal_visible {
                    let focused = self.terminal_has_focus(window, cx);
                    self.terminal_visible = false;
                    self.panels_visible = true;
                    if focused {
                        self.command_line.update(cx, |s, cx| s.focus(window, cx));
                    } else {
                        self.focus_pane(self.active, window, cx);
                    }
                } else if self.ensure_terminal(cx) {
                    self.terminal_visible = true;
                    self.focus_terminal_input(window, cx);
                }
                self.persist(cx);
            }
            "panels" => {
                if self.panels_visible && !self.ensure_terminal(cx) {
                    return;
                }
                self.panels_visible = !self.panels_visible;
                if !self.panels_visible {
                    self.terminal_visible = true;
                    self.terminal_focus.focus(window, cx);
                } else {
                    self.focus_pane(self.active, window, cx);
                }
                self.persist(cx);
            }
            "command-line" if self.terminal_visible && self.shell_busy() => {
                self.focus_running_terminal(window, cx)
            }
            "command-line" => {
                if self.terminal_visible
                    && let Some(t) = self.terminals.get_mut(self.terminal_active)
                {
                    t.scroll_to_bottom();
                    cx.notify();
                }
                self.command_line.update(cx, |s, cx| s.focus(window, cx))
            }
            "escape" => {
                if self.close_path_suggestions(cx) {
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
                } else if let Some((pane, id)) =
                    Pane::visible_opposite_file(&self.panes, self.active)
                {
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
            "new-window" => self.open_new_window(None, window, cx),
            "quit" => self.request_close_window(window, cx),
            "quit-app" => self.request_quit_application(false, window, cx),
            id if id.starts_with("quickjs:") => {
                let values = self.vscode_context(window, cx);
                self.run_script_action(id, None, &values, cx);
            }
            id if id.starts_with("vscode:") => self.invoke_vscode(id, None, window, cx),
            _ => {
                if let Some((ext, c)) = self.extensions.iter().find_map(|e| {
                    e.contributions
                        .iter()
                        .find(|c| c.id == id && !self.declared_script_command(&e.manifest.id, id))
                        .map(|c| (e.manifest.id.clone(), c.clone()))
                }) {
                    self.invoke_extension(ext, c.id, c.title, json!(null), cx);
                }
            }
        }
        cx.notify();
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
    fn preview_target(&self) -> Option<(usize, usize)> {
        let pane = &self.panes[self.active];
        let tab = pane.tabs.get(pane.active)?;
        if tab.preview {
            return Some((self.active, pane.active));
        }
        self.panes[1 - self.active]
            .tabs
            .iter()
            .position(|target| target.preview && target.preview_source == Some(tab.id()))
            .map(|index| (1 - self.active, index))
    }
    fn preview_origin(&self, pane: usize) -> Option<u64> {
        (pane == self.active).then(|| self.panes[pane].tabs[self.panes[pane].active].id())
    }

    fn start_preview(&mut self, source: usize, window: &mut Window, cx: &mut Context<Self>) {
        let source_id = self.panes[source].tabs[self.panes[source].active].id();
        let pane = 1 - source;
        if let Some(index) = self.panes[pane]
            .tabs
            .iter()
            .position(|tab| tab.preview && tab.preview_source.is_some())
            .or_else(|| {
                self.panes[pane]
                    .tabs
                    .iter()
                    .position(Tab::is_definition_preview)
            })
        {
            self.panes[pane].tabs[index].preview_source = Some(source_id);
            self.panes[pane].active = index;
        } else {
            let id = self.id();
            let mut tab = Tab::new(TabContent::Pending {
                id,
                path: None,
                error: None,
            });
            tab.preview = true;
            tab.preview_source = Some(source_id);
            self.panes[pane].insert_after_active(tab);
        }
        let panel = &mut self.panes[pane];
        panel.tabs[panel.active].opposite_file = Some(OppositeFile {
            source: source_id,
            modified: false,
        });
        self.sync_previews(window, cx);
        cx.notify();
    }
    fn sync_previews(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.panels_visible {
            return;
        }
        for pane in 0..2 {
            let source = 1 - pane;
            let Some(source_tab) = self.panes[source].tabs.get(self.panes[source].active) else {
                continue;
            };
            let source_id = source_tab.id();
            if !self.panes[pane]
                .tabs
                .iter()
                .any(|tab| tab.preview && tab.preview_source == Some(source_id))
            {
                continue;
            }
            let path = self
                .directory(source)
                .and_then(Directory::focused)
                .filter(|entry| !entry.directory && !entry.parent)
                .map(|entry| entry.path.clone());
            // A switched-away source tab pauses following; it does not clear its preview.
            let targets = self.panes[pane]
                .tabs
                .iter()
                .filter(|tab| tab.follows_changed_file(source_id, &path))
                .map(Tab::id)
                .collect::<Vec<_>>();
            for id in targets {
                let request = self.id();
                let refocus = self.has_tab_focus(pane, id, window, cx);
                if let Some(tab) = self.panes[pane].tabs.iter_mut().find(|tab| tab.id() == id) {
                    tab.navigation = Default::default();
                    tab.begin_preview_load(path.clone(), request, Instant::now());
                }
                if refocus {
                    self.focus_pane(pane, window, cx);
                }
                self.release_unused_documents(cx);
                if let Some(path) = path.clone() {
                    self.open_document_into(pane, path, true, FileTab::Existing(id), window, cx);
                }
                cx.notify();
            }
        }
    }
    pub(crate) fn update_preview_display(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let mut next_redraw = None;
        let mut released = false;
        let mut refocus = None;
        for (pane_index, pane) in self.panes.iter_mut().enumerate() {
            for (index, tab) in pane.tabs.iter_mut().enumerate() {
                let visible = self.panels_visible && pane.active == index;
                if let Some(previous) = &tab.previous_preview {
                    if now >= previous.deadline
                        || (visible
                            && matches!(&tab.content, TabContent::Media { view, .. }
                            if view.update(cx, |view, cx| view.preview_ready(window, cx))))
                    {
                        tab.previous_preview = None;
                        released = true;
                        if visible && pane_index == self.active && self.focus.is_focused(window) {
                            refocus = Some(tab.id());
                        }
                    } else {
                        if visible {
                            next_redraw =
                                Some(next_redraw.map_or(previous.deadline, |deadline: Instant| {
                                    deadline.min(previous.deadline)
                                }));
                        }
                        if let TabContent::Media { view, .. } = &previous.content {
                            view.update(cx, |view, _| view.set_visible(false));
                        }
                    }
                }
                if let TabContent::Media { view, .. } = &tab.content {
                    view.update(cx, |view, _| {
                        view.set_visible(visible && tab.previous_preview.is_none())
                    });
                }
            }
        }
        if released {
            self.release_unused_documents(cx);
        }
        if let Some(deadline) = next_redraw {
            self.redraw_at(deadline, window, cx);
        }
        if let Some(id) = refocus {
            let view = cx.weak_entity();
            window.on_next_frame(move |window, cx| {
                let _ = view.update(cx, |this, cx| {
                    let pane = &this.panes[this.active];
                    if !this.has_dialog()
                        && this.focus.is_focused(window)
                        && pane.tabs[pane.active].id() == id
                    {
                        this.focus_active_content(window, cx);
                    }
                });
            });
        }
    }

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
                        .filter(|doc| doc.can_reload() && doc.path.host_path().is_some())
                        .map(|doc| {
                            (
                                doc.id,
                                doc.path.clone(),
                                doc.last_disk_revision,
                                doc.saved,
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
                        for (id, path, last_revision, previous, readonly, forced_text, codec) in
                            files
                        {
                            if let Some((revision, result)) = text_file::check_for_update(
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
                .or_else(|| Some(vscode::language_id(name))),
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
            "plaintext" => "Plain Text",
            "xml" => "XML",
            "html" => "HTML",
            "css" => "CSS",
            "json" => "JSON",
            "jsonc" => "JSON with Comments",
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
        let items = std::iter::once(vscode::QuickPickItem {
            label: "Automatic".into(),
            description: Some("Use language detection".into()),
            detail: None,
            separator: false,
        })
        .chain(ids.iter().map(|s| vscode::QuickPickItem {
            label: Self::language_title(s),
            description: Some(s.clone()),
            detail: None,
            separator: false,
        }))
        .collect();
        let title = if doc.untitled.is_some() {
            "Select Language"
        } else {
            "Select Language for This File"
        };
        self.show_modal(
            Modal::QuickPick {
                request: vscode::QuickPick {
                    title: Some(title.into()),
                    place_holder: Some("Search languages".into()),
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
                if self.config_catalog.languages.language(name).is_some()
                    || vscode::language_id(name) != "plaintext"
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

    fn create_text_document(
        &mut self,
        codec: crate::encoding::Codec,
        path: Location,
        text: String,
        hash: ContentHash,
        disk_revision: Option<DiskRevision>,
        remote_edit: Option<RemoteDocument>,
        readonly: bool,
        forced_text: bool,
        settings_draft_root: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> u64 {
        let id = self.id();
        let detected_language = self.detect_language(&path, &text);
        let language = language_for(path.name_path());
        let cursor = self.workspace.restore_cursor(&SavedLocation::from(&path));
        let input = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language)
                .soft_wrap(false)
                .line_number(false)
                .default_value(text)
        });
        input.update(cx, |state, cx| {
            self.grammars
                .configure_as(path.name_path(), detected_language.as_deref(), state, cx)
        });
        if let Some(cursor) = cursor {
            input.update(cx, |editor, cx| cursor.restore(editor, cx));
        }
        let subscription = cx.subscribe_in(
            &input,
            window,
            move |this, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.typing_edit(id, window, cx);
                    // Bound the crash-loss interval even during continuous typing.
                    this.draft_due
                        .get_or_insert_with(|| Instant::now() + Duration::from_secs(1));
                }
                if matches!(event, InputEvent::Change)
                    && let Some(doc) = this.documents.get_mut(&id)
                {
                    let was_dirty = doc.dirty();
                    doc.version += 1;
                    doc.edited = true;
                    doc.reload_error = None;
                    doc.clear_diagnostic_decorations(cx);
                    if let Some(view) = &doc.inactive_view {
                        let text = input.read(cx).value();
                        view.input.update(cx, |editor, cx| {
                            let scroll = editor.scroll_offset();
                            editor.set_value(text, window, cx);
                            editor.set_scroll_offset(scroll, cx);
                        });
                    }
                    let text = input.read(cx).text().clone();
                    if doc.path.local().is_none() && !doc.readonly {
                        this.language_servers
                            .virtual_text(&doc.path, Some(text.clone()));
                    }
                    let history = input.read(cx).history_change().map(|(_, action)| action);
                    for buffer in &doc.services.buffers {
                        buffer.change_with_history(text.clone(), history);
                    }
                    if this.hover.is_for_document(id) && this.hover.clear() {
                        cx.notify();
                    }
                    // The editor redraws itself. Rebuild the surrounding
                    // panes only when their modified indicator changes.
                    if !was_dirty && doc.dirty() {
                        let mut pinned = false;
                        for tab in this.panes.iter_mut().flat_map(|pane| &mut pane.tabs) {
                            if matches!(tab.content, TabContent::Document(doc) if doc == id) {
                                pinned |= tab.preview;
                                tab.mark_edited();
                            }
                        }
                        if pinned {
                            this.persist(cx);
                        }
                        cx.notify();
                    }
                }
            },
        );
        let mut gutter = vcs_gutter::Gutter::default();
        gutter.attach(&input, cx);
        self.documents.register(Document {
            gutter_provider: Default::default(),
            gutter,
            draft_cache: Default::default(),
            id,
            path,
            input,
            inactive_view: None,
            diagnostics: DiagnosticDecorations::default(),
            vim: Default::default(),
            settings_draft_root,
            language_override: None,
            detected_language,
            untitled: None,
            forced_text,
            codec,
            saved: hash,
            remote_edit,
            version: 1,
            saved_version: 1,
            readonly,
            line_wrap: Some(false),
            editor_options: Default::default(),
            line_numbers: false,
            saving: false,
            edited: false,
            last_disk_revision: disk_revision,
            reload_error: None,
            services: Default::default(),
            editing: Default::default(),
            typescript: None,
            lsp_status: None,
            restricted_folder: None,
            _subscription: subscription,
        });
        id
    }
    fn release_unused_documents(&mut self, cx: &App) {
        let used = self
            .panes
            .iter()
            .flat_map(|pane| &pane.tabs)
            .flat_map(|tab| {
                std::iter::once(&tab.content).chain(
                    tab.previous_preview
                        .as_ref()
                        .map(|previous| &previous.content),
                )
            })
            .filter_map(|content| match content {
                TabContent::Document(id) => Some(*id),
                _ => None,
            })
            .collect::<std::collections::HashSet<_>>();
        for document in self
            .documents
            .release_unused(&used, |id| self.extension_documents.retains(id))
        {
            self.workspace.remember_cursor(
                SavedLocation::from(&document.path),
                CursorPosition::capture(document.input.read(cx)),
            );
            if !document.readonly || document.services.primary().is_some() {
                self.language_servers.virtual_text(&document.path, None);
            }
        }
    }
    fn has_tab_focus(&self, pane: usize, id: u64, window: &Window, cx: &App) -> bool {
        let tab = &self.panes[pane].tabs[self.panes[pane].active];
        if self.active != pane || self.has_dialog() || tab.id() != id {
            return false;
        }
        if tab.previous_preview.is_some() {
            return self.focus.contains_focused(window, cx);
        }
        match &tab.content {
            TabContent::Document(id) => self.documents.get(id).is_some_and(|document| {
                document
                    .input
                    .read(cx)
                    .focus_handle(cx)
                    .contains_focused(window, cx)
            }),
            TabContent::Media { view, .. } => {
                view.read(cx).focus_handle(cx).contains_focused(window, cx)
            }
            TabContent::Hex { view, .. } => {
                view.read(cx).focus_handle().contains_focused(window, cx)
            }
            _ => self.focus.contains_focused(window, cx),
        }
    }

    fn install_content(
        &mut self,
        pane: usize,
        content: TabContent,
        target: FileTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.install_content_with_focus(pane, content, target, true, window, cx);
    }

    fn install_content_with_focus(
        &mut self,
        pane: usize,
        content: TabContent,
        target: FileTab,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(id) = target.existing() {
            let refocus = self.has_tab_focus(pane, id, window, cx);
            if let Some(tab) = self.panes[pane].tabs.iter_mut().find(|tab| tab.id() == id) {
                if !matches!(content, TabContent::Media { .. }) {
                    tab.previous_preview = None;
                }
                tab.content = content;
                tab.pending_view = None;
            }
            self.release_unused_documents(cx);
            if refocus {
                self.focus_pane(pane, window, cx);
            }
            cx.notify();
            return;
        }
        let existing =
            self.panes[pane]
                .tabs
                .iter()
                .position(|tab| match (&tab.content, &content) {
                    (TabContent::Document(existing), TabContent::Document(id)) => existing == id,
                    (TabContent::Image { path: existing, .. }, TabContent::Image { path, .. })
                    | (TabContent::Media { path: existing, .. }, TabContent::Media { path, .. })
                        if matches!(
                            target,
                            FileTab::Preview { .. }
                                | FileTab::ByteMatch(_)
                                | FileTab::OppositeEdit { .. }
                        ) =>
                    {
                        existing == path
                    }
                    (
                        TabContent::Hex {
                            path: existing_path,
                            view: existing,
                            ..
                        },
                        TabContent::Hex { path, view, .. },
                    ) => {
                        existing_path == path
                            && existing.read(cx).readonly == view.read(cx).readonly
                    }
                    _ => false,
                });
        let tab = if matches!(content, TabContent::Document(_)) {
            Tab::with_id(self.id(), content)
        } else {
            Tab::new(content)
        };
        if matches!(
            target,
            FileTab::Preview { .. } | FileTab::ByteMatch(_) | FileTab::OppositeEdit { .. }
        ) {
            let after = match target {
                FileTab::Preview { after } => after,
                _ => None,
            };
            let dirty = self
                .file_changes(&tab.content, cx)
                .is_some_and(|(_, _, dirty)| dirty);
            self.panes[pane].show_file_preview(tab, existing, dirty, after);
            if let FileTab::OppositeEdit { source } = target {
                let panel = &mut self.panes[pane];
                panel.tabs[panel.active].opposite_file = Some(OppositeFile {
                    source,
                    modified: dirty,
                });
            }
            self.release_unused_documents(cx);
        } else if let Some(index) = existing {
            self.panes[pane].tabs[index].make_permanent();
            self.panes[pane].active = index;
        } else {
            self.panes[pane].insert_after_active(tab);
        }
        let panel = &mut self.panes[pane];
        let tab = &mut panel.tabs[panel.active];
        if matches!(tab.content, TabContent::Document(_)) {
            // Direct opens (including an already open F3/F4 target) start fresh.
            // Only an explicit jump or traversal carries a trail across the read.
            tab.navigation = self.pending_navigation[pane]
                .take()
                .filter(|(request, _)| *request == self.open_request[pane])
                .map(|(_, history)| history)
                .unwrap_or_default();
        }
        if focus {
            self.focus_pane(pane, window, cx);
        }
        self.persist(cx);
    }

    fn hex_content(
        &self,
        id: u64,
        path: Location,
        buffer: Entity<HexBuffer>,
        readonly: bool,
        mode: ByteViewMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TabContent {
        let readonly = readonly || path.local().is_none();
        let view =
            cx.new(|cx| HexView::new(buffer.clone(), readonly, mode, self.palette, window, cx));
        let subscription = cx.observe(&buffer, move |this, buffer, cx| {
            if !readonly
                && buffer.read(cx).dirty()
                && let Some((pane, index)) = this.tab_position(id)
                && this.panes[pane].tabs[index].preview
            {
                this.panes[pane].tabs[index].mark_edited();
                this.persist(cx);
            }
            cx.notify();
        });
        TabContent::Hex {
            id,
            path,
            view,
            _subscription: subscription,
        }
    }
    pub fn open_document(
        &mut self,
        pane: usize,
        path: PathBuf,
        readonly: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_document_into(pane, path.into(), readonly, FileTab::Permanent, window, cx);
    }
    fn open_entry(
        &mut self,
        pane: usize,
        entry: Entry,
        external: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if entry.directory {
            self.navigate(pane, entry.path, window, cx);
        } else if let Some(path) = entry
            .path
            .local()
            .filter(|p| crate::callback::is_dotdir_package(p))
        {
            self.confirm_extension_package(path.to_owned(), window, cx);
        } else {
            self.enter_possible_archive(pane, entry, Some(external), window, cx);
        }
    }

    // Right only enters containers. Enter and double-click retain their normal
    // file action if a bounded signature probe finds no archive.
    fn enter_possible_archive(
        &mut self,
        pane: usize,
        entry: Entry,
        fallback: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(format) = ARCHIVE_FORMATS.for_path(entry.path.name_path()) {
            return self.enter_archive(pane, entry.path, format, window, cx);
        }
        let Some(path) = entry.path.local().map(Path::to_owned) else {
            if let Some(external) = fallback {
                self.open_regular_entry(pane, entry, external, window, cx)
            }
            return;
        };
        let Some(directory) = self.directory(pane) else {
            return;
        };
        let listing = directory.id;
        self.open_request[pane] += 1;
        let request = self.open_request[pane];
        let probe = cx.background_executor().spawn(async move {
            let format = crate::detection::local_archive(&path);
            let run = format.is_none()
                && fallback == Some(true)
                && crate::system_open::runs_in_terminal(&path);
            (format, run)
        });
        cx.spawn_in(window, async move |this, cx| {
            let (format, run) = probe.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.active != pane
                    || this.open_request[pane] != request
                    || this.has_dialog()
                    || !this.directory(pane).is_some_and(|d| {
                        d.id == listing && d.focused().is_some_and(|e| e.path == entry.path)
                    })
                {
                    return;
                }
                if let Some(format) = format {
                    this.enter_archive(pane, entry.path, format, window, cx);
                } else if run && let Some(path) = entry.path.local() {
                    this.request_shell_file(path.to_owned(), false, window, cx);
                } else if let Some(external) = fallback {
                    this.open_regular_entry(pane, entry, external, window, cx);
                }
            });
        })
        .detach();
    }
    fn enter_archive(
        &mut self,
        pane: usize,
        path: Location,
        format: &'static dyn dotdir_archive_api::ArchiveFormat,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match Archive::mount_location(path, format) {
            Ok(root) => self.navigate(pane, root, window, cx),
            Err(error) => self.error(error, cx),
        }
    }
    pub(crate) fn open_system_location(
        &mut self,
        location: &Location,
        current_folder: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = location.local() else {
            self.error(
                "Open with System Default requires a local file or folder.",
                cx,
            );
            return;
        };
        let metadata = match std::fs::metadata(path) {
            Ok(m) => m,
            Err(e) => {
                self.error(e, cx);
                return;
            }
        };
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        #[cfg(unix)]
        let mode = std::os::unix::fs::PermissionsExt::mode(&metadata.permissions());
        #[cfg(not(unix))]
        let mode = 0;
        let app = metadata.is_dir() && !current_folder && crate::system_open::is_application(path);
        let folder = metadata.is_dir() && !app;
        let risk = if app {
            Some("This is a macOS application bundle.".into())
        } else if folder {
            None
        } else {
            crate::display_name::launch_risk(&name, mode)
        };
        self.request_system_open(path.to_owned(), name, folder, risk, window, cx);
    }
    fn request_system_open(
        &mut self,
        path: PathBuf,
        name: String,
        folder: bool,
        risk: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let warning = crate::display_name::name_warning(&name);
        let risk = risk.filter(|_| warning.is_some() || self.settings.confirm_run_programs);
        if warning.is_some() || risk.is_some() {
            // Never let a disguised name or a program open on a single keypress.
            let title = if risk.is_some() {
                "Run Program?"
            } else {
                "Open Suspicious File?"
            };
            let shown = crate::display_name::display_name(&name);
            let mut description = format!("Open “{shown}” with the system?");
            for reason in [warning.map(|w| format!("{w}.")), risk]
                .into_iter()
                .flatten()
            {
                description.push('\n');
                description.push_str(&reason);
            }
            self.skip_run_confirmation = false;
            self.prompt(
                PromptKind::OpenExternal {
                    path,
                    target: LaunchTarget::System { folder },
                    // Disguised names always ask; only plain programs can opt out.
                    can_skip: warning.is_none(),
                },
                title,
                description,
                String::new(),
                window,
                cx,
            );
            return;
        }
        self.launch_system(path, folder, cx);
    }
    fn launch_system(&mut self, path: PathBuf, folder: bool, cx: &mut Context<Self>) {
        let task = cx
            .background_executor()
            .spawn(async move { crate::system_open::launch(&path, folder) });
        cx.spawn(async move |this, cx| {
            if let Err(e) = task.await {
                let _ = this.update(cx, |this, cx| {
                    this.error(format!("Could not open item: {e}"), cx)
                });
            }
        })
        .detach();
    }
    fn open_regular_entry(
        &mut self,
        pane: usize,
        entry: Entry,
        external: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = entry.path.local().filter(|_| external) {
            let risk = crate::display_name::launch_risk(&entry.name, entry.mode);
            self.request_system_open(path.to_owned(), entry.name, false, risk, window, cx);
        } else {
            let readonly = entry.path.archive_member().is_some()
                || matches!(entry.path, Location::Provider(_));
            self.open_document_into(pane, entry.path, readonly, FileTab::Permanent, window, cx);
        }
    }
    fn open_document_into(
        &mut self,
        pane: usize,
        path: Location,
        readonly: bool,
        target: FileTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_file_into(pane, path, readonly, target, None, window, cx);
    }

    fn can_edit_remote_document(&self, path: &Location) -> bool {
        matches!(path, Location::Provider(path) if self.filesystems.can_edit_remote(path))
    }

    fn viewer_filter(&self, path: &Location) -> Option<MediaFilter> {
        let bundled = MediaFilter::bundled();
        let builtin = bundled
            .matches(path.name_path())
            .then(|| (crate::media::VIEWER.priority, bundled.clone()));
        let extensions = self
            .extensions
            .iter()
            .flat_map(|e| &e.contributions)
            .filter_map(|c| c.viewer.as_ref())
            .filter_map(|v| {
                MediaFilter::new(&v.patterns)
                    .ok()
                    .filter(|f| f.matches(path.name_path()))
                    .map(|f| (v.priority, f))
            });
        builtin
            .into_iter()
            .chain(extensions)
            .max_by_key(|(priority, _)| *priority)
            .map(|(_, filter)| filter)
    }

    pub(crate) fn has_media_viewer(&self, path: &Location) -> bool {
        self.viewer_hints
            .get(path)
            .is_some_and(|h| h.image().is_some())
            || image_format(path).is_some()
            || self.viewer_filter(path).is_some()
    }

    fn preferred_viewer(&self, path: &Location) -> ViewerPresentation {
        self.settings
            .viewer_presentations
            .get(&ViewerPresentation::file_type(path.name_path()))
            .copied()
            .unwrap_or_default()
    }

    pub(crate) fn viewer_menu(
        &self,
        tab: u64,
        path: &Location,
        current: ViewerPresentation,
        cx: &Context<Self>,
    ) -> ViewerMenu {
        ViewerMenu {
            owner: cx.weak_entity(),
            tab,
            path: path.clone(),
            current,
            archive: self.viewer_archive(path).is_some(),
            extension: self.provider(path).map(|v| v.2),
            preference: self.preferred_viewer(path),
            palette: self.palette,
        }
    }

    pub(crate) fn select_viewer_presentation(
        &mut self,
        tab: u64,
        path: &Location,
        mode: ViewerPresentation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((pane, index)) = self.tab_position(tab) else {
            return;
        };
        if self.panes[pane].active != index {
            return;
        }
        let current = match &self.panes[pane].tabs[index].content {
            TabContent::Document(id) => self
                .documents
                .get(id)
                .filter(|d| d.readonly)
                .map(|d| &d.path),
            TabContent::Directory(b) => b.current().path.archive_source(),
            TabContent::Hex { path, view, .. } if view.read(cx).readonly => Some(path),
            TabContent::Image { path, .. } | TabContent::Media { path, .. } => Some(path),
            _ => None,
        };
        if current != Some(path) {
            return;
        }
        let key = ViewerPresentation::file_type(path.name_path());
        if let Err(error) = self.update_shared_settings(
            |settings| {
                if mode == ViewerPresentation::Auto {
                    settings.viewer_presentations.remove(&key);
                } else {
                    settings.viewer_presentations.insert(key, mode);
                }
            },
            cx,
        ) {
            self.error(error, cx);
            return;
        }
        self.focus_pane(pane, window, cx);
        self.open_file_into(
            pane,
            path.clone(),
            true,
            FileTab::Existing(tab),
            None,
            window,
            cx,
        );
    }

    pub(crate) fn viewer_archive(
        &self,
        path: &Location,
    ) -> Option<&'static dyn dotdir_archive_api::ArchiveFormat> {
        let name = self
            .viewer_hints
            .get(path)
            .and_then(|h| h.archive())
            .map(Path::new)
            .unwrap_or_else(|| path.name_path());
        ARCHIVE_FORMATS.for_path(name)
    }

    fn install_presentation(
        &mut self,
        pane: usize,
        path: Location,
        target: FileTab,
        mode: ViewerPresentation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = target.existing();
        if mode == ViewerPresentation::Archive
            && let Some(format) = self.viewer_archive(&path)
        {
            match Archive::mount_location(path, format) {
                Ok(root) => {
                    let id = self.id();
                    self.install_content(
                        pane,
                        TabContent::Directory(DirectoryBrowser::new(id, root)),
                        target,
                        window,
                        cx,
                    );
                    self.reload(id);
                }
                Err(e) => self.error(e, cx),
            }
            return;
        }
        if mode == ViewerPresentation::Extension {
            if let Some(provider) = self.provider(&path) {
                if tab.is_none() {
                    self.open_request[pane] += 1;
                }
                let id = self.id();
                let owner = cx.weak_entity();
                let fs = self.filesystems.clone();
                let viewer = cx.new(|cx| {
                    native_viewer::View::new(owner, fs, path.clone(), provider, window, cx)
                });
                self.install_content(
                    pane,
                    TabContent::Image {
                        id,
                        path,
                        image: None,
                        viewer: Some(viewer),
                    },
                    target,
                    window,
                    cx,
                );
                return;
            }
        }
        if mode == ViewerPresentation::Media {
            if let Some(filter) = self.viewer_filter(&path) {
                if tab.is_none() {
                    self.open_request[pane] += 1;
                }
                let id = tab.unwrap_or_else(|| self.id());
                let source = if tab.is_some() { 1 - pane } else { self.active };
                let sort = self.directory(source).map(|d| d.sort).unwrap_or_default();
                let parent = path.parent();
                let source_directory = self
                    .directory(source)
                    .filter(|d| {
                        Some(&d.path) == parent.as_ref()
                            || path.local().and_then(Path::parent).is_some_and(|parent| {
                                d.path
                                    .local()
                                    .and_then(|directory| directory.canonicalize().ok())
                                    .as_deref()
                                    == Some(parent)
                            })
                    })
                    .map(|d| (d.id, d.path.clone()));
                let view = cx.new(|cx| {
                    MediaViewer::new(
                        path.clone(),
                        self.filesystems.clone(),
                        filter,
                        self.settings.show_hidden,
                        sort,
                        window,
                        cx,
                    )
                });
                if tab
                    .and_then(|id| self.panes[pane].tabs.iter().find(|tab| tab.id() == id))
                    .is_some_and(|tab| tab.previous_preview.is_some())
                {
                    view.update(cx, |view, _| view.set_visible(false));
                }
                let subscription = cx.subscribe_in(
                    &view,
                    window,
                    move |this, view, event, window, cx| match event {
                        MediaEvent::AvailabilityChanged => cx.notify(),
                        MediaEvent::Close => {
                            if let Some((pane, index)) = this.tab_position(id)
                                && matches!(&this.panes[pane].tabs[index].content,
                                    TabContent::Media { view: current, .. } if current == view)
                            {
                                this.request_close_tab(pane, id, window, cx);
                            }
                        }
                        MediaEvent::Changed => {
                            let Some((pane, index)) = this.tab_position(id) else {
                                return;
                            };
                            let target = &mut this.panes[pane].tabs[index];
                            let TabContent::Media {
                                path,
                                view: current,
                                ..
                            } = &mut target.content
                            else {
                                return;
                            };
                            if current.entity_id() != view.entity_id() {
                                return;
                            }
                            let new_path = view.read(cx).path.clone();
                            *path = new_path.clone();
                            let following = target.preview;
                            let (rows, columns) = this.layout(window);
                            let mut selected_path = None;
                            if (tab.is_none() || following)
                                && let Some((id, original_path)) = &source_directory
                                && let Some(directory) = this.directory_by_id(*id)
                                && &directory.path == original_path
                                && let Some(index) = directory
                                    .entries
                                    .iter()
                                    .position(|e| e.path.file_name() == new_path.file_name())
                            {
                                directory.cursor = index;
                                directory.ensure_visible(rows, columns);
                                selected_path = Some(directory.entries[index].path.clone());
                            }
                            if following {
                                // Keep the source spelling (e.g. /tmp versus /private/tmp).
                                // Decoder status changes must not restart the same preview.
                                this.panes[pane].tabs[index].preview_path =
                                    selected_path.or(Some(new_path));
                            }
                            if this.active == pane
                                && this.panes[pane].active == index
                                && !this.has_dialog()
                            {
                                this.focus_pane(pane, window, cx);
                            }
                            cx.notify();
                        }
                    },
                );
                self.install_content(
                    pane,
                    TabContent::Media {
                        id,
                        path,
                        view,
                        _subscription: subscription,
                    },
                    target,
                    window,
                    cx,
                );
                return;
            }
        }
        self.error("The requested viewer is no longer available.", cx);
    }
    fn open_file_into(
        &mut self,
        pane: usize,
        path: Location,
        readonly: bool,
        target: FileTab,
        byte_mode: Option<ByteViewMode>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = target.existing();
        let path = match path {
            Location::Local(path) => Location::Local(path.canonicalize().unwrap_or(path)),
            archive => archive,
        };
        let mode = byte_mode.map(ViewerPresentation::from).unwrap_or_else(|| {
            if matches!(target, FileTab::EncodedPreview(..)) {
                return ViewerPresentation::Text;
            }
            if readonly {
                self.preferred_viewer(&path)
            } else {
                ViewerPresentation::Auto
            }
        });
        let force_text = mode == ViewerPresentation::Text;
        let byte_mode = mode.bytes();
        // A synchronous media or byte-mode switch must supersede outstanding reads too.
        let existing_request = tab.map(|id| {
            let generation = self.id();
            if let Some(t) = self.panes[pane].tabs.iter_mut().find(|t| t.id() == id) {
                t.load_request = generation;
            }
            generation
        });
        if let (Some(id), Some(mode)) = (tab, byte_mode)
            && let Some(TabContent::Hex {
                path: existing,
                view,
                ..
            }) = self.panes[pane]
                .tabs
                .iter()
                .find(|t| t.id() == id)
                .map(|t| &t.content)
            && *existing == path
            && view.read(cx).readonly == readonly
        {
            view.update(cx, |view, cx| view.set_mode(mode, window, cx));
            cx.notify();
            return;
        }
        let readonly = readonly || (!path.editable() && !self.can_edit_remote_document(&path));
        if let Some(mode) = byte_mode
            && tab.is_none()
            && let Some((index, view)) =
                self.panes[pane]
                    .tabs
                    .iter()
                    .enumerate()
                    .find_map(|(index, tab)| match &tab.content {
                        TabContent::Hex {
                            path: existing,
                            view,
                            ..
                        } if *existing == path
                            && view.read(cx).readonly == (readonly || path.local().is_none()) =>
                        {
                            Some((index, view.clone()))
                        }
                        _ => None,
                    })
        {
            view.update(cx, |view, cx| view.set_mode(mode, window, cx));
            if let FileTab::ByteMatch(offset) = target {
                view.update(cx, |v, cx| v.select(offset, window, cx));
            }
            self.set_tab(pane, index, window, cx);
            return;
        }
        if matches!(mode, ViewerPresentation::Auto | ViewerPresentation::Text)
            && let Some(doc) = self
                .documents
                .values_mut()
                .find(|d| d.path == path && d.forced_text == force_text && d.readonly == readonly)
        {
            let id = doc.id;
            if !readonly && let Err(error) = doc.enable_editing() {
                self.error(error, cx);
                return;
            }
            self.enable_language_server(id, cx);
            if tab.is_none() {
                self.open_request[pane] += 1;
            }
            self.install_content(pane, TabContent::Document(id), target, window, cx);
            return;
        }
        if tab.is_none() {
            self.open_request[pane] += 1;
        }
        let request = existing_request.unwrap_or(self.open_request[pane]);
        let tx = self.tx.clone();
        let filesystems = self.filesystems.clone();
        if tab.is_none() {
            self.status = format!("Opening {}…", path.display());
        }
        let encoding = match target {
            FileTab::EncodedPreview(_, encoding) => Some(encoding.to_owned()),
            _ => path.local().and_then(|p| self.resource_encoding(p)),
        };
        let catalog = self.config_catalog.clone();
        let enabled = self.settings.vscode.enabled.clone();
        let media = self.viewer_filter(&path).is_some();
        std::thread::spawn(move || {
            let mut hint = None;
            let mut probe =
                |file: &hex_file::HexFile, bytes: &[u8]| -> anyhow::Result<Option<OpenedFile>> {
                    let len = file.source.len();
                    let detected = hint.insert(catalog.hint(
                        path.name_path(),
                        bytes,
                        len == bytes.len() as u64,
                        &enabled,
                    ));
                    detected.open(&path, file, mode, media)
                };
            let result = hex_file::open_with(
                &path,
                readonly,
                mode,
                &filesystems,
                encoding.as_deref(),
                readonly.then_some(&mut probe),
            );
            let _ = tx.send(Message::Opened {
                request,
                pane,
                path,
                readonly,
                target,
                byte_mode: byte_mode.unwrap_or(if readonly {
                    ByteViewMode::Dump
                } else {
                    ByteViewMode::Hex
                }),
                hint,
                result,
            });
        });
    }
    fn schema_language(&self, path: &Path) -> Option<&'static str> {
        if crate::syntax::configuration_language(path).is_some() {
            return None;
        }
        let json = &self.config_catalog.json;
        let language = json.language(path)?;
        // Keep explicitly enabled language providers for files without a schema association.
        if self.is_settings_file(&Location::Local(path.into()))
            || path.ends_with(".vscode/settings.json")
            || json.associated(path)
            || vscode::language_extension(&self.vscode_extensions, &self.settings.vscode, path)
                .is_none()
        {
            Some(language)
        } else {
            None
        }
    }

    fn enable_language_server(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(doc) = self
            .documents
            .get(&id)
            .filter(|doc| self.language_document(doc) && doc.services.primary().is_none())
        else {
            return;
        };
        let path = doc.path.clone();
        let text = doc.input.read(cx).text().clone();
        let snapshot = text.clone();
        let requested = doc.requested_language().map(str::to_owned);
        let buffer = if let Some((local, language)) = path
            .local()
            .filter(|_| self.config_catalog.json.provider.is_some())
            .and_then(|p| match requested.as_deref() {
                Some("json") => Some((p, "json")),
                Some("jsonc") => Some((p, "jsonc")),
                Some(_) => None,
                None => self.schema_language(p).map(|language| (p, language)),
            }) {
            let Some(parent) = local.parent() else { return };
            let root = doc
                .settings_draft_root
                .as_deref()
                .or_else(|| {
                    local
                        .ends_with(".vscode/settings.json")
                        .then(|| parent.parent())
                        .flatten()
                })
                .or_else(|| crate::activation::settings_workspace(parent))
                .unwrap_or(parent);
            let trusted = self.settings.trusts(root)
                && (local
                    .canonicalize()
                    .is_ok_and(|target| self.settings.trusts(&target))
                    || doc.settings_draft_root.is_some());
            let buffer = self.language_servers.attach_json(
                id,
                local,
                text,
                language,
                root,
                trusted,
                &self.config_catalog,
            );
            self.documents.get_mut(&id).unwrap().restricted_folder =
                (!trusted).then(|| root.to_owned());
            buffer
        } else if let Some(local) = path.local() {
            let Ok(target) = local.canonicalize() else {
                return;
            };
            let restricted_folder_for = |settings: &Settings, root: &Path| {
                if !settings.trusts(root) {
                    Some(root.to_owned())
                } else if settings.trust_source(&target).is_none() {
                    target.parent().map(Path::to_owned)
                } else {
                    None
                }
            };
            use crate::typescript::{Mode, Selection};
            let native = match requested.as_deref() {
                choice
                    if self.language_servers.projected(local)
                        && choice
                            .is_none_or(|id| local.extension().is_some_and(|ext| ext == id)) =>
                {
                    local.extension().and_then(|ext| ext.to_str())
                }
                Some(id) => crate::typescript::by_id(id),
                None => crate::typescript::language(local),
            }
            .and_then(|language| {
                Some((
                    language,
                    self.language_servers.typescript_project(local, language)?,
                ))
            });
            let doc = self.documents.get_mut(&id).unwrap();
            doc.typescript = native.as_ref().map(|(language, project)| {
                doc.restricted_folder = restricted_folder_for(&self.settings, &project.root);
                Selection::load(
                    &project.root,
                    language,
                    doc.restricted_folder.is_none(),
                    &self.config_catalog,
                    &mut self.settings.vscode,
                )
            });
            let mode = doc.typescript.as_ref().map_or(Mode::Auto, |s| s.mode);
            let candidate = |restricted_only: bool| {
                let (extension, language) = if let Some(id) = requested.as_deref() {
                    self.vscode_extensions
                        .iter()
                        .rev()
                        .filter(|e| {
                            self.settings.vscode.enabled(&e.id)
                                && (!restricted_only || e.available(false))
                        })
                        .filter_map(|e| e.match_id(id).map(|(score, _)| (score, e)))
                        .filter(|(score, _)| *score >= 2 || native.is_none())
                        .max_by_key(|(score, _)| *score)
                        .map(|(_, e)| (e, id))
                } else {
                    vscode::matching_language_extension(
                        &self.vscode_extensions,
                        &self.settings.vscode,
                        local,
                        |ext| !restricted_only || ext.available(false),
                    )
                }?;
                let mut project = self
                    .language_servers
                    .project_for(local, extension, language)?;
                let restricted_folder = restricted_folder_for(&self.settings, &project.root);
                project.trusted = restricted_folder.is_none();
                Some((extension, language, project, restricted_folder))
            };
            let preferred = match mode
                .for_document(self.language_servers.projected(local))
                .external(|| candidate(false))
            {
                Ok(value) => value,
                Err(status) => {
                    self.documents.get_mut(&id).unwrap().lsp_status = Some(status.into());
                    return;
                }
            };
            if let Some(preferred) = preferred {
                let (extension, language, project, untrusted) =
                    if preferred.0.available(preferred.2.trusted) {
                        preferred
                    } else {
                        candidate(true).unwrap_or(preferred)
                    };
                self.documents.get_mut(&id).unwrap().restricted_folder = untrusted.clone();
                if let Some(root) = untrusted {
                    let doc = self.documents.get_mut(&id).unwrap();
                    doc.lsp_status = None;
                    if extension.restricted_support() != vscode::RestrictedSupport::Full
                        && self.trust_prompt.is_none()
                        && self.declined_trust.insert(root.to_owned())
                    {
                        self.trust_prompt = Some(root.to_owned());
                    }
                    if !extension.available(false) {
                        doc.lsp_status = Some(format!(
                            "{} unavailable in Restricted Mode",
                            extension.title
                        ));
                        return;
                    }
                }
                self.language_servers.attach_project(
                    project,
                    id,
                    local,
                    text,
                    language,
                    extension,
                    &self.settings.vscode,
                )
            } else {
                let Some((language, mut project)) = native else {
                    return;
                };
                if let Err(error) =
                    crate::native_package::installed_package(&self.extensions_directory())
                {
                    self.documents.get_mut(&id).unwrap().lsp_status = Some(error.to_string());
                    return;
                }
                let restricted = restricted_folder_for(&self.settings, &project.root);
                self.documents.get_mut(&id).unwrap().restricted_folder = restricted.clone();
                if let Some(root) = restricted {
                    self.documents.get_mut(&id).unwrap().lsp_status =
                        Some("Native TypeScript requires workspace trust".into());
                    if self.trust_prompt.is_none() && self.declined_trust.insert(root.clone()) {
                        self.trust_prompt = Some(root);
                    }
                    return;
                }
                project.trusted = true;
                let executable = match std::env::current_exe() {
                    Ok(path) => path,
                    Err(error) => {
                        self.documents.get_mut(&id).unwrap().lsp_status =
                            Some(format!("Cannot start native TypeScript: {error}"));
                        return;
                    }
                };
                let buffer = self
                    .language_servers
                    .attach_typescript(project, id, local, text, language, executable);
                self.language_servers
                    .configure_typescript(&self.config_catalog, &self.settings.vscode);
                buffer
            }
        } else if self.virtual_workspace(&path) {
            if !doc.readonly {
                self.language_servers
                    .virtual_text(&path, Some(text.clone()));
            }
            let Some((extension, language)) = Self::virtual_typescript(
                &path,
                &self.vscode_extensions,
                &self.config_catalog,
                &self.settings.vscode,
            ) else {
                return;
            };
            match std::env::current_exe()
                .map_err(anyhow::Error::from)
                .and_then(|exe| {
                    self.language_servers.attach_virtual(
                        id,
                        &path,
                        text,
                        extension,
                        &exe,
                        language,
                        &self.settings.vscode,
                        self.filesystems.clone(),
                    )
                }) {
                Ok(buffer) => Some(buffer),
                Err(error) => {
                    self.documents.get_mut(&id).unwrap().lsp_status = Some(format!("{error:#}"));
                    None
                }
            }
        } else {
            None
        };
        let Some(buffer) = buffer else {
            return;
        };
        let doc = self.documents.get_mut(&id).unwrap();
        doc.services.buffers.push(buffer);
        if let Some(local) = path.local()
            && let Ok(target) = local.canonicalize()
        {
            self.language_servers.attach_companions(
                &mut doc.services,
                id,
                local,
                &snapshot,
                requested.as_deref(),
                &self.vscode_extensions,
                &self.settings.vscode,
                |root| self.settings.trusts(root) && self.settings.trust_source(&target).is_some(),
            );
        }
        self.bind_language_services(id, cx);
    }

    fn bind_language_services(&mut self, id: u64, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        let doc = self.documents.get_mut(&id).unwrap();
        let path = doc.path.clone();
        doc.lsp_status = Some(doc.services.status());
        doc.input.update(cx, |state, cx| {
            state.dismiss_lsp_overlays(cx);
            let lsp = state.lsp_mut();
            lsp.completion_provider = None;
            lsp.definition_provider = None;
            lsp.show_definition = None;
            lsp.code_action_providers.clear();
        });
        let Some(buffer) = doc.services.primary().cloned() else {
            return;
        };
        let provider = Rc::new(lsp::EditorProvider(buffer, doc.services.buffers.clone()));
        let buffer = Rc::downgrade(&provider.0);
        let code_actions = doc.path.local().is_some();
        doc.input.update(cx, |state, _| {
            state.set_snippet_path(path.name_path());
            state.use_custom_completion_menu();
            let lsp = state.lsp_mut();
            lsp.completion_provider = Some(provider.clone());
            lsp.set_completion_highlighter(Rc::new(gpui_kit::base::input::highlight_characters));
            if code_actions {
                for buffer in &provider.1 {
                    lsp.code_action_providers
                        .push(Rc::new(lsp::ActionProvider(buffer.clone())));
                }
            }
            lsp.definition_provider = Some(provider);
            lsp.show_definition = Some(Rc::new(move |params, modifiers, window, cx| {
                if let Some(url) = crate::markdown_view::external_url(params.uri.as_str()) {
                    cx.open_url(&url);
                    return true;
                }
                let Some(destination) = buffer
                    .upgrade()
                    .and_then(|buffer| buffer.source_location(&params.uri))
                else {
                    return false;
                };
                let target = params.selection.map(|range| range.start);
                let weak = weak.clone();
                window.defer(cx, move |window, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        let pane = this.active;
                        if this.active_document() != Some(id) {
                            return;
                        }
                        if modifiers.shift {
                            let source = &mut this.panes[pane];
                            source.tabs[source.active].make_permanent();
                        }
                        let target_pane = if modifiers.alt { 1 - pane } else { pane };
                        this.follow_definition_trust(id, &destination, cx);
                        this.open_definition_preview(target_pane, destination, target, window, cx);
                    });
                });
                true
            }));
        });
    }

    pub(crate) fn open_source_location(
        &mut self,
        pane: usize,
        path: PathBuf,
        position: Option<lsp_types::Position>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_source_at(pane, path.into(), position, window, cx);
    }

    fn virtual_editor(
        &self,
        name: &str,
        text: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorState> {
        let path = Path::new(name);
        let input = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language_for(path))
                .soft_wrap(false)
                .line_number(false)
                .default_value(text)
        });
        input.update(cx, |state, cx| self.grammars.configure(path, state, cx));
        input
    }

    fn show_virtual_document(
        &mut self,
        source: u64,
        doc: lsp::VirtualDocument,
        subscription: lsp::VirtualSubscription,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        if self
            .documents
            .get(&source)?
            .services
            .session(subscription.session)
            .is_none()
        {
            return None;
        }
        let source_pane = [self.active, 1 - self.active].into_iter().find(|&p| {
            let pane = &self.panes[p];
            pane.tabs
                .get(pane.active)
                .is_some_and(|tab| matches!(tab.content, TabContent::Document(id) if id == source))
        })?;
        let source_tab = self.panes[source_pane].tabs[self.panes[source_pane].active].id();
        let pane = match doc.column {
            -2 => 1 - source_pane,
            1 => 0,
            2 => 1,
            _ => source_pane,
        };
        let tabs = &self.panes[pane].tabs;
        let existing = tabs
            .iter()
            .enumerate()
            .find_map(|(i, tab)| match &tab.content {
                TabContent::Virtual {
                    uri,
                    subscription: Some(owner),
                    input,
                    ..
                } if *uri == doc.uri && owner.session == subscription.session => {
                    Some((i, input.clone()))
                }
                _ => None,
            });
        let existing_index = existing.as_ref().map(|(i, _)| *i);
        let slot =
            existing_index.or_else(|| tabs.iter().position(|tab| doc.preview && tab.preview));
        let id = slot
            .map(|i| self.panes[pane].tabs[i].id())
            .unwrap_or_else(|| self.id());
        let input = if let Some((_, input)) = existing {
            input.update(cx, |editor, cx| {
                if editor.value().as_ref() != doc.text {
                    let cursor = CursorPosition::capture(editor);
                    editor.set_value(doc.text, window, cx);
                    cursor.restore(editor, cx);
                }
            });
            input
        } else {
            self.virtual_editor(&doc.name, doc.text.into(), window, cx)
        };
        if let Some(range) = doc.selection {
            input.update(cx, |editor, cx| {
                let text = editor.text();
                let offset =
                    |position| text.position_to_offset(&lsp::editor_position(text, position));
                editor.set_selected_range(offset(range.start)..offset(range.end), cx);
            });
        }
        let content = TabContent::Virtual {
            id,
            uri: doc.uri,
            name: doc.name,
            input,
            subscription: Some(Rc::new(subscription)),
        };
        let mut tab = Tab::new(content);
        tab.preview =
            doc.preview && existing_index.is_none_or(|i| self.panes[pane].tabs[i].preview);
        if tab.preview && pane != source_pane {
            tab.preview_source = Some(source_tab);
        }
        if let Some(i) = slot {
            self.panes[pane].tabs[i] = tab;
            self.panes[pane].active = i;
        } else {
            self.panes[pane].insert_after_active(tab);
        }
        if doc.preview && pane == source_pane {
            let selected = self.panes[pane].active;
            self.panes[pane].activate_preview(selected, Some(source_tab));
        }
        self.release_unused_documents(cx);
        if !doc.preserve_focus || pane == source_pane {
            self.focus_pane(pane, window, cx);
        }
        cx.notify();
        Some(pane + 1)
    }

    fn open_definition_preview(
        &mut self,
        pane: usize,
        path: Location,
        position: Option<lsp_types::Position>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_position_preview(pane, path, position, PositionSource::Definition, window, cx);
    }
    fn open_position_preview(
        &mut self,
        pane: usize,
        path: Location,
        position: Option<lsp_types::Position>,
        source: PositionSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = match path {
            Location::Local(path) => Location::Local(path.canonicalize().unwrap_or(path)),
            path => path,
        };
        if self.jump_in_active_document(pane, &path, position, window, cx) {
            return;
        }
        // Clicking an inactive results pane can leave the destination editor
        // focused. It is still a result visit, not a definition from that editor.
        let (encoding, history, after) = match source {
            PositionSource::Definition => {
                (None, self.document_history(cx), self.preview_origin(pane))
            }
            PositionSource::Result(encoding) => (encoding, Default::default(), None),
        };
        let existing = self.panes[pane].tabs.iter().position(|tab| {
            matches!(tab.content, TabContent::Document(id) if self.documents[&id].path == path)
        });
        let index = if let Some(index) = existing.or_else(|| {
            self.panes[pane]
                .tabs
                .iter()
                .position(Tab::is_definition_preview)
        }) {
            index
        } else {
            let id = self.id();
            let mut tab = Tab::new(TabContent::Pending {
                id,
                path: None,
                error: None,
            });
            tab.preview = true;
            self.panes[pane].insert_after_active(tab);
            self.panes[pane].active
        };
        let index = if after.is_some() {
            self.panes[pane].activate_preview(index, after);
            self.panes[pane].active
        } else {
            index
        };
        self.panes[pane].tabs[index].navigation = history;
        if existing.is_some() {
            self.panes[pane].tabs[index].source_position = position;
            self.release_unused_documents(cx);
            self.set_tab(pane, index, window, cx);
            return;
        }
        let tab = &mut self.panes[pane].tabs[index];
        tab.opposite_file = None;
        tab.begin_preview_load(Some(path.clone()), 0, Instant::now());
        tab.source_position = position;
        let id = tab.id();
        self.release_unused_documents(cx);
        self.set_tab(pane, index, window, cx);
        // Archive rewrites currently encode text as UTF-8. Keep other encodings read-only.
        let readonly = encoding.is_some() && path.archive_source().is_some();
        let target = encoding.map_or(FileTab::Existing(id), |e| FileTab::EncodedPreview(id, e));
        self.open_document_into(pane, path, readonly, target, window, cx);
    }

    fn open_source_at(
        &mut self,
        pane: usize,
        path: Location,
        position: Option<lsp_types::Position>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = match path {
            Location::Local(path) => Location::Local(path.canonicalize().unwrap_or(path)),
            path => path,
        };
        if self.jump_in_active_document(pane, &path, position, window, cx) {
            return;
        }
        if position.is_some() {
            self.pending_navigation[pane] =
                Some((self.open_request[pane] + 1, self.document_history(cx)));
        }
        self.open_document_into(pane, path.clone(), false, FileTab::Permanent, window, cx);
        if let Some(position) = position {
            let selected = &self.panes[pane].tabs[self.panes[pane].active];
            if let TabContent::Document(id) = selected.content
                && self.documents[&id].path == path
            {
                self.reveal_source_position(id, position, window, cx);
            } else {
                self.source_jump[pane] = Some((self.open_request[pane], position));
            }
        }
    }

    fn reveal_source_position(
        &mut self,
        id: u64,
        position: lsp_types::Position,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(doc) = self.documents.get_mut(&id) {
            let centered = doc.input.update(cx, |editor, cx| {
                let position = lsp::editor_position(editor.text(), position);
                editor.unfold_at(position, cx);
                editor.set_cursor_position(position, window, cx);
                let offset = editor.text().position_to_offset(&position);
                editor.reveal_offsets(offset..offset, 1, cx)
            });
            // A new preview may not have a viewport yet. Retry through the
            // same post-layout path used by TextEditor.revealRange(InCenter).
            doc.editor_options.reveal =
                (!centered).then_some((lsp_types::Range::new(position, position), 1));
        }
    }

    pub fn reconcile_after_history(&self, id: u64, cx: &mut Context<Self>) {
        let Some(document) = self.documents.get(&id) else {
            return;
        };
        let before = document.version;
        let view = cx.weak_entity();
        // This listener runs during action capture. Queue behind the change events
        // emitted by the editor during the subsequent action dispatch.
        cx.defer(move |cx| {
            cx.defer(move |cx| {
                let _ = view.update(cx, |this, cx| {
                    if let Some(document) = this.documents.get_mut(&id)
                        && document.version != before
                        && document.reconcile_saved_text(cx)
                    {
                        cx.notify();
                    }
                });
            });
        });
    }

    pub fn resolve_external_change(
        &mut self,
        choice: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Modal::ExternalChange {
            id,
            target,
            observed,
        }) = self.modal.take()
        else {
            return;
        };
        match choice {
            // The initial save already applied its participants before finding the conflict.
            0 => self.write_document(id, target, observed, window, cx),
            1 => {
                let suggested = target.local().map(Path::to_owned).unwrap_or_else(|| {
                    self.cwd(self.active)
                        .join(target.file_name().unwrap_or_default())
                });
                self.prompt(
                    PromptKind::SaveAs(id),
                    "Save as",
                    "Destination filename".into(),
                    suggested.display().to_string(),
                    window,
                    cx,
                );
            }
            _ => self.focus_pane(self.active, window, cx),
        }
        cx.notify();
    }

    pub fn save(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .documents
            .get(&id)
            .is_some_and(|doc| doc.untitled.is_some())
        {
            self.choose_document_destination(id, None, window, cx);
            return;
        }
        if let Some(doc) = self.documents.get(&id) {
            self.save_to(
                id,
                doc.path.clone(),
                doc.settings_draft_root.is_none().then_some(doc.saved),
                window,
                cx,
            );
        }
    }

    fn write_document(
        &mut self,
        id: u64,
        path: Location,
        expected: Option<ContentHash>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let settings_file = self.is_settings_file(&path);
        if let Some(d) = self.documents.get_mut(&id) {
            if d.readonly || d.saving {
                return;
            }
            if d.untitled.is_none() && !d.path.editable() && (d.remote_edit.is_none() || !d.dirty())
            {
                return;
            }
            let text = d.input.read(cx).value().to_string();
            if settings_file && let Err(error) = serde_json::from_str::<Settings>(&text) {
                self.report_error("Invalid settings.json", &error.into(), cx);
                return;
            }
            let bytes = match d.codec.encode(&text) {
                Ok(bytes) => bytes,
                Err(error) => {
                    self.report_error("Cannot encode file", &error, cx);
                    return;
                }
            };
            d.saving = true;
            let version = d.version;
            self.saving_file = Some(path.display());
            let draft_root = d.settings_draft_root.clone().filter(|_| path == d.path);
            let remote_edit = d.remote_edit.clone();
            let filesystems = self.filesystems.clone();
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                let hash = ContentHash::new(&bytes);
                let result = match &path {
                    Location::Local(local) => (|| {
                        if let Some(root) = draft_root {
                            let path = crate::project_settings::checked_path(&root)?;
                            std::fs::create_dir_all(path.parent().unwrap())?;
                        }
                        crate::operations::save_bytes(local, expected, &bytes)?;
                        Ok(None)
                    })(),
                    Location::Archive { .. } => expected
                        .context("Missing archive entry version")
                        .and_then(|expected| {
                            path.save_archive_member(expected, &text, &filesystems)
                        })
                        .map(|()| None),
                    Location::Provider(provider) => remote_edit
                        .context("Missing the original S3 ETag")
                        .and_then(|document| {
                            filesystems.save_remote_document(
                                provider,
                                document,
                                text.as_bytes().to_vec(),
                                &CancelToken::new(),
                            )
                        })
                        .map(Some),
                };
                let _ = tx.send(Message::Saved {
                    id,
                    target: path,
                    version,
                    hash,
                    result,
                });
            });
            self.focus_modal(window, cx);
            cx.notify();
        }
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

    pub fn request_close_tab(
        &mut self,
        pane: usize,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(TabContent::Custom(v)) = self.panes[pane]
            .tabs
            .iter()
            .find(|t| t.id() == id)
            .map(|t| &t.content)
        {
            v.send("close");
            return;
        }
        let document = self.panes[pane]
            .tabs
            .iter()
            .find(|tab| tab.id() == id)
            .and_then(|tab| {
                if let TabContent::Hex { view, .. } = &tab.content {
                    let view = view.read(cx);
                    if view.readonly || self.has_other_hex_editor(id, &view.buffer, cx) {
                        return None;
                    }
                }
                self.file_changes(&tab.content, cx)
            });
        if let Some((path, saving, dirty)) = document {
            if saving {
                self.error("Wait for the save to finish", cx);
                return;
            }
            if dirty {
                self.prompt(
                    PromptKind::CloseTab { pane, id },
                    "Unsaved changes",
                    format!("Discard changes to {}?", path.display()),
                    String::new(),
                    window,
                    cx,
                );
                return;
            }
        }
        self.close_tab(pane, id, window, cx);
    }
    pub(crate) fn request_close_other_tabs(
        &mut self,
        pane: usize,
        keep: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = &self.panes[pane];
        if !panel.tabs.iter().any(|tab| tab.id() == keep) {
            return;
        }
        let others: Vec<_> = panel.tabs.iter().filter(|tab| tab.id() != keep).collect();
        let ids = others.iter().map(|tab| tab.id()).collect::<Vec<_>>();
        let closed = |id| ids.contains(&id);
        let survives = |content: &TabContent| {
            self.panes
                .iter()
                .flat_map(|pane| &pane.tabs)
                .filter(|tab| !closed(tab.id()))
                .any(|tab| match (content, &tab.content) {
                    (TabContent::Document(document), TabContent::Document(other)) => {
                        document == other
                    }
                    (TabContent::Hex { view, .. }, TabContent::Hex { view: other, .. }) => {
                        !other.read(cx).readonly && view.read(cx).buffer == other.read(cx).buffer
                    }
                    _ => false,
                })
        };
        let mut dirty = false;
        for tab in others {
            if let Some((_, saving, modified)) = self.file_changes(&tab.content, cx) {
                if saving && !survives(&tab.content) {
                    self.error("Wait for pending saves before closing tabs", cx);
                    return;
                }
                dirty |= modified && !survives(&tab.content);
            }
        }
        if dirty {
            self.prompt(
                PromptKind::CloseOtherTabs { pane, keep, ids },
                "Unsaved changes",
                "Discard unsaved changes in the other tabs?".into(),
                String::new(),
                window,
                cx,
            );
        } else if !ids.is_empty() {
            self.close_tabs(pane, &ids, Some(keep), window, cx);
        }
    }

    pub fn close_tab(&mut self, pane: usize, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tabs(pane, &[id], None, window, cx);
    }

    fn close_tabs(
        &mut self,
        pane: usize,
        ids: &[u64],
        keep: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_request[pane] += 1;
        let fallback = self.pane_location(pane);
        let origin = self.panes[pane]
            .tabs
            .get(self.panes[pane].active)
            .filter(|tab| ids.contains(&tab.id()) && keep.is_none())
            .and_then(|tab| tab.opposite_file.as_ref().map(|file| file.source));
        for &id in ids {
            let panel = &mut self.panes[pane];
            let Some(index) = panel.tabs.iter().position(|tab| tab.id() == id) else {
                continue;
            };
            if let TabContent::Directory(browser) = &panel.tabs[index].content {
                if let Some(watcher) = &self.watcher {
                    for directory in &browser.columns {
                        watcher.remove(&directory.id.to_string());
                    }
                }
                self.panel_scrolls.remove(&browser.id);
            }
            let closed = panel.remove_tab(index);
            if matches!(closed.content, TabContent::Marketplace(_)) {
                self.close_market_media(cx);
            }
            if let TabContent::Hex { view, .. } = closed.content {
                let view = view.read(cx);
                if !view.readonly
                    && view.buffer.read(cx).dirty()
                    && !self.has_other_hex_editor(id, &view.buffer, cx)
                {
                    let buffer = view.buffer.clone();
                    buffer.update(cx, |buffer, cx| buffer.discard(cx));
                }
            }
            if let Some(watcher) = &self.watcher {
                watcher.remove(&id.to_string());
            }
        }
        self.release_unused_documents(cx);
        self.ensure_directory_tab(pane, fallback);
        if let Some(index) =
            keep.and_then(|id| self.panes[pane].tabs.iter().position(|tab| tab.id() == id))
        {
            self.panes[pane].active = index;
        }
        if let Some((source, index)) = origin.and_then(|id| self.tab_position(id)) {
            self.set_tab(source, index, window, cx);
        } else {
            self.focus_pane(pane, window, cx);
            self.persist(cx);
        }
    }
    fn ensure_directory_tab(&mut self, pane: usize, fallback: Location) {
        if self.panes[pane].tabs.is_empty() {
            let id = self.id();
            let browser = DirectoryBrowser::new(id, fallback);
            self.panes[pane]
                .tabs
                .push(Tab::new(TabContent::Directory(browser)));
            self.reload(id);
        }
    }
    pub fn request_close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.error_messages.is_empty() {
            return;
        }
        #[cfg(windows)]
        if matches!(self.modal, Some(Modal::DeleteLocked { .. })) {
            self.error(
                "Respond to or cancel the pending file prompt before closing this window.",
                cx,
            );
            return;
        }
        if matches!(
            self.modal,
            Some(
                Modal::Conflict { .. }
                    | Modal::ArchivePassword { .. }
                    | Modal::RemoteConnections { busy: true, .. }
            )
        ) {
            self.error(
                "Respond to or cancel the pending file prompt before closing this window.",
                cx,
            );
            return;
        }
        if self.market.installing.is_some() {
            self.error(
                "Wait for the extension installation to finish before closing this window.",
                cx,
            );
            return;
        }
        let mut documents = self
            .panes
            .iter()
            .flat_map(|pane| &pane.tabs)
            .filter_map(|tab| self.file_changes(&tab.content, cx));
        if documents.any(|(_, saving, _)| saving) {
            self.error("Wait for pending saves before closing", cx);
            return;
        }
        let keep = self.keep_on_window_close();
        let dirty = self.has_unprotected_changes(keep, cx) || self.operation.active().is_some();
        let running = self.busy_shell_count();
        if dirty || running > 0 {
            let mut message = String::new();
            if dirty {
                message.push_str(if keep {
                    "Local text drafts will be restored. Discard other unsaved changes and cancel active operations?"
                } else {
                    "Discard unsaved buffers and cancel any active operation in this window?"
                });
            }
            append_terminal_warning(&mut message, running);
            self.prompt(
                PromptKind::Quit,
                "Close Window",
                message,
                String::new(),
                window,
                cx,
            );
        } else {
            self.finish_close_window(window, cx);
        }
    }

    fn finish_close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(error) = self.persist_exit(cx).and_then(|_| {
            self.workspace
                .close_window(self.window_id, self.keep_on_window_close())
        }) {
            self.report_error("Could not preserve window session", &error, cx);
            return;
        }
        self.shutting_down = true;
        window.remove_window();
    }

    fn busy_shell_count(&self) -> usize {
        if self.terminals.is_empty() {
            return 0;
        }
        let parents = crate::process_client::process_parents();
        self.terminals
            .iter()
            .filter(|t| t.pending_on_exit() || t.pid().is_some_and(|pid| parents.contains(&pid)))
            .count()
    }
    fn persist_exit(&self, cx: &App) -> anyhow::Result<()> {
        self.persist_checked(cx)?;
        self.save_shells(cx)
    }

    fn request_quit_application(
        &mut self,
        confirmed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.quit_with_update(confirmed, false, window, cx)
    }
    fn quit_with_update(
        &mut self,
        confirmed: bool,
        install: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let windows = self.workspace.other_windows(self.window_id);
        let mut busy = false;
        let mut dirty = false;
        let mut running = 0;
        let mut check = |this: &Self, cx: &App| {
            running += this.busy_shell_count();
            busy |= this.operation.active().is_some()
                || this.saving_file.is_some()
                || this.market.installing.is_some()
                || matches!(
                    this.modal,
                    Some(
                        Modal::RemoteConnections { busy: true, .. } | Modal::ArchivePassword { .. }
                    )
                );
            dirty |= this.has_unprotected_changes(this.hot_exit() != "off", cx);
        };
        check(self, cx);
        for window in &windows {
            if let Some(entity) = window.upgrade() {
                check(entity.read(cx), cx);
            }
        }
        if busy {
            self.error(
                "Finish or cancel pending operations before quitting DotDir.",
                cx,
            );
        } else if dirty && install {
            self.error(
                "Save or close changes that cannot be restored before updating.",
                cx,
            );
        } else if (dirty || running > 0) && !confirmed {
            let mut message = if dirty {
                "Discard unsaved changes that cannot be restored across all windows?".to_owned()
            } else {
                String::new()
            };
            append_terminal_warning(&mut message, running);
            self.prompt(
                PromptKind::QuitApplication { install },
                if install {
                    "Restart to Update"
                } else {
                    "Quit DotDir"
                },
                message,
                String::new(),
                window,
                cx,
            );
        } else {
            let result = (|| -> anyhow::Result<()> {
                self.persist_exit(cx)?;
                for window in windows {
                    if let Some(entity) = window.upgrade() {
                        entity.read(cx).persist_exit(cx)?;
                    }
                }
                Ok(())
            })();
            if let Err(e) = result {
                self.report_error("Could not preserve window sessions", &e, cx);
                return;
            }
            if install && let Err(e) = desktop_update_ui::install() {
                self.report_error("Could not install DotDir update", &e, cx);
                return;
            }
            self.shutting_down = true;
            cx.quit();
        }
    }

    pub(crate) fn tab_location<'a>(&'a self, content: &'a TabContent) -> Option<&'a Location> {
        match content {
            TabContent::Directory(browser) => Some(&browser.current().path),
            TabContent::Custom(v) => Some(&v.path),
            TabContent::Document(id) => self.documents.get(id).map(|doc| &doc.path),
            TabContent::Image { path, .. }
            | TabContent::Hex { path, .. }
            | TabContent::Media { path, .. } => Some(path),
            TabContent::Pending { path, .. } => path.as_ref(),
            _ => None,
        }
    }

    fn saved_tab(&self, tab: &Tab, cx: &App) -> Option<SavedTab> {
        if matches!(&tab.content,TabContent::Listing{snapshot,..} if snapshot.processes()) {
            return Some(SavedTab::Processes);
        }
        if let TabContent::Listing { snapshot, .. } = &tab.content
            && snapshot.temporary()
        {
            return Some(snapshot.saved_collection());
        }
        if let TabContent::Webview(view) = &tab.content {
            return view.panel.saved((&view.location).into());
        }
        let path = SavedLocation::from(self.tab_location(&tab.content)?);
        let (readonly, byte_mode) = match &tab.content {
            TabContent::Directory(browser) => {
                return Some(SavedTab::from_browser(
                    browser,
                    self.panel_scrolls
                        .get(&browser.id)
                        .map_or(browser.restored_scroll, ColumnScroll::saved_offset),
                ));
            }

            TabContent::Document(id) => {
                let doc = self.documents.get(id)?;
                if doc.untitled.is_some() {
                    return None;
                }
                (doc.readonly, None)
            }
            TabContent::Hex { view, .. } => {
                let view = view.read(cx);
                (view.readonly, Some(view.mode()))
            }
            TabContent::Pending { .. } => tab.pending_view.unwrap_or((true, None)),
            _ => (true, None),
        };
        Some(SavedTab::File {
            path,
            readonly,
            byte_mode,
        })
    }

    fn remember_placement(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.placement = WindowPlacement::capture(window, cx);
        self.session_changed_at = Some(Instant::now());
    }

    fn window_session(&self, cx: &App) -> WindowSession {
        let panes = std::array::from_fn(|index| {
            let pane = &self.panes[index];
            let mut active = 0;
            let mut tabs = Vec::new();
            for (index, tab) in pane.tabs.iter().enumerate() {
                if let Some(saved) = self
                    .draft_tab(tab, cx)
                    .or_else(|| (!tab.preview).then(|| self.saved_tab(tab, cx)).flatten())
                {
                    if index <= pane.active {
                        active = tabs.len();
                    }
                    tabs.push(saved);
                }
            }
            if tabs.is_empty() {
                tabs.push(SavedTab::directory(SavedLocation::from(
                    &self.pane_location(index),
                )));
            }
            SavedPane { tabs, active }
        });
        WindowSession {
            id: self.window_id,
            panes,
            active: self.active,
            presentations: [self.settings.presentation(0), self.settings.presentation(1)],
            split: self.settings.panel_split,
            show_hidden: self.settings.show_hidden,
            font_size: self.settings.font_size,
            terminal_height: self.settings.terminal_height,
            terminal_visible: self.terminal_visible,
            panels_visible: self.panels_visible,
            placement: Some(self.placement),
        }
    }

    pub(crate) fn open_new_window(
        &mut self,
        tab: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut session = self.window_session(cx);
        session.id = self.workspace.new_id();
        session.placement = Some(WindowPlacement::capture(window, cx).cascaded());
        session.panels_visible = true;
        session.terminal_visible = false;
        session.panes = std::array::from_fn(|pane| SavedPane {
            tabs: vec![SavedTab::directory(SavedLocation::from(
                &self.pane_location(pane),
            ))],
            active: 0,
        });
        let mut extra = None;
        if let Some(id) = tab {
            let Some((pane, index)) = self.tab_position(id) else {
                return;
            };
            let selected = &self.panes[pane].tabs[index];
            session.active = pane;
            if let Some(tab) = self.saved_tab(selected, cx) {
                session.panes[pane].tabs = vec![tab];
            } else {
                extra = match &selected.content {
                    TabContent::Panel {
                        title,
                        extension,
                        command,
                        node,
                        ..
                    } => Some(TabContent::Panel {
                        id: 0,
                        title: title.clone(),
                        extension: extension.clone(),
                        command: command.clone(),
                        node: node.clone(),
                    }),
                    TabContent::Listing { snapshot, .. } => Some(TabContent::Listing {
                        id: 0,
                        snapshot: snapshot.duplicate(),
                    }),
                    _ => None,
                };
            }
        }
        let workspace = self.workspace.clone();
        let view = cx.weak_entity();
        window.defer(cx, move |_, cx| {
            match workspace::open_window(workspace, session, extra, cx) {
                Ok(handle) => {
                    let _ = handle.update(cx, |_, window, _| window.activate_window());
                }
                Err(error) => {
                    let _ = view.update(cx, |this, cx| {
                        this.error(format!("Could not open a window: {error}"), cx)
                    });
                }
            }
        });
    }

    pub fn persist(&self, cx: &App) {
        if let Err(error) = self.persist_checked(cx) {
            eprintln!("Cannot save window session: {error:#}");
        }
    }
    fn persist_checked(&self, cx: &App) -> anyhow::Result<()> {
        let active = self.active_document();
        let cursors = self
            .documents
            .values()
            .filter(|doc| Some(doc.id) != active)
            .chain(active.and_then(|id| self.documents.get(&id)))
            .map(|doc| {
                (
                    SavedLocation::from(&doc.path),
                    CursorPosition::capture(doc.input.read(cx)),
                )
            });
        let session = self.window_session(cx);
        anyhow::ensure!(
            !session.has_drafts() || self.workspace.durable(),
            "The profile database is unavailable. Save your changes before closing."
        );
        self.workspace.save_window(session, cursors)
    }
}

#[cfg(test)]
mod tab_tests {
    use super::{
        ByteViewMode, PREVIEW_GRACE, Pane, SavedLocation, SavedPane, SavedTab, Tab, TabContent,
        parse_copy_destinations, quote_copy_destination,
    };
    use std::path::PathBuf;
    use std::time::Instant;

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
    fn file_tabs_open_next_to_the_active_tab_and_close_back_to_it() {
        let file = |id| Tab::new(TabContent::Document(id));
        let mut pane = Pane {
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
            tabs: vec![source(3), source(4)],
            active: 1,
        };
        let mut opposite = Pane {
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
                tabs: vec![Tab::new(TabContent::Document(3))],
                active: 0,
            },
            Pane {
                tabs: vec![viewer, Tab::new(TabContent::Document(4))],
                active: 0,
            },
        ];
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

#[path = "native_viewer.rs"]
pub(crate) mod native_viewer;
