//! Protocol for signed Marketplace Source Control providers.
//!
//! The desktop passes the working-copy root after `PROTOCOL_ARG`. The process
//! reads one JSON request from stdin and writes one JSON response to stdout.
//! Status advertises supported actions and reports paths relative to that root.
//! Use a nonzero exit status and stderr for errors.

use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Seek},
    path::{Component, Path},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub const PROTOCOL_ARG: &str = "--dotdir-source-control-v1";

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Capability {
    Diff,
    Add,
    Revert,
    DeleteMissing,
    Commit,
    Update,
    History,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum Request {
    Status,
    Diff { path: String },
    Add { path: String },
    Revert { path: String },
    DeleteMissing { path: String },
    Commit { message: String },
    Update,
    History,
    Revision { revision: u64 },
}

impl Request {
    pub fn capability(&self) -> Option<Capability> {
        Some(match self {
            Self::Status => return None,
            Self::Diff { .. } => Capability::Diff,
            Self::Add { .. } => Capability::Add,
            Self::Revert { .. } => Capability::Revert,
            Self::DeleteMissing { .. } => Capability::DeleteMissing,
            Self::Commit { .. } => Capability::Commit,
            Self::Update => Capability::Update,
            Self::History | Self::Revision { .. } => Capability::History,
        })
    }

    pub fn mutates(&self) -> bool {
        matches!(
            self,
            Self::Add { .. }
                | Self::Revert { .. }
                | Self::DeleteMissing { .. }
                | Self::Commit { .. }
                | Self::Update
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Change {
    Conflict,
    Added,
    Modified,
    Deleted,
    Missing,
    Untracked,
}

impl Change {
    pub fn badge(self) -> &'static str {
        match self {
            Self::Conflict => "!",
            Self::Added => "A",
            Self::Modified => "M",
            Self::Deleted => "D",
            Self::Missing => "!",
            Self::Untracked => "?",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct File {
    pub path: String,
    pub change: Change,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Snapshot {
    pub reference: String,
    pub files: Vec<File>,
    pub capabilities: Vec<Capability>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Revision {
    pub number: u64,
    pub summary: String,
    pub author: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Response {
    Status(Snapshot),
    History { revisions: Vec<Revision> },
    Text { text: String },
}

pub fn relative_path(path: &str) -> Result<&Path> {
    let path = Path::new(path);
    ensure!(
        matches!(path.components().next(), Some(Component::Normal(_)))
            && path
                .components()
                .all(|part| matches!(part, Component::Normal(_))),
        "Expected a repository-relative path"
    );
    Ok(path)
}

pub fn native_command(exe: &Path) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new(exe);
        command.creation_flags(0x08000000);
        command
    }
    #[cfg(not(windows))]
    Command::new(exe)
}

/// Bound subprocess output and keep stdin noninteractive. A file avoids pipe deadlocks.
pub fn run(command: &mut Command, input: Option<&[u8]>, timeout: Duration) -> Result<Vec<u8>> {
    use std::io::Write;
    const MAX_OUTPUT: u64 = 8 * 1024 * 1024;
    const MAX_ERROR: u64 = 128 * 1024;
    let mut output = tempfile::tempfile()?;
    let mut error = tempfile::tempfile()?;
    let stdin = match input {
        Some(bytes) => {
            let mut file = tempfile::tempfile()?;
            file.write_all(bytes)?;
            file.rewind()?;
            Stdio::from(file)
        }
        None => Stdio::null(),
    };
    let mut child = command
        .stdin(stdin)
        .stdout(output.try_clone()?)
        .stderr(error.try_clone()?)
        .spawn()?;
    let start = Instant::now();
    loop {
        if start.elapsed() >= timeout
            || output.metadata()?.len() > MAX_OUTPUT
            || error.metadata()?.len() > MAX_ERROR
        {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Source Control command exceeded its time or output limit");
        }
        if let Some(status) = child.try_wait()? {
            if !status.success() {
                error.rewind()?;
                let mut bytes = Vec::new();
                error.take(MAX_ERROR).read_to_end(&mut bytes)?;
                bail!(
                    "Source Control command failed ({status}): {}",
                    String::from_utf8_lossy(&bytes).trim()
                );
            }
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    output.rewind()?;
    let mut bytes = Vec::new();
    output.take(MAX_OUTPUT + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= MAX_OUTPUT,
        "Source Control output limit exceeded"
    );
    Ok(bytes)
}

pub mod contribution;
pub mod repository;
