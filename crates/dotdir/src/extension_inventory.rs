//! Select one approved installation per owner before dispatching any runtime.
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
pub(crate) type Packages = BTreeMap<String, (Option<node_semver::Version>, PathBuf, Value)>;

pub(crate) type Approved = (Packages, BTreeMap<String, String>);

use std::sync::{Arc, OnceLock};

#[derive(Default)]
pub(crate) struct Profile {
    current: Option<Arc<Discovery>>,
    published: bool,
}
pub(crate) struct Discovery {
    revision: u64,
    directory: PathBuf,
    policy: Arc<crate::policy::Snapshot>,
    settings: crate::extension_adapter::Settings,
    snapshot: OnceLock<Arc<Snapshot>>,
}
impl Discovery {
    pub fn get(&self) -> Arc<Snapshot> {
        self.snapshot
            .get_or_init(|| Arc::new(Snapshot::scan(&self.directory, &self.settings)))
            .clone()
    }
}
impl Profile {
    pub fn request(
        &mut self,
        revision: u64,
        directory: PathBuf,
        settings: &crate::extension_adapter::Settings,
    ) -> Arc<Discovery> {
        let policy = crate::policy::current();
        if let Some(scan) = &self.current
            && scan.revision == revision
            && scan.directory == directory
            && Arc::ptr_eq(&scan.policy, &policy)
            && scan.settings.locale == settings.locale
            && scan.settings.node == settings.node
            && scan.settings.enabled == settings.enabled
        {
            return scan.clone();
        }
        let scan = Arc::new(Discovery {
            revision,
            directory,
            policy,
            settings: settings.clone(),
            snapshot: Default::default(),
        });
        self.current = Some(scan.clone());
        self.published = false;
        scan
    }

    /// Reject retired scans and publish process-wide registrations exactly once.
    pub fn accept(&mut self, snapshot: &Arc<Snapshot>) -> Option<bool> {
        let scan = self.current.as_ref()?;
        if !Arc::ptr_eq(&scan.policy, &crate::policy::current())
            || !Arc::ptr_eq(&scan.policy, &snapshot.policy)
            || !Arc::ptr_eq(scan.snapshot.get()?, snapshot)
        {
            return None;
        }
        Some(!std::mem::replace(&mut self.published, true))
    }
}

pub(crate) struct Snapshot {
    pub policy: std::sync::Arc<crate::policy::Snapshot>,
    pub extensions: Arc<[crate::extension_adapter::Extension]>,
    pub catalog: std::sync::Arc<crate::configuration::Catalog>,
    pub services: Arc<crate::native_package::Services>,
    pub packages: Packages,
    pub diagnostics: Vec<String>,
}
impl Snapshot {
    pub fn scan(directory: &Path, settings: &crate::extension_adapter::Settings) -> Self {
        let policy = crate::policy::current();
        let (mut packages, denied) = approved_packages(directory, None, &policy);
        let (extensions, catalog, services, mut diagnostics) =
            crate::extension_adapter::discover_inventory(
                directory,
                settings,
                (packages.clone(), denied),
                &policy,
            );
        packages.retain(|id, _| !catalog.policy_blocks.contains_key(id));
        diagnostics.extend(catalog.policy_blocks.values().cloned());
        Self {
            policy,
            extensions: extensions.into(),
            catalog,
            services: Arc::new(services),
            packages,
            diagnostics,
        }
    }
}
pub(crate) fn approved_packages(
    directory: &Path,
    candidate: Option<(&str, &Path, Value)>,
    policy: &crate::policy::Snapshot,
) -> (Packages, BTreeMap<String, String>) {
    approved_with_stage(directory, candidate, policy, None)
}

pub(crate) fn approved_with_stage(
    directory: &Path,
    candidate: Option<(&str, &Path, Value)>,
    policy: &crate::policy::Snapshot,
    stage: Option<&Path>,
) -> Approved {
    let lock = crate::open_vsx::publication::gate(directory);
    let _read = lock.read().unwrap();
    #[cfg(test)]
    SCANS.with(|count| count.set(count.get() + 1));
    let mut packages = BTreeMap::new();
    let mut denied = BTreeMap::new();
    for entry in std::iter::once(directory)
        .chain(stage)
        .flat_map(fs::read_dir)
        .flatten()
        .flatten()
    {
        let dir = entry.path();
        if policy.requires_archive() && (dir.is_symlink() || dir.join("extension").is_symlink()) {
            continue;
        }
        let Some((package, manifest)) = crate::open_vsx::discover_package(&dir) else {
            continue;
        };
        let Ok(root) = package.root.canonicalize() else {
            continue;
        };
        let id = package.entry.id();
        let version = &package.entry.version;
        if !crate::open_vsx::allowed_manifest(policy, &root, &manifest) {
            denied.insert(
                id.clone(),
                crate::tr!(
                    "extension-inventory-approved-with-stage-is-blocked-by-extension-policy",
                    id = id.to_string()
                ),
            );
            continue;
        }
        let version = version_key(version);
        if packages
            .get(&id)
            .is_none_or(|(v, p, _)| (&version, &root) > (v, p))
        {
            packages.insert(id, (version, root, manifest));
        }
    }
    if let Some((id, root, manifest)) = candidate
        && candidate_matches(id, &manifest)
        && crate::open_vsx::allowed_manifest(policy, root, &manifest)
    {
        packages.insert(
            id.to_owned(),
            (
                version_key(manifest["version"].as_str().unwrap_or_default()),
                root.to_owned(),
                manifest,
            ),
        );
    }
    // A rejected newer version must not poison an approved installed version.
    denied.retain(|id, _| {
        !packages.contains_key(id) && !crate::extension_adapter::adapter::provides_dependency(id)
    });
    let mut dependency_blocks = BTreeMap::new();
    // Required dependencies propagate denial. Extension pack members are optional
    // and are checked individually. Do not remove unrelated cycles or built-ins.
    loop {
        let before = packages.len();
        packages.retain(|id, (_, _, manifest)| {
            let reason = manifest["extensionDependencies"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .find_map(|dep| denied.get(&dep.to_ascii_lowercase()).cloned());
            if let Some(reason) = reason {
                let chain = crate::tr!(
                    "extension-inventory-approved-with-stage-requires",
                    id = id.to_string(),
                    reason = reason.to_string()
                );
                dependency_blocks.insert(id.clone(), chain.clone());
                denied.insert(id.clone(), chain);
                false
            } else {
                true
            }
        });
        if packages.len() == before {
            break;
        }
    }
    (packages, dependency_blocks)
}

pub(crate) fn candidate_matches(id: &str, manifest: &Value) -> bool {
    dotdir_extension_api::package::identity(manifest)
        .is_ok_and(|entry| dotdir_extension_api::package_id(&entry.publisher, &entry.name) == id)
}

// Keep malformed installed packages visible for removal, below valid versions.
// Paths and platform preferences break equal-precedence ties at the call site.
pub(crate) fn version_key(version: &str) -> Option<node_semver::Version> {
    node_semver::Version::parse(version).ok()
}

#[test]
fn semver_precedence_matches_the_update_channel() {
    assert!(version_key("1.2.3-beta.2") < version_key("1.2.3-beta.10"));
    assert!(version_key("1.2.3-rc.1") < version_key("1.2.3"));
    assert!(version_key("1.2.3+build.7") > version_key("1.2.2"));
    assert_eq!(version_key("1.2.3+build.7"), version_key("1.2.3"));
    assert!(version_key("malformed") < version_key("0.0.0"));
}

#[cfg(test)]
thread_local! { static SCANS:std::cell::Cell<usize>=const {std::cell::Cell::new(0)}; }

#[test]
fn refresh_is_one_scan_across_services() {
    let dir = tempfile::tempdir().unwrap();
    SCANS.with(|count| count.set(0));
    let snapshot = Snapshot::scan(dir.path(), &Default::default());
    assert!(snapshot.services.remote_packages().is_empty());
    assert!(snapshot.services.panels().next().is_none());
    assert_eq!(SCANS.with(|count| count.get()), 1);
}

#[test]
fn profile_shares_discovery_and_rejects_late_generations() {
    let dir = tempfile::tempdir().unwrap();
    let mut profile = Profile::default();
    let mut settings = crate::extension_adapter::Settings::default();
    let first = profile.request(1, dir.path().to_owned(), &settings);
    settings
        .configuration
        .insert("editor.tabSize".into(), 2.into());
    let other = profile.request(1, dir.path().to_owned(), &settings);
    assert!(Arc::ptr_eq(&first.get(), &other.get()));
    assert_eq!(profile.accept(&first.get()), Some(true));
    assert_eq!(profile.accept(&other.get()), Some(false));
    let old = profile.request(2, dir.path().to_owned(), &settings);
    settings.enabled.push("example.ext".into());
    let latest = profile.request(2, dir.path().to_owned(), &settings);
    assert_eq!(profile.accept(&latest.get()), Some(true));
    assert_eq!(profile.accept(&old.get()), None);
    assert_eq!(profile.accept(&first.get()), None);
}
