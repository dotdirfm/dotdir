//! Host service wire types. Transport sessions own handles and pending replies.
//! A compatible frame still needs host authorization and document revision checks.
use lsp_types::Position;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;

pub const VERSION: u32 = 1;

pub fn frame(event: Value) -> Value {
    let mut frame = json!({"protocol":VERSION});
    frame["event"] = event;
    frame
}

pub fn decode<'de, T: serde::de::DeserializeOwned, D: Deserializer<'de>>(
    d: D,
) -> Result<T, D::Error> {
    #[derive(Deserialize)]
    struct Frame {
        protocol: u32,
        event: Value,
    }
    let frame = Frame::deserialize(d)?;
    if frame.protocol != VERSION {
        return Err(serde::de::Error::custom(format!(
            "Unsupported host service protocol {} (expected {})",
            frame.protocol, VERSION
        )));
    }
    serde_json::from_value(frame.event).map_err(serde::de::Error::custom)
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Folder {
    pub path: PathBuf,
    pub name: String,
}
pub type Variables = std::collections::BTreeMap<String, String>;
#[derive(Serialize, Deserialize)]
pub struct SnippetEntry {
    pub range: lsp_types::Range,
    pub vars: Variables,
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Request {
    ExpandSnippet {
        source: String,
        vars: Variables,
    },
    Snippet {
        uri: String,
        revision: String,
        entries: Vec<SnippetEntry>,
        source: String,
        before: bool,
        after: bool,
    },
    WorkspaceText {
        files: Vec<WorkspaceTextEdit>,
    },
    Folders {
        root: PathBuf,
        folders: Vec<Folder>,
        previous: Option<Vec<Folder>>,
    },
    Options {
        uri: String,
        values: Value,
    },
    Reveal {
        uri: String,
        range: lsp_types::Range,
        alignment: u8,
    },
    Languages,
    SetLanguage {
        uri: String,
        language: String,
    },
    ReadClipboard,
    WriteClipboard {
        value: String,
    },
    Compare {
        original: String,
        modified: String,
        title: String,
    },
    CallbackRoute {
        extension: String,
    },
    OpenExternal {
        value: String,
    },
    PickPaths {
        save: bool,
        directory: Option<PathBuf>,
        filters: std::collections::BTreeMap<String, Vec<String>>,
        title: Option<String>,
        files: bool,
        folders: bool,
        multiple: bool,
    },

    Transcode {
        encode: bool,
        content: String,
        encoding: Option<String>,
        uri: Option<String>,
    },
    Open {
        encoding: Option<String>,
        uri: String,
        content: Option<String>,
        language: Option<String>,
    },
    Show {
        uri: String,
        column: i32,
        preview: bool,
        preserve_focus: bool,
        selection: Option<lsp_types::Range>,
    },
    Edit {
        uri: String,
        revision: String,
        edits: Vec<Edit>,
    },
    Save {
        uri: String,
        save_as: bool,
    },
    Release {
        lease: u64,
    },
    Dirty {
        include_untitled: bool,
    },
}

#[derive(Serialize, Deserialize)]
pub struct WorkspaceTextEdit {
    pub uri: lsp_types::Uri,
    pub digest: [u8; 32],
    pub edits: Vec<lsp_types::TextEdit>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Edit {
    pub start: Position,
    pub end: Position,
    pub text: String,
}

impl From<lsp_types::TextEdit> for Edit {
    fn from(edit: lsp_types::TextEdit) -> Self {
        Self {
            start: edit.range.start,
            end: edit.range.end,
            text: edit.new_text,
        }
    }
}

#[test]
fn version_is_required_before_dispatch_and_edits_preserve_revision() {
    let edit = json!({"action":"edit","uri":"file:///test","revision":"r1","edits":[{"start":{"line":0,"character":0},"end":{"line":0,"character":1},"text":"b"}]});
    assert!(decode::<Request, _>(edit.clone()).is_err());
    assert!(decode::<Request, _>(json!({"protocol":VERSION+1,"event":edit})).is_err());
    let request: Request = decode(frame(edit.clone())).unwrap();
    assert_eq!(serde_json::to_value(request).unwrap(), edit);
}

/// Requests sent to a registered filesystem provider. IDs are scoped to a
/// transport, increase monotonically, and are never reused on that transport.
#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum FileRequest {
    Call {
        id: u64,
        params: Value,
    },
    Cancel {
        id: u64,
    },
    Watch {
        id: u64,
        scheme: String,
        uri: String,
    },
    Unwatch {
        id: u64,
        scheme: String,
    },
}

impl FileRequest {
    pub fn into_message(self) -> Value {
        // Move potentially large base64 file bodies into the transport.
        if let Self::Call { id, params } = self {
            let mut message = json!({"op":"call","id":id});
            message["params"] = params;
            message
        } else {
            serde_json::to_value(self)
                .expect("filesystem control contains only strings and integers")
        }
    }
}

pub mod language;
pub mod ui;
