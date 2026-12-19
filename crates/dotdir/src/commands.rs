pub(crate) mod panel;
use gpui_kit::{Action, App, KeyBinding, KeyContext, Keymap};
#[cfg(test)]
use gpui_kit::{Keystroke, Modifiers};
use serde::Deserialize;

#[derive(Clone, Debug, PartialEq, Deserialize, schemars::JsonSchema, Action)]
#[action(namespace = dotdir)]
pub struct RunCommand {
    pub id: String,
}

/// Capabilities of the active pane, independent of keyboard focus. Opening F1
/// moves focus into an input without changing this command target.
#[derive(Clone, Copy, Debug, Default)]
pub struct CommandState {
    pub deleted_entry: bool,
    pub source_control_provider: bool,
    pub auto_fetch_setting: bool,
    pub remote_provider: bool,
    pub saved_connections: bool,
    pub panel_actions: [bool; 4],
    pub registered_panel: bool,
    pub listing: bool,
    pub collect_results: bool,
    pub temp: bool,
    pub file_listing: bool,
    pub temp_entry: bool,
    pub temp_destination: bool,
    pub real_destination: bool,
    pub temp_editable: bool,
    pub panels_visible: bool,
    pub directory: bool,
    pub archive: bool,
    pub archive_editable: bool,
    pub archive_writable: bool,
    pub opposite_archive_writable: bool,
    pub archive_creation: bool,
    pub provider: bool,
    pub remote_download: bool,
    pub remote_editable: bool,
    pub remote_create_file: bool,
    pub entry: bool,
    pub previous_column: bool,
    pub real_entry: bool,
    pub folder_entry: bool,
    pub shell_file: bool,
    pub file: bool,
    pub byte_viewer: bool,
    pub items: bool,
    pub selection: bool,
    pub file_tab: bool,
    pub parent: bool,
    pub can_save: bool,
    pub navigate_back: bool,
    pub navigate_forward: bool,
    pub line_wrap: Option<bool>,
    pub show_keystrokes: bool,
    pub language_server: bool,
    pub signature_help: bool,
    pub inlay_hints: bool,
    pub document_symbols: bool,
    pub workspace_symbols: bool,
    pub document_colors: bool,
    pub call_hierarchy: bool,
    pub type_hierarchy: bool,
    pub references: bool,
    pub implementation: bool,
    pub declaration: bool,
    pub type_definition: bool,
    pub rename_symbol: bool,
    pub native_language: bool,
    pub organize_imports: bool,
    pub sort_imports: bool,
    pub remove_unused_imports: bool,
    pub format_document: bool,
    pub format_selection: bool,
    pub has_tab: bool,
    pub multiple_tabs: bool,
    pub preview: bool,
    pub operation_idle: bool,
    pub media: Option<MediaState>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MediaState {
    pub playable_video: bool,
    pub previous: bool,
    pub next: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum Availability {
    Always,
    Panels,
    Directory,
    WritableDirectory,
    NewFile,
    SearchLocation,
    Entry,
    PreviousColumn,
    RealEntry,
    File,
    ViewBytes,
    LocalFile,
    EditableFile,
    Items,
    Copy,
    CopyPath,
    CopyCursor,
    MoveCursor,
    #[cfg(target_os = "macos")]
    RemoveQuarantine,
    RemoteConnections,
    SourceControl,
    AutoFetchSettings,
    MutateSelection,
    CreateArchive,
    Parent,
    RenameOrSave,
    Save,
    NavigateBack,
    NavigateForward,
    TextDocument,
    LanguageServer,
    SignatureHelp,
    InlayHints,
    DocumentSymbols,
    WorkspaceSymbols,
    DocumentColors,
    CallHierarchy,
    TypeHierarchy,
    References,
    Implementation,
    Declaration,
    TypeDefinition,
    RenameSymbol,
    NativeLanguage,
    OrganizeImports,
    SortImports,
    RemoveUnusedImports,
    FormatDocument,
    FormatSelection,
    Tab,
    MultipleTabs,
    Preview,
    Media,
    PreviousMedia,
    NextMedia,
    PlayableVideo,
}
impl Availability {
    pub fn matches(self, state: &CommandState) -> bool {
        let local = !state.archive && !state.provider;
        match self {
            Self::Always => true,
            Self::Panels => state.panels_visible,
            Self::Directory => state.directory,
            Self::WritableDirectory => {
                state.directory
                    && (local
                        || state.operation_idle
                            && (state.archive_writable || state.remote_create_file))
            }
            Self::NewFile => {
                state.operation_idle
                    && (local
                        || state.directory && (state.archive_writable || state.remote_create_file))
            }
            Self::SearchLocation => !state.provider,
            Self::Entry => state.directory && state.entry,
            Self::PreviousColumn => state.directory && (state.entry || state.previous_column),
            Self::RealEntry => state.directory && state.real_entry,
            Self::File => state.directory && state.file,
            Self::ViewBytes => Self::File.matches(state) || state.byte_viewer,
            Self::LocalFile => state.directory && state.file && local,
            Self::EditableFile => {
                state.directory
                    && state.file
                    && (local || state.archive_editable || state.remote_editable)
            }
            Self::Items => state.directory && state.items,
            Self::Copy => {
                state.directory
                    && state.selection
                    && state.operation_idle
                    && (!state.provider || state.remote_download)
            }
            Self::RemoteConnections => {
                state.panels_visible && (state.remote_provider || state.saved_connections)
            }
            Self::SourceControl => state.source_control_provider,
            Self::AutoFetchSettings => state.auto_fetch_setting,
            #[cfg(target_os = "macos")]
            Self::RemoveQuarantine => {
                local
                    && state.panels_visible
                    && state.directory
                    && state.selection
                    && state.operation_idle
            }
            Self::CopyCursor => state.real_entry && Self::Copy.matches(state),
            Self::MoveCursor => state.real_entry && Self::MutateSelection.matches(state),
            Self::CopyPath => {
                state.panels_visible && (state.directory && state.selection || state.file_tab)
            }
            Self::MutateSelection => {
                Self::Copy.matches(state)
                    && (local || state.archive_writable || state.remote_download)
            }
            Self::CreateArchive => {
                Self::Copy.matches(state) && state.archive_creation && !state.provider
            }
            Self::Parent => state.directory && state.parent,
            Self::RenameOrSave => {
                (state.directory && local && state.real_entry && state.operation_idle)
                    || state.can_save
            }
            Self::Save => state.can_save,
            Self::NavigateBack => state.panels_visible && state.navigate_back,
            Self::NavigateForward => state.panels_visible && state.navigate_forward,
            Self::TextDocument => state.panels_visible && state.line_wrap.is_some(),
            Self::Implementation => state.panels_visible && state.implementation,
            Self::Declaration => state.panels_visible && state.declaration,
            Self::TypeDefinition => state.panels_visible && state.type_definition,
            Self::InlayHints => state.panels_visible && state.inlay_hints,
            Self::SignatureHelp => state.panels_visible && state.signature_help,
            Self::DocumentSymbols => state.panels_visible && state.document_symbols,
            Self::WorkspaceSymbols => state.panels_visible && state.workspace_symbols,
            Self::DocumentColors => state.panels_visible && state.document_colors,
            Self::CallHierarchy => state.panels_visible && state.call_hierarchy,
            Self::TypeHierarchy => state.panels_visible && state.type_hierarchy,
            Self::References => state.panels_visible && state.references,
            Self::NativeLanguage => state.panels_visible && state.native_language,
            Self::OrganizeImports => state.panels_visible && state.organize_imports,
            Self::SortImports => state.panels_visible && state.sort_imports,
            Self::RemoveUnusedImports => state.panels_visible && state.remove_unused_imports,
            Self::FormatDocument => state.panels_visible && state.format_document,
            Self::FormatSelection => state.panels_visible && state.format_selection,
            Self::RenameSymbol => state.panels_visible && state.rename_symbol,
            Self::LanguageServer => state.panels_visible && state.language_server,
            Self::Tab => state.has_tab,
            Self::MultipleTabs => state.multiple_tabs,
            Self::Preview => state.panels_visible && state.preview,
            Self::Media => state.media.is_some(),
            Self::PreviousMedia => state.media.is_some_and(|m| m.previous),
            Self::NextMedia => state.media.is_some_and(|m| m.next),
            Self::PlayableVideo => state.media.is_some_and(|m| m.playable_video),
        }
    }
}

pub struct Command {
    pub id: &'static str,
    pub title: &'static str,
    pub key: &'static str,
    pub context: &'static str,
    pub availability: Availability,
}
pub(crate) const ROW_COMMANDS: [&str; 4] = ["open", "view", "trash", "delete-permanently"];
impl Command {
    pub fn available(&self, state: &CommandState) -> bool {
        if state.deleted_entry && matches!(self.id, "open" | "view") {
            return true;
        }
        if matches!(self.id, "run-in-terminal" | "source-in-current-shell") {
            return state.panels_visible && state.shell_file;
        }
        if matches!(self.id, "open-folder-tab" | "open-folder-opposite-tab") {
            return state.panels_visible && state.folder_entry;
        }
        if self.id == "temp-send" {
            return state.collect_results || state.directory && state.real_entry;
        }
        if self.id == "temp-save" {
            return state.temp;
        }
        if self.id == "temp-reveal" {
            return state.temp_entry;
        }
        if let Some(i) = ROW_COMMANDS.iter().position(|&id| id == self.id)
            && state.panel_actions[i]
        {
            return true;
        }
        if state.listing
            && matches!(
                self.id,
                "brief" | "view-brief" | "view-details" | "view-icons"
            )
        {
            return state.panels_visible;
        }
        if state.registered_panel && self.id == "refresh" {
            return true;
        }
        if state.file_listing {
            match self.id {
                "open" | "open-system" | "view" => return state.temp_entry,
                "trash" | "delete-permanently" => return state.temp && state.temp_entry,
                "edit" => return state.temp_editable,
                "copy" => {
                    return state.temp_entry && (state.real_destination || state.temp_destination);
                }
                "move" => return state.temp_entry && state.real_destination,
                _ => {}
            }
        } else if state.temp_destination && state.directory {
            match self.id {
                "copy" | "copy-cursor" => return state.real_entry,
                "move" => return false,
                _ => {}
            }
        }
        self.availability.matches(state)
    }

    pub fn title(&self, state: &CommandState) -> &'static str {
        match self.id {
            "trash" | "delete-permanently" if state.temp => "Remove references",
            "copy" if state.temp_destination => "Add to Temporary Panel",
            "view" if state.directory && state.entry && !state.real_entry => {
                "Calculate Current Folder Size"
            }
            "view" if state.directory && state.entry && !state.file => "Calculate Folder Size",
            "copy" if state.archive && !state.opposite_archive_writable => "Extract Archive",
            "copy" if state.remote_download => "Copy Remote Entries",
            "trash" if state.remote_download => "Delete Remote Entries",
            "trash" if state.archive => "Delete Archive Entries",
            "toggle-line-wrap" if state.line_wrap == Some(true) => "Disable Line Wrap",
            "toggle-line-wrap" if state.line_wrap == Some(false) => "Enable Line Wrap",
            "toggle-keystrokes" if state.show_keystrokes => "Hide Keystrokes",
            _ => self.title,
        }
    }

    fn binding(&self) -> Option<KeyBinding> {
        (!self.key.is_empty()).then(|| {
            KeyBinding::new(
                self.key,
                RunCommand { id: self.id.into() },
                Some(self.context),
            )
        })
    }
}

#[cfg(test)]
/// Resolve the actual winning binding, including context and user overrides.
/// An unavailable winner must not fall back to a shadowed default command.
pub fn function_key_binding(
    keymap: &Keymap,
    contexts: &[KeyContext],
    number: usize,
    modifiers: Modifiers,
) -> Option<KeyBinding> {
    let keystroke = Keystroke {
        key: format!("f{number}"),
        modifiers,
        ..Default::default()
    };
    let (bindings, pending) = keymap.bindings_for_input(&[keystroke], contexts);
    if pending {
        return None;
    }
    bindings.into_iter().next().filter(|b| {
        let action = b.action().as_any();
        action.is::<RunCommand>() || action.is::<ExtensionShortcut>()
    })
}

pub(crate) fn binding_command(binding: &KeyBinding) -> Option<&str> {
    let action = binding.action().as_any();
    if let Some(shortcut) = action.downcast_ref::<ExtensionShortcut>() {
        return Some(&shortcut.command);
    }
    action
        .downcast_ref::<RunCommand>()
        .map(|command| command.id.as_str())
}

/// Resolve hints before F1 moves focus to its search input. Later bindings
/// (including user overrides) are preferred if they win in the original context.
pub(crate) fn palette_bindings(
    keymap: &Keymap,
    contexts: &[KeyContext],
) -> std::collections::HashMap<String, KeyBinding> {
    let mut result = std::collections::HashMap::new();
    for binding in keymap.bindings().rev() {
        let Some(id) = binding_command(binding) else {
            continue;
        };
        if result.contains_key(id) {
            continue;
        }
        let (matches, pending) = keymap.bindings_for_input(binding.keystrokes(), contexts);
        if !pending
            && matches
                .first()
                .is_some_and(|winner| winner.action().partial_eq(binding.action()))
        {
            result.insert(id.to_owned(), binding.clone());
        }
    }
    result
}

#[cfg(test)]
fn function_key_command(
    keymap: &Keymap,
    contexts: &[KeyContext],
    number: usize,
    modifiers: Modifiers,
) -> Option<String> {
    binding_command(&function_key_binding(keymap, contexts, number, modifiers)?).map(str::to_owned)
}
// GPUI's static bindings use explicit modifiers. Keep the platform choice at
// the declaration so the keymap and every consumer see the same shortcut.
macro_rules! primary {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
}

// F1 keeps this English search alias even when the visible command is translated.
const DISPLAY_LANGUAGE_ALIAS: &str = "Configure Display Language";

pub const COMMANDS: &[Command] = &[
    Command {
        id: "customize-toolbar",
        title: "Customize Toolbar…",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "keep-preview",
        title: "Keep Preview Tab",
        key: primary!("shift-enter"),
        context: "DotDir",
        availability: Availability::Preview,
    },
    Command {
        id: "palette",
        title: "Show All Commands",
        key: "f1",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "toggle-keystrokes",
        title: "Show Keystrokes",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "duplicate-panel-tab",
        title: "Duplicate Tab",
        key: "",
        context: "DotDir",
        availability: Availability::Tab,
    },
    Command {
        id: "jump-to",
        title: "Jump To…",
        key: "",
        context: "FilePane",
        availability: Availability::Directory,
    },
    Command {
        id: "left-panel-menu",
        title: "Open Left Panel Menu",
        key: "alt-f1",
        context: "DotDir",
        availability: Availability::Panels,
    },
    Command {
        id: "right-panel-menu",
        title: "Open Right Panel Menu",
        key: "alt-f2",
        context: "DotDir",
        availability: Availability::Panels,
    },
    Command {
        id: "rename",
        title: "Rename / Save File",
        key: "f2",
        context: "DotDir",
        availability: Availability::RenameOrSave,
    },
    Command {
        id: "view",
        title: "View File",
        key: "f3",
        context: "DotDir",
        availability: Availability::Entry,
    },
    Command {
        id: "edit",
        title: "Edit File",
        key: "f4",
        context: "FilePane",
        availability: Availability::EditableFile,
    },
    Command {
        id: "view-hex",
        title: "View as Hex",
        key: "",
        context: "FilePane || PreviewPane",
        availability: Availability::ViewBytes,
    },
    Command {
        id: "view-dump",
        title: "View as Dump",
        key: "",
        context: "FilePane || PreviewPane",
        availability: Availability::ViewBytes,
    },
    Command {
        id: "edit-hex",
        title: "Edit as Hex",
        key: "",
        context: "FilePane",
        availability: Availability::LocalFile,
    },
    Command {
        id: "copy",
        title: "Copy to Opposite Panel",
        key: "f5",
        context: "FilePane",
        availability: Availability::Copy,
    },
    #[cfg(target_os = "macos")]
    Command {
        id: "remove-quarantine",
        title: "Remove Quarantine",
        key: "",
        context: "FilePane",
        availability: Availability::RemoveQuarantine,
    },
    Command {
        id: "insert-file-name",
        title: "Insert File Name into Command Line",
        key: "ctrl-enter",
        context: "FilePane || (ShellPrompt > Input)",
        availability: Availability::Entry,
    },
    Command {
        id: "insert-file-path",
        title: "Insert Full Path into Command Line",
        key: primary!("f"),
        context: "FilePane || (ShellPrompt > Input)",
        availability: Availability::Entry,
    },
    Command {
        id: "copy-path",
        title: "Copy Path",
        key: primary!("shift-c"),
        context: "DotDir",
        availability: Availability::CopyPath,
    },
    Command {
        id: "unicode-inspect",
        title: "Inspect Unicode Warnings",
        key: "",
        context: "DotDir",
        availability: Availability::Panels,
    },
    Command {
        id: "undo-files",
        title: "Undo Last File Operation",
        key: if cfg!(target_os = "macos") {
            "cmd-z"
        } else {
            "ctrl-z"
        },
        context: "FilePane",
        availability: Availability::Directory,
    },
    Command {
        id: "bisect",
        title: "Extensions: Start or Continue Bisect",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "bisect-reset",
        title: "Extensions: Reset Bisect",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "ssh-connect",
        title: "SSH: New Connection",
        key: "",
        context: "DotDir",
        availability: Availability::Panels,
    },
    Command {
        id: "ssh-forward",
        title: "SSH: Local Port Forwarding",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "ssh-terminal",
        title: "SSH: Open Terminal",
        key: "",
        context: "DotDir",
        availability: Availability::Panels,
    },
    Command {
        id: "remote-connections",
        title: "Remote Connections",
        key: "",
        context: "DotDir",
        availability: Availability::RemoteConnections,
    },
    Command {
        id: "copy-cursor",
        title: "Copy Item Under Cursor",
        key: "shift-f5",
        context: "FilePane",
        availability: Availability::CopyCursor,
    },
    Command {
        id: "rename-move",
        title: "Rename/Move",
        key: "shift-f6",
        context: "FilePane",
        availability: Availability::MoveCursor,
    },
    Command {
        id: "move",
        title: "Move to Opposite Panel",
        key: "f6",
        context: "FilePane",
        availability: Availability::MutateSelection,
    },
    Command {
        id: "mkdir",
        title: "New Folder",
        key: "f7",
        context: "FilePane",
        availability: Availability::WritableDirectory,
    },
    Command {
        id: "trash",
        title: "Move to Trash",
        key: "f8",
        context: "FilePane",
        availability: Availability::MutateSelection,
    },
    Command {
        id: "delete-permanently",
        title: "Delete Permanently",
        key: "shift-f8",
        context: "FilePane",
        availability: Availability::MutateSelection,
    },
    Command {
        id: "select-color-theme",
        title: "Preferences: Color Theme…",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "select-keymap",
        title: "Preferences: Keyboard Shortcut Profile…",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "toggle-vim-mode",
        title: "Preferences: Toggle Vim Mode",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "configure-file-icons",
        title: "Preferences: Customize File Icons…",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "select-file-icon-theme",
        title: "Preferences: File Icon Theme…",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "configure-display-language",
        title: DISPLAY_LANGUAGE_ALIAS,
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "git-auto-fetch",
        title: "Git: Configure Auto Fetch",
        key: "",
        context: "DotDir",
        availability: Availability::AutoFetchSettings,
    },
    Command {
        id: "source-control",
        title: "Source Control: Open",
        key: "",
        context: "DotDir",
        availability: Availability::SourceControl,
    },
    Command {
        id: "manage-workspace-trust",
        title: "Workspaces: Manage Workspace Trust",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "organization-policies",
        title: "DotDir: Show Organization Policies",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "about",
        title: "DotDir: About",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "desktop-check",
        title: "DotDir: Check for Updates",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "desktop-download",
        title: "DotDir: Download Update",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "desktop-restart",
        title: "DotDir: Restart to Update",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "desktop-notes",
        title: "DotDir: Show Release Notes",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "check-extension-updates",
        title: "Extensions: Check for Updates",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "update-all-extensions",
        title: "Extensions: Update All Extensions",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "manage-node-runtimes",
        title: "Developer: Manage Node.js Runtimes",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "settings",
        title: "Settings",
        key: "f9",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "new-window",
        title: "New Window",
        key: primary!("n"),
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "quit-app",
        title: "Quit DotDir",
        key: primary!("q"),
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "quit",
        title: "Close Window",
        key: "f10",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "extensions",
        title: "Extensions",
        key: "f11",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "temp-open",
        title: "Open Saved Collection",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "temp-save",
        title: "Save Temporary Collection As",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "temp-new",
        title: "New Temporary Panel",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "temp-send",
        title: "Send to Temporary Panel",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "temp-reveal",
        title: "Reveal Original in Opposite Panel",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "selection.summary",
        title: "Selection: Show Summary",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "focus-terminal",
        title: "Switch Focus Between Panel and Terminal",
        key: "f12",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "terminal",
        title: "Toggle Terminal Visibility",
        key: primary!("f12"),
        context: "TerminalPane || ShellPrompt",
        availability: Availability::Always,
    },
    Command {
        id: "switch",
        title: "Switch Panel",
        key: "tab",
        context: "FilePane || MediaViewer || ResultsPane || (ResultsPane > Input) || PreviewPane || (PreviewPane > Input) || (CleanDocument > Input) || PreviewTab || (PreviewTab > Input)",
        availability: Availability::Panels,
    },
    Command {
        id: "up",
        title: "Cursor Up",
        key: "up",
        context: "FilePane",
        availability: Availability::Entry,
    },
    Command {
        id: "down",
        title: "Cursor Down",
        key: "down",
        context: "FilePane",
        availability: Availability::Entry,
    },
    Command {
        id: "left",
        title: "Previous Column",
        key: "left",
        context: "FilePane",
        availability: Availability::PreviousColumn,
    },
    Command {
        id: "right",
        title: "Next Column",
        key: "right",
        context: "FilePane",
        availability: Availability::Entry,
    },
    Command {
        id: "first",
        title: "First Entry",
        key: "home",
        context: "FilePane",
        availability: Availability::Entry,
    },
    Command {
        id: "last",
        title: "Last Entry",
        key: "end",
        context: "FilePane",
        availability: Availability::Entry,
    },
    Command {
        id: "page-up",
        title: "Previous Page",
        key: "pageup",
        context: "FilePane",
        availability: Availability::Entry,
    },
    Command {
        id: "page-down",
        title: "Next Page",
        key: "pagedown",
        context: "FilePane",
        availability: Availability::Entry,
    },
    Command {
        id: "open-folder-tab",
        title: "Open Folder in New Tab",
        key: "shift-enter",
        context: "FilePane && isFolder && !isParentEntry && !isApplicationBundle",
        availability: Availability::Entry,
    },
    Command {
        id: "open-folder-opposite-tab",
        title: "Open Folder in New Tab in Opposite Panel",
        key: if cfg!(target_os = "macos") {
            "cmd-shift-enter"
        } else {
            "alt-shift-enter"
        },
        context: "FilePane && isFolder && !isParentEntry",
        availability: Availability::Entry,
    },
    Command {
        id: "notebook-cells",
        title: "Notebooks: Show Cells and Outputs",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "debug-sessions",
        title: "Debug: Show Sessions and Call Stack",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "test-explorer",
        title: "Testing: Show Test Explorer",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "new-terminal",
        title: "Terminal: New Terminal…",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "select-default-shell",
        title: "Terminal: Select Default Shell…",
        key: "",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "run-in-terminal",
        title: "Run in Terminal",
        key: "",
        context: "FilePane",
        availability: Availability::Entry,
    },
    Command {
        id: "source-in-current-shell",
        title: "Source in Current Shell",
        key: "",
        context: "FilePane",
        availability: Availability::Entry,
    },
    Command {
        id: "open-system",
        title: "Open with System Default",
        key: "shift-enter",
        context: "FilePane && (!isFolder || isParentEntry || isApplicationBundle)",
        availability: Availability::Entry,
    },
    Command {
        id: "open",
        title: "Open Entry",
        key: "enter",
        context: "FilePane",
        availability: Availability::Entry,
    },
    Command {
        id: "parent",
        title: "Go to Parent Folder",
        key: "backspace",
        context: "FilePane",
        availability: Availability::Parent,
    },
    Command {
        id: "home",
        title: "Go to Home Folder",
        key: primary!("home"),
        context: "FilePane",
        availability: Availability::Directory,
    },
    Command {
        id: "refresh",
        title: "Refresh Folder",
        key: primary!("r"),
        context: "FilePane",
        availability: Availability::Directory,
    },
    Command {
        id: "hidden",
        title: "Toggle Hidden Files",
        key: primary!("."),
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "new-tab",
        title: "New Folder Tab",
        key: primary!("t"),
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "close-tab",
        title: "Close Tab",
        key: primary!("w"),
        context: "DotDir",
        availability: Availability::Tab,
    },
    Command {
        id: "next-tab",
        title: "Next Tab",
        key: "ctrl-pagedown",
        context: "DotDir",
        availability: Availability::MultipleTabs,
    },
    Command {
        id: "mark",
        title: "Mark / Unmark Entry",
        key: "space",
        context: "FilePane",
        availability: Availability::RealEntry,
    },
    Command {
        id: "mark-next",
        title: "Mark Entry and Move Down",
        key: "insert",
        context: "FilePane",
        availability: Availability::Entry,
    },
    Command {
        id: "select-group",
        title: "Select Group…",
        key: "+",
        context: "FilePane",
        availability: Availability::Items,
    },
    Command {
        id: "unselect-group",
        title: "Unselect Group…",
        key: "-",
        context: "FilePane",
        availability: Availability::Items,
    },
    Command {
        id: "select-all",
        title: "Mark All Entries",
        key: primary!("a"),
        context: "FilePane",
        availability: Availability::Items,
    },
    Command {
        id: "mark-down",
        title: "Select Down",
        key: "shift-down",
        context: "FilePane",
        availability: Availability::Entry,
    },
    Command {
        id: "mark-up",
        title: "Select Up",
        key: "shift-up",
        context: "FilePane",
        availability: Availability::Entry,
    },
    Command {
        id: "mark-left",
        title: "Select to Previous Column",
        key: "shift-left",
        context: "FilePane",
        availability: Availability::Entry,
    },
    Command {
        id: "mark-right",
        title: "Select to Next Column",
        key: "shift-right",
        context: "FilePane",
        availability: Availability::Entry,
    },
    Command {
        id: "mark-first",
        title: "Select to First Entry",
        key: "shift-home",
        context: "FilePane",
        availability: Availability::Entry,
    },
    Command {
        id: "mark-last",
        title: "Select to Last Entry",
        key: "shift-end",
        context: "FilePane",
        availability: Availability::Entry,
    },
    Command {
        id: "mark-page-up",
        title: "Select to Previous Page",
        key: "shift-pageup",
        context: "FilePane",
        availability: Availability::Entry,
    },
    Command {
        id: "mark-page-down",
        title: "Select to Next Page",
        key: "shift-pagedown",
        context: "FilePane",
        availability: Availability::Entry,
    },
    Command {
        id: "location",
        title: "Go to Folder",
        key: if cfg!(target_os = "macos") {
            "cmd-l"
        } else {
            "alt-d"
        },
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "replace-in-files",
        title: "Replace in Files",
        key: primary!("shift-h"),
        context: "DotDir",
        availability: Availability::SearchLocation,
    },
    Command {
        id: "find-in-files",
        title: "Find in Files",
        key: primary!("shift-f"),
        context: "DotDir",
        availability: Availability::SearchLocation,
    },
    Command {
        id: "find",
        title: "Find Files",
        key: "alt-f7",
        context: "DotDir",
        availability: Availability::SearchLocation,
    },
    Command {
        id: "new-file",
        title: "Open / Create File",
        key: "shift-f4",
        context: "DotDir",
        availability: Availability::NewFile,
    },
    Command {
        id: "create-archive",
        title: "Create Archive…",
        key: "",
        context: "FilePane",
        availability: Availability::CreateArchive,
    },
    Command {
        id: "save",
        title: "Save File",
        key: primary!("s"),
        context: "DotDir",
        availability: Availability::Save,
    },
    Command {
        id: "navigate-back",
        title: "Navigate Back",
        key: if cfg!(target_os = "macos") {
            "cmd-left"
        } else {
            "alt-left"
        },
        context: "FilePane || (NavigationBack > Input)",
        availability: Availability::NavigateBack,
    },
    Command {
        id: "navigate-forward",
        title: "Navigate Forward",
        key: if cfg!(target_os = "macos") {
            "cmd-right"
        } else {
            "alt-right"
        },
        context: "FilePane || (NavigationForward > Input)",
        availability: Availability::NavigateForward,
    },
    Command {
        id: "toggle-line-wrap",
        title: "Toggle Line Wrap",
        key: "",
        context: "DotDir",
        availability: Availability::TextDocument,
    },
    Command {
        id: "toggle-line-numbers",
        title: "Toggle Line Numbers",
        key: "cmd-f3",
        context: "TextEditor",
        availability: Availability::TextDocument,
    },
    Command {
        id: "nativeLanguage.projectStatus",
        title: "Native Language Server: Show Project Status",
        key: "",
        context: "TextEditor",
        availability: Availability::NativeLanguage,
    },
    Command {
        id: "nativeLanguage.restart",
        title: "Native Language Server: Restart",
        key: "",
        context: "TextEditor",
        availability: Availability::NativeLanguage,
    },
    Command {
        id: "source.organizeImports",
        title: "Organize Imports",
        key: "",
        context: "TextEditor",
        availability: Availability::OrganizeImports,
    },
    Command {
        id: "source.sortImports",
        title: "Sort Imports",
        key: "",
        context: "TextEditor",
        availability: Availability::SortImports,
    },
    Command {
        id: "source.removeUnusedImports",
        title: "Remove Unused Imports",
        key: "",
        context: "TextEditor",
        availability: Availability::RemoveUnusedImports,
    },
    Command {
        id: "expand-selection",
        title: "Expand Selection",
        key: "alt-shift-right",
        context: "TextEditor",
        availability: Availability::TextDocument,
    },
    Command {
        id: "shrink-selection",
        title: "Shrink Selection",
        key: "alt-shift-left",
        context: "TextEditor",
        availability: Availability::TextDocument,
    },
    Command {
        id: "compare-panels",
        title: "Compare with Opposite Panel",
        key: "",
        context: "",
        availability: Availability::Panels,
    },
    Command {
        id: "compare-marked",
        title: "Compare Two Marked Files",
        key: "",
        context: "",
        availability: Availability::Panels,
    },
    Command {
        id: "compare-saved",
        title: "Compare with Saved",
        key: "",
        context: "",
        availability: Availability::TextDocument,
    },
    Command {
        id: "compare-clipboard",
        title: "Compare with Clipboard",
        key: "",
        context: "",
        availability: Availability::Panels,
    },
    Command {
        id: "history-browse",
        title: "Local History: Browse All Files",
        key: "",
        context: "",
        availability: Availability::Panels,
    },
    Command {
        id: "history-enable",
        title: "Local History: Enable Recording",
        key: "",
        context: "",
        availability: Availability::Panels,
    },
    Command {
        id: "history-disable",
        title: "Local History: Stop Recording",
        key: "",
        context: "",
        availability: Availability::Panels,
    },
    Command {
        id: "history-clear",
        title: "Local History: Clear All Versions",
        key: "",
        context: "",
        availability: Availability::Panels,
    },
    Command {
        id: "file-history",
        title: "Timeline: Show File History",
        key: "",
        context: "",
        availability: Availability::Panels,
    },
    Command {
        id: "workspace-history",
        title: "Timeline: Show Workspace History",
        key: "",
        context: "",
        availability: Availability::Panels,
    },
    Command {
        id: "editor.action.commentLine",
        title: "Toggle Line Comment",
        key: if cfg!(target_os = "macos") {
            "cmd-/"
        } else {
            "ctrl-/"
        },
        context: "TextEditor",
        availability: Availability::TextDocument,
    },
    Command {
        id: "editor.action.blockComment",
        title: "Toggle Block Comment",
        key: "alt-shift-a",
        context: "TextEditor",
        availability: Availability::TextDocument,
    },
    Command {
        id: "format-document",
        title: "Language: Format Document",
        key: "alt-shift-f",
        context: "TextEditor",
        availability: Availability::FormatDocument,
    },
    Command {
        id: "format-selection",
        title: "Language: Format Selection",
        key: "",
        context: "TextEditor",
        availability: Availability::FormatSelection,
    },
    Command {
        id: "toggle-inlay-hints",
        title: "Language: Toggle Inlay Hints",
        key: "",
        context: "TextEditor",
        availability: Availability::InlayHints,
    },
    Command {
        id: "signature-help",
        title: "Language: Signature Help",
        key: "ctrl-shift-space",
        context: "TextEditor",
        availability: Availability::SignatureHelp,
    },
    Command {
        id: "document-symbols",
        title: "Language: Go to Symbol in File",
        key: primary!("shift-o"),
        context: "TextEditor",
        availability: Availability::DocumentSymbols,
    },
    Command {
        id: "workspace-symbols",
        title: "Language: Go to Symbol in Workspace",
        key: primary!("alt-o"),
        context: "TextEditor",
        availability: Availability::WorkspaceSymbols,
    },
    Command {
        id: "implementation",
        title: "Language: Go to Implementation",
        key: "ctrl-f12",
        context: "TextEditor",
        availability: Availability::Implementation,
    },
    Command {
        id: "declaration",
        title: "Language: Go to Declaration",
        key: "",
        context: "TextEditor",
        availability: Availability::Declaration,
    },
    Command {
        id: "type-definition",
        title: "Language: Go to Type Definition",
        key: "",
        context: "TextEditor",
        availability: Availability::TypeDefinition,
    },
    Command {
        id: "color-presentation",
        title: "Language: Change Color Format",
        key: "",
        context: "TextEditor",
        availability: Availability::DocumentColors,
    },
    Command {
        id: "incoming-calls",
        title: "Language: Show Incoming Calls",
        key: "",
        context: "TextEditor",
        availability: Availability::CallHierarchy,
    },
    Command {
        id: "outgoing-calls",
        title: "Language: Show Outgoing Calls",
        key: "",
        context: "TextEditor",
        availability: Availability::CallHierarchy,
    },
    Command {
        id: "supertypes",
        title: "Language: Show Supertypes",
        key: "",
        context: "TextEditor",
        availability: Availability::TypeHierarchy,
    },
    Command {
        id: "subtypes",
        title: "Language: Show Subtypes",
        key: "",
        context: "TextEditor",
        availability: Availability::TypeHierarchy,
    },
    Command {
        id: "references",
        title: "Language: Find All References",
        key: "shift-f12",
        context: "TextEditor",
        availability: Availability::References,
    },
    Command {
        id: "rename-symbol",
        title: "Language: Rename Symbol",
        key: "shift-f6",
        context: "TextEditor",
        availability: Availability::RenameSymbol,
    },
    Command {
        id: "definition",
        title: "Language: Go to Definition",
        key: primary!("alt-down"),
        context: "Input",
        availability: Availability::LanguageServer,
    },
    Command {
        id: "inline-trigger",
        title: "Language: Trigger Inline Suggestion",
        key: "",
        context: "TextEditor",
        availability: Availability::LanguageServer,
    },
    Command {
        id: "inline-next",
        title: "Language: Next Inline Suggestion",
        key: "alt-]",
        context: "TextEditor",
        availability: Availability::LanguageServer,
    },
    Command {
        id: "inline-previous",
        title: "Language: Previous Inline Suggestion",
        key: "alt-[",
        context: "TextEditor",
        availability: Availability::LanguageServer,
    },
    Command {
        id: "completions",
        title: "Language: Show Completions",
        key: "ctrl-space",
        context: "Input",
        availability: Availability::LanguageServer,
    },
    Command {
        id: "escape",
        title: "Cancel / Close",
        key: "escape",
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "imageViewer.navigatePrev",
        title: "Image Viewer: Previous",
        key: "left",
        context: "MediaViewer",
        availability: Availability::PreviousMedia,
    },
    Command {
        id: "imageViewer.navigateNext",
        title: "Image Viewer: Next",
        key: "right",
        context: "MediaViewer",
        availability: Availability::NextMedia,
    },
    Command {
        id: "media-play-pause",
        title: "Media: Play / Pause",
        key: "space",
        context: "MediaViewer",
        availability: Availability::PlayableVideo,
    },
    Command {
        id: "media-refresh",
        title: "Media: Reload",
        key: primary!("r"),
        context: "MediaViewer",
        availability: Availability::Media,
    },
    Command {
        id: "sync",
        title: "Open Current Folder in Opposite Panel",
        key: primary!("equal"),
        context: "FilePane",
        availability: Availability::Directory,
    },
    Command {
        id: "brief",
        title: "Toggle Brief / Details View",
        key: primary!("1"),
        context: "FilePane",
        availability: Availability::Directory,
    },
    Command {
        id: "view-icons",
        title: "Large Icons View",
        key: primary!("2"),
        context: "DotDir",
        availability: Availability::Directory,
    },
    Command {
        id: "view-details",
        title: "Details View",
        key: primary!("3"),
        context: "DotDir",
        availability: Availability::Directory,
    },
    Command {
        id: "view-columns",
        title: "Finder Columns View",
        key: primary!("4"),
        context: "DotDir",
        availability: Availability::Directory,
    },
    Command {
        id: "view-brief",
        title: "Brief View",
        key: primary!("shift-1"),
        context: "DotDir",
        availability: Availability::Directory,
    },
    Command {
        id: "sort-name",
        title: "Sort by Name",
        key: "ctrl-f3",
        context: "FilePane",
        availability: Availability::Directory,
    },
    Command {
        id: "sort-size",
        title: "Sort by Size",
        key: "ctrl-f6",
        context: "FilePane",
        availability: Availability::Directory,
    },
    Command {
        id: "sort-date",
        title: "Sort by Modified Date",
        key: "ctrl-f5",
        context: "FilePane",
        availability: Availability::Directory,
    },
    Command {
        id: "sort-extension",
        title: "Sort by Extension",
        key: "ctrl-f4",
        context: "FilePane",
        availability: Availability::Directory,
    },
    Command {
        id: "quick-view",
        title: "Preview in Opposite Panel",
        key: "cmd-f3",
        context: "DotDir",
        availability: Availability::File,
    },
    Command {
        id: "quick-edit",
        title: "Edit in Opposite Panel",
        key: "cmd-f4",
        context: "FilePane",
        availability: Availability::EditableFile,
    },
    Command {
        id: "panels",
        title: "Toggle File Panels",
        key: primary!("o"),
        context: "DotDir",
        availability: Availability::Always,
    },
    Command {
        id: "command-line",
        title: "Focus Command Line",
        key: "ctrl-l",
        context: "DotDir",
        availability: Availability::Always,
    },
];

#[derive(Deserialize)]
pub struct UserBinding {
    pub key: String,
    pub command: String,
    #[serde(alias = "when")]
    pub context: Option<String>,
}
#[cfg(any(target_os = "windows", target_os = "macos", test))]
fn alternate_preview_bindings() -> [KeyBinding; 2] {
    [("alt-f3", "quick-view"), ("alt-f4", "quick-edit")]
        .map(|(key, id)| KeyBinding::new(key, RunCommand { id: id.into() }, Some("FilePane")))
}

#[derive(Clone, Debug, PartialEq, Deserialize, schemars::JsonSchema, Action)]
#[action(namespace = dotdir)]
pub struct ExtensionShortcut {
    pub command: String,
    pub marker: String,
}

const USER_BINDING: gpui_kit::KeyBindingMetaIndex = gpui_kit::KeyBindingMetaIndex(0);

/// Refresh extension shortcuts and the selected profile above the defaults.
/// User bindings retain the last layer.
pub fn bind_extensions<'a>(
    extensions: impl Iterator<Item = &'a [crate::extension_actions::ExtensionCommand]>,
    profile: Vec<KeyBinding>,
    cx: &mut App,
) {
    let keymap = cx.key_bindings();
    let (user, defaults): (Vec<_>, Vec<_>) = keymap
        .borrow()
        .bindings()
        .filter(|b| {
            b.meta() != Some(crate::keymaps::KEYMAP_BINDING)
                && !b.action().as_any().is::<ExtensionShortcut>()
        })
        .cloned()
        .partition(|b| b.meta() == Some(USER_BINDING) && b.action().as_any().is::<RunCommand>());
    let mut bindings = defaults;
    for commands in extensions {
        let mut shortcuts: Vec<_> = commands
            .iter()
            .flat_map(|cmd| cmd.shortcuts.iter().map(move |s| (cmd, s)))
            .collect();
        shortcuts.sort_by_key(|(_, s)| s.order);
        for (command, shortcut) in shortcuts {
            let context = gpui_kit::KeyBindingContextPredicate::parse(&shortcut.marker)
                .expect("generated shortcut context");
            if let Ok(binding) = KeyBinding::load(
                &shortcut.key,
                Box::new(ExtensionShortcut {
                    command: command.id.clone(),
                    marker: shortcut.marker.clone(),
                }),
                Some(std::rc::Rc::new(context)),
                false,
                None,
                cx,
            ) {
                bindings.push(binding);
            }
        }
    }
    bindings.extend(profile);
    bindings.extend(user);
    keymap.borrow_mut().clear();
    cx.bind_keys(bindings);
}

fn switch_panel_binding() -> KeyBinding {
    KeyBinding::new(
        "ctrl-tab",
        RunCommand {
            id: "switch".into(),
        },
        Some("DotDir"),
    )
}

pub fn bind(cx: &mut App, path: &std::path::Path) {
    cx.bind_keys([
        #[cfg(target_os = "macos")]
        KeyBinding::new(
            "cmd-,",
            RunCommand {
                id: "settings".into(),
            },
            Some("DotDir"),
        ),
        KeyBinding::new(
            primary!("shift-p"),
            RunCommand {
                id: "palette".into(),
            },
            Some("DotDir"),
        ),
        KeyBinding::new(
            "alt-pageup",
            RunCommand {
                id: "parent".into(),
            },
            Some("FilePane"),
        ),
        KeyBinding::new(
            "delete",
            RunCommand { id: "trash".into() },
            Some("FilePane"),
        ),
        KeyBinding::new(
            "shift-delete",
            RunCommand {
                id: "delete-permanently".into(),
            },
            Some("FilePane"),
        ),
        #[cfg(target_os = "macos")]
        KeyBinding::new(
            "shift-backspace",
            RunCommand {
                id: "delete-permanently".into(),
            },
            Some("FilePane"),
        ),
    ]);
    use crate::virtual_panel::FilterAction;
    cx.bind_keys(
        [
            ("enter", FilterAction::Next),
            ("down", FilterAction::Next),
            ("shift-enter", FilterAction::Previous),
            ("up", FilterAction::Previous),
            ("escape", FilterAction::Close),
        ]
        .map(|(key, action)| KeyBinding::new(key, action, Some("ListingFilter > Input"))),
    );
    cx.bind_keys(COMMANDS.iter().filter_map(Command::binding));
    #[cfg(not(target_os = "macos"))]
    cx.bind_keys([KeyBinding::new(
        "ctrl-f3",
        RunCommand {
            id: "toggle-line-numbers".into(),
        },
        Some("TextEditor"),
    )]);
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    cx.bind_keys(alternate_preview_bindings());
    #[cfg(target_os = "macos")]
    cx.bind_keys(
        [
            ("cmd-f1", "left-panel-menu"),
            ("cmd-f2", "right-panel-menu"),
        ]
        .map(|(key, id)| KeyBinding::new(key, RunCommand { id: id.into() }, Some("DotDir"))),
    );
    // XKB reports KP_Add and KP_Subtract. GPUI strips the KP_ prefix.
    #[cfg(target_os = "linux")]
    cx.bind_keys(
        [("add", "select-group"), ("subtract", "unselect-group")]
            .map(|(key, id)| KeyBinding::new(key, RunCommand { id: id.into() }, Some("FilePane"))),
    );
    cx.bind_keys([switch_panel_binding()]);
    if let Ok(bytes) = std::fs::read(path) {
        match serde_json::from_slice::<Vec<UserBinding>>(&bytes) {
            Ok(bindings) => {
                let bindings = bindings
                    .into_iter()
                    .filter_map(|b| {
                        let context = gpui_kit::KeyBindingContextPredicate::parse(
                            b.context.as_deref().unwrap_or("FilePane"),
                        )
                        .ok()?;
                        KeyBinding::load(
                            &b.key,
                            Box::new(RunCommand { id: b.command }),
                            Some(std::rc::Rc::new(context)),
                            false,
                            None,
                            cx,
                        )
                        .ok()
                        .map(|binding| binding.with_meta(USER_BINDING))
                    })
                    .collect::<Vec<_>>();
                cx.bind_keys(bindings);
            }
            Err(e) => eprintln!("Cannot read keybindings: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{COMMANDS, CommandState, MediaState, RunCommand, function_key_command};
    use gpui_kit::{KeyBinding, KeyContext, Keymap, Keystroke, Modifiers};

    fn available(id: &str, state: &CommandState) -> bool {
        COMMANDS
            .iter()
            .find(|c| c.id == id)
            .unwrap()
            .available(state)
    }

    #[test]
    fn optional_commands_follow_their_own_contributions() {
        let mut state = CommandState {
            panels_visible: true,
            ..Default::default()
        };
        assert!(!available("source-control", &state));
        assert!(!available("git-auto-fetch", &state));
        assert!(!available("remote-connections", &state));

        // A working-copy provider like SVN need not contribute Git settings.
        state.source_control_provider = true;
        assert!(available("source-control", &state));
        assert!(!available("git-auto-fetch", &state));
        state.auto_fetch_setting = true;
        assert!(available("git-auto-fetch", &state));

        state.remote_provider = true;
        assert!(available("remote-connections", &state));
        state.remote_provider = false;
        state.saved_connections = true;
        assert!(available("remote-connections", &state));
        state.panels_visible = false;
        assert!(!available("remote-connections", &state));
    }

    #[test]
    fn registered_panels_expose_only_bound_row_actions() {
        let mut state = CommandState {
            registered_panel: true,
            listing: true,
            panels_visible: true,
            ..Default::default()
        };
        assert!(available("refresh", &state));
        for id in ["view-icons", "view-brief", "view-details", "brief"] {
            assert!(available(id, &state));
        }
        assert!(!available("view-columns", &state));
        assert!(!available("view", &state));
        state.panel_actions = super::ROW_COMMANDS.map(|id| id == "view" || id == "open");
        assert!(available("view", &state) && available("open", &state));
        assert!(!available("trash", &state));
    }

    #[test]
    fn terminal_focus_and_visibility_have_distinct_bindings() {
        let map = Keymap::new(
            COMMANDS
                .iter()
                .filter_map(super::Command::binding)
                .collect(),
        );
        let resolve = |contexts: &[&str], key: &'static str| {
            let stack = contexts
                .iter()
                .map(|s| KeyContext::parse(s).unwrap())
                .collect::<Vec<_>>();
            map.bindings_for_input(&[Keystroke::parse(key).unwrap()], &stack)
                .0
                .first()
                .and_then(super::binding_command)
                .map(str::to_owned)
        };
        for stack in [
            vec!["DotDir", "TerminalPane"],
            vec!["DotDir", "ShellPrompt", "Input"],
        ] {
            assert_eq!(resolve(&stack, "f12").as_deref(), Some("focus-terminal"));
            assert_eq!(
                resolve(&stack, primary!("f12")).as_deref(),
                Some("terminal")
            );
        }
        assert_eq!(
            resolve(&["DotDir", "FilePane"], "f12").as_deref(),
            Some("focus-terminal")
        );
        assert_eq!(
            resolve(&["DotDir", "TextEditor"], "ctrl-f12").as_deref(),
            Some("implementation")
        );
    }

    #[test]
    fn prompt_insertions_are_scoped_to_files_and_the_shell_input() {
        let map = Keymap::new(
            COMMANDS
                .iter()
                .filter_map(super::Command::binding)
                .collect(),
        );
        for (key, id) in [
            ("ctrl-enter", "insert-file-name"),
            (primary!("f"), "insert-file-path"),
        ] {
            for (contexts, expected) in [
                (vec!["DotDir", "FilePane"], true),
                (vec!["DotDir", "ShellPrompt", "Input"], true),
                (vec!["DotDir", "Input"], false),
            ] {
                let contexts = contexts
                    .into_iter()
                    .map(|s| KeyContext::parse(s).unwrap())
                    .collect::<Vec<_>>();
                let (bindings, _) =
                    map.bindings_for_input(&[Keystroke::parse(key).unwrap()], &contexts);
                assert_eq!(
                    bindings.first().and_then(super::binding_command) == Some(id),
                    expected
                );
            }
        }
    }

    #[test]
    fn terminal_file_actions_require_a_local_file_in_a_visible_panel() {
        let mut state = CommandState {
            panels_visible: true,
            ..Default::default()
        };
        for id in ["run-in-terminal", "source-in-current-shell"] {
            state.shell_file = false;
            assert!(!available(id, &state));
            state.shell_file = true;
            assert!(available(id, &state));
            state.panels_visible = false;
            assert!(!available(id, &state));
            state.panels_visible = true;
        }
    }
    #[test]
    fn folder_shortcuts_follow_the_focused_entry() {
        let mut map = Keymap::default();
        map.add_bindings(COMMANDS.iter().filter_map(|c| c.binding()));
        let winner = |key: &'static str, context: &str| {
            let bindings = map
                .bindings_for_input(
                    &[Keystroke::parse(key).unwrap()],
                    &[
                        KeyContext::parse("DotDir").unwrap(),
                        KeyContext::parse(context).unwrap(),
                    ],
                )
                .0;
            bindings
                .first()
                .and_then(|b| b.action().as_any().downcast_ref::<RunCommand>())
                .map(|a| a.id.clone())
        };
        for (context, id) in [
            ("FilePane", "open-system"),
            ("FilePane isFolder", "open-folder-tab"),
            ("FilePane isFolder isParentEntry", "open-system"),
            ("FilePane isFolder isApplicationBundle", "open-system"),
        ] {
            assert_eq!(winner("shift-enter", context).as_deref(), Some(id));
        }
        let opposite = if cfg!(target_os = "macos") {
            "cmd-shift-enter"
        } else {
            "alt-shift-enter"
        };
        assert_eq!(
            winner(opposite, "FilePane isFolder").as_deref(),
            Some("open-folder-opposite-tab")
        );
        let binding: super::UserBinding = serde_json::from_str(
            r#"{"key":"shift-enter","command":"open-system","when":"FilePane && isFolder"}"#,
        )
        .unwrap();
        assert_eq!(binding.context.as_deref(), Some("FilePane && isFolder"));
    }

    #[test]
    fn import_commands_follow_individual_provider_capabilities() {
        let mut state = CommandState {
            panels_visible: true,
            sort_imports: true,
            ..Default::default()
        };
        assert!(available("source.sortImports", &state));
        assert!(!available("source.organizeImports", &state));
        assert!(!available("source.removeUnusedImports", &state));
        state.panels_visible = false;
        assert!(!available("source.sortImports", &state));
    }

    #[test]
    fn archive_commands_follow_format_write_and_create_capabilities() {
        let state = CommandState {
            panels_visible: true,
            directory: true,
            archive: true,
            entry: true,
            file: true,
            real_entry: true,
            selection: true,
            operation_idle: true,
            ..Default::default()
        };
        for id in ["open", "view", "quick-view", "copy"] {
            assert!(available(id, &state), "{id}");
        }
        for id in [
            "edit",
            "quick-edit",
            "move",
            "trash",
            "delete-permanently",
            "mkdir",
            "rename",
            "new-file",
            "create-archive",
        ] {
            assert!(!available(id, &state), "{id}");
        }
        let writable = CommandState {
            archive_writable: true,
            archive_editable: true,
            archive_creation: true,
            ..state
        };
        for id in [
            "copy",
            "edit",
            "move",
            "trash",
            "delete-permanently",
            "mkdir",
            "new-file",
            "create-archive",
        ] {
            assert!(available(id, &writable), "{id}");
        }
    }

    #[test]
    fn keep_preview_requires_a_preview_target_in_visible_panels() {
        let mut state = CommandState::default();
        assert!(!available("keep-preview", &state));
        state.panels_visible = true;
        assert!(!available("keep-preview", &state));
        state.preview = true;
        assert!(available("keep-preview", &state));
        state.panels_visible = false;
        assert!(!available("keep-preview", &state));
    }

    #[test]
    fn copy_path_requires_a_visible_selection_or_file_tab() {
        let mut state = CommandState {
            panels_visible: true,
            directory: true,
            entry: true,
            ..Default::default()
        };
        assert!(!available("copy-path", &state));
        state.selection = true;
        assert!(available("copy-path", &state));
        state.directory = false;
        state.selection = false;
        state.file_tab = true;
        assert!(available("copy-path", &state));
        state.panels_visible = false;
        assert!(!available("copy-path", &state));
    }

    #[test]
    fn remote_panel_supports_copy_move_and_confirmed_delete() {
        let mut state = CommandState {
            panels_visible: true,
            directory: true,
            provider: true,
            remote_download: true,
            operation_idle: true,
            archive_creation: true,
            real_entry: true,
            selection: true,
            ..Default::default()
        };
        assert!(available("copy", &state));
        state.file = true;
        assert!(!available("edit", &state));
        state.remote_editable = true;
        assert!(available("edit", &state));
        assert!(available("quick-edit", &state));
        assert!(!available("edit-hex", &state));
        assert!(available("move", &state));
        assert!(available("trash", &state));
        for command in ["rename", "mkdir", "new-file", "create-archive"] {
            assert!(!available(command, &state), "{command}");
        }
        state.remote_create_file = true;
        assert!(available("new-file", &state));
        state.operation_idle = false;
        assert!(!available("new-file", &state));
        state.operation_idle = true;
        state.remote_download = false;
        assert!(!available("copy", &state));
    }

    #[test]
    fn tab_switches_from_viewers_and_clean_documents_but_indents_dirty_documents() {
        let mut bindings = vec![KeyBinding::new(
            "tab",
            RunCommand {
                id: "editor-tab".into(),
            },
            Some("Input"),
        )];
        bindings.extend(COMMANDS.iter().filter_map(|command| command.binding()));
        bindings.push(super::switch_panel_binding());
        let keymap = Keymap::new(bindings);
        for (contexts, expected) in [
            (vec!["DotDir", "FilePane"], "switch"),
            (vec!["DotDir", "MediaViewer"], "switch"),
            (vec!["DotDir", "MediaViewer", "NativeView"], "switch"),
            (vec!["DotDir", "ResultsPane"], "switch"),
            (vec!["DotDir", "ResultsPane", "Input"], "switch"),
            (vec!["DotDir", "PreviewPane"], "switch"),
            (vec!["DotDir", "PreviewPane", "Input"], "switch"),
            (
                vec![
                    "DotDir",
                    "CleanDocument",
                    "TextEditor NavigationBack",
                    "Input mode=editor",
                ],
                "switch",
            ),
            (vec!["DotDir", "PreviewTab", "Input"], "switch"),
            (
                vec!["DotDir", "PreviewTab", "TextEditor", "Input mode=editor"],
                "switch",
            ),
            (
                vec!["DotDir", "TextEditor", "Input mode=editor"],
                "editor-tab",
            ),
            (vec!["DotDir", "PreviewTab", "MediaViewer"], "switch"),
            (
                vec!["DotDir", "PreviewTab", "MediaViewer", "NativeView"],
                "switch",
            ),
            (vec!["DotDir", "Input"], "editor-tab"),
        ] {
            let contexts = contexts
                .into_iter()
                .map(|context| KeyContext::parse(context).unwrap())
                .collect::<Vec<_>>();
            let (forced, pending) =
                keymap.bindings_for_input(&[Keystroke::parse("ctrl-tab").unwrap()], &contexts);
            assert!(!pending);
            assert_eq!(super::binding_command(&forced[0]), Some("switch"));
            let (bindings, pending) =
                keymap.bindings_for_input(&[Keystroke::parse("tab").unwrap()], &contexts);
            assert!(!pending);
            assert_eq!(
                bindings[0]
                    .action()
                    .as_any()
                    .downcast_ref::<RunCommand>()
                    .unwrap()
                    .id,
                expected
            );
        }
    }

    #[test]
    fn function_bar_resolves_held_modifiers_and_release_from_the_keymap() {
        let keymap = Keymap::new(
            COMMANDS
                .iter()
                .filter_map(super::Command::binding)
                .collect(),
        );
        let contexts = [
            KeyContext::parse("DotDir").unwrap(),
            KeyContext::parse("FilePane").unwrap(),
        ];
        for (key, expected) in [
            ("f7", Some("mkdir")),
            ("alt-f7", Some("find")),
            ("ctrl-f3", Some("sort-name")),
            ("ctrl-f4", Some("sort-extension")),
            ("ctrl-f5", Some("sort-date")),
            ("ctrl-f6", Some("sort-size")),
            ("cmd-f3", Some("quick-view")),
            ("cmd-f4", Some("quick-edit")),
            ("shift-f4", Some("new-file")),
            ("f8", Some("trash")),
            ("shift-f8", Some("delete-permanently")),
            ("alt-shift-f7", None),
        ] {
            let stroke = Keystroke::parse(key).unwrap();
            let number = stroke.key.trim_start_matches('f').parse().unwrap();
            assert_eq!(
                function_key_command(&keymap, &contexts, number, stroke.modifiers).as_deref(),
                expected,
                "{key}"
            );
        }
        assert_eq!(
            function_key_command(&keymap, &contexts, 7, Modifiers::default()).as_deref(),
            Some("mkdir")
        );
        let input = [
            KeyContext::parse("DotDir").unwrap(),
            KeyContext::parse("Input").unwrap(),
        ];
        assert_eq!(
            function_key_command(&keymap, &input, 7, Modifiers::default()),
            None
        );
        assert_eq!(
            function_key_command(&keymap, &input, 7, Modifiers::alt()).as_deref(),
            Some("find")
        );
        let cmd_f3 = Keystroke::parse("cmd-f3").unwrap().modifiers;
        assert_eq!(
            function_key_command(&keymap, &input, 3, cmd_f3).as_deref(),
            Some("quick-view")
        );
        let editor = [
            KeyContext::parse("DotDir").unwrap(),
            KeyContext::parse("TextEditor").unwrap(),
            KeyContext::parse("Input").unwrap(),
        ];
        assert_eq!(
            function_key_command(&keymap, &editor, 3, cmd_f3).as_deref(),
            Some("toggle-line-numbers")
        );
    }

    #[test]
    fn function_bar_uses_contextual_user_overrides_without_falling_back() {
        let mut keymap = Keymap::new(
            COMMANDS
                .iter()
                .filter_map(super::Command::binding)
                .collect(),
        );
        keymap.add_bindings([
            KeyBinding::new("alt-f7", RunCommand { id: "copy".into() }, Some("FilePane")),
            KeyBinding::new(
                "cmd-alt-f7",
                RunCommand {
                    id: "selection.summary".into(),
                },
                Some("DotDir"),
            ),
        ]);
        let contexts = [
            KeyContext::parse("DotDir").unwrap(),
            KeyContext::parse("FilePane").unwrap(),
        ];
        let command = function_key_command(&keymap, &contexts, 7, Modifiers::alt()).unwrap();
        assert_eq!(command, "copy");
        // No selection: show the overridden command disabled, never Find Files.
        assert!(!available(
            &command,
            &CommandState {
                directory: true,
                ..Default::default()
            }
        ));
        assert_eq!(
            function_key_command(
                &keymap,
                &contexts,
                7,
                Keystroke::parse("cmd-alt-f7").unwrap().modifiers
            )
            .as_deref(),
            Some("selection.summary")
        );
        let input = [
            KeyContext::parse("DotDir").unwrap(),
            KeyContext::parse("Input").unwrap(),
        ];
        assert_eq!(
            function_key_command(&keymap, &input, 7, Modifiers::alt()).as_deref(),
            Some("find")
        );
    }

    #[test]
    fn media_commands_follow_active_media_capabilities() {
        let directory = CommandState {
            panels_visible: true,
            directory: true,
            ..Default::default()
        };
        let image = CommandState {
            media: Some(MediaState {
                next: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        let video = CommandState {
            media: Some(MediaState {
                playable_video: true,
                previous: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        for state in [CommandState::default(), directory, image] {
            assert!(!available("media-play-pause", &state));
        }
        assert!(!available("media-refresh", &directory));
        assert!(available("media-refresh", &image));
        assert!(available("imageViewer.navigateNext", &image));
        assert!(!available("imageViewer.navigatePrev", &image));
        assert!(available("media-play-pause", &video));
        assert!(available("imageViewer.navigatePrev", &video));
        assert!(!available("imageViewer.navigateNext", &video));
        // A video still loading, failing decoding, or replaced by an image
        // loses playback capability; a custom keybinding cannot retain it.
        let unavailable_video = CommandState {
            media: Some(MediaState::default()),
            ..video
        };
        assert!(!available("media-play-pause", &unavailable_video));
    }

    #[test]
    fn file_commands_require_their_target_and_recheck_busy_operations() {
        let mut state = CommandState {
            panels_visible: true,
            directory: true,
            entry: true, // the parent entry
            operation_idle: true,
            ..Default::default()
        };
        assert!(available("open", &state));
        assert!(available("mkdir", &state));
        assert!(available("view", &state));
        for id in ["rename", "edit", "copy", "move", "trash", "parent"] {
            assert!(!available(id, &state), "{id}");
        }
        state.real_entry = true; // a directory can be renamed/transferred, not edited
        state.selection = true;
        assert!(available("rename", &state));
        assert!(available("copy", &state));
        assert!(available("view", &state));
        assert!(!available("edit", &state));
        state.file = true;
        for id in ["view", "edit", "quick-view", "quick-edit"] {
            assert!(available(id, &state), "{id}");
        }
        state.operation_idle = false;
        for id in ["copy", "move", "trash", "rename"] {
            assert!(!available(id, &state), "{id}");
        }
        state.operation_idle = true;
        state.real_entry = false; // parent focused but actual files remain marked
        state.file = false;
        assert!(available("copy", &state));
        assert!(!available("rename", &state));
    }

    #[test]
    fn left_can_leave_an_empty_child_column_without_a_focused_entry() {
        let mut state = CommandState {
            panels_visible: true,
            directory: true,
            ..Default::default()
        };
        assert!(!available("left", &state));
        state.previous_column = true;
        assert!(available("left", &state));
        assert!(!available("right", &state));
        assert!(!available("open", &state));
    }

    #[test]
    fn editor_empty_directory_and_terminal_have_distinct_command_sets() {
        let mut editor = CommandState {
            panels_visible: true,
            has_tab: true,
            line_wrap: Some(true),
            ..Default::default()
        };
        assert!(!available("save", &editor)); // read-only or saving
        let wrap = COMMANDS
            .iter()
            .find(|c| c.id == "toggle-line-wrap")
            .unwrap();
        assert!(wrap.available(&editor));
        assert!(available("toggle-line-numbers", &editor));
        assert_eq!(wrap.title(&editor), "Disable Line Wrap");
        editor.line_wrap = Some(false);
        assert_eq!(wrap.title(&editor), "Enable Line Wrap");
        editor.panels_visible = false;
        assert!(!wrap.available(&editor));
        editor.panels_visible = true;
        editor.can_save = true;
        assert!(available("save", &editor));
        assert!(available("rename", &editor)); // F2 saves an editable document
        for id in [
            "edit",
            "copy",
            "view-columns",
            "sort-name",
            "media-play-pause",
        ] {
            assert!(!available(id, &editor), "{id}");
        }
        let empty_directory = CommandState {
            panels_visible: true,
            directory: true,
            ..Default::default()
        };
        assert!(available("mkdir", &empty_directory));
        assert!(available("refresh", &empty_directory));
        assert!(!available("open", &empty_directory));
        assert!(!available("select-all", &empty_directory));
        assert!(!wrap.available(&empty_directory));
        assert!(!available("toggle-line-numbers", &empty_directory));
        assert!(!available("next-tab", &editor));
        editor.multiple_tabs = true;
        assert!(available("next-tab", &editor));
        let terminal_only = CommandState::default();
        for id in ["palette", "settings", "terminal", "panels", "quit"] {
            assert!(available(id, &terminal_only), "{id}");
        }
        for id in ["copy", "switch", "close-tab", "media-refresh", "save"] {
            assert!(!available(id, &terminal_only), "{id}");
        }
    }

    #[test]
    fn navigation_shortcuts_override_editor_movement_only_with_history() {
        for (id, marker) in [
            ("navigate-back", "NavigationBack"),
            ("navigate-forward", "NavigationForward"),
        ] {
            let command = COMMANDS.iter().find(|c| c.id == id).unwrap();
            let keymap = Keymap::new(vec![
                KeyBinding::new(
                    command.key,
                    RunCommand {
                        id: "movement".into(),
                    },
                    Some("Input"),
                ),
                command.binding().unwrap(),
            ]);
            let stroke = [Keystroke::parse(command.key).unwrap()];
            let winner = |contexts: &[KeyContext]| {
                keymap.bindings_for_input(&stroke, contexts).0[0]
                    .action()
                    .as_any()
                    .downcast_ref::<RunCommand>()
                    .unwrap()
                    .id
                    .clone()
            };
            let contexts = |editor: &str| {
                [
                    KeyContext::parse("DotDir").unwrap(),
                    KeyContext::parse(editor).unwrap(),
                    KeyContext::parse("Input mode=editor").unwrap(),
                ]
            };
            assert_eq!(winner(&[KeyContext::parse("FilePane").unwrap()]), id);
            assert_eq!(winner(&contexts(&format!("TextEditor {marker}"))), id);
            assert_eq!(winner(&contexts("TextEditor")), "movement");
            assert_eq!(winner(&[KeyContext::parse("Input").unwrap()]), "movement");
        }
    }

    #[test]
    fn windows_alt_preview_shortcuts_only_apply_in_file_panes() {
        let keymap = Keymap::new(super::alternate_preview_bindings().into());
        for (number, id) in [(3, "quick-view"), (4, "quick-edit")] {
            for (context, expected) in [
                ("FilePane", Some(id)),
                ("TextEditor", None),
                ("Input", None),
            ] {
                assert_eq!(
                    function_key_command(
                        &keymap,
                        &[KeyContext::parse(context).unwrap()],
                        number,
                        Modifiers::alt()
                    )
                    .as_deref(),
                    expected
                );
            }
        }
    }

    #[test]
    fn palette_uses_the_winning_contextual_binding_and_preserves_chords() {
        let bind = |key, id: &str, context| {
            KeyBinding::new(key, RunCommand { id: id.into() }, Some(context))
        };
        let keymap = Keymap::new(vec![
            bind("ctrl-n", "new-window", "DotDir"),
            bind("ctrl-shift-c", "copy-path", "DotDir"),
            bind("ctrl-k ctrl-c", "copy-path", "FilePane"),
            bind("ctrl-n", "new-file", "FilePane"),
        ]);
        let context = |name| KeyContext::parse(name).unwrap();
        let files = super::palette_bindings(&keymap, &[context("DotDir"), context("FilePane")]);
        assert!(!files.contains_key("new-window"));
        assert_eq!(files["new-file"].keystrokes()[0].key(), "n");
        let chord = files["copy-path"].keystrokes();
        assert_eq!(
            chord.iter().map(|k| k.key()).collect::<Vec<_>>(),
            ["k", "c"]
        );
        let editor = super::palette_bindings(&keymap, &[context("DotDir"), context("TextEditor")]);
        assert!(editor.contains_key("new-window"));
        assert!(!editor.contains_key("new-file"));
        assert_eq!(editor["copy-path"].keystrokes().len(), 1);
    }

    #[test]
    fn view_shortcut_reaches_active_pane_when_command_line_has_focus() {
        let keymap = Keymap::new(
            COMMANDS
                .iter()
                .filter_map(super::Command::binding)
                .collect(),
        );
        for key in ["f3", "cmd-f3"] {
            for context in ["FilePane", "Input"] {
                let (bindings, pending) = keymap.bindings_for_input(
                    &[Keystroke::parse(key).unwrap()],
                    &[
                        KeyContext::parse("DotDir").unwrap(),
                        KeyContext::parse(context).unwrap(),
                    ],
                );
                assert!(!pending);
                let expected = if key == "f3" { "view" } else { "quick-view" };
                assert!(available(
                    expected,
                    &CommandState {
                        directory: true,
                        entry: true,
                        real_entry: true,
                        file: true,
                        ..Default::default()
                    }
                ));
                assert!(
                    bindings.iter().any(|binding| {
                        binding
                            .action()
                            .as_any()
                            .downcast_ref::<RunCommand>()
                            .is_some_and(|action| action.id == expected)
                    }),
                    "{key} should open the active pane's selected file with {context} focused"
                );
            }
        }
    }
}

#[test]
fn search_commands_are_available_inside_archives() {
    let state = CommandState {
        archive: true,
        ..Default::default()
    };
    for id in ["find", "find-in-files"] {
        assert!(
            COMMANDS
                .iter()
                .find(|c| c.id == id)
                .unwrap()
                .available(&state)
        );
    }
}
