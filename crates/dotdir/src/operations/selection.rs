//! Immutable file identities shared by a prompt, its watcher and its worker.
use std::{
    collections::BTreeMap,
    fs::Metadata,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Default)]
pub(crate) struct SourceRevisions(Arc<BTreeMap<PathBuf, Metadata>>);

impl SourceRevisions {
    pub fn capture(paths: impl IntoIterator<Item = PathBuf>) -> io::Result<Self> {
        let mut entries = BTreeMap::new();
        for path in paths {
            if let std::collections::btree_map::Entry::Vacant(slot) = entries.entry(path) {
                let meta = slot.key().symlink_metadata().map_err(|e| {
                    io::Error::new(e.kind(), format!("{}: {e}", slot.key().display()))
                })?;
                slot.insert(meta);
            }
        }
        Ok(Self(Arc::new(entries)))
    }

    pub fn check(&self, path: &Path) -> io::Result<()> {
        let meta = self
            .0
            .get(path)
            .ok_or_else(|| io::Error::other("Missing source approval"))?;
        dotdir_core::replacement::check_source(path, meta)
    }

    pub fn check_all(&self) -> io::Result<()> {
        for (path, meta) in self.0.iter() {
            dotdir_core::replacement::check_source(path, meta)?;
        }
        Ok(())
    }

    /// Transient failures block the operation, but don't dismiss its prompt.
    pub fn changed(&self) -> Option<&Path> {
        self.0.iter().find_map(|(path, meta)| {
            dotdir_core::replacement::check_source(path, meta)
                .is_err_and(|e| {
                    matches!(
                        e.kind(),
                        io::ErrorKind::NotFound
                            | io::ErrorKind::NotADirectory
                            | io::ErrorKind::InvalidInput
                    )
                })
                .then_some(path.as_path())
        })
    }
}
