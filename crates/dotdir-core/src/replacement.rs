//! Metadata and publication for staged document saves. The caller checks
//! the original revision immediately before publishing in the same directory.
use std::{
    fs::{self, File},
    io,
    path::Path,
};
use tempfile::TempPath;

/// Replace the resolved target of an open document. The caller owns its
/// lock and supplies content-specific validation (digest, cancellation, etc.).
/// Only return the staged identity/result after publication succeeds.
pub fn replace_existing<T, E: From<io::Error>>(
    path: &Path,
    original: &File,
    write: impl FnOnce(&mut File) -> Result<(), E>,
    validate: impl FnOnce(&File) -> Result<T, E>,
) -> Result<T, E> {
    let target = path.canonicalize()?;
    let previous = original.metadata()?;
    let parent = target
        .parent()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    write(staged.as_file_mut())?;
    prepare(original, staged.as_file())?;
    let result = validate(staged.as_file())?;
    if path.canonicalize()? != target
        || same_file::Handle::from_file(original.try_clone()?)?
            != same_file::Handle::from_path(&target)?
    {
        return Err(io::Error::other("Save target changed").into());
    }
    Expected::Existing(&previous).check(&target)?;
    publish(staged.into_temp_path(), &target)?;
    Ok(result)
}

fn prepare(original: &File, staged: &File) -> io::Result<()> {
    let meta = original.metadata()?;
    if !meta.is_file() || meta.permissions().readonly() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "Saving requires a writable regular file",
        ));
    }
    if link_count(original)? > 1 {
        return Err(io::Error::other(
            "This file has multiple hard links. Use Save As to avoid breaking them.",
        ));
    }
    preserve_metadata(original, staged)?;
    staged.sync_all()
}

#[cfg(unix)]
fn link_count(file: &File) -> io::Result<u64> {
    use std::os::unix::fs::MetadataExt;
    Ok(file.metadata()?.nlink())
}

#[cfg(unix)]
fn preserve_metadata(original: &File, staged: &File) -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let from = original.metadata()?;
    let to = staged.metadata()?;
    if from.uid() != to.uid() || from.gid() != to.gid() {
        std::os::unix::fs::fchown(staged, Some(from.uid()), Some(from.gid()))?;
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::fd::AsRawFd;
        // Preserve ACLs, quarantine and resource forks without copying old bytes.
        let flags = libc::COPYFILE_ACL | libc::COPYFILE_XATTR;
        if unsafe {
            libc::fcopyfile(
                original.as_raw_fd(),
                staged.as_raw_fd(),
                std::ptr::null_mut(),
                flags,
            )
        } != 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        use xattr::FileExt;
        // A new file may have inherited a different access ACL.
        if staged.get_xattr("system.posix_acl_access")?.is_some() {
            staged.remove_xattr("system.posix_acl_access")?;
        }
        for key in original.list_xattr()? {
            if key == "security.capability" {
                continue;
            }
            if let Some(value) = original.get_xattr(&key)? {
                if staged.get_xattr(&key)?.as_ref() != Some(&value) {
                    staged.set_xattr(&key, &value)?;
                }
            }
        }
    }
    // Never grant setuid/setgid privileges to edited content.
    staged.set_permissions(std::fs::Permissions::from_mode(from.mode() & 0o1777))
}

#[cfg(unix)]
fn publish(staged: TempPath, target: &Path) -> io::Result<()> {
    staged.persist(target).map_err(|e| e.error)
}

#[cfg(windows)]
fn link_count(file: &File) -> io::Result<u64> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::*;
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(info.nNumberOfLinks.into())
}

#[cfg(windows)]
fn preserve_metadata(_: &File, _: &File) -> io::Result<()> {
    Ok(())
}

#[cfg(windows)]
fn publish(staged: TempPath, target: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::ReplaceFileW;
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let (target, source) = (wide(target), wide(&staged));
    // ReplaceFile merges the original ACL and named streams (including Zone.Identifier).
    if unsafe {
        ReplaceFileW(
            target.as_ptr(),
            source.as_ptr(),
            std::ptr::null(),
            0,
            std::ptr::null(),
            std::ptr::null(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn same_revision(previous: &fs::Metadata, current: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (
            previous.dev(),
            previous.ino(),
            previous.mode(),
            previous.ctime(),
            previous.ctime_nsec(),
        ) != (
            current.dev(),
            current.ino(),
            current.mode(),
            current.ctime(),
            current.ctime_nsec(),
        ) {
            return false;
        }
    }
    previous.file_type() == current.file_type()
        && previous.len() == current.len()
        && previous.modified().ok() == current.modified().ok()
        && previous.created().ok() == current.created().ok()
}

/// Recheck the selected entry itself (including a dangling symlink).
/// A name can refer to a different file after a prompt or progress callback.
pub fn check_source(path: &Path, observed: &fs::Metadata) -> io::Result<()> {
    let current = path.symlink_metadata()?;
    if !same_revision(observed, &current) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("Source changed: {}", path.display()),
        ));
    }
    Ok(())
}

/// A conflict decision authorizes one observed entry, or creation only.
/// Inspect the entry itself so dangling links also occupy their names.
#[derive(Clone, Copy)]
pub enum Expected<'a> {
    Missing,
    Existing(&'a fs::Metadata),
}

impl<'a> From<Option<&'a fs::Metadata>> for Expected<'a> {
    fn from(value: Option<&'a fs::Metadata>) -> Self {
        value.map_or(Self::Missing, Self::Existing)
    }
}

impl Expected<'_> {
    pub fn check(self, path: &Path) -> io::Result<Option<fs::Metadata>> {
        let current = match path.symlink_metadata() {
            Ok(meta) => Some(meta),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        let matches = match (self, &current) {
            (Self::Missing, None) => true,
            (Self::Existing(old), Some(new)) => same_revision(old, new),
            _ => false,
        };
        if !matches {
            return Err(io::Error::new(
                if matches!(self, Self::Missing) {
                    io::ErrorKind::AlreadyExists
                } else {
                    io::ErrorKind::InvalidInput
                },
                format!("Destination changed: {}", path.display()),
            ));
        }
        Ok(current)
    }

    /// The caller owns and cleans the staging name, including after success.
    pub fn publish(self, staged: &Path, target: &Path) -> io::Result<()> {
        match self {
            Self::Missing => crate::rename::publish_new(staged, target),
            Self::Existing(_) => {
                self.check(target)?;
                fs::rename(staged, target)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, io::Write};

    #[cfg(unix)]
    #[test]
    fn dangling_links_are_entries_and_retargeting_invalidates_approval() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("link");
        let stage = dir.path().join("data");
        fs::write(&stage, "new").unwrap();
        symlink("missing", &target).unwrap();
        assert!(Expected::Missing.check(&target).is_err());
        let old = target.symlink_metadata().unwrap();
        fs::remove_file(&target).unwrap();
        symlink("different", &target).unwrap();
        assert!(Expected::Existing(&old).publish(&stage, &target).is_err());
        assert_eq!(target.read_link().unwrap(), Path::new("different"));
    }

    #[test]
    fn failed_write_or_validation_never_publishes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc");
        fs::write(&path, "old").unwrap();
        let original = File::open(&path).unwrap();
        let failed: io::Result<()> = replace_existing(
            &path,
            &original,
            |out| {
                out.write_all(b"partial")?;
                Err(io::ErrorKind::StorageFull.into())
            },
            |_| panic!("validation after failed write"),
        );
        assert!(failed.is_err());
        let cancelled: io::Result<()> = replace_existing(
            &path,
            &original,
            |out| out.write_all(b"complete"),
            |_| Err(io::ErrorKind::Interrupted.into()),
        );
        assert!(cancelled.is_err());
        assert_eq!(fs::read(&path).unwrap(), b"old");
        assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    }

    #[test]
    fn replacement_preserves_attributes_and_refuses_hard_links() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("doc");
        fs::write(&path, b"old").unwrap();
        #[cfg(unix)]
        xattr::set(&path, "user.dotdir-test", b"preserved").unwrap();
        let mut staged = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
        staged.write_all(b"new").unwrap();
        prepare(&File::open(&path).unwrap(), staged.as_file()).unwrap();
        publish(staged.into_temp_path(), &path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"new");
        #[cfg(unix)]
        assert_eq!(
            xattr::get(&path, "user.dotdir-test").unwrap().unwrap(),
            b"preserved"
        );
        fs::hard_link(&path, dir.path().join("alias")).unwrap();
        assert!(
            prepare(
                &File::open(&path).unwrap(),
                &tempfile::tempfile_in(dir.path()).unwrap()
            )
            .is_err()
        );
    }
}
