//! Select one approved installation per owner before dispatching any runtime.
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};
pub(crate) type Packages = BTreeMap<String, ((Vec<u32>, bool), PathBuf, Value)>;

pub(crate) fn approved_packages(
    directory: &Path,
    candidate: Option<(&str, &Path, Value)>,
    policy: &crate::policy::Snapshot,
) -> (Packages, BTreeMap<String, String>) {
    let mut packages = BTreeMap::new();
    let mut denied = BTreeMap::new();
    for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
        if entry.file_name() == crate::native_package::LEGACY_BUILTIN {
            continue;
        }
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
            denied.insert(id.clone(), format!("{id} is blocked by extension policy"));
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
        !packages.contains_key(id) && !matches!(id.as_str(), "vscode.git" | "vscode.git-base")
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
                let chain = format!("{id} requires {reason}");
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
    dotdir_extension_host::discovery::importer("package.json")
        .and_then(|a| a.identify(manifest))
        .is_ok_and(|identity| identity.id() == id)
}

pub(crate) fn version_key(version: &str) -> (Vec<u32>, bool) {
    let (stable, prerelease) = version.split_once('-').unwrap_or((version, ""));
    (
        stable
            .split('.')
            .map(|part| part.parse().unwrap_or(0))
            .collect(),
        prerelease.is_empty(),
    )
}
