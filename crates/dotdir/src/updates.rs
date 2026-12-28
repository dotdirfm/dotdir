//! Profile-wide Open VSX updates. Workers only write staging directories.
//! The UI publishes a verified candidate after checking all windows for busy hosts.
use crate::{
    extension_adapter, node_runtime as node,
    open_vsx::{self as market, Entry, Installed},
};
use anyhow::{Context, Result, ensure};
use node_semver::Version;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct Preferences {
    pub check: bool,
    pub automatic: bool,
    pub interval_hours: u32,
    pub extensions: BTreeMap<String, Policy>,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            check: true,
            automatic: true,
            interval_hours: 12,
            extensions: BTreeMap::new(),
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub struct Policy {
    pub automatic: Option<bool>,
    pub runtime: Decision,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Decision {
    #[default]
    Ask,
    Allow,
    Keep,
}
impl Preferences {
    pub fn policy(&self, id: &str) -> Policy {
        self.extensions.get(id).copied().unwrap_or_default()
    }
    pub fn auto(&self, id: &str, local: bool) -> bool {
        self.automatic && self.policy(id).automatic.unwrap_or(!local)
    }
}
#[derive(Default, Serialize, Deserialize)]
pub struct Cache {
    #[serde(default)]
    pub recommendations: crate::recommendations::Index,
    #[serde(default)]
    pub dismissed: std::collections::BTreeSet<String>,
    pub checked: u64,
    #[serde(default)]
    pub needs_node: BTreeMap<String, String>,
    #[serde(default)]
    pub deferred: BTreeMap<String, String>,
    pub available: BTreeMap<String, Entry>,
}
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
impl Cache {
    pub fn due(&self, p: &Preferences, now: u64) -> bool {
        p.check
            && (self.checked == 0
                || now < self.checked
                || now - self.checked >= u64::from(p.interval_hours.max(1)) * 3600)
    }
}
pub struct State {
    pub cache: Cache,
    pub next: Instant,
    pub checking: bool,
    pub resume: bool,
    pub staged: BTreeMap<String, Prepared>,
    pub revision: u64,
    pub all: bool,
    pub status: String,
    pub queue: VecDeque<Job>,
    pub ready: Option<Prepared>,
    pub prompts: VecDeque<Prepared>,
    pub remember: bool,
    pub busy: Option<String>,
    pub versions: Option<(String, Vec<Entry>)>,
    pub tx: mpsc::Sender<Event>,
    pub rx: mpsc::Receiver<Event>,
}
impl State {
    pub fn new(cache: Cache) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            cache,
            next: Instant::now(),
            checking: false,
            resume: true,
            staged: Default::default(),
            revision: 0,
            all: false,
            status: String::new(),
            queue: Default::default(),
            ready: Default::default(),
            prompts: Default::default(),
            remember: false,
            busy: None,
            versions: None,
            tx,
            rx,
        }
    }
    pub fn forget_uninstalled(&mut self, id: &str) {
        self.cache.available.remove(id);
        self.cache.needs_node.remove(id);
        self.cache.deferred.remove(id);
        self.queue.retain(|job| job.entry.id() != id);
        self.ready.take_if(|item| item.job.entry.id() == id);
        self.prompts.retain(|item| item.job.entry.id() != id);
        self.staged.remove(id);
        if self
            .versions
            .as_ref()
            .is_some_and(|(target, _)| target == id)
        {
            self.versions = None;
        }
        self.remember = false;
        self.revision += 1;
    }

    pub fn enqueue(&mut self, job: Job) {
        let id = job.entry.id();
        if self.busy.as_ref() == Some(&id) {
            return;
        }
        if self
            .ready
            .iter()
            .chain(&self.prompts)
            .any(|p| p.job.entry.id() == id && p.job.entry.version == job.entry.version)
        {
            return;
        }
        self.ready.take_if(|p| p.job.entry.id() == id);
        if self.prompts.front().is_some_and(|p| p.job.entry.id() == id) {
            self.remember = false;
        }
        self.prompts.retain(|p| p.job.entry.id() != id);
        self.queue.retain(|j| j.entry.id() != id);
        self.queue.push_back(job);
        self.next = Instant::now();
    }

    /// Each validation uses the installed dependency graph. Publish the ready
    /// package first so it cannot invalidate the next candidate's snapshot.
    pub fn begin_next(&mut self) -> Option<Job> {
        if self.busy.is_some() || self.ready.is_some() {
            return None;
        }
        let job = self.queue.pop_front()?;
        self.busy = Some(job.entry.id());
        self.revision += 1;
        Some(job)
    }

    pub fn apply_batch(&mut self) {
        if let Some(ready) = &mut self.ready {
            ready.job.apply_now = true;
            for job in &mut self.queue {
                job.apply_now = true;
            }
            self.next = Instant::now();
        }
    }

    pub fn poll_due(&mut self, now: Instant) -> bool {
        if now < self.next && self.busy.is_none() && !self.checking {
            return false;
        }
        // Throttle idle checks and waiting for open documents, never worker replies.
        self.next = now + std::time::Duration::from_millis(500);
        true
    }
}
pub enum Event {
    Recommendations(crate::recommendations::Index),
    Checked(Vec<(String, Result<Option<Entry>>)>),
    Versions(String, Result<Vec<Entry>>),
    Prepared(Result<Box<Prepared>>),
}
#[derive(Clone)]
pub struct Job {
    pub entry: Entry,
    pub manual: bool,
    pub allow: bool,
    pub apply_now: bool,
}
pub struct Prepared {
    pub job: Job,
    pub old: PathBuf,
    pub from: String,
    pub ranges: Option<Vec<String>>,
    pub stage: tempfile::TempDir,
    pub package: PathBuf,
    pub snapshot: BTreeMap<String, (PathBuf, String)>,
    pub enabled: Vec<String>,
    pub preferred: Option<PathBuf>,
}
impl Prepared {
    pub fn identity(&self) -> (String, String) {
        (self.job.entry.id(), self.job.entry.version.clone())
    }
}
pub fn snapshot(all: &BTreeMap<String, Installed>) -> BTreeMap<String, (PathBuf, String)> {
    all.iter()
        .map(|(id, p)| (id.clone(), (p.root.clone(), p.entry.version.clone())))
        .collect()
}

// Old Open VSX installs predate the channel marker. Only consider packages in
// the registry installer layout. Never replace unpacked development extensions.
pub(crate) fn managed(root: &Path, entry: &Entry) -> bool {
    if entry.namespace.eq_ignore_ascii_case("zed-import") {
        return false;
    }
    let Some(dir) = root.parent() else {
        return false;
    };
    let Some(name) = dir.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let prefix = format!("{}-{}", entry.id(), entry.version);
    root.ends_with("extension")
        && !root.is_symlink()
        && !dir.is_symlink()
        && (name == prefix
            || market::target_platform().is_some_and(|t| name == format!("{prefix}-{t}")))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Page {
    extensions: Vec<Entry>,
    total_size: usize,
}
fn sorted(id: &str, entries: Vec<Entry>) -> Vec<Entry> {
    let mut versions = BTreeMap::new();
    let policy = crate::policy::current();
    for e in entries {
        if e.id() != id || !e.installable() || policy.check(&e).is_err() {
            continue;
        }
        let Some(v) = extension_adapter::version_key(&e.version) else {
            continue;
        };
        if !versions.contains_key(&v) || e.target_platform.as_deref() == market::target_platform() {
            versions.insert(v, e);
        }
    }
    versions.into_values().rev().collect()
}
pub fn versions(id: &str, until: Option<&str>) -> Result<Vec<Entry>> {
    crate::policy::current().policy.distribution.extensions()?;
    let namespace = id.split('.').next().unwrap_or_default();
    if market::Provider::for_id(id) == market::Provider::Zed {
        let (_, name) = id.split_once('.').context("Missing extension name")?;
        return Ok(market::release(namespace, name)?.into_iter().collect());
    }
    let base = market::registry(namespace);
    let mut entries = vec![];
    for _ in 0..100 {
        crate::policy::current().policy.distribution.extensions()?;
        let page: Page = market::json(&format!(
            "{base}/api/-/query?extensionId={id}&includeAllVersions=true&size=50&offset={}",
            entries.len()
        ))?;
        if page.extensions.is_empty() {
            break;
        }
        entries.extend(page.extensions);
        if entries.len() >= page.total_size
            || until.is_some_and(|v| entries.iter().any(|e| e.version == v && e.installable()))
        {
            break;
        }
    }
    Ok(sorted(id, entries))
}
fn latest(p: &Installed) -> Result<Option<Entry>> {
    let releases = versions(&p.entry.id(), Some(&p.entry.version))?;
    compatible_release(p, releases)
}
fn compatible_release(p: &Installed, releases: Vec<Entry>) -> Result<Option<Entry>> {
    let current = Version::parse(&p.entry.version)?;
    let preview = p.entry.pre_release
        || releases
            .iter()
            .any(|e| e.version == p.entry.version && e.pre_release);
    Ok(releases.into_iter().find(|e| {
        e.pre_release == preview && Version::parse(&e.version).is_ok_and(|v| v > current)
    }))
}
pub fn check(dir: &Path, prefs: &Preferences) -> Vec<(String, Result<Option<Entry>>)> {
    market::installed(dir)
        .into_iter()
        .filter(|(id, p)| {
            managed(&p.root, &p.entry)
                && (!p.local_vsix || prefs.policy(id).automatic == Some(true))
        })
        .map(|(id, p)| (id, latest(&p)))
        .collect()
}
pub fn prepare(
    dir: &Path,
    settings: &extension_adapter::Settings,
    job: Job,
    previous: Option<Prepared>,
) -> Result<Prepared> {
    crate::policy::current().policy.distribution.extensions()?;
    let id = job.entry.id();
    let all = market::installed(dir);
    let old = all.get(&id).context("Extension is no longer installed")?;
    ensure!(
        managed(&old.root, &old.entry),
        "Only packaged extensions can be updated"
    );
    ensure!(
        job.manual
            || (settings.updates.auto(&id, old.local_vsix)
                && Version::parse(&job.entry.version)? > Version::parse(&old.entry.version)?),
        "Automatic update no longer applies"
    );
    let (stage, new) = if let Some(p) = previous {
        ensure!(
            p.from == old.entry.version && p.job.entry.version == job.entry.version,
            "Update target changed"
        );
        let new = market::package_in(&p.package).context("Staged package disappeared")?;
        (p.stage, new)
    } else {
        let stage = market::stage_install(dir)?;
        let new = market::install(&job.entry, &stage.path().join("candidate"))?;
        (stage, new)
    };
    let manifest: serde_json::Value = dotdir_extension_host::discovery::inventory(&new.root)?;
    extension_adapter::validate_dependency_update(dir, &id, &new.root, &manifest, settings)?;
    let mut ranges = None;
    if manifest["main"].is_string() {
        let required = runtime_ranges(dir, &new, manifest, settings, None)?;
        let preferred = settings.node.as_deref();
        if let Some(runtime) = node::choose(&node::inventory(preferred), preferred, &required)? {
            node::retain(&runtime.path)?;
        } else {
            if job.allow || settings.updates.policy(&id).runtime == Decision::Allow {
                let base = settings.node_mirror.as_deref().unwrap_or(node::OFFICIAL);
                let (v, _) = node::releases(base, &required)?
                    .into_iter()
                    .next()
                    .context("No compatible Node.js release")?;
                node::download(base, &v)?;
                node::resolve(preferred, &required)?;
            } else {
                ranges = Some(required);
            }
        }
    }
    Ok(Prepared {
        job,
        old: old.root.clone(),
        from: old.entry.version.clone(),
        ranges,
        stage,
        package: new.root.parent().unwrap().to_owned(),
        snapshot: snapshot(&all),
        enabled: settings.enabled.clone(),
        preferred: settings.node.clone(),
    })
}

pub(crate) fn runtime_ranges(
    dir: &Path,
    new: &Installed,
    manifest: serde_json::Value,
    settings: &extension_adapter::Settings,
    stage: Option<&Path>,
) -> Result<Vec<String>> {
    let id = new.entry.id();
    let main = new.root.join(manifest["main"].as_str().unwrap());
    ensure!(
        main.is_file()
            || main.with_extension("js").is_file()
            || main.with_extension("cjs").is_file()
            || main.join("index.js").is_file()
            || main.join("package.json").is_file(),
        "Missing extension entry point"
    );
    let policy = crate::policy::current();
    let inventory = crate::extension_inventory::approved_with_stage(
        dir,
        Some((&id, &new.root, manifest)),
        &policy,
        stage,
    );
    let packages = extension_adapter::discover_inventory(dir, settings, inventory, &policy).0;
    let ext = packages
        .iter()
        .find(|e| e.id == id)
        .context("Invalid or unavailable extension entry point")?;
    let mut required = ext.ranges.clone();
    let mut todo = vec![ext];
    let mut seen = std::collections::BTreeSet::new();
    while let Some(e) = todo.pop() {
        if seen.insert(&e.id) {
            if let Some(range) = &e.engine
                && !required.contains(range)
            {
                required.push(range.clone());
            }
            for d in &e.dependencies {
                todo.push(packages.iter().find(|p| &p.id == d).with_context(|| {
                    crate::tr!(
                        "updates-runtime-ranges-missing-dependency",
                        d = d.to_string()
                    )
                })?);
            }
        }
    }
    Ok(required)
}

// Move superseded packages outside discovery, including older versions that
// would otherwise win after a downgrade. Restore them if publication fails.
pub fn publish(dir: &Path, p: Prepared, apply: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    crate::policy::current().policy.distribution.extensions()?;
    ensure!(p.ranges.is_none(), "Node.js approval required");
    let gate = market::publication::gate(dir);
    let _publish = gate.write().unwrap();
    ensure!(
        snapshot(&market::installed_unlocked(dir)) == p.snapshot,
        "Extensions changed while preparing update"
    );
    let dest = market::install_destination(&p.job.entry, dir)?;
    let mut moved = vec![];
    let mut published = false;
    let result = (|| -> Result<()> {
        for item in fs::read_dir(dir)? {
            let path = item?.path();
            let Some(old) = market::maintained_package(&path) else {
                continue;
            };
            if old.entry.id() != p.job.entry.id() {
                continue;
            }
            ensure!(
                managed(&old.root, &old.entry),
                "An unpacked copy also exists. Remove it before switching versions."
            );
            if old.local_vsix && old.root != p.old {
                ensure!(
                    extension_adapter::version_key(&old.entry.version)
                        < extension_adapter::version_key(&p.job.entry.version),
                    "A separately installed VSIX would override this version"
                );
                continue;
            }
            let backup = p.stage.path().join(format!("old-{}", moved.len()));
            fs::rename(&path, &backup)?;
            moved.push((path, backup));
        }
        ensure!(!moved.is_empty(), "Extension was removed");
        // Approval can change while a download or Node runtime prompt is pending.
        crate::policy::current().policy.distribution.extensions()?;
        let candidate = market::package_in(&p.package).context("Missing staged extension")?;
        ensure!(
            candidate.entry.id() == p.job.entry.id()
                && candidate.entry.version == p.job.entry.version,
            "Staged extension identity changed"
        );
        market::verify_install(&candidate, &crate::policy::current())?;
        crate::policy::current().policy.distribution.extensions()?;
        fs::rename(&p.package, &dest)?;
        published = true;
        apply(&dest.join("extension"))
    })();
    if result.is_err() {
        let restore = (|| -> Result<()> {
            if published {
                fs::rename(&dest, &p.package)?;
            }
            for (path, backup) in moved.into_iter().rev() {
                fs::rename(backup, path)?;
            }
            Ok(())
        })();
        if let Err(e) = restore {
            // Preserve backups even when the OS refuses to restore a locked file.
            let recovery = p.stage.keep();
            anyhow::bail!(
                "Restore failed ({e}). Backups are in {}",
                recovery.display()
            );
        }
    }
    if result.is_ok() {
        std::thread::spawn(move || drop(p.stage));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn entry(version: &str, preview: bool) -> Entry {
        serde_json::from_value(json!({"namespace":"demo","name":"test","version":version,"preRelease":preview,"targetPlatform":"universal","files":{"download":"https://open-vsx.org/example"}})).unwrap()
    }
    fn package(dir: &Path, version: &str) -> PathBuf {
        let path = dir.join(format!("demo.test-{version}"));
        fs::create_dir_all(path.join("extension")).unwrap();
        fs::write(
            path.join("extension/package.json"),
            json!({"publisher":"demo","name":"test","version":version}).to_string(),
        )
        .unwrap();
        path
    }
    #[test]
    fn update_all_prepares_each_package_once_against_the_latest_inventory() {
        let dir = tempfile::tempdir().unwrap();
        package(dir.path(), "1.0.0");
        let mut state = State::new(Cache::default());
        let job = |name: &str| {
            let mut entry = entry("2.0.0", false);
            entry.name = name.into();
            Job {
                entry,
                manual: true,
                allow: false,
                apply_now: false,
            }
        };
        for name in ["one", "two", "three"] {
            state.enqueue(job(name));
        }
        let mut prepared = vec![];
        while let Some(next) = state.begin_next() {
            assert!(state.begin_next().is_none());
            let mut candidate = staged(dir.path(), "2.0.0");
            assert_eq!(candidate.snapshot.len(), prepared.len() + 1);
            let name = next.entry.name.clone();
            prepared.push(name.clone());
            assert_eq!(state.busy.take(), Some(next.entry.id()));
            candidate.job = next;
            state.ready = Some(candidate);
            // The UI can wait here indefinitely while a document is open.
            assert!(state.begin_next().is_none());
            if name == "one" {
                state.apply_batch();
                state.enqueue(job("later"));
            }
            let ready = state.ready.take().unwrap();
            assert_eq!(ready.job.apply_now, name != "later");
            assert_eq!(ready.snapshot, snapshot(&market::installed(dir.path())));
            let root = dir.path().join(format!("demo.{name}-2.0.0/extension"));
            fs::create_dir_all(&root).unwrap();
            fs::write(
                root.join("package.json"),
                json!({"publisher":"demo","name":name,"version":"2.0.0"}).to_string(),
            )
            .unwrap();
        }
        assert_eq!(prepared, ["one", "two", "three", "later"]);
    }

    #[test]
    fn update_polling_only_throttles_idle_or_blocked_work() {
        let mut state = State::new(Cache::default());
        let now = Instant::now();
        assert!(state.poll_due(now));
        assert!(!state.poll_due(now));
        state.checking = true;
        assert!(state.poll_due(now));
        state.checking = false;
        state.busy = Some("demo.test".into());
        assert!(state.poll_due(now));
    }

    #[test]
    fn uninstall_drops_staged_updates_and_preserves_other_packages() {
        let dir = tempfile::tempdir().unwrap();
        package(dir.path(), "1.0.0");
        let mut state = State::new(Cache::default());
        let next = staged(dir.path(), "2.0.0");
        let id = next.job.entry.id();
        let path = next.stage.path().to_owned();
        state.queue.push_back(next.job.clone());
        state
            .cache
            .available
            .insert(id.clone(), next.job.entry.clone());
        state
            .cache
            .deferred
            .insert("other.test".into(), "1.2.3".into());
        state.staged.insert(id.clone(), next);
        state.forget_uninstalled(&id);
        assert!(state.queue.is_empty() && state.cache.available.is_empty());
        assert!(!path.exists());
        assert_eq!(state.cache.deferred["other.test"], "1.2.3");
        assert_eq!(state.revision, 1);
    }

    fn staged(dir: &Path, version: &str) -> Prepared {
        let stage = market::stage_install(dir).unwrap();
        let package = package(stage.path(), version);
        let all = market::installed(dir);
        let old = &all["demo.test"];
        Prepared {
            job: Job {
                entry: entry(version, false),
                manual: true,
                allow: false,
                apply_now: false,
            },
            old: old.root.clone(),
            from: old.entry.version.clone(),
            ranges: None,
            stage,
            package,
            snapshot: snapshot(&all),
            enabled: vec![],
            preferred: None,
        }
    }
    #[test]
    #[ignore = "changes process-wide policy, run alone"]
    fn managed_rollout() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("extensions");
        package(&dir, "1.0.0");
        let allow = r#"{"AllowedExtensions":{"*":false,"demo.test":["1.0.0","2.0.0"]}}"#;
        crate::policy::set_test_machine(allow);
        let candidate = staged(&dir, "2.0.0");
        crate::policy::set_test_machine(r#"{"AllowedExtensions":{"demo.test":["1.0.0"]}}"#);
        assert!(publish(&dir, candidate, |_| panic!("revoked package applied")).is_err());
        assert_eq!(market::installed(&dir)["demo.test"].entry.version, "1.0.0");
        crate::policy::set_test_machine(allow);
        publish(&dir, staged(&dir, "2.0.0"), |_| Ok(())).unwrap();
        assert_eq!(market::installed(&dir)["demo.test"].entry.version, "2.0.0");
        crate::policy::set_test_machine("{}");
    }
    #[test]
    fn schedule_policy_and_sqlite_roundtrip() {
        let mut p = Preferences::default();
        let mut cache = Cache {
            checked: 100,
            ..Default::default()
        };
        assert!(!cache.due(&p, 100 + 43199));
        assert!(cache.due(&p, 100 + 43200));
        p.check = false;
        assert!(!cache.due(&p, 999999));
        assert!(p.auto("a", false));
        assert!(!p.auto("a", true));
        p.extensions.entry("a".into()).or_default().automatic = Some(false);
        assert!(!p.auto("a", false));
        assert!(p.auto("b", false));
        cache
            .available
            .insert("demo.test".into(), entry("2.0.0", true));
        let db = crate::state_db::StateDb::temporary().unwrap();
        db.save_updates(&cache).unwrap();
        let loaded = db.updates().unwrap();
        assert_eq!(loaded.checked, 100);
        assert!(loaded.available["demo.test"].pre_release);
    }
    #[test]
    fn local_vsix_is_excluded_and_unpacked_copies_are_preserved() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("extensions");
        let path = package(&dir, "1.0.0");
        fs::write(path.join("extension.vsixmanifest"),r#"<PackageManifest><Metadata><Identity Publisher="demo" Id="test" Version="1.0.0"/></Metadata></PackageManifest>"#).unwrap();
        assert!(check(&dir, &Preferences::default()).is_empty());
        let p = staged(&dir, "2.0.0");
        fs::rename(&path, dir.join("development")).unwrap();
        assert!(publish(&dir, p, |_| Ok(())).is_err());
        assert!(dir.join("development/extension/package.json").exists());
    }
    #[test]
    fn channels_and_platform_selection() {
        let tmp = tempfile::tempdir().unwrap();
        let mut old = market::package_in(&package(tmp.path(), "1.0.0")).unwrap();
        let mut native = entry("1.10.0", false);
        native.target_platform = market::target_platform().map(String::from);
        let mut wrong = entry("4.0.0", false);
        wrong.target_platform = Some("unsupported".into());
        let list = sorted(
            "demo.test",
            vec![
                wrong,
                native,
                entry("1.10.0", false),
                entry("1.9.0", false),
                entry("2.0.0", true),
            ],
        );
        let best = compatible_release(&old, list.clone()).unwrap().unwrap();
        assert_eq!(best.version, "1.10.0");
        assert_eq!(best.target_platform.as_deref(), market::target_platform());
        old.entry.pre_release = true;
        assert_eq!(
            compatible_release(&old, list).unwrap().unwrap().version,
            "2.0.0"
        );
    }
    #[test]
    fn rollback_and_explicit_downgrade() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("extensions");
        package(&dir, "2.0.0");
        package(&dir, "3.0.0");
        assert!(
            publish(&dir, staged(&dir, "4.0.0"), |_| anyhow::bail!(
                "theme failed"
            ))
            .is_err()
        );
        assert_eq!(market::installed(&dir)["demo.test"].entry.version, "3.0.0");
        assert!(dir.join("demo.test-2.0.0").exists());
        publish(&dir, staged(&dir, "1.0.0"), |_| Ok(())).unwrap();
        assert_eq!(market::installed(&dir)["demo.test"].entry.version, "1.0.0");
    }
    #[test]
    fn runtime_approval_keeps_installed_version() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("extensions");
        package(&dir, "1.0.0");
        let p = staged(&dir, "2.0.0");
        let root = p.package.join("extension");
        fs::write(root.join("main.js"), "").unwrap();
        fs::write(root.join("package.json"),json!({"publisher":"demo","name":"test","version":"2.0.0","main":"./main.js","engines":{"node":">=9000"}}).to_string()).unwrap();
        let p = prepare(&dir, &Default::default(), p.job.clone(), Some(p)).unwrap();
        assert!(p.ranges.is_some());
        assert!(publish(&dir, p, |_| Ok(())).is_err());
        assert_eq!(market::installed(&dir)["demo.test"].entry.version, "1.0.0");
    }
    #[test]
    #[ignore = "requires an isolated profile and downloads signed Node.js 22.22.0"]
    fn approved_runtime_download() {
        assert!(std::env::var_os("DOTDIR_CONFIG_DIR").is_some());
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("extensions");
        package(&dir, "1.0.0");
        let p = staged(&dir, "2.0.0");
        let root = p.package.join("extension");
        fs::write(root.join("main.js"), "").unwrap();
        fs::write(root.join("package.json"),json!({"publisher":"demo","name":"test","version":"2.0.0","main":"./main.js","engines":{"node":"22.22.0"}}).to_string()).unwrap();
        let settings = extension_adapter::Settings::default();
        let mut p = prepare(&dir, &settings, p.job.clone(), Some(p)).unwrap();
        assert!(p.ranges.is_some());
        assert_eq!(market::installed(&dir)["demo.test"].entry.version, "1.0.0");
        p.job.allow = true;
        let p = prepare(&dir, &settings, p.job.clone(), Some(p)).unwrap();
        assert!(p.ranges.is_none());
        publish(&dir, p, |_| Ok(())).unwrap();
        assert_eq!(market::installed(&dir)["demo.test"].entry.version, "2.0.0");
    }
    #[test]
    #[ignore = "downloads an actual Open VSX package into a temporary profile"]
    fn live_registry_update() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("extensions");
        let releases = versions("teabyii.ayu", None).unwrap();
        let previous = &releases[1];
        market::install(previous, &dir).unwrap();
        let mut results = check(&dir, &Default::default());
        let entry = results.pop().unwrap().1.unwrap().unwrap();
        let version = entry.version.clone();
        let p = prepare(
            &dir,
            &Default::default(),
            Job {
                entry,
                manual: false,
                allow: false,
                apply_now: false,
            },
            None,
        )
        .unwrap();
        publish(&dir, p, |_| Ok(())).unwrap();
        assert_eq!(
            market::installed(&dir)["teabyii.ayu"].entry.version,
            version
        );
    }
}
