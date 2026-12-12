//! Package validation and network access run outside the gate. Windows sharing
//! a profile see either the old installation or the entire new dependency set.
use super::*;
use std::sync::{LazyLock, Mutex, RwLock, Weak};

pub(crate) fn gate(directory: &Path) -> Arc<RwLock<()>> {
    static PROFILES: LazyLock<Mutex<BTreeMap<PathBuf, Weak<RwLock<()>>>>> =
        LazyLock::new(Default::default);
    let path = directory
        .canonicalize()
        .unwrap_or_else(|_| directory.to_owned());
    let mut profiles = PROFILES.lock().unwrap();
    profiles.retain(|_, entry| entry.strong_count() > 0);
    if let Some(lock) = profiles.get(&path).and_then(Weak::upgrade) {
        return lock;
    }
    let lock = Arc::new(RwLock::new(()));
    profiles.insert(path, Arc::downgrade(&lock));
    lock
}

pub(super) fn commit(
    directory: &Path,
    stage: tempfile::TempDir,
    prior: &BTreeMap<String, (PathBuf, String)>,
    policy: &crate::policy::Snapshot,
    root: &Entry,
) -> Result<Installed> {
    let gate = gate(directory);
    let _publish = gate.write().unwrap();
    ensure!(
        *crate::policy::current() == *policy,
        "Policy changed while preparing packages"
    );
    ensure!(
        crate::updates::snapshot(&installed_unlocked(directory)) == *prior,
        "Installed extensions changed while preparing packages. Retry installation."
    );
    let mut plan = vec![];
    for item in fs::read_dir(stage.path())? {
        let path = item?.path();
        let package = package_in(&path).context("Invalid staged package")?;
        let entry = &package.entry;
        check_replacement(directory, entry)?;
        let target = install_destination(entry, directory)?;
        if target.try_exists()? {
            existing_install(&target.join("extension"), entry)?;
        } else {
            plan.push((path, target));
        }
    }
    let target = install_destination(root, directory)?.join("extension");
    let mut published = vec![];
    let result = (|| {
        for (from, to) in plan {
            dotdir_core::rename_no_replace(&from, &to)?;
            published.push((from, to));
        }
        let installed = existing_install(&target, root)?;
        ensure!(
            *crate::policy::current() == *policy,
            "Policy changed while publishing packages"
        );
        Ok(installed)
    })();
    if let Err(error) = result {
        let mut leftovers = vec![];
        for (from, to) in published.into_iter().rev() {
            if let Err(e) = dotdir_core::rename_no_replace(&to, &from) {
                leftovers.push(format!("{} ({e})", to.display()));
            }
        }
        ensure!(
            leftovers.is_empty(),
            "{error:#}. Could not roll back {}",
            leftovers.join(", ")
        );
        return Err(error);
    }
    result
}
