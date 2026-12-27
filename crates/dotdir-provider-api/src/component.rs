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
    Command {
        id: String,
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
