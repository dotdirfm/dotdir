//! Background window messages and tab-open targets.

use crate::{
    archive::Location,
    archive_passwords::PasswordRequest,
    document::{ContentHash, DiskRevision, TextUpdate},
    extension_adapter,
    filesystems::RemoteDocument,
    folder_sizes::FolderSizeEvent,
    hex_file::OpenedFile,
    hex_view::ByteViewMode,
    icon_theme::IconTheme,
    lsp,
    model::Entry,
    open_vsx,
    vscode_theme::ImportedTheme,
};
use dotdir_extension_host::{ExtensionReply, LoadedExtension};
use std::{path::PathBuf, sync::Arc};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileTab {
    Permanent,
    Preview {
        after: Option<u64>,
    },
    ByteMatch(u64),
    EncodedPreview(u64, &'static str),
    /// An explicit F3 or F4 action from a file panel.
    FromPanel {
        source: u64,
    },
    OppositeEdit {
        source: u64,
    },
    Existing(u64),
}

pub(crate) enum PositionSource {
    Definition,
    Result(Option<&'static str>),
    RemoteResult {
        encoding: Option<&'static str>,
        readonly: bool,
    },
}

impl FileTab {
    pub(crate) fn existing(self) -> Option<u64> {
        match self {
            Self::Existing(id) | Self::EncodedPreview(id, _) => Some(id),
            _ => None,
        }
    }
}

pub(crate) struct PendingExtension {
    pub(crate) test_run: Option<u64>,
    pub(crate) origin: Option<(u64, Location)>,
    pub(crate) extension: String,
    pub(crate) command: String,
    pub(crate) title: String,
    pub(crate) target: Option<u64>,
    pub(crate) notify: bool,
    pub(crate) opening: bool,
    pub(crate) files: crate::virtual_panel::FileRefs,
    pub(crate) rx: std::sync::mpsc::Receiver<anyhow::Result<ExtensionReply>>,
}
pub(crate) enum Message {
    #[cfg(debug_assertions)]
    TimingProbe(std::time::Instant),
    ExtensionActivation(u64, crate::activation::Event),
    Market(open_vsx::Event),
    IconTheme(u64, anyhow::Result<Box<IconTheme>>),
    ColorTheme(u64, anyhow::Result<Box<ImportedTheme>>),
    Lsp(lsp::Notice),
    ProjectSettings(Vec<crate::project_settings::Change>),
    ProjectSaved(PathBuf, anyhow::Result<crate::configuration::Values>),
    IconThemeChanged(Arc<IconTheme>, Arc<IconTheme>),
    MountedRoots(Vec<crate::mounts::Drive>),
    MissingDirectory {
        id: u64,
        generation: u64,
        parent: PathBuf,
    },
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
    FilePresence {
        id: u64,
        path: Location,
        missing: bool,
    },
    Reloaded {
        id: u64,
        previous: ContentHash,
        revision: DiskRevision,
        result: anyhow::Result<Option<TextUpdate>>,
    },
    SshPrompt(dotdir_remote::askpass::Prompt),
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
    HistoryWarning(anyhow::Error),
    Saved {
        id: u64,
        ticket: crate::document::SaveTicket,
        target: Location,
        version: u64,
        result: anyhow::Result<(ContentHash, Option<RemoteDocument>)>,
    },
    HexSaved(anyhow::Result<()>),

    Inventory(u64, Arc<crate::extension_inventory::Snapshot>),
    Extension(u64, anyhow::Result<LoadedExtension>),
    GuestService {
        generation: u64,
        extension: String,
        id: u64,
        request: serde_json::Value,
    },
    VsCode(extension_adapter::Event),
    ExtensionReply {
        generation: u64,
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

impl Message {
    // Check before resolving any endpoint by package ID. A new host may
    // reuse both the extension name and the numeric request ID.
    pub(super) fn from_current_host(&self, current: u64) -> bool {
        match self {
            Self::Inventory(generation, _)
            | Self::Extension(generation, _)
            | Self::GuestService { generation, .. }
            | Self::ExtensionReply { generation, .. } => *generation == current,
            _ => true,
        }
    }
}

#[test]
fn queued_guest_work_cannot_cross_host_replacement() {
    let calls = [1, 2].map(|generation| Message::GuestService {
        generation,
        extension: "demo.tools".into(),
        id: 1,
        request: serde_json::json!({"action":"watch","enabled":true}),
    });
    let accepted: Vec<_> = calls.iter().filter(|m| m.from_current_host(2)).collect();
    assert_eq!(accepted.len(), 1);
    assert!(std::ptr::eq(accepted[0], &calls[1]));
    assert!(!calls[1].from_current_host(3));
    assert!(!Message::Extension(1, Err(anyhow::anyhow!("old"))).from_current_host(2));
    let root = tempfile::tempdir().unwrap();
    let snapshot = crate::extension_inventory::Snapshot::scan(root.path(), &Default::default());
    let discovery = Message::Inventory(1, Arc::new(snapshot));
    assert!(discovery.from_current_host(1));
    assert!(!discovery.from_current_host(2));
    assert!(Message::Watch(42).from_current_host(3));
}
