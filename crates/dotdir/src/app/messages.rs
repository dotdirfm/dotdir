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
    Preview { after: Option<u64> },
    ByteMatch(u64),
    EncodedPreview(u64, &'static str),
    OppositeEdit { source: u64 },
    Existing(u64),
}

pub(crate) enum PositionSource {
    Definition,
    Result(Option<&'static str>),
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
        ticket: crate::document::SaveTicket,
        target: Location,
        version: u64,
        hash: ContentHash,
        result: anyhow::Result<Option<RemoteDocument>>,
    },
    HexSaved(anyhow::Result<()>),

    Extension(u64, anyhow::Result<LoadedExtension>),
    QuickJsService {
        extension: String,
        id: u64,
        request: serde_json::Value,
    },
    VsCode(extension_adapter::Event),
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
