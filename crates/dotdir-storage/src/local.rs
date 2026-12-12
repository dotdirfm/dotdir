//! Local mutations on workspace-resolved paths. The caller owns authorization.
use dotdir_core::{
    move_op::DestinationTree,
    replacement::{Expected, replace_existing},
};
use std::{
    fs::{self, File, Metadata},
    io::{self, Write},
    path::{Path, PathBuf},
};

/// Resolve against a canonical workspace root. Entry operations follow parents
/// only, so deleting a symlink never deletes its referent.
pub fn resolve(root: &Path, path: &Path, follow_leaf: bool) -> io::Result<PathBuf> {
    if follow_leaf {
        return resolve_inside(root, path);
    }
    let name = path.file_name().ok_or(io::ErrorKind::InvalidInput)?;
    Ok(resolve_inside(root, parent(path)?)?.join(name))
}

pub fn remove_path(path: &Path, recursive: bool) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.is_dir() {
        if recursive {
            fs::remove_dir_all(path)
        } else {
            fs::remove_dir(path)
        }
    } else {
        fs::remove_file(path)
    }
}

fn resolve_inside(root: &Path, path: &Path) -> io::Result<PathBuf> {
    let mut missing = Vec::new();
    let mut current = path;
    let mut resolved = loop {
        match current.canonicalize() {
            Ok(canonical) => break canonical,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                // A dangling symlink is an entry, not a missing path component.
                match current.symlink_metadata() {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    _ => return Err(error),
                }
            }
            Err(error) => return Err(error),
        }
        let name = current.file_name().ok_or(io::ErrorKind::InvalidInput)?;
        missing.push(name.to_os_string());
        current = current.parent().ok_or(io::ErrorKind::InvalidInput)?;
    };
    for part in missing.iter().rev() {
        resolved.push(part);
    }
    if resolved.starts_with(root) {
        Ok(resolved)
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Path is outside the workspace",
        ))
    }
}

fn parent(path: &Path) -> io::Result<&Path> {
    path.parent()
        .ok_or_else(|| io::ErrorKind::InvalidInput.into())
}

fn destination(path: &Path, overwrite: bool) -> io::Result<Option<Metadata>> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Ok(_) if !overwrite => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "Destination already exists",
        )),
        other => other.map(Some),
    }
}

pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_checked(path, bytes, || Ok(()))
}

pub(crate) fn write_checked(
    path: &Path,
    bytes: &[u8],
    check: impl Fn() -> io::Result<()>,
) -> io::Result<()> {
    write_with(path, |file| file.write_all(bytes), check)
}

fn write_with(
    path: &Path,
    write: impl FnOnce(&mut File) -> io::Result<()>,
    check: impl Fn() -> io::Result<()>,
) -> io::Result<()> {
    match destination(path, true)? {
        Some(meta) if meta.is_file() => {
            let original = File::options().read(true).write(true).open(path)?;
            replace_existing(path, &original, write, |_| check())
        }
        Some(meta) if meta.is_dir() => Err(io::ErrorKind::IsADirectory.into()),
        Some(_) => Err(io::Error::other("Expected a writable regular file")),
        None => {
            let folder = parent(path)?;
            fs::create_dir_all(folder)?;
            let mut stage = tempfile::NamedTempFile::new_in(folder)?;
            write(stage.as_file_mut())?;
            stage.as_file().sync_all()?;
            check()?;
            stage.persist_noclobber(path).map_err(|e| e.error)?;
            Ok(())
        }
    }
}

fn check_overlap(source: &Path, target: &Path) -> io::Result<()> {
    // Compare real directory identities too. A case alias or symlinked parent
    // can otherwise put the staging directory inside the tree being copied.
    fn contains(dir: &Path, path: &Path) -> io::Result<bool> {
        if !dir.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
            return Ok(false);
        }
        let directory = dir.canonicalize()?;
        for ancestor in path.ancestors() {
            match ancestor.canonicalize() {
                Ok(resolved) => return Ok(resolved.starts_with(&directory)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            }
        }
        Ok(false)
    }
    if source.starts_with(target)
        || target.starts_with(source)
        || contains(source, target)?
        || contains(target, source)?
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Source and destination overlap",
        ));
    }
    Ok(())
}

pub fn rename(source: &Path, target: &Path, overwrite: bool) -> io::Result<()> {
    let meta = source.symlink_metadata()?;
    if source == target {
        return Ok(());
    }
    check_overlap(source, target)?;
    let old = destination(target, overwrite)?;
    let tree = DestinationTree::observe(target, old.as_ref(), || false)?;
    tree.rename_entry(source, target, &meta, Expected::from(old.as_ref()))
}

pub fn copy(source: &Path, target: &Path, overwrite: bool) -> io::Result<()> {
    copy_checked(source, target, overwrite, || Ok(()))
}

pub(crate) fn copy_checked(
    source: &Path,
    target: &Path,
    overwrite: bool,
    check: impl Fn() -> io::Result<()>,
) -> io::Result<()> {
    check_overlap(source, target)?;
    let meta = source.symlink_metadata()?;
    let old = destination(target, overwrite)?;
    let tree = DestinationTree::observe(target, old.as_ref(), || false)?;
    let folder = parent(target)?;
    fs::create_dir_all(folder)?;
    let stage = tempfile::Builder::new()
        .prefix(".dotdir-copy-")
        .tempdir_in(folder)?;
    let incoming = stage.path().join("incoming");
    copy_new(source, &incoming, &meta, &check)?;
    check()?;
    tree.rename_entry(&incoming, target, &meta, Expected::from(old.as_ref()))
}

// Only called inside a private staging directory. Never merge partial results
// into the live destination, even when a nested entry cannot be copied.
fn copy_new(
    source: &Path,
    target: &Path,
    meta: &Metadata,
    check: &impl Fn() -> io::Result<()>,
) -> io::Result<()> {
    check()?;
    if meta.is_dir() {
        fs::create_dir(target)?;
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            copy_new(
                &entry.path(),
                &target.join(entry.file_name()),
                &entry.metadata()?,
                check,
            )?;
        }
    } else if meta.is_file() {
        fs::copy(source, target)?;
    } else {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "Cannot copy links or special files",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_write_never_publishes_partial_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc");
        for existing in [false, true] {
            if existing {
                fs::write(&path, "original").unwrap();
            }
            write_with(
                &path,
                |f| {
                    f.write_all(b"partial")?;
                    Err(io::Error::other("interrupted"))
                },
                || Ok(()),
            )
            .unwrap_err();
            if existing {
                assert_eq!(fs::read(&path).unwrap(), b"original");
            } else {
                assert!(!path.exists());
            }
            assert_eq!(
                dir.path().read_dir().unwrap().count(),
                usize::from(existing)
            );
        }
    }

    #[test]
    fn directory_replacement_is_complete_and_rejects_overlap() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source");
        let target = dir.path().join("target");
        write(&source.join("child"), b"new").unwrap();
        write(&target.join("old"), b"old").unwrap();
        for op in [copy, rename] {
            assert!(op(&source, &source.join("nested"), true).is_err());
            assert!(op(&source.join("child"), &source, true).is_err());
            assert!(op(&source, &target, false).is_err());
            assert_eq!(fs::read(target.join("old")).unwrap(), b"old");
            op(&source, &target, true).unwrap();
            assert!(!target.join("old").exists());
            assert_eq!(fs::read(target.join("child")).unwrap(), b"new");
            write(&target.join("old"), b"old").unwrap();
        }
        assert!(!source.exists());
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    }
}
