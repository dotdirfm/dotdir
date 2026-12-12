//! Disposable local copies of small remote archives.
use crate::{
    archive::VirtualFile,
    filesystems::{Filesystems, ProviderPath},
};
use anyhow::{Context, Result, ensure};
use dotdir_core::copy::CancelToken;
use dotdir_remote::ObjectVersion;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    env,
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

const CACHE_DIRECTORY: &str = "remote-archives";
const CACHE_LIMIT: u64 = 512 * 1024 * 1024;
const COPY_BLOCK: usize = 64 * 1024;
static NEXT_TEMPORARY: AtomicU64 = AtomicU64::new(0);

#[derive(Serialize, Deserialize)]
struct Entry {
    path: String,
    size: u64,
    etag: String,
    modified_ms: u64,
}

pub(crate) fn open(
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
    let key = format!("{:x}", Sha256::digest(identity.as_bytes()));
    let cache = root.join(format!("{key}.bin"));
    let meta = root.join(format!("{key}.json"));
    if let Some(entry) = read_entry(&meta)
        && entry_matches(&entry, path, &version)
        && fs::metadata(&cache).is_ok_and(|metadata| metadata.len() == version.size)
        && let Ok(file) = VirtualFile::local(&cache)
    {
        touch(&cache);
        return Ok(Some(file));
    }

    let file = filesystems.open_remote(path, cancel)?;
    ensure!(
        file.size == version.size,
        "Remote archive changed while opening"
    );
    ensure_root(&root)?;
    let mut temporary = tempfile::Builder::new()
        .prefix(".remote-archive-")
        .tempfile_in(&root)
        .context("Creating the remote archive cache")?;
    let mut reader = file.reader;
    let mut remaining = file.size;
    let mut buffer = [0; COPY_BLOCK];
    while remaining > 0 {
        ensure!(!cancel.is_cancelled(), "Remote archive download cancelled");
        let count = reader.read(&mut buffer[..remaining.min(COPY_BLOCK as u64) as usize])?;
        ensure!(count > 0, "Remote archive changed while downloading");
        temporary.write_all(&buffer[..count])?;
        remaining -= count as u64;
    }
    temporary.as_file().sync_all()?;
    if cache.exists() {
        let _ = fs::remove_file(&cache);
    }
    temporary
        .persist(&cache)
        .map_err(|error| error.error)
        .context("Saving the remote archive cache")?;
    touch(&cache);
    write_entry(
        &meta,
        &Entry {
            path: path.to_string(),
            size: version.size,
            etag: version.etag,
            modified_ms: version.modified_ms,
        },
    );
    prune(&root);
    Ok(Some(VirtualFile::local(&cache)?))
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

fn entry_matches(entry: &Entry, path: &ProviderPath, version: &ObjectVersion) -> bool {
    entry.path == path.to_string()
        && entry.size == version.size
        && entry.etag == version.etag
        && entry.modified_ms == version.modified_ms
}

fn read_entry(path: &Path) -> Option<Entry> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn write_entry(path: &Path, entry: &Entry) {
    let Ok(bytes) = serde_json::to_vec(entry) else {
        return;
    };
    let temporary = path.with_extension(format!(
        "json.tmp-{}-{}",
        std::process::id(),
        NEXT_TEMPORARY.fetch_add(1, Ordering::Relaxed)
    ));
    if fs::write(&temporary, bytes).is_err() {
        return;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600));
    }
    if fs::rename(&temporary, path).is_err() {
        let _ = fs::remove_file(&temporary);
    }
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

fn prune(root: &Path) {
    let Ok(directory) = fs::read_dir(root) else {
        return;
    };
    let mut files = directory
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            (path.extension().and_then(|ext| ext.to_str()) == Some("bin"))
                .then(|| entry.metadata().ok().map(|metadata| (path, metadata)))
                .flatten()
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
    if total <= CACHE_LIMIT {
        return;
    }
    files.sort_by_key(|(modified, _, _)| *modified);
    for (_, size, path) in files {
        if total <= CACHE_LIMIT {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(size);
            let _ = fs::remove_file(path.with_extension("json"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_metadata_must_match_the_remote_version() {
        let directory = tempfile::tempdir().unwrap();
        let path = ProviderPath::parse("ftp://fixture/archive.zip")
            .unwrap()
            .unwrap();
        let version = ObjectVersion {
            etag: "\"one\"".into(),
            modified_ms: 1234,
            size: 4096,
            directory: false,
        };
        let meta = directory.path().join("entry.json");
        write_entry(
            &meta,
            &Entry {
                path: path.to_string(),
                size: version.size,
                etag: version.etag.clone(),
                modified_ms: version.modified_ms,
            },
        );
        let entry = read_entry(&meta).unwrap();
        assert!(entry_matches(&entry, &path, &version));
        assert!(!entry_matches(
            &entry,
            &path,
            &ObjectVersion {
                etag: "\"two\"".into(),
                ..version.clone()
            }
        ));
        assert!(!entry_matches(
            &entry,
            &ProviderPath::parse("ftp://fixture/other.zip")
                .unwrap()
                .unwrap(),
            &version
        ));
    }
}
