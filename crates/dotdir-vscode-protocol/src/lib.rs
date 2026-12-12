//! Serialized requests shared by the desktop and the adapter declaration generator.
use serde::Serialize;
use serde_json::{Map, Value};
use std::{collections::BTreeMap, path::PathBuf};

pub mod localization;

#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionLocalization {
    pub locale: String,
    #[cfg_attr(feature = "bindings", ts(type = "unknown"))]
    pub package_json: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "bindings", ts(optional))]
    pub bundle: Option<Bundle>,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[derive(Clone, Serialize)]
pub struct Bundle {
    pub path: PathBuf,
    pub messages: BTreeMap<String, String>,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct Position {
    pub line: u32,
    pub character: u32,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub file_name: PathBuf,
    pub language_id: &'static str,
    pub version: u64,
    pub text: String,
    pub anchor: Position,
    pub active: Position,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct CommandPackage {
    pub extension: String,
    pub root: PathBuf,
    pub main: PathBuf,
    pub localization: ExtensionLocalization,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[derive(Serialize)]
pub struct Invocation {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "bindings", ts(type = "unknown", optional))]
    pub args: Option<Value>,
    pub id: u64,
    pub extension: String,
    pub command: String,
    pub editor: Option<Snapshot>,
}

#[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    Window {
        #[cfg_attr(feature = "bindings", ts(type = "unknown"))]
        event: Value,
    },
    WillSave {
        id: u64,
        editor: Snapshot,
        dirty: bool,
    },
    PromptEvent {
        #[cfg_attr(feature = "bindings", ts(type = "unknown"))]
        event: Value,
    },
    CancelProgress {
        id: u64,
    },
    MessageChoice {
        id: u64,
        choice: Option<usize>,
    },
    Filesystem {
        #[cfg_attr(feature = "bindings", ts(type = "unknown"))]
        message: Value,
    },
    Initialize {
        storage: PathBuf,
        packages: Vec<CommandPackage>,
        #[serde(rename = "isTrusted")]
        trusted: bool,
        #[serde(rename = "restrictedConfigurations")]
        restricted: Vec<String>,
        #[cfg_attr(feature = "bindings", ts(type = "Record<string, unknown>"))]
        configuration: Map<String, Value>,
        #[cfg_attr(feature = "bindings", ts(type = "Record<string, unknown>"))]
        overrides: Map<String, Value>,
    },
    UserConfiguration {
        #[cfg_attr(feature = "bindings", ts(type = "Record<string, unknown>"))]
        overrides: Map<String, Value>,
    },
    ConfigurationResult {
        id: u64,
        #[cfg_attr(feature = "bindings", ts(type = "unknown"))]
        result: Value,
    },
    Workspace {
        directory: Option<PathBuf>,
        #[cfg_attr(feature = "bindings", ts(type = "Record<string, unknown>"))]
        values: Map<String, Value>,
    },
    RestorePanel(#[cfg_attr(feature = "bindings", ts(type = "Record<string, unknown>"))] Value),
    UriCallback {
        extension: String,
        uri: String,
    },
    Activate {
        extension: String,
    },
    Run(Invocation),
    Ack {
        id: u64,
        serial: u64,
        editor: Option<Snapshot>,
        error: Option<String>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn run_flattens_invocation_and_omits_absent_arguments() {
        let request = Request::Run(Invocation {
            args: None,
            id: 17,
            extension: "example.tools".into(),
            command: "example.run".into(),
            editor: None,
        });
        assert_eq!(
            serde_json::to_value(request).unwrap(),
            json!({
                "type":"run", "id":17, "extension":"example.tools", "command":"example.run", "editor":null
            })
        );
    }

    #[test]
    fn save_uses_camel_case_snapshot_and_numeric_positions() {
        let request = Request::WillSave {
            id: 1,
            dirty: true,
            editor: Snapshot {
                file_name: "sample.ts".into(),
                language_id: "typescript",
                version: 3,
                text: "abc".into(),
                anchor: Position {
                    line: 0,
                    character: 2,
                },
                active: Position {
                    line: 0,
                    character: 0,
                },
            },
        };
        assert_eq!(
            serde_json::to_value(request).unwrap(),
            json!({
                "type":"will_save", "id":1, "dirty":true,
                "editor":{"fileName":"sample.ts","languageId":"typescript","version":3,"text":"abc",
                    "anchor":{"line":0,"character":2},"active":{"line":0,"character":0}}
            })
        );
    }
}
