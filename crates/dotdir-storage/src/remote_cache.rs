//! Disposable local copies of small remote archives.
use crate::{
    archive::VirtualFile,
    filesystems::{Filesystems, ProviderPath},
};
use anyhow::{Context, Result, ensure};
use dotdir_core::copy::CancelToken;
use dotdir_remote::ObjectVersion;
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const CACHE_DIRECTORY: &str = "remote-archives";
const CACHE_LIMIT: u64 = 512 * 1024 * 1024;
const COPY_BLOCK: usize = 64 * 1024;

pub fn open(
    filesystems: &Filesystems,
    path: &ProviderPath,
    limit: u64,
    cancel: &CancelToken,
) -> Result<Option<VirtualFile>> {
    if limit == 0 || cancel.is_cancelled() {
        return Ok(None);
    }
    let Some(version) = filesystems.upload_version(path, cancel)? else {
        return Ok(None);
    };
    if version.directory || version.size == 0 || version.size > limit || version.size > CACHE_LIMIT
    {
        return Ok(None);
    }
    // A cache cannot detect changes reliably without some server identity.
    if version.etag.is_empty() && version.modified_ms == 0 {
        return Ok(None);
    }

    let root = cache_root(filesystems);
    let identity = filesystems
        .remote_identity(path)
        .unwrap_or_else(|| path.to_string());
    let cache = generation_path(&root, &identity, &version)?;
    if let Ok(file) = VirtualFile::local(&cache)
        && file.len() == version.size
    {
        touch(&cache);
        return Ok(Some(file));
    }

    let file = filesystems.open_remote_snapshot(path, &version, cancel)?;
    ensure!(
        file.size == version.size,
        "Remote archive changed while opening"
    );
    ensure_root(&root)?;
    let snapshot = download(&cache, &version, file.reader, cancel, || {
        filesystems.upload_version(path, cancel)
    })?;
    prune(&root, CACHE_LIMIT);
    Ok(Some(snapshot))
}

// The immutable file name binds the data to both the connection and the
// server revision. There is no separate metadata file to publish or race.
fn generation_path(root: &Path, identity: &str, version: &ObjectVersion) -> Result<PathBuf> {
    let key = Sha256::digest(serde_json::to_vec(&(identity, version))?);
    Ok(root.join(format!("v2-{key:x}.bin")))
}

fn download(
    cache: &Path,
    version: &ObjectVersion,
    mut reader: impl Read,
    cancel: &CancelToken,
    current_version: impl FnOnce() -> Result<Option<ObjectVersion>>,
) -> Result<VirtualFile> {
    let mut temporary = tempfile::Builder::new()
        .prefix(".remote-archive-")
        .tempfile_in(cache.parent().context("Missing archive cache directory")?)
        .context("Creating the remote archive cache")?;
    let mut remaining = version.size;
    let mut buffer = [0; COPY_BLOCK];
    while remaining > 0 {
        ensure!(!cancel.is_cancelled(), "Remote archive download cancelled");
        let count = reader.read(&mut buffer[..remaining.min(COPY_BLOCK as u64) as usize])?;
        ensure!(count > 0, "Remote archive changed while downloading");
        temporary.write_all(&buffer[..count])?;
        remaining -= count as u64;
    }
    drop(reader);
    temporary.as_file().sync_all()?;
    // Some providers implement open_snapshot as an ordinary read.
    ensure!(
        current_version()?.as_ref() == Some(version),
        "Remote archive changed while downloading"
    );
    ensure!(!cancel.is_cancelled(), "Remote archive download cancelled");
    // Open before publication so a concurrent prune cannot strand this reader.
    let snapshot = VirtualFile::local(temporary.path())?;
    temporary
        .persist(cache)
        .map_err(|error| error.error)
        .context("Saving the remote archive cache")?;
    Ok(snapshot)
}

fn cache_root(filesystems: &Filesystems) -> PathBuf {
    env::var_os("DOTDIR_REMOTE_ARCHIVE_CACHE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let configured = filesystems.remote_archive_cache_dir();
            if configured.as_os_str().is_empty() {
                env::temp_dir().join("dotdir").join(CACHE_DIRECTORY)
            } else {
                configured.to_owned()
            }
        })
}

fn ensure_root(root: &Path) -> Result<()> {
    fs::create_dir_all(root).context("Creating the remote archive cache folder")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(root, fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

fn touch(path: &Path) {
    if let Ok(file) = OpenOptions::new().write(true).open(path) {
        let _ = file.set_modified(SystemTime::now());
    }
}

fn prune(root: &Path, limit: u64) {
    let Ok(directory) = fs::read_dir(root) else {
        return;
    };
    let mut files = directory
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            // Restrict eviction to current and legacy cache entries.
            if path.extension()?.to_str()? != "bin" {
                return None;
            }
            let stem = path.file_stem()?.to_str()?;
            let hash = stem.strip_prefix("v2-").unwrap_or(stem);
            if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            let metadata = entry.metadata().ok()?;
            metadata.is_file().then_some((path, metadata))
        })
        .map(|(path, metadata)| {
            (
                metadata.modified().unwrap_or(UNIX_EPOCH),
                metadata.len(),
                path,
            )
        })
        .collect::<Vec<_>>();
    let mut total = files.iter().map(|(_, size, _)| *size).sum::<u64>();
    if total <= limit {
        return;
    }
    files.sort_by_key(|(modified, _, _)| *modified);
    for (_, size, path) in files {
        if total <= limit {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(size);
            if path.file_stem().is_some_and(|s| s.len() == 64) {
                let _ = fs::remove_file(path.with_extension("json"));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(etag: &str) -> ObjectVersion {
        ObjectVersion {
            etag: etag.into(),
            modified_ms: 1234,
            size: 4,
            directory: false,
        }
    }

    fn contents(mut file: VirtualFile) -> Vec<u8> {
        let mut bytes = vec![];
        file.read_to_end(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn short_cancelled_and_changed_downloads_publish_nothing() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let v = version("one");
        let path = generation_path(dir.path(), "connection", &v)?;
        let cancel = CancelToken::new();
        assert!(download(&path, &v, &b"x"[..], &cancel, || Ok(Some(v.clone()))).is_err());
        assert!(
            download(&path, &v, &b"data"[..], &cancel, || Ok(Some(version(
                "two"
            ))))
            .is_err()
        );
        assert!(
            download(&path, &v, &b"data"[..], &cancel, || {
                cancel.cancel();
                Ok(Some(v.clone()))
            })
            .is_err()
        );
        assert_eq!(dir.path().read_dir()?.count(), 0);
        Ok(())
    }

    #[test]
    fn concurrent_publication_isolates_equal_size_revisions_and_readers() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let first = version("one");
        let second = version("two");
        let old = generation_path(dir.path(), "connection", &first)?;
        let new = generation_path(dir.path(), "connection", &second)?;
        assert_ne!(
            old,
            generation_path(dir.path(), "other connection", &first)?
        );
        assert_ne!(old, new);
        let cancel = CancelToken::new();
        let reader = download(&old, &first, &b"aaaa"[..], &cancel, || {
            Ok(Some(first.clone()))
        })?;
        let barrier = std::sync::Barrier::new(3);
        std::thread::scope(|scope| {
            for _ in 0..2 {
                scope.spawn(|| {
                    let result = download(&new, &second, &b"bbbb"[..], &cancel, || {
                        barrier.wait();
                        barrier.wait();
                        Ok(Some(second.clone()))
                    })
                    .unwrap();
                    assert_eq!(contents(result), b"bbbb");
                });
            }
            barrier.wait();
            let visible = new.exists();
            let original = fs::read(&old);
            barrier.wait();
            assert!(!visible);
            assert_eq!(original.unwrap(), b"aaaa");
        });
        assert_eq!(fs::read(&new)?, b"bbbb");
        fs::File::options()
            .write(true)
            .open(&old)?
            .set_modified(UNIX_EPOCH)?;
        let unrelated = dir.path().join("unrelated.bin");
        fs::write(&unrelated, b"keep")?;
        prune(dir.path(), second.size);
        assert!(!old.exists());
        assert_eq!(contents(reader), b"aaaa");
        assert_eq!(fs::read(&new)?, b"bbbb");
        assert_eq!(fs::read(unrelated)?, b"keep");
        Ok(())
    }
}
