use serde_json::Value;
use std::sync::Arc;
#[derive(Clone, Debug, Default, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorProviders {
    pub hover: Option<bool>,
    pub definition: Option<bool>,
    #[serde(default)]
    pub inline_completion: bool,
    pub completion: Option<bool>,
    #[serde(skip)]
    pub completion_resolve: bool,
    #[serde(skip)]
    pub completion_triggers: Vec<String>,
    #[serde(default)]
    pub supported_code_action: String,
    pub semantic_tokens: Option<SemanticMode>,
    // VS Code providers send a per-response legend. Standard LSP negotiates it once.
    #[serde(skip)]
    pub semantic_legend: Option<Arc<lsp_types::SemanticTokensLegend>>,
    #[serde(default)]
    pub semantic_generation: u64,
    #[serde(default)]
    pub code_lens: bool,
    #[serde(default)]
    pub lens_generation: u64,
    pub inlay_hints: bool,
    #[serde(default)]
    pub inlay_resolve: bool,
    pub inlay_generation: u64,
    pub signature_help: bool,
    pub signature_triggers: Vec<String>,
    pub signature_retriggers: Vec<String>,
    #[serde(default)]
    pub selection_ranges: bool,
    pub document_symbols: bool,
    pub workspace_symbols: bool,
    pub references: bool,
    pub implementation: bool,
    #[serde(default)]
    pub declaration: bool,
    pub type_definition: bool,
    pub rename: bool,
    #[serde(default)]
    pub document_colors: bool,
    #[serde(default)]
    pub call_hierarchy: bool,
    #[serde(default)]
    pub type_hierarchy: bool,
    #[serde(default)]
    pub language_configuration: Option<Value>,
    #[serde(default)]
    pub on_type_triggers: Vec<String>,
    #[serde(default)]
    pub linked_editing: bool,
    #[serde(default)]
    pub editing_generation: u64,
    pub formatting: bool,
    pub range_formatting: bool,
    #[serde(default)]
    pub will_save: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SemanticMode {
    Range,
    Full,
}
