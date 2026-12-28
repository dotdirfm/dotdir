//! Standard LSP initialization and capability negotiation.
//!
//! The desktop supplies workspace identity and initialization options. This
//! module owns the client capability document, the tracked subset of server
//! capabilities, and the UTF-16 position-encoding check.

use anyhow::{Result, ensure};
use lsp_types::TextDocumentSyncKind;
use serde_json::{Value, json};

/// The document-synchronization subset of a server's capabilities.
///
/// Unsupported capabilities keep the client defaults: track changes
/// incrementally, send open/close and save notifications, and omit the saved
/// text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SyncSettings {
    pub kind: TextDocumentSyncKind,
    pub open_close: bool,
    pub save: bool,
    pub include_text: bool,
}

impl Default for SyncSettings {
    fn default() -> Self {
        Self {
            kind: TextDocumentSyncKind::INCREMENTAL,
            open_close: true,
            save: true,
            include_text: false,
        }
    }
}

impl SyncSettings {
    pub fn from_capabilities(capabilities: &Value) -> Self {
        use lsp_types::{TextDocumentSyncCapability, TextDocumentSyncSaveOptions};
        let default = Self::default();
        let Ok(capability) = serde_json::from_value::<TextDocumentSyncCapability>(
            capabilities["textDocumentSync"].clone(),
        ) else {
            // Servers that omit sync negotiate the client's previous behavior.
            return default;
        };
        match capability {
            TextDocumentSyncCapability::Kind(kind) => Self { kind, ..default },
            TextDocumentSyncCapability::Options(options) => {
                let (save, include_text) = match options.save {
                    Some(TextDocumentSyncSaveOptions::Supported(false)) => (false, false),
                    Some(TextDocumentSyncSaveOptions::SaveOptions(save)) => {
                        (true, save.include_text.unwrap_or(false))
                    }
                    Some(TextDocumentSyncSaveOptions::Supported(true)) | None => (true, false),
                };
                Self {
                    kind: options.change.unwrap_or(default.kind),
                    open_close: options.open_close.unwrap_or(default.open_close),
                    save,
                    include_text,
                }
            }
        }
    }
}

/// The server capabilities the client tracks, parsed from an initialize result.
#[derive(Debug)]
pub struct Capabilities {
    pub sync: SyncSettings,
    pub pull_diagnostics: bool,
    pub prepare_rename: bool,
    pub file_rename: bool,
}

impl Capabilities {
    pub fn parse(response: &Value) -> Result<Self> {
        let capabilities = &response["capabilities"];
        let encoding = capabilities["positionEncoding"]
            .as_str()
            .unwrap_or("utf-16");
        ensure!(
            encoding == "utf-16",
            "Unsupported language server position encoding"
        );
        Ok(Self {
            sync: SyncSettings::from_capabilities(capabilities),
            pull_diagnostics: capabilities["diagnosticProvider"].is_object(),
            prepare_rename: capabilities["renameProvider"]["prepareProvider"] == true,
            file_rename: capabilities["workspace"]["fileOperations"]["willRename"].is_object(),
        })
    }
}

/// The standard client capabilities sent with every initialize request.
pub fn client_capabilities() -> Value {
    json!({
        "general": {"positionEncodings": ["utf-16"]},
        "workspace": {
            "configuration": true,
            "workspaceFolders": true,
            "semanticTokens": {"refreshSupport": true},
            "inlayHint": {"refreshSupport": true},
            "fileOperations": {"willRename": true},
            "diagnostics": {"refreshSupport": true},
        },
        "textDocument": {
            "semanticTokens": {
                "requests": {"range": true, "full": true},
                "formats": ["relative"],
                "tokenTypes": [
                    "namespace", "type", "class", "enum", "interface", "struct",
                    "typeParameter", "parameter", "variable", "property", "enumMember",
                    "event", "function", "method", "macro", "keyword", "modifier",
                    "comment", "string", "number", "regexp", "operator", "decorator",
                    "label"
                ],
                "tokenModifiers": [
                    "declaration", "definition", "readonly", "static", "deprecated",
                    "abstract", "async", "modification", "documentation",
                    "defaultLibrary", "local"
                ],
                "multilineTokenSupport": false,
                "overlappingTokenSupport": false,
            },
            "inlayHint": {"resolveSupport":{"properties":["tooltip","textEdits","label.tooltip","label.location","label.command"]}},
            "codeAction": {
                "codeActionLiteralSupport": {
                    "codeActionKind": {
                        "valueSet": [
                            "quickfix", "source", "source.organizeImports",
                            "source.sortImports", "source.removeUnusedImports"
                        ]
                    }
                }
            },
            "rename": {"prepareSupport": true, "prepareSupportDefaultBehavior": 1},
            "signatureHelp": {
                "contextSupport": true,
                "signatureInformation": {
                    "activeParameterSupport": true,
                    "parameterInformation": {"labelOffsetSupport": true}
                }
            },
            "completion": {
                "contextSupport": true,
                "completionItem": {
                    "snippetSupport": true,
                    "documentationFormat": ["markdown", "plaintext"]
                }
            },
            "definition": {"linkSupport": true},
            "hover": {"contentFormat": ["markdown", "plaintext"]},
            "formatting": {"dynamicRegistration": true},
            "diagnostic": {"dynamicRegistration": false},
        }
    })
}

/// Build the initialize request parameters. Workspace identity and options stay
/// with the caller.
pub fn initialize_params(
    process_id: u32,
    root_uri: Option<&str>,
    workspace_folders: Value,
    initialization_options: Value,
) -> Value {
    json!({
        "clientInfo": {"name": "DotDir"},
        "processId": process_id,
        "rootUri": root_uri,
        "workspaceFolders": workspace_folders,
        "initializationOptions": initialization_options,
        "capabilities": client_capabilities(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_negotiation_selects_full_incremental_or_none() {
        let sync = SyncSettings::from_capabilities(&json!({"textDocumentSync": 1}));
        assert_eq!(sync.kind, TextDocumentSyncKind::FULL);
        let sync = SyncSettings::from_capabilities(
            &json!({"textDocumentSync": {"change": 2, "openClose": true}}),
        );
        assert_eq!(sync.kind, TextDocumentSyncKind::INCREMENTAL);
        // Servers that omit the capability keep the previous incremental behavior.
        let sync = SyncSettings::from_capabilities(&json!({}));
        assert_eq!(sync.kind, TextDocumentSyncKind::INCREMENTAL);

        let sync = SyncSettings::from_capabilities(&json!({
            "textDocumentSync": {"change": 1, "openClose": false, "save": false}
        }));
        assert_eq!(sync.kind, TextDocumentSyncKind::FULL);
        assert!(!sync.open_close);
        assert!(!sync.save);
        assert!(!sync.include_text);

        let sync = SyncSettings::from_capabilities(&json!({
            "textDocumentSync": {"change": 2, "save": {"includeText": true}}
        }));
        assert!(sync.open_close);
        assert!(sync.save);
        assert!(sync.include_text);

        let sync = SyncSettings::from_capabilities(&json!({"textDocumentSync": 0}));
        assert_eq!(sync.kind, TextDocumentSyncKind::NONE);
    }

    #[test]
    fn capabilities_parse_sync_features_and_encoding() {
        let capabilities = Capabilities::parse(&json!({
            "capabilities": {
                "positionEncoding": "utf-16",
                "textDocumentSync": {"change": 1, "save": false},
                "diagnosticProvider": {"interFileDependencies": true},
                "renameProvider": {"prepareProvider": true},
                "workspace": {"fileOperations": {"willRename": {}}}
            }
        }))
        .unwrap();
        assert_eq!(capabilities.sync.kind, TextDocumentSyncKind::FULL);
        assert!(!capabilities.sync.save);
        assert!(capabilities.pull_diagnostics);
        assert!(capabilities.prepare_rename);
        assert!(capabilities.file_rename);

        let defaults = Capabilities::parse(&json!({"capabilities": {}})).unwrap();
        assert_eq!(defaults.sync, SyncSettings::default());
        assert!(!defaults.pull_diagnostics);
        assert!(!defaults.prepare_rename);
        assert!(!defaults.file_rename);

        let error = Capabilities::parse(&json!({
            "capabilities": {"positionEncoding": "utf-8"}
        }))
        .unwrap_err();
        assert!(format!("{error:#}").contains("position encoding"));
    }

    #[test]
    fn initialize_params_include_workspace_options_and_capabilities() {
        let params = initialize_params(
            42,
            Some("file:///project"),
            json!([{"uri": "file:///project", "name": "project"}]),
            json!({"isTrusted": true}),
        );
        assert_eq!(params["clientInfo"]["name"], "DotDir");
        assert_eq!(params["processId"], 42);
        assert_eq!(params["rootUri"], "file:///project");
        assert_eq!(params["workspaceFolders"][0]["name"], "project");
        assert_eq!(params["initializationOptions"]["isTrusted"], true);
        assert_eq!(
            params["capabilities"]["general"]["positionEncodings"][0],
            "utf-16"
        );
        assert_eq!(
            params["capabilities"]["textDocument"]["completion"]["completionItem"]["snippetSupport"],
            true
        );
        assert!(
            params["capabilities"]["textDocument"]["semanticTokens"]["tokenTypes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|value| value == "function")
        );

        let detached = initialize_params(7, None, json!([]), Value::Null);
        assert!(detached["rootUri"].is_null());
        assert_eq!(detached["workspaceFolders"], json!([]));
    }
}
