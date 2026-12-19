//! Darwin packs many names and their stat fields into one syscall. Only
//! regular files have the layout we need. Mount points, links and special
//! files retain the ordinary path-based metadata semantics.
use super::{EntryInfo, EntryKind, from_metadata};
use crate::copy::CancelToken;
use std::{
    ffi::OsStr,
    fs,
    os::{
        fd::AsRawFd,
        unix::{ffi::OsStrExt, fs::OpenOptionsExt},
    },
    path::Path,
};

// sys/attr.h. ATTR_CMN_ERROR is returned immediately after attribute_set_t.
const ERROR: u32 = 0x20000000;
const COMMON: u32 = libc::ATTR_CMN_RETURNED_ATTRS
    | ERROR
    | libc::ATTR_CMN_NAME
    | libc::ATTR_CMN_OBJTYPE
    | libc::ATTR_CMN_MODTIME
    | libc::ATTR_CMN_ACCESSMASK;
const FILE: u32 = libc::ATTR_FILE_LINKCOUNT | libc::ATTR_FILE_DATALENGTH;
const VREG: u32 = 1;

/// No record is published until the scan succeeds. Unsupported filesystems,
/// missing names and malformed buffers cause a fresh portable scan.
pub(super) fn read(path: &Path, cancel: &CancelToken) -> Option<Vec<EntryInfo>> {
    let directory = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    let mut attributes = libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: COMMON,
        volattr: 0,
        dirattr: 0,
        fileattr: FILE,
        forkattr: 0,
    };
    let mut buffer = vec![0u8; 64 * 1024];
    let mut entries = Vec::new();
    loop {
        if cancel.is_cancelled() {
            return None;
        }
        // SAFETY: the descriptor stays open, both pointers are valid for
        // the call and the supplied capacity is the writable byte length.
        let count = unsafe {
            libc::getattrlistbulk(
                directory.as_raw_fd(),
                (&raw mut attributes).cast(),
                buffer.as_mut_ptr().cast(),
                buffer.len(),
                libc::FSOPT_PACK_INVAL_ATTRS.into(),
            )
        };
        match count {
            -1 => return None,
            0 => return Some(entries),
            _ => {}
        }
        let mut batch = buffer.as_slice();
        for _ in 0..count {
            let length = u32::from_ne_bytes(field(batch, 0)?) as usize;
            let (row, rest) = batch.split_at_checked(length)?;
            batch = rest;
            let name = filename(row)?;
            let entry = if let Some(info) = regular(row, name) {
                info
            } else {
                let full = path.join(name);
                let meta = fs::symlink_metadata(&full).ok()?;
                from_metadata(name.to_owned(), &full, meta)
            };
            entries.push(entry);
        }
    }
}

// Darwin packs attributes on four-byte boundaries, including off_t and timespec.
// Decode native-endian bytes without constructing potentially unaligned references.
fn field<const N: usize>(row: &[u8], offset: usize) -> Option<[u8; N]> {
    row.get(offset..offset + N)?.try_into().ok()
}

fn filename(row: &[u8]) -> Option<&OsStr> {
    // length, five returned masks, error, attrreference_t (relative to itself)
    let common = u32::from_ne_bytes(field(row, 4)?);
    if common & libc::ATTR_CMN_NAME == 0 || u32::from_ne_bytes(field(row, 24)?) != 0 {
        return None;
    }
    let offset = 28 + usize::try_from(i32::from_ne_bytes(field(row, 28)?)).ok()?;
    let len = u32::from_ne_bytes(field(row, 32)?) as usize;
    let bytes = row.get(offset..offset + len)?.strip_suffix(&[0])?;
    if bytes.is_empty()
        || matches!(bytes, b"." | b"..")
        || bytes.contains(&0)
        || bytes.contains(&b'/')
    {
        return None;
    }
    Some(OsStr::from_bytes(bytes))
}

// FSOPT_PACK_INVAL_ATTRS preserves offsets even when an attribute is absent.
// After the name reference come objtype (36), timespec (40), access mask
// (56), file link count (60) and data fork length (64). Check both masks
// before using any of those fields.
fn regular(row: &[u8], name: &OsStr) -> Option<EntryInfo> {
    if u32::from_ne_bytes(field(row, 4)?) & COMMON != COMMON
        || u32::from_ne_bytes(field(row, 16)?) & FILE != FILE
        || u32::from_ne_bytes(field(row, 36)?) != VREG
    {
        return None;
    }
    let secs = i64::from_ne_bytes(field(row, 40)?);
    let nanos = i64::from_ne_bytes(field(row, 48)?);
    if !(0..1_000_000_000).contains(&nanos) {
        return None;
    }
    let mtime_ms = if secs < 0 {
        0.
    } else {
        std::time::Duration::new(secs as u64, nanos as u32).as_secs_f64() * 1000.
    };
    Some(EntryInfo {
        file_name: name.to_owned(),
        name: name.to_string_lossy().into_owned(),
        kind: EntryKind::File,
        mode: (u32::from_ne_bytes(field(row, 56)?) & 0o7777) | u32::from(libc::S_IFREG),
        nlink: u32::from_ne_bytes(field(row, 60)?),
        size: u64::from_ne_bytes(field(row, 64)?) as f64,
        mtime_ms,
        hidden: name.as_bytes().starts_with(b"."),
        link_target: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};

    #[test]
    fn bulk_matches_portable_across_batches() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path();
        let file = path.join("русский 中文.txt");
        fs::write(&file, b"contents").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o751)).unwrap();
        fs::hard_link(&file, path.join(".hidden")).unwrap();
        fs::create_dir(path.join("folder")).unwrap();
        symlink("folder", path.join("dir-link")).unwrap();
        symlink(&file, path.join("file-link")).unwrap();
        symlink("absent", path.join("broken")).unwrap();
        for n in 0..1050 {
            fs::File::create(path.join(format!("entry-{n}"))).unwrap();
        }
        let token = CancelToken::new();
        let mut bulk = read(path, &token).unwrap();
        let mut portable = super::super::portable_entries(path, &token).unwrap();
        for rows in [&mut bulk, &mut portable] {
            rows.sort_by(|a, b| a.file_name.cmp(&b.file_name));
        }
        assert_eq!(bulk.len(), portable.len());
        for (a, b) in bulk.iter().zip(&portable) {
            assert_eq!(a, b);
        }
        token.cancel();
        assert!(super::super::entries_cancellable(path.to_str().unwrap(), &token).is_err());
    }

    #[test]
    fn invalid_records_do_not_produce_paths() {
        let mut row = [0u8; 80];
        row[4..8].copy_from_slice(&COMMON.to_ne_bytes());
        row[28..32].copy_from_slice(&44u32.to_ne_bytes());
        row[32..36].copy_from_slice(&4u32.to_ne_bytes());
        row[72..76].copy_from_slice(b"bad\0");
        assert_eq!(filename(&row), Some(OsStr::new("bad")));
        let name = filename(&row).unwrap();
        assert!(regular(&row, name).is_none());
        row[16..20].copy_from_slice(&FILE.to_ne_bytes());
        row[36..40].copy_from_slice(&VREG.to_ne_bytes());
        row[64..72].copy_from_slice(&123u64.to_ne_bytes());
        assert_eq!(regular(&row, filename(&row).unwrap()).unwrap().size, 123.);
        assert!(filename(&row[..74]).is_none());
        row[72..76].copy_from_slice(b"../\0");
        assert!(filename(&row).is_none());
        row[28..32].copy_from_slice(&(-3i32).to_ne_bytes());
        assert!(filename(&row).is_none());
    }
}
