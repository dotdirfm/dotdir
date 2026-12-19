//! Desktop-side extension adapter supervisor and package interpretation.
//!
//! `host` owns process, stdio and protocol orchestration. `manifest` isolates
//! extension discovery, manifest/contribution parsing and settings for a later
//! move into the adapter extension. `adapter` verifies the installed adapter
//! package; `protocol` defines the desktop/adapter messages.

use crate::{
    extension_actions::{ActionManifest, ExtensionCommand, ManifestCommand},
    extension_logs::ExtensionLogs,
    filesystems::extension_fs::Endpoint,
    notifications::{MessageRequest, MessageRequests, Toast},
    vscode_nls::{ExtensionLocalization, Locale},
};
use anyhow::{Context as _, Result, bail, ensure};
use dotdir_vscode_protocol::{CommandPackage, Request};
pub(crate) use dotdir_vscode_protocol::{Invocation, Snapshot};
use gpui_kit::{
    Context, EntityInputHandler, Window,
    component::input::{EditorState, Rope},
};
use lsp_types::Position;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, BufWriter, Read, Write},
    ops::Range,
    path::{Component, Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

pub(crate) mod adapter;
mod diagnostics;
mod host;
mod manifest;
mod protocol;
mod settings;
#[cfg(test)]
mod tests;

pub(crate) use host::*;
pub(crate) use manifest::*;
pub(crate) use protocol::*;
pub(crate) use settings::*;
