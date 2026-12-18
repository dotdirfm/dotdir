//! All windows share the application profile and its enabled native package.
//! Trust decisions remain per workspace at the calling sites.
use anyhow::Result;
use dotdir_provider_api::Worker;
use dotdir_vcs_api::contribution::{Declaration, Feature};
pub use dotdir_vcs_api::repository::*;
use std::sync::{Arc, Mutex};
use std::{
    path::{Path, PathBuf},
    sync::RwLock,
};
struct Package {
    id: String,
    digest: Option<String>,
    apis: serde_json::Value,
    declaration: Declaration,
    root: PathBuf,
    scanner: Mutex<Option<Worker>>,
    cancel: dotdir_provider_api::Cancellation,
}
static PACKAGES: RwLock<Vec<Arc<Package>>> = RwLock::new(Vec::new());
impl Package {
    fn start(&self) -> Result<Worker> {
        crate::extension_storage::worker(&self.root, &self.id, "sourceControl")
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
                        .context("Source control provider was uninstalled")?;
                anyhow::ensure!(
                    package.entry.id() == self.id && package.root == self.root,
                    "Source control package changed"
                );
                crate::open_vsx::verify_install(&package, &crate::policy::current())?;
                worker
            }
            None => self.start()?,
        };
        use std::time::Duration;
        let (seconds, context) = match req {
            Request::Snapshot(_) => (15, tr_static!("git-client-call-repository-scan-failed")),
            Request::Menu(_) | Request::History(..) | Request::Compare(..) | Request::Text(..) => {
                (60, tr_static!("git-client-call-repository-read-failed"))
            }
            _ => (
                300,
                tr_static!(
                    "git-client-call-repository-operation-interrupted-outcome-unknown-refresh"
                ),
            ),
        };
        let reply = worker
            .request::<Response>(req, Duration::from_secs(seconds), &self.cancel)
            .with_context(|| {
                crate::tr!(
                    "git-client-call-s-limit",
                    context = context.to_string(),
                    seconds = seconds
                )
            })?;
        if let Some(mut slot) = slot {
            *slot = Some(worker)
        }
        reply.map_err(|s| anyhow::anyhow!(s))
    }
}
pub(crate) fn configure(services: &crate::native_package::Services) {
    let packages = services
        .matching(crate::native_package::Capability::SourceControl)
        .filter_map(|(service, m)| {
            let crate::native_package::Service { id, root } = service.clone();
            let declaration =
                crate::native_package::repository_declaration(&m["contributes"]).ok()??;
            Some(Arc::new(Package {
                id,
                digest: m["dotdirManifestSha256"].as_str().map(str::to_owned),
                root,
                apis: m["contributes"]["adapterApis"].clone(),
                declaration,
                scanner: Mutex::new(None),
                cancel: Default::default(),
            }))
        })
        .collect();
    reconcile(&mut PACKAGES.write().unwrap(), packages);
}

fn reconcile(current: &mut Vec<Arc<Package>>, mut packages: Vec<Arc<Package>>) {
    for next in &mut packages {
        if next.digest.is_some()
            && let Some(i) = current.iter().position(|old| {
                old.id == next.id && old.root == next.root && old.digest == next.digest
            })
        {
            *next = current.swap_remove(i);
        }
    }
    for package in std::mem::replace(current, packages) {
        package.cancel.cancel();
    }
}
pub(crate) fn available() -> bool {
    PACKAGES
        .read()
        .unwrap()
        .iter()
        .any(|p| p.declaration.repository.is_some())
}
fn nearest(packages: &[Arc<Package>], folder: &Path) -> Option<(PathBuf, Arc<Package>)> {
    packages
        .iter()
        .filter_map(|p| Some((p.declaration.root(folder)?.to_owned(), p.clone())))
        .max_by_key(|(root, _)| root.components().count())
}
fn selected(folder: &Path) -> Option<(PathBuf, Arc<Package>)> {
    let packages = PACKAGES.read().unwrap().clone();
    nearest(&packages, folder)
}
pub(crate) fn working_copy(folder: &Path) -> Option<(PathBuf, String, String, PathBuf)> {
    let (root, p) = selected(folder)?;
    p.declaration.repository.is_none().then(|| {
        (
            root,
            p.id.clone(),
            p.declaration.label.clone(),
            p.root.clone(),
        )
    })
}
pub fn discover(folder: &Path) -> Option<PathBuf> {
    #[cfg(test)]
    if PACKAGES.read().unwrap().is_empty() {
        return dotdir_git::discover(folder);
    }
    let (root, p) = selected(folder)?;
    p.declaration.repository.is_some().then_some(root)
}
pub fn features(folder: &Path) -> Vec<Feature> {
    selected(folder)
        .and_then(|(_, p)| p.declaration.repository.clone())
        .unwrap_or_default()
}
fn route(req: &Request) -> Result<Option<Arc<Package>>> {
    use Feature::*;
    let (folder, feature) = match req {
        Request::Snapshot(p) | Request::Menu(p) => (p, None),
        Request::Run(p, op, _) => (
            p,
            Some(match op {
                Operation::Create(_) | Operation::Switch(_) | Operation::Track(_) => Branches,
                Operation::Fetch(_) | Operation::Pull(_) | Operation::Push(_) => Remotes,
                Operation::SaveStash { .. } | Operation::Stash(..) => Stash,
            }),
        ),
        Request::Fetch(p, _) => (p, Some(Remotes)),
        Request::History(p, ..) => (p, Some(History)),
        Request::Text(p, ..) | Request::Compare(p, ..) => (p, Some(Diff)),
        Request::Stage(p, ..) | Request::Perform(p, ..) => (p, Some(Staging)),
        Request::Commit(p, ..) => (p, Some(Commit)),
    };
    let Some((root, p)) = selected(folder) else {
        return Ok(None);
    };
    if matches!(
        req,
        Request::Run(..)
            | Request::Fetch(..)
            | Request::Stage(..)
            | Request::Perform(..)
            | Request::Commit(..)
    ) {
        anyhow::ensure!(
            root == *folder,
            "Repository root changed. Refresh before retrying"
        );
    }
    anyhow::ensure!(
        p.declaration.repository.is_some() && feature.is_none_or(|f| p.declaration.supports(f)),
        "Operation unavailable for {}",
        p.declaration.label
    );
    Ok(Some(p))
}
fn request<T: serde::de::DeserializeOwned>(req: Request) -> Result<T> {
    let package = route(&req)?;
    let value = match package {
        Some(package) => package.call(&req)?,
        #[cfg(test)]
        None => dotdir_git::dispatch(serde_json::from_value(serde_json::to_value(req)?)?)?,
        #[cfg(not(test))]
        None => anyhow::bail!("Enable a compatible repository provider in F11 → .dir"),
    };
    Ok(serde_json::from_value(value)?)
}
pub fn snapshot(p: &Path) -> Result<Snapshot> {
    request(Request::Snapshot(p.into()))
}
pub fn menu(p: &Path) -> Result<RepositoryMenu> {
    request(Request::Menu(p.into()))
}
pub fn run(op: &Operation, p: &Path, b: Option<&str>) -> Result<String> {
    request(Request::Run(p.into(), op.clone(), b.map(str::to_owned)))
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
pub(crate) fn adapter_worker(
    folder: Option<&Path>,
    api: &str,
    version: u32,
) -> Result<Option<Worker>> {
    let packages: Vec<_> = PACKAGES
        .read()
        .unwrap()
        .iter()
        .filter(|p| p.apis[api] == version)
        .cloned()
        .collect();
    folder
        .and_then(|f| nearest(&packages, f))
        .map(|(_, p)| p)
        .or_else(|| packages.first().cloned())
        .map(|p| p.start())
        .transpose()
}

#[test]
fn closest_marker_selects_transport_independently_of_package_name() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let nested = dir.path().join("nested");
    std::fs::create_dir(&nested)?;
    std::fs::write(dir.path().join(".worktree"), "linked")?;
    std::fs::create_dir(nested.join(".working"))?;
    let package = |id: &str, marker: &str, repository| {
        Arc::new(Package {
            id: id.into(),
            digest: Some(id.into()),
            apis: serde_json::Value::Null,
            root: dir.path().to_owned(),
            scanner: Mutex::new(None),
            cancel: Default::default(),
            declaration: Declaration {
                label: id.into(),
                marker: marker.into(),
                repository,
            },
        })
    };
    let installed = [
        package("example.rich", ".worktree", Some(vec![Feature::Diff])),
        package("example.simple", ".working", None),
    ];
    assert_eq!(nearest(&installed, &nested).unwrap().1.id, "example.simple");
    assert_eq!(
        nearest(&installed, dir.path()).unwrap().1.id,
        "example.rich"
    );
    Ok(())
}

#[test]
fn unchanged_source_control_survives_another_window() {
    let package = |hash: &str| {
        Arc::new(Package {
            id: "test.service".into(),
            digest: Some(hash.into()),
            root: "root".into(),
            apis: serde_json::Value::Null,
            declaration: Declaration {
                label: "test".into(),
                marker: ".example".into(),
                repository: None,
            },
            scanner: Mutex::new(None),
            cancel: Default::default(),
        })
    };
    let worker = package("v1");
    let mut active = vec![worker.clone()];
    let (release, wait) = std::sync::mpsc::channel();
    let token = worker.cancel.clone();
    let task = std::thread::spawn(move || {
        wait.recv().unwrap();
        assert!(!token.cancelled());
    });
    reconcile(&mut active, vec![package("v1")]);
    assert!(Arc::ptr_eq(&active[0], &worker));
    release.send(()).unwrap();
    task.join().unwrap();
    reconcile(&mut active, vec![package("v2")]);
    assert!(worker.cancel.cancelled());
    let latest = active[0].clone();
    assert!(!latest.cancel.cancelled());
    reconcile(&mut active, vec![]);
    assert!(latest.cancel.cancelled());
}
