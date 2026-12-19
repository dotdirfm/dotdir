use super::*;

pub(crate) const API_VERSION: &str =
    include_str!("../../../../extensions/marketplace/vscode-adapter/vscode-version.txt")
        .trim_ascii();
pub(crate) const TIMEOUT: Duration = Duration::from_secs(15);
pub(crate) const MAX_REPLY_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum LanguageCommandResult {
    GoToLocation { location: lsp_types::Location },
    Status { message: String },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct QuickPick {
    pub title: Option<String>,
    pub place_holder: Option<String>,
    pub items: Vec<QuickPickItem>,
    #[serde(default)]
    pub match_on_description: bool,
    #[serde(default)]
    pub match_on_detail: bool,
}

#[derive(Deserialize)]
pub(crate) struct QuickPickItem {
    pub label: String,
    pub description: Option<String>,
    pub detail: Option<String>,
    #[serde(default)]
    pub separator: bool,
}

impl QuickPick {
    pub fn matches(&self, query: &str) -> Vec<usize> {
        let query = query.to_lowercase();
        self.items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                if item.separator {
                    return None;
                }
                let label = item.label.to_lowercase();
                let description = item
                    .description
                    .as_deref()
                    .filter(|_| self.match_on_description)
                    .map(str::to_lowercase);
                let detail = item
                    .detail
                    .as_deref()
                    .filter(|_| self.match_on_detail)
                    .map(str::to_lowercase);
                query
                    .split_whitespace()
                    .all(|word| {
                        label.contains(word)
                            || description.as_ref().is_some_and(|text| text.contains(word))
                            || detail.as_ref().is_some_and(|text| text.contains(word))
                    })
                    .then_some(index)
            })
            .collect()
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum WorkspaceChange {
    Resource(ResourceEdit),
    Text(WorkspaceTextEdit),
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(crate) enum ResourceEdit {
    Create {
        uri: lsp_types::Uri,
        options: ResourceOptions,
        contents: Option<String>,
    },
    Rename {
        uri: lsp_types::Uri,
        #[serde(rename = "newUri")]
        new_uri: lsp_types::Uri,
        options: ResourceOptions,
    },
    Delete {
        uri: lsp_types::Uri,
        options: ResourceOptions,
    },
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct ResourceOptions {
    pub overwrite: bool,
    pub ignore_if_exists: bool,
    pub ignore_if_not_exists: bool,
    pub recursive: bool,
}

pub(crate) use dotdir_extension_api::services::{Edit, WorkspaceTextEdit};
#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Reply {
    ActivationMetric {
        extension: String,
        reason: super::diagnostics::Reason,
        elapsed: u64,
        failed: bool,
    },
    Window {
        #[serde(deserialize_with = "dotdir_extension_api::services::decode")]
        event: crate::extension_window::Event,
    },
    UpdateUserConfiguration {
        id: u64,
        update: crate::project_settings::Update,
    },
    SaveListeners {
        active: bool,
    },
    SaveEdits {
        id: u64,
        batches: SaveEdits,
    },
    UpdateConfiguration {
        id: u64,
        directory: PathBuf,
        update: crate::project_settings::Update,
    },
    Prompt {
        request: crate::prompts::Request,
    },
    Progress {
        request: crate::extension_progress::Request,
    },
    ShowMessage {
        request: MessageRequest,
    },
    Filesystem {
        #[serde(deserialize_with = "dotdir_extension_api::services::decode")]
        message: Value,
    },
    Context {
        key: String,
        value: Option<Value>,
    },
    Log {
        extension: String,
        message: String,
    },
    Edit {
        id: u64,
        serial: u64,
        version: u64,
        edits: Vec<Edit>,
    },
    WorkspaceEdit {
        id: u64,
        serial: u64,
        version: u64,
        files: Vec<WorkspaceChange>,
    },
    Done {
        id: u64,
        error: Option<CommandError>,
    },
}

#[derive(Deserialize)]
pub(crate) struct CommandError {
    message: String,
    stack: Option<String>,
}

impl From<CommandError> for anyhow::Error {
    fn from(error: CommandError) -> Self {
        host_error(&error.message, error.stack.as_deref())
    }
}

pub(crate) fn host_error(message: &str, stack: Option<&str>) -> anyhow::Error {
    match stack.filter(|stack| !stack.is_empty()) {
        Some(stack) => anyhow::anyhow!("{stack}").context(message.to_owned()),
        None => anyhow::anyhow!("{message}"),
    }
}

pub(crate) struct Event {
    pub process: u64,
    pub reply: Result<Reply>,
}

pub(crate) struct Pending {
    pub id: u64,
    pub document: Option<u64>,
    pub version: u64,
    pub text: Rope,
    pub extension: String,
    pub command: String,
    pub started: Instant,
    pub(crate) deadline: Instant,
}

pub(crate) type SaveEdits = Vec<Vec<lsp_types::TextEdit>>;
