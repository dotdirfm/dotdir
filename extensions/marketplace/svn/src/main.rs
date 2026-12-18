#[macro_use(tr_static)]
extern crate dotdir_i18n;
dotdir_i18n::catalog!("ru", "zh-CN");

use anyhow::{Context, Result, bail, ensure};
use dotdir_vcs_api::{
    Capability, Change, File, PROTOCOL_ARG, Request, Response, Revision, Snapshot, native_command,
    relative_path, run,
};
use roxmltree::{Document, Node};
use std::{path::PathBuf, time::Duration};

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    ensure!(
        args.next().as_deref() == Some(PROTOCOL_ARG.as_ref()),
        "Expected {PROTOCOL_ARG}"
    );
    let root = PathBuf::from(args.next().context("Missing working copy")?);
    ensure!(
        args.next().is_none() && root.join(".svn").is_dir(),
        "Expected an SVN working copy root"
    );
    let request = serde_json::from_reader(std::io::stdin().lock())?;
    let svn = Svn {
        root,
        exe: client("svn").context("Subversion CLI not found. Install svn and add it to PATH.")?,
    };
    serde_json::to_writer(std::io::stdout().lock(), &svn.execute(request)?)?;
    Ok(())
}

fn client(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&paths)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(&file))
        .find(|path| path.is_file())
}

struct Svn {
    root: PathBuf,
    exe: PathBuf,
}

impl Svn {
    fn command(&self, args: &[&str]) -> Result<String> {
        let out = run(
            native_command(&self.exe)
                .current_dir(&self.root)
                .arg(args[0])
                .args(["--non-interactive", "--no-auth-cache"])
                .args(&args[1..]),
            None,
            Duration::from_secs(60),
        )?;
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    fn target(&self, path: &str) -> Result<String> {
        if path == "." {
            return Ok(".@".into());
        }
        let relative = relative_path(path)?;
        ensure!(
            !relative.components().any(|part| part.as_os_str() == ".svn"),
            "Invalid SVN target"
        );
        // Resolve existing parent directories, even if the target is missing or a versioned symlink.
        let root = self.root.canonicalize()?;
        let parent = self
            .root
            .join(relative)
            .parent()
            .context("Missing target parent")?
            .to_owned();
        let existing = parent
            .ancestors()
            .find(|p| p.exists())
            .context("Missing target parent")?;
        ensure!(
            existing.canonicalize()?.starts_with(&root),
            "Target is outside the working copy"
        );
        Ok(format!("{path}@"))
    }

    fn execute(&self, request: Request) -> Result<Response> {
        let text = match request {
            Request::Status => {
                let info = self.command(&["info", "--xml", "--", "."])?;
                let status = self.command(&["status", "--xml", "--ignore-externals", "--", "."])?;
                return Ok(Response::Status(snapshot(&info, &status)?));
            }
            Request::Diff { path } => {
                let target = self.target(&path)?;
                self.command(&[
                    "diff",
                    "--internal-diff",
                    "--old",
                    &format!("{target}BASE"),
                    "--new",
                    &target,
                ])?
            }
            Request::Add { path } => {
                ensure!(path != ".", "Cannot add the working copy root");
                self.command(&["add", "--", &self.target(&path)?])?
            }
            Request::DeleteMissing { path } => {
                let target = self.target(&path)?;
                ensure!(
                    path != "."
                        && self
                            .root
                            .join(relative_path(&path)?)
                            .symlink_metadata()
                            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound),
                    "The path is no longer missing"
                );
                self.command(&["delete", "--keep-local", "--", &target])?
            }
            Request::Revert { path } => {
                self.command(&["revert", "--depth", "empty", "--", &self.target(&path)?])?
            }
            Request::Commit { message } => {
                ensure!(!message.trim().is_empty(), "A commit message is required");
                self.command(&["commit", "--force-log", "-m", &message, "--", "."])?
            }
            Request::Update => self.command(&["update", "--ignore-externals", "--", "."])?,
            Request::History => {
                let xml =
                    self.command(&["log", "--xml", "--limit", "40", "-r", "HEAD:1", "--", "."])?;
                return Ok(Response::History {
                    revisions: revisions(&xml)?,
                });
            }
            Request::Revision { revision } => {
                ensure!(revision > 0, "Invalid revision");
                self.command(&[
                    "diff",
                    "--internal-diff",
                    "-c",
                    &revision.to_string(),
                    "--",
                    ".",
                ])?
            }
        };
        Ok(Response::Text { text })
    }
}

fn child_text<'a>(node: Node<'a, '_>, tag: &str) -> Option<&'a str> {
    node.children()
        .find(|child| child.has_tag_name(tag))?
        .text()
}

fn snapshot(info: &str, status: &str) -> Result<Snapshot> {
    let doc = Document::parse(info)?;
    let entry = doc
        .descendants()
        .find(|node| node.has_tag_name("entry"))
        .context("Missing SVN info")?;
    let reference = child_text(entry, "relative-url").unwrap_or("^/");
    let revision = entry.attribute("revision").unwrap_or_default();
    let mut files = Vec::new();
    let doc = Document::parse(status)?;
    for entry in doc.descendants().filter(|n| n.has_tag_name("entry")) {
        let Some(state) = entry.children().find(|n| n.has_tag_name("wc-status")) else {
            continue;
        };
        let props = state.attribute("props");
        let change =
            if state.attribute("tree-conflicted") == Some("true") || props == Some("conflicted") {
                Change::Conflict
            } else {
                match state.attribute("item") {
                    Some("conflicted" | "obstructed" | "incomplete") => Change::Conflict,
                    Some("added") => Change::Added,
                    Some("deleted") => Change::Deleted,
                    Some("missing") => Change::Missing,
                    Some("replaced" | "modified") => Change::Modified,
                    Some("unversioned") => Change::Untracked,
                    Some("normal") if props == Some("modified") => Change::Modified,
                    _ => continue,
                }
            };
        let raw = entry.attribute("path").context("Missing SVN path")?;
        let path = raw.strip_prefix("./").unwrap_or(raw);
        if path != "." && relative_path(path).is_err() {
            bail!("SVN returned a path outside the working copy");
        }
        files.push(File {
            path: path.into(),
            change,
        });
    }
    Ok(Snapshot {
        reference: format!("{reference} · r{revision}"),
        files,
        capabilities: vec![
            Capability::Diff,
            Capability::Add,
            Capability::Revert,
            Capability::DeleteMissing,
            Capability::Commit,
            Capability::Update,
            Capability::History,
        ],
    })
}

fn revisions(xml: &str) -> Result<Vec<Revision>> {
    let doc = Document::parse(xml)?;
    doc.root_element()
        .children()
        .filter(|n| n.has_tag_name("logentry"))
        .map(|entry| {
            let number = entry
                .attribute("revision")
                .context("Missing revision")?
                .parse()?;
            let summary = child_text(entry, "msg")
                .and_then(|m| m.lines().next())
                .filter(|m| !m.is_empty())
                .unwrap_or(tr_static!("main-revisions-no-commit-message"))
                .to_owned();
            Ok(Revision {
                number,
                summary,
                author: child_text(entry, "author").unwrap_or_default().into(),
            })
        })
        .collect()
}
