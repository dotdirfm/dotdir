//! All windows share the application profile and its enabled native package.
//! Trust decisions remain per workspace at the calling sites.
#[path = "../../dotdir-vcs-api/src/repository.rs"]
mod types;
use anyhow::Result;
use std::{
    path::{Path, PathBuf},
    sync::RwLock,
};
pub use types::*;
const ID: &str = "dotdirfm.git";
use dotdir_provider_api::Worker;
use std::sync::{Arc, Mutex};
struct Package {
    root: PathBuf,
    scanner: Mutex<Option<Worker>>,
}
static PACKAGE: RwLock<Option<Arc<Package>>> = RwLock::new(None);
impl Package {
    fn start(&self) -> Result<Worker> {
        Worker::start(&crate::native_package::provider_binary(&self.root, ID)?)
    }
    fn call(&self, req: &Request) -> Result<serde_json::Value> {
        use anyhow::Context;
        // Keep frequent status scans warm. Mutations use separate processes and
        // are never retried automatically after a lost reply.
        let mut slot = if matches!(req, Request::Snapshot(_)) {
            Some(self.scanner.lock().unwrap())
        } else {
            None
        };
        let mut worker = match slot.as_mut().and_then(|s| s.take()) {
            Some(worker) => {
                let package =
                    crate::open_vsx::package_in(self.root.parent().context("Missing Git package")?)
                        .context("Git was uninstalled")?;
                anyhow::ensure!(
                    package.entry.id() == ID && package.root == self.root,
                    "Git package changed"
                );
                crate::open_vsx::verify_install(&package, &crate::policy::current())?;
                worker
            }
            None => self.start()?,
        };
        worker.send(req)?;
        let reply = worker.recv::<Response>()?;
        if let Some(mut slot) = slot {
            *slot = Some(worker)
        }
        reply.map_err(|s| anyhow::anyhow!(s))
    }
}
pub(crate) fn configure(directory: &Path, enabled: bool) {
    let root = if enabled {
        crate::open_vsx::installed(directory)
            .remove(ID)
            .map(|p| p.root)
    } else {
        None
    };
    *PACKAGE.write().unwrap() = root.map(|root| {
        Arc::new(Package {
            root,
            scanner: Mutex::new(None),
        })
    });
}
pub(crate) fn available() -> bool {
    PACKAGE.read().unwrap().is_some()
}
fn request<T: serde::de::DeserializeOwned>(req: Request) -> Result<T> {
    let package = PACKAGE.read().unwrap().clone();
    let value = match package {
        Some(package) => package.call(&req)?,
        #[cfg(test)]
        None => dotdir_git::dispatch(serde_json::from_value(serde_json::to_value(req)?)?)?,
        #[cfg(not(test))]
        None => anyhow::bail!("Install and enable Git in F11 → .dir"),
    };
    Ok(serde_json::from_value(value)?)
}
impl Snapshot {
    pub fn read(p: &Path) -> Result<Self> {
        request(Request::Snapshot(p.into()))
    }
}
impl RepositoryMenu {
    pub fn read(p: &Path) -> Result<Self> {
        request(Request::Menu(p.into()))
    }
}
impl Operation {
    pub fn run(&self, p: &Path, b: Option<&str>) -> Result<String> {
        request(Request::Run(p.into(), self.clone(), b.map(str::to_owned)))
    }
}
pub fn auto_fetch(p: &Path, all: bool) -> Result<()> {
    request(Request::Fetch(p.into(), all))
}
pub fn recent_commits(p: &Path, tip: &str, n: usize) -> Result<Vec<RecentCommit>> {
    request(Request::History(p.into(), tip.into(), n))
}
pub fn committed_text(
    p: &Path,
    path: &Path,
    head: Option<&str>,
    new: bool,
    n: usize,
) -> Option<String> {
    request(Request::Text(
        p.into(),
        path.into(),
        head.map(str::to_owned),
        new,
        n,
    ))
    .ok()
    .flatten()
}
pub fn compare(p: &Path, q: &Comparison) -> Result<Report> {
    request(Request::Compare(p.into(), q.clone()))
}
pub fn stage_all(p: &Path, files: &[FileChange]) -> Result<()> {
    request(Request::Stage(p.into(), files.to_vec()))
}
pub fn perform(p: &Path, f: &FileChange, a: Action) -> Result<Vec<Hunk>> {
    request(Request::Perform(p.into(), f.clone(), a))
}
pub fn commit(p: &Path, text: &str) -> Result<()> {
    request(Request::Commit(p.into(), text.into()))
}
pub fn extension_request(
    p: Option<&Path>,
    trusted: bool,
    params: &serde_json::Value,
) -> Result<serde_json::Value> {
    if !available() && params["action"].is_null() {
        return Ok(serde_json::json!([]));
    }
    request(Request::Extension(
        p.map(Path::to_owned),
        trusted,
        params.clone(),
    ))
}

/// Read-only discovery is available in Restricted Mode. Keep this path free of
/// subprocesses, external filters and hooks, even when the repository defines them.
pub fn discover(folder: &Path) -> Option<std::path::PathBuf> {
    folder
        .ancestors()
        .find(|p| p.join(".git").exists())
        .map(Path::to_owned)
}
