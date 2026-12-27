//! Single-use component worker protocol. The desktop selects the operation,
//! verifies both artifacts and grants only the data in this request.
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const MAX_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum World {
    #[serde(rename = "dotdir@1.0.0")]
    DotDir,
    #[serde(rename = "zed@0.7.0")]
    Zed,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub world: World,
    pub module: String,
    pub operation: Operation,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", deny_unknown_fields)]
pub enum Operation {
    Labels {
        id: String,
        target: LabelTarget,
        items: Vec<LabelInput>,
    },
    Command {
        id: String,
        settings: Value,
    },
    Additional {
        id: String,
        target: String,
        initialization: bool,
        settings: Value,
    },
    Configuration {
        id: String,
        settings: Value,
    },
    LanguageServer {
        id: String,
        binary: String,
        settings: Value,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", deny_unknown_fields)]
pub enum Reply {
    Labels {
        items: Vec<Option<CodeLabel>>,
    },
    Configuration {
        settings: Option<Value>,
    },
    Message {
        text: String,
    },
    Server {
        command: String,
        args: Vec<String>,
        options: Option<Value>,
    },
}

/// No guest-selected workspace, publisher, environment or process.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", deny_unknown_fields)]
pub enum HostRequest {
    ReadText { path: String },
    Artifact { url: String, path: String },
}

/// Only presentation fields cross the component boundary. No document text,
/// commands, edit ranges or server-private resolve data are sent.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabelInput {
    pub label: String,
    pub kind: Option<i32>,
    pub detail: Option<String>,
    pub label_details: Option<LabelDetails>,
    pub insert_text_format: Option<i32>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LabelDetails {
    pub detail: Option<String>,
    pub description: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LabelTarget {
    Completions,
    Symbols,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CodeLabel {
    pub code: String,
    pub spans: Vec<LabelSpan>,
    pub filter: std::ops::Range<usize>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum LabelSpan {
    Code(std::ops::Range<usize>),
    Literal {
        text: String,
        highlight: Option<String>,
    },
}
pub const LABEL_BATCH: usize = 128;
impl CodeLabel {
    pub fn display(&self) -> Option<String> {
        if self.code.len() > 4096 || self.spans.len() > 64 {
            return None;
        }
        let mut text = String::new();
        for span in &self.spans {
            text.push_str(match span {
                LabelSpan::Code(range) => self.code.get(range.clone())?,
                LabelSpan::Literal { text, highlight } => {
                    if highlight.as_ref().is_some_and(|s| s.len() > 128) {
                        return None;
                    }
                    text
                }
            });
            if text.len() > 1024 {
                return None;
            }
        }
        if text.is_empty() || text.chars().any(char::is_control) {
            return None;
        }
        text.get(self.filter.clone())?;
        Some(text)
    }
}
