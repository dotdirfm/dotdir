//! Host service wire types. Transport sessions own handles and pending replies.
//! A compatible frame still needs host authorization and document revision checks.
use lsp_types::Position;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;

pub mod debug;
pub mod notebook;
pub mod testing;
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

/// Decode one versioned host-service frame, such as a QuickJS guest request.
/// The frame shape matches the JSON carried by `window.event`.
pub fn decode_value(value: Value) -> Result<Request, serde_json::Error> {
    use serde::de::Error as _;
    #[derive(Deserialize)]
    struct Frame {
        protocol: u32,
        event: Value,
    }
    let frame = Frame::deserialize(value)?;
    if frame.protocol != VERSION {
        return Err(serde_json::Error::custom(format!(
            "Unsupported host service protocol {} (expected {})",
            frame.protocol, VERSION
        )));
    }
    serde_json::from_value(frame.event)
}

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Request {
    Notebook {
        notebook: Value,
    },
    DebugSession {
        session: Value,
    },
    PickTask {
        tasks: Value,
    },
    PublishTests {
        controller: Value,
    },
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
    /// Editor selections in priority order. Start is the anchor, end the caret.
    Selections {
        uri: String,
        version: u64,
        ranges: Vec<lsp_types::Range>,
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
    /// Read the active editor (`uri: None`) or one open document without
    /// showing it. Returns the current snapshot or an error if it is not open.
    Snapshot {
        uri: Option<String>,
    },
    /// Move the selection of an open document. Does not focus or show it.
    SetSelection {
        uri: String,
        range: lsp_types::Range,
    },
    /// Subscribe or unsubscribe an extension-scoped id to changes of one open
    /// document. `uri: None` resolves to the active document at subscription.
    Watch {
        id: u64,
        uri: Option<String>,
        enabled: bool,
    },
    /// Read the current `when`-clause context keys.
    ContextKeys,
    /// Evaluate a `when` clause against the current context keys.
    EvaluateWhen {
        when: String,
    },
    /// Read a UTF-8 text file through the host's workspace filesystem.
    ReadText {
        uri: String,
        limit: Option<u64>,
    },
    /// Read binary file contents. The response is base64 encoded.
    ReadFile {
        uri: String,
        limit: Option<u64>,
    },
    /// Write binary file contents supplied as base64.
    WriteFile {
        uri: String,
        data: String,
    },
    /// Write a UTF-8 text file. Host policy decides whether the path is writable.
    WriteText {
        uri: String,
        text: String,
    },
    /// Read file metadata through the host's workspace filesystem.
    Stat {
        uri: String,
    },
    /// List one workspace filesystem directory.
    ReadDirectory {
        uri: String,
    },
    /// Create a directory and any missing parents.
    CreateDirectory {
        uri: String,
    },
    /// Delete a file or directory. Directories require `recursive` unless empty.
    Delete {
        uri: String,
        #[serde(default)]
        recursive: bool,
    },
    /// Move a file or directory.
    Rename {
        source: String,
        target: String,
        #[serde(default)]
        overwrite: bool,
    },
    /// Copy a file or directory.
    Copy {
        source: String,
        target: String,
        #[serde(default)]
        overwrite: bool,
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

#[test]
fn document_actions_decode_through_the_shared_versioned_frame() {
    let decoded = decode_value(frame(json!({"action":"snapshot","uri":null}))).unwrap();
    assert!(matches!(decoded, Request::Snapshot { uri: None }));
    let decoded = decode_value(frame(json!({
        "action":"setSelection",
        "uri":"file:///test",
        "range":{"start":{"line":1,"character":0},"end":{"line":1,"character":4}}
    })))
    .unwrap();
    assert!(matches!(decoded, Request::SetSelection { .. }));
    let decoded = decode_value(frame(json!({
        "action":"watch",
        "id":7,
        "uri":null,
        "enabled":true
    })))
    .unwrap();
    assert!(matches!(
        decoded,
        Request::Watch {
            id: 7,
            uri: None,
            enabled: true
        }
    ));
    let decoded = decode_value(frame(json!({"action":"contextKeys"}))).unwrap();
    assert!(matches!(decoded, Request::ContextKeys));
    let decoded = decode_value(frame(json!({
        "action":"evaluateWhen",
        "when":"editorLangId == rust"
    })))
    .unwrap();
    assert!(matches!(decoded, Request::EvaluateWhen { .. }));
    let decoded = decode_value(frame(json!({
        "action":"readText",
        "uri":"file:///workspace/a.txt",
        "limit":1024
    })))
    .unwrap();
    assert!(matches!(
        decoded,
        Request::ReadText {
            limit: Some(1024),
            ..
        }
    ));
    let decoded = decode_value(frame(json!({
        "action":"writeText",
        "uri":"file:///workspace/a.txt",
        "text":"next"
    })))
    .unwrap();
    assert!(matches!(decoded, Request::WriteText { .. }));
    let decoded = decode_value(frame(json!({
        "action":"readFile",
        "uri":"file:///workspace/a.bin",
        "limit":4
    })))
    .unwrap();
    assert!(matches!(decoded, Request::ReadFile { limit: Some(4), .. }));
    let decoded = decode_value(frame(json!({
        "action":"writeFile",
        "uri":"file:///workspace/a.bin",
        "data":"AQID"
    })))
    .unwrap();
    assert!(matches!(decoded, Request::WriteFile { .. }));
    assert!(matches!(
        decode_value(frame(json!({"action":"stat","uri":"file:///a"}))).unwrap(),
        Request::Stat { .. }
    ));
    assert!(matches!(
        decode_value(frame(json!({"action":"readDirectory","uri":"file:///"}))).unwrap(),
        Request::ReadDirectory { .. }
    ));
    assert!(matches!(
        decode_value(frame(json!({"action":"createDirectory","uri":"file:///a"}))).unwrap(),
        Request::CreateDirectory { .. }
    ));
    assert!(matches!(
        decode_value(frame(
            json!({"action":"delete","uri":"file:///a","recursive":true})
        ))
        .unwrap(),
        Request::Delete {
            recursive: true,
            ..
        }
    ));
    assert!(matches!(
        decode_value(frame(json!({
            "action":"rename","source":"file:///a","target":"file:///b","overwrite":false
        })))
        .unwrap(),
        Request::Rename {
            overwrite: false,
            ..
        }
    ));
    assert!(matches!(
        decode_value(frame(json!({
            "action":"copy","source":"file:///a","target":"file:///b","overwrite":true
        })))
        .unwrap(),
        Request::Copy {
            overwrite: true,
            ..
        }
    ));
    assert!(decode_value(json!({"protocol":VERSION+1,"event":{"action":"snapshot"}})).is_err());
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

pub mod context;
pub mod document;
pub mod filesystem;
pub mod guest;
pub mod language;
pub mod ui;
