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
    Debug {
        adapter: String,
        binary: String,
        config: Value,
    },
    Labels {
        id: String,
        target: LabelTarget,
        items: Vec<LabelInput>,
    },
    Arguments {
        id: String,
        spec: ArgumentSpec,
        args: Vec<String>,
        complete: bool,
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
    Debug {
        command: String,
        args: Vec<String>,
        request: String,
        configuration: Value,
    },
    Labels {
        items: Vec<Option<CodeLabel>>,
    },
    Configuration {
        settings: Option<Value>,
    },
    Suggestions {
        items: Vec<Suggestion>,
    },
    Output {
        text: String,
        sections: Vec<OutputSection>,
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
    ReadText {
        path: String,
    },
    Artifact {
        url: String,
        path: String,
    },
    Release {
        repository: String,
        tag: Option<String>,
    },
    Npm {
        package: String,
        version: Option<String>,
    },
    NodePath,
    NodeVersion {
        executable: String,
    },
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ArgumentSpec {
    pub description: String,
    #[serde(default)]
    pub tooltip: String,
    #[serde(default)]
    pub required: bool,
}
impl ArgumentSpec {
    pub fn valid(&self) -> bool {
        !self.description.trim().is_empty()
            && self.description.len() <= 1024
            && self.tooltip.len() <= 1024
    }
    pub fn accepts(&self, args: &[String], complete: bool) -> bool {
        self.valid()
            && args.len() <= 64
            && args.iter().map(String::len).sum::<usize>() <= 8192
            && (complete || !self.required || args.iter().any(|arg| !arg.is_empty()))
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Suggestion {
    pub label: String,
    pub text: String,
    pub run: bool,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct OutputSection {
    pub label: String,
    pub range: std::ops::Range<usize>,
}
impl Reply {
    pub fn valid_arguments(&self, complete: bool) -> bool {
        match self {
            Self::Suggestions { items } => {
                complete
                    && items.len() <= 128
                    && items.iter().all(|i| {
                        !i.label.trim().is_empty()
                            && i.label.len() <= 512
                            && i.text.len() <= 4096
                            && !i.text.chars().chain(i.label.chars()).any(char::is_control)
                    })
            }
            Self::Output { text, sections } => {
                !complete
                    && text.len() <= 1024 * 1024
                    && sections.len() <= 128
                    && sections
                        .iter()
                        .all(|s| s.label.len() <= 512 && text.get(s.range.clone()).is_some())
            }
            _ => false,
        }
    }
}
