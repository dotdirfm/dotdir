//! Download provenance markers that operating systems use to vet untrusted files.
//!
//! macOS Gatekeeper reads the `com.apple.quarantine` extended attribute and
//! Windows SmartScreen and Office read the `Zone.Identifier` alternate data
//! stream (Mark of the Web). A file manager that copies or extracts a
//! downloaded file without these markers lets the result bypass both checks,
//! so every copy, extraction and download keeps or adds them.
use std::{io, path::Path};

/// Extended attributes that must survive a copy even when the user turns off
/// extended attribute copying.
pub const PRESERVED_XATTRS: &[&str] = &["com.apple.quarantine"];

/// Returns whether `name` is an extended attribute that marks downloaded files.
pub fn is_provenance_xattr(name: &std::ffi::OsStr) -> bool {
    PRESERVED_XATTRS.iter().any(|preserved| name == *preserved)
}

/// Remove only the quarantine attribute of this entry. xattr::remove does
/// not follow symlinks. An already unmarked entry is a successful no-op.
#[cfg(target_os = "macos")]
pub fn remove_quarantine(path: &Path) -> io::Result<()> {
    match xattr::remove(path, "com.apple.quarantine") {
        Err(e) if e.raw_os_error() == Some(libc::ENOATTR) => Ok(()),
        result => result,
    }
}

/// Copies the download marker of `source`, if it has one, onto `destination`.
/// Files without a marker leave `destination` unchanged.
pub fn inherit(source: &Path, destination: &Path) -> io::Result<()> {
    platform::inherit(source, destination)
}

/// Marks `destination` as downloaded from the internet. `origin` is a
/// URL-like description of where the data came from, recorded where the
/// platform supports it.
pub fn mark_downloaded(destination: &Path, origin: Option<&str>) -> io::Result<()> {
    platform::mark_downloaded(destination, origin)
}

#[cfg(target_os = "macos")]
mod platform {
    use std::{io, path::Path, time::SystemTime};

    const QUARANTINE: &str = "com.apple.quarantine";

    pub fn inherit(source: &Path, destination: &Path) -> io::Result<()> {
        match xattr::get(source, QUARANTINE)? {
            Some(value) => xattr::set(destination, QUARANTINE, &value),
            None => Ok(()),
        }
    }

    pub fn mark_downloaded(destination: &Path, _origin: Option<&str>) -> io::Result<()> {
        if xattr::get(destination, QUARANTINE)?.is_some() {
            return Ok(());
        }
        let seconds = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|time| time.as_secs())
            .unwrap_or_default();
        // Flags 0x0081: downloaded by an application, not yet user approved.
        let value = format!("0081;{seconds:08x};DotDir;");
        xattr::set(destination, QUARANTINE, value.as_bytes())
    }
}

#[cfg(windows)]
mod platform {
    use std::{ffi::OsString, fs, io, path::Path};

    fn stream(path: &Path) -> std::path::PathBuf {
        let mut name = OsString::from(path.as_os_str());
        name.push(":Zone.Identifier");
        name.into()
    }

    pub fn inherit(source: &Path, destination: &Path) -> io::Result<()> {
        if source.symlink_metadata()?.is_symlink() || destination.symlink_metadata()?.is_symlink() {
            return Ok(());
        }
        match fs::read(stream(source)) {
            Ok(marker) => fs::write(stream(destination), marker),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub fn mark_downloaded(destination: &Path, origin: Option<&str>) -> io::Result<()> {
        if stream(destination).exists() {
            return Ok(());
        }
        let mut marker = String::from("[ZoneTransfer]\r\nZoneId=3\r\n");
        if let Some(origin) = origin.filter(|origin| !origin.contains(['\r', '\n'])) {
            marker.push_str("HostUrl=");
            marker.push_str(origin);
            marker.push_str("\r\n");
        }
        fs::write(stream(destination), marker)
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod platform {
    use std::{io, path::Path};

    // Linux desktops have no system-wide download marker that launchers enforce.
    pub fn inherit(_source: &Path, _destination: &Path) -> io::Result<()> {
        Ok(())
    }

    pub fn mark_downloaded(_destination: &Path, _origin: Option<&str>) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn removing_quarantine_leaves_other_attributes_and_link_targets_alone() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("download");
        let link = dir.path().join("link");
        std::fs::write(&target, b"x").unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        mark_downloaded(&target, None).unwrap();
        remove_quarantine(&link).unwrap();
        assert!(
            xattr::get(&target, "com.apple.quarantine")
                .unwrap()
                .is_some()
        );
        xattr::set(&target, "user.dotdir_test", b"keep").unwrap();
        remove_quarantine(&target).unwrap();
        remove_quarantine(&target).unwrap();
        assert!(
            xattr::get(&target, "com.apple.quarantine")
                .unwrap()
                .is_none()
        );
        assert_eq!(
            xattr::get(&target, "user.dotdir_test").unwrap().unwrap(),
            b"keep"
        );
    }

    #[test]
    fn inherit_copies_quarantine_and_mark_adds_it() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("download.zip");
        let copy = dir.path().join("copy.bin");
        let fresh = dir.path().join("fresh.bin");
        for path in [&source, &copy, &fresh] {
            std::fs::write(path, b"x").unwrap();
        }
        xattr::set(&source, "com.apple.quarantine", b"0083;0;Test;").unwrap();
        inherit(&source, &copy).unwrap();
        assert_eq!(
            xattr::get(&copy, "com.apple.quarantine")
                .unwrap()
                .as_deref(),
            Some(&b"0083;0;Test;"[..])
        );
        mark_downloaded(&fresh, None).unwrap();
        assert!(
            xattr::get(&fresh, "com.apple.quarantine")
                .unwrap()
                .is_some()
        );
    }
}
