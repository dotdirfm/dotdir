use crate::{
    archive::{Location, PREVIEW_LIMIT, SourceStamp, VirtualFile},
    document::{self, ContentHash, DiskRevision},
    filesystems::{Filesystems, RemoteDocument},
    media::image_format,
};
use anyhow::{Context as _, Result, ensure};
use dotdir_core::copy::CancelToken;
use dotdir_image_viewer::StillFormat;
use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    sync::{Arc, Mutex},
};

use crate::viewer_presentation::Presentation;

pub const PAGE_BYTES: u64 = 64 * 1024;

pub enum OpenedFile {
    Presentation(Presentation),
    Text {
        codec: crate::encoding::Codec,
        forced_text: bool,
        text: String,
        hash: ContentHash,
        disk_revision: Option<DiskRevision>,
        remote_edit: Option<RemoteDocument>,
    },
    Hex(HexFile),
    Media(StillFormat, Vec<u8>),
}

pub struct HexFile {
    pub source: ByteSource,
    pub stamp: Option<SourceStamp>,
}

#[derive(Clone)]
pub enum ByteSource {
    Local { file: Arc<Mutex<File>>, len: u64 },
    Virtual(VirtualFile),
}

impl ByteSource {
    pub fn len(&self) -> u64 {
        match self {
            Self::Local { len, .. } => *len,
            Self::Virtual(file) => file.len(),
        }
    }

    pub fn read(&self, offset: u64, count: u64) -> Result<Vec<u8>> {
        let count = self.len().saturating_sub(offset).min(count);
        let mut bytes = vec![0; usize::try_from(count)?];
        if bytes.is_empty() {
            return Ok(bytes);
        }
        fn read_at(input: &mut (impl Read + Seek), offset: u64, bytes: &mut [u8]) -> Result<()> {
            input.seek(SeekFrom::Start(offset))?;
            input.read_exact(bytes)?;
            Ok(())
        }
        match self {
            Self::Local { file, .. } => read_at(&mut *file.lock().unwrap(), offset, &mut bytes)?,
            Self::Virtual(file) => read_at(&mut file.clone(), offset, &mut bytes)?,
        }
        Ok(bytes)
    }
}

fn is_binary(bytes: &[u8], complete: bool) -> bool {
    bytes.iter().any(|&byte| byte == 0)
        || std::str::from_utf8(bytes).is_err_and(|error| complete || error.error_len().is_some())
}

#[cfg(test)]
pub fn open(
    path: &Location,
    readonly: bool,
    mode: Presentation,
    filesystems: &Filesystems,
) -> Result<OpenedFile> {
    open_encoded(path, readonly, mode, filesystems, None)
}
pub fn open_encoded(
    path: &Location,
    readonly: bool,
    mode: Presentation,
    filesystems: &Filesystems,
    encoding: Option<&str>,
) -> Result<OpenedFile> {
    open_with(path, readonly, mode, filesystems, encoding, None)
}
pub fn open_with(
    path: &Location,
    readonly: bool,
    mode: Presentation,
    filesystems: &Filesystems,
    encoding: Option<&str>,
    probe: Option<&mut dyn FnMut(&HexFile, &[u8]) -> Result<Option<OpenedFile>>>,
) -> Result<OpenedFile> {
    let force_bytes = mode.bytes().is_some();
    let force_text = readonly && mode == Presentation::Text;
    if probe.is_none()
        && !force_bytes
        && !force_text
        && readonly
        && path.local().is_none()
        && let Some(format) = image_format(path)
    {
        return Ok(OpenedFile::Media(format, path.read_preview(filesystems)?));
    }
    let disk_revision = if force_bytes {
        None
    } else {
        path.host_path().map(document::disk_revision)
    };
    let mut remote_edit = None;
    let file = if let Some(path) = path.local() {
        let file = File::open(path)?;
        let metadata = file.metadata()?;
        ensure!(metadata.is_file(), "Expected a regular file");
        HexFile {
            stamp: Some(SourceStamp::from_file(&file)?),
            source: ByteSource::Local {
                file: Arc::new(Mutex::new(file)),
                len: metadata.len(),
            },
        }
    } else if let Location::Provider(path) = path
        && !force_bytes
        && filesystems.can_edit_remote(path)
    {
        let (file, edit) = filesystems.open_remote_document(path, &CancelToken::new())?;
        remote_edit = edit;
        HexFile {
            stamp: None,
            source: ByteSource::Virtual(VirtualFile::streaming(file.reader, file.size)),
        }
    } else {
        HexFile {
            stamp: None,
            source: ByteSource::Virtual(path.open_seekable(filesystems, &CancelToken::new())?),
        }
    };
    let len = file.source.len();
    let mut sample = None;
    if let Some(probe) = probe {
        let bytes = file.source.read(0, PAGE_BYTES)?;
        if let Some(opened) = probe(&file, &bytes)? {
            // Keep the already-open source and its file identity for byte views.
            return Ok(match opened {
                OpenedFile::Presentation(Presentation::Dump | Presentation::Hex) => {
                    OpenedFile::Hex(file)
                }
                other => other,
            });
        }
        sample = Some(bytes);
    }
    if force_bytes {
        return Ok(OpenedFile::Hex(file));
    }
    if (path.local().is_some() || encoding.is_some()) && len <= PREVIEW_LIMIT {
        let prefix = file.source.read(0, 3)?;
        let fallback =
            crate::encoding::Codec::named(encoding.unwrap_or("utf8")).unwrap_or_default();
        let codec = crate::encoding::Codec::detect(&prefix, fallback);
        if codec != Default::default() || encoding.is_some() {
            let bytes = file.source.read(0, len)?;
            if let Ok(text) = codec.decode(&bytes)
                && !text.contains('\0')
            {
                return Ok(OpenedFile::Text {
                    codec,
                    forced_text: force_text,
                    hash: ContentHash::new(&bytes),
                    text,
                    disk_revision,
                    remote_edit,
                });
            }
        }
    }
    if force_text && len <= PREVIEW_LIMIT {
        let bytes = file.source.read(0, len)?;
        return Ok(OpenedFile::Text {
            codec: Default::default(),
            forced_text: true,
            hash: ContentHash::new(&bytes),
            text: String::from_utf8_lossy(&bytes).into_owned(),
            disk_revision,
            remote_edit,
        });
    }
    let sample = match sample {
        Some(bytes) => bytes,
        None => file.source.read(0, PAGE_BYTES)?,
    };
    let known_binary = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ["bin", "exe", "dll", "so", "dylib", "o", "obj"]
                .iter()
                .any(|name| name.eq_ignore_ascii_case(ext))
        });
    let known_binary = known_binary
        && !(len <= PAGE_BYTES
            && std::str::from_utf8(&sample)
                .ok()
                .is_some_and(crate::detection::structured_text));
    if known_binary || is_binary(&sample, len <= PAGE_BYTES) || (readonly && len > PREVIEW_LIMIT) {
        return Ok(OpenedFile::Hex(file));
    }
    if len > PREVIEW_LIMIT {
        // A binary file can begin with a long ASCII header. A sample taken at
        // an arbitrary offset may start or end inside a UTF-8 code point.
        for offset in [len / 2, len - PAGE_BYTES] {
            let sample = file.source.read(offset, PAGE_BYTES)?;
            let continuation = sample
                .iter()
                .take(3)
                .take_while(|&&byte| byte & 0xc0 == 0x80)
                .count();
            if is_binary(&sample[continuation..], false) {
                return Ok(OpenedFile::Hex(file));
            }
        }
        if path.local().is_some() {
            anyhow::bail!(
                "File exceeds the 16 MiB text editor limit. Use Edit as Hex to edit bytes."
            );
        }
        anyhow::bail!("File exceeds the 16 MiB text editor limit. Use F3 to preview it.");
    }
    let bytes = if len <= PAGE_BYTES {
        sample
    } else {
        file.source.read(0, len)?
    };
    if is_binary(&bytes, true) {
        Ok(OpenedFile::Hex(file))
    } else {
        ensure!(
            readonly || !matches!(path, Location::Provider(_)) || remote_edit.is_some(),
            "The remote server did not provide a usable ETag for editing. Use F3 to preview the object."
        );
        Ok(OpenedFile::Text {
            codec: Default::default(),
            forced_text: false,
            hash: ContentHash::new(&bytes),
            text: String::from_utf8(bytes)?,
            disk_revision,
            remote_edit,
        })
    }
}

#[derive(Clone, Copy)]
pub struct ByteEdit {
    pub before: u8,
    pub after: u8,
}

struct EditRun {
    offset: u64,
    before: Vec<u8>,
    after: Vec<u8>,
}

impl EditRun {
    fn contiguous(edits: &BTreeMap<u64, ByteEdit>) -> Vec<Self> {
        let mut runs: Vec<Self> = Vec::new();
        for (&offset, edit) in edits {
            if let Some(run) = runs.last_mut()
                && offset - run.offset == run.after.len() as u64
            {
                run.before.push(edit.before);
                run.after.push(edit.after);
            } else {
                runs.push(Self {
                    offset,
                    before: vec![edit.before],
                    after: vec![edit.after],
                });
            }
        }
        runs
    }
}

pub fn save(
    path: &Path,
    stamp: &SourceStamp,
    edits: &BTreeMap<u64, ByteEdit>,
) -> Result<SourceStamp> {
    let _awake = crate::power::file_operation();
    let _guard = crate::operations::LOCAL_SAVE_LOCK.lock().unwrap();
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1); // FILE_SHARE_READ
    }
    let mut file = options.open(path)?;
    #[cfg(unix)]
    file.try_lock()
        .map_err(|error| anyhow::anyhow!("Could not lock the file for saving: {error}"))?;
    let check = |file: &File| -> Result<()> {
        ensure!(
            SourceStamp::from_file(file)? == *stamp,
            "File changed on disk. Your edits are still open."
        );
        Ok(())
    };
    check(&file)?;
    let len = file.metadata()?.len();
    let runs = EditRun::contiguous(edits);
    let mut original = Vec::new();
    for run in &runs {
        ensure!(
            run.offset <= len && run.before.len() as u64 <= len - run.offset,
            "Edit extends beyond the end of the file"
        );
        original.resize(run.before.len(), 0);
        file.seek(SeekFrom::Start(run.offset))?;
        file.read_exact(&mut original)?;
        ensure!(
            original == run.before,
            "File changed on disk. Your edits are still open."
        );
    }
    stamp.check(path)?;
    let mut written = 0;
    let result = (|| -> Result<()> {
        for run in &runs {
            file.seek(SeekFrom::Start(run.offset))?;
            written += 1; // write_all can fail after a partial write
            file.write_all(&run.after)?;
        }
        file.sync_data()?;
        Ok(())
    })();
    if let Err(error) = result {
        let rollback = (|| -> Result<()> {
            for run in &runs[..written] {
                file.seek(SeekFrom::Start(run.offset))?;
                file.write_all(&run.before)?;
            }
            file.sync_data()?;
            Ok(())
        })();
        if let Err(rollback) = rollback {
            return Err(error.context(crate::tr!(
                "hex-file-save-save-failed-and-could-not-restore",
                rollback = rollback.to_string()
            )));
        }
        return Err(error.context("Save failed. The affected bytes were restored."));
    }
    // Windows may finalize the modification time when the last write handle closes.
    drop(file);
    let saved = SourceStamp::from_path(path)
        .context("Bytes were saved, but the file could not be reopened")?;
    ensure!(
        stamp.same_file(&saved),
        "The file was replaced while saving. Your edits are still open."
    );
    Ok(saved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::SeekFrom;

    #[test]
    fn automatic_archive_view_keeps_bytes_and_explicit_archive_still_mounts() {
        let temp = tempfile::tempdir().unwrap();
        let fs = Filesystems::new(Default::default());
        let catalog = crate::configuration::Catalog::builtin();
        for name in ["game.zip", "game.jsdos"] {
            let file = temp.path().join(name);
            let bytes = b"PK\x03\x04abcdefgh";
            std::fs::write(&file, bytes).unwrap();
            let path = Location::Local(file);
            let view = |mode| {
                open_with(
                    &path,
                    true,
                    mode,
                    &fs,
                    None,
                    Some(&mut |source, sample| {
                        catalog
                            .hint(path.name_path(), sample, true, &[])
                            .open(&path, source, sample, mode, false)
                    }),
                )
                .unwrap()
            };
            let OpenedFile::Hex(file) = view(Presentation::Auto) else {
                panic!("expected byte viewer")
            };
            assert_eq!(file.source.read(0, 12).unwrap(), bytes);
            assert!(matches!(
                view(Presentation::Archive),
                OpenedFile::Presentation(Presentation::Archive)
            ));
        }
    }

    #[test]
    fn presentation_overrides_preserve_raw_bytes_and_editor_detection() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("Sample.PNG");
        let raw = [0x89, b'P', b'N', b'G', 0];
        std::fs::write(&file, raw).unwrap();
        assert_eq!(Presentation::file_type(&file), ".png");
        let path = Location::Local(file);
        let fs = Filesystems::new(Default::default());
        let OpenedFile::Text {
            forced_text: true,
            text,
            ..
        } = open(&path, true, Presentation::Text, &fs).unwrap()
        else {
            panic!("expected read-only text")
        };
        assert_eq!(text, String::from_utf8_lossy(&raw));
        for mode in [Presentation::Hex, Presentation::Dump] {
            let OpenedFile::Hex(hex) = open(&path, true, mode, &fs).unwrap() else {
                panic!("expected bytes")
            };
            assert_eq!(hex.source.read(0, 5).unwrap(), raw);
        }
        assert!(matches!(
            open(&path, false, Presentation::Auto, &fs).unwrap(),
            OpenedFile::Hex(_)
        ));
    }

    #[test]
    fn reads_and_saves_small_ranges_above_four_gib() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large.bin");
        let offset = 5 * 1024 * 1024 * 1024 + 7;
        let len = offset + 3;
        let mut file = File::create(&path).unwrap();
        // On Windows, mark the fixture sparse before extending it.
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            unsafe extern "system" {
                fn DeviceIoControl(
                    handle: *mut std::ffi::c_void,
                    control: u32,
                    input: *mut std::ffi::c_void,
                    input_len: u32,
                    output: *mut std::ffi::c_void,
                    output_len: u32,
                    written: *mut u32,
                    overlapped: *mut std::ffi::c_void,
                ) -> i32;
            }
            let null = std::ptr::null_mut();
            let mut written = 0;
            let ok = unsafe {
                DeviceIoControl(
                    file.as_raw_handle(),
                    0x900c4,
                    null,
                    0,
                    null,
                    0,
                    &mut written,
                    null,
                )
            };
            assert_ne!(ok, 0, "{}", std::io::Error::last_os_error());
        }
        file.set_len(len).unwrap();
        file.seek(SeekFrom::Start(offset)).unwrap();
        file.write_all(&[0xab, 0xcd, 0xef]).unwrap();
        drop(file);
        let OpenedFile::Hex(hex) = open(
            &Location::from(path.clone()),
            false,
            Presentation::Auto,
            &Filesystems::new(Default::default()),
        )
        .unwrap() else {
            panic!("expected hex");
        };
        assert_eq!(hex.source.len(), len);
        assert_eq!(hex.source.read(offset, 32).unwrap(), [0xab, 0xcd, 0xef]);
        let edits = BTreeMap::from([
            (
                offset,
                ByteEdit {
                    before: 0xab,
                    after: 0x42,
                },
            ),
            (
                offset + 1,
                ByteEdit {
                    before: 0xcd,
                    after: 0x43,
                },
            ),
        ]);
        let stamp = save(&path, hex.stamp.as_ref().unwrap(), &edits).unwrap();
        assert_eq!(
            hex.source.read(offset - 1, 32).unwrap(),
            [0, 0x42, 0x43, 0xef]
        );
        assert_eq!(std::fs::metadata(&path).unwrap().len(), len);
        let stale = BTreeMap::from([(
            offset + 2,
            ByteEdit {
                before: 0,
                after: 0xee,
            },
        )]);
        assert!(save(&path, &stamp, &stale).is_err());
        assert_eq!(hex.source.read(offset, 32).unwrap(), [0x42, 0x43, 0xef]);
        assert!(save(&path, hex.stamp.as_ref().unwrap(), &edits).is_err());
        let second = BTreeMap::from([(
            offset + 2,
            ByteEdit {
                before: 0xef,
                after: 0xee,
            },
        )]);
        save(&path, &stamp, &second).unwrap();
        assert_eq!(hex.source.read(offset, 32).unwrap(), [0x42, 0x43, 0xee]);
    }

    #[test]
    fn text_detection_handles_nuls_and_split_utf8() {
        assert!(!is_binary(b"hello\n", true));
        assert!(is_binary(b"hello\0", true));
        assert!(!is_binary(b"hello\xe2\x82", false));
        assert!(is_binary(b"hello\xe2\x82", true));
        assert!(is_binary(b"hello\xff", false));
    }
}
