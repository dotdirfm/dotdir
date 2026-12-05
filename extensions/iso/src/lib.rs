//! Read-only ISO 9660. Keep file extents seekable, including inside other archives.
use anyhow::{Context, Result, ensure};
use dotdir_archive_api::*;
use std::{
    collections::{BTreeMap, HashSet},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
#[derive(Debug)]
pub struct Iso;
pub static ISO: Iso = Iso;
#[derive(Debug)]
struct Disc {
    source: VirtualFile,
    entries: BTreeMap<PathBuf, (bool, u64, u64)>,
}
fn extent(record: &[u8]) -> Result<(u64, u64)> {
    ensure!(
        record.len() >= 34 && record[26] == 0 && record[27] == 0 && record[25] & 128 == 0,
        "Unsupported ISO record (interleaved or multi-extent)"
    );
    let sector = u32::from_le_bytes(record[2..6].try_into()?) as u64 + record[1] as u64;
    Ok((
        sector * 2048,
        u32::from_le_bytes(record[10..14].try_into()?) as u64,
    ))
}
fn name(record: &[u8], joliet: bool) -> Result<Option<String>> {
    let n = record[32] as usize;
    let raw = record.get(33..33 + n).context("Invalid ISO filename")?;
    if raw == [0] || raw == [1] {
        return Ok(None);
    }
    let mut extra = record
        .get(33 + n + usize::from(n % 2 == 0)..)
        .unwrap_or_default();
    let mut long = Vec::new();
    while extra.len() >= 4 {
        let len = extra[2] as usize;
        if len < 4 || len > extra.len() {
            break;
        }
        if &extra[..2] == b"SL" {
            return Ok(None);
        }
        if &extra[..2] == b"NM" && len >= 5 {
            long.extend_from_slice(&extra[5..len]);
        }
        extra = &extra[len..];
    }
    let name = if !long.is_empty() {
        String::from_utf8(long)?
    } else {
        let mut s = if joliet {
            ensure!(raw.len() % 2 == 0, "Invalid Joliet name");
            String::from_utf16(
                &raw.chunks_exact(2)
                    .map(|v| u16::from_be_bytes([v[0], v[1]]))
                    .collect::<Vec<_>>(),
            )?
        } else {
            std::str::from_utf8(raw)?.to_owned()
        };
        if let Some((base, version)) = s.rsplit_once(';')
            && version.parse::<u16>().is_ok()
        {
            s = base.trim_end_matches('.').to_owned();
        }
        s
    };
    ensure!(
        !name.is_empty()
            && name != "."
            && name != ".."
            && !name.contains(['/', '\\', '\0'])
            && Path::new(&name)
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_))),
        "Unsafe ISO filename"
    );
    Ok(Some(name))
}
impl ArchiveFormat for Iso {
    fn info(&self) -> &'static FormatInfo {
        &FormatInfo {
            id: "iso",
            name: "ISO 9660",
            version: env!("CARGO_PKG_VERSION"),
            suffixes: &["iso"],
            writable: false,
        }
    }
    fn open(
        &self,
        mut source: VirtualFile,
        _: &dyn PasswordAccess,
    ) -> Result<Box<dyn ArchiveReader>> {
        source.seek(SeekFrom::Start(16 * 2048))?;
        let mut root = None;
        for _ in 0..128 {
            let mut b = [0; 2048];
            source.read_exact(&mut b)?;
            ensure!(&b[1..6] == b"CD001", "Expected an ISO 9660 image");
            if b[0] == 255 {
                break;
            }
            let joliet = b[0] == 2 && matches!(&b[88..91], b"%/@" | b"%/C" | b"%/E");
            if joliet || b[0] == 1 && root.is_none() {
                ensure!(
                    u16::from_le_bytes([b[128], b[129]]) == 2048,
                    "Unsupported ISO block size"
                );
                root = Some((extent(&b[156..190])?, joliet));
            }
        }
        let (root, joliet) = root.context("Missing ISO volume")?;
        let mut pending = vec![(PathBuf::new(), root)];
        let mut seen = HashSet::new();
        let mut entries = BTreeMap::new();
        let mut total = 0;
        while let Some((base, (start, size))) = pending.pop() {
            ensure!(
                seen.insert(start) && base.components().count() < 128,
                "Cyclic or deeply nested ISO"
            );
            total += size;
            ensure!(total <= 128 << 20, "ISO directory index exceeds 128 MiB");
            let mut directory = source.clone().slice(start, size)?;
            let mut pos = 0;
            while pos < size {
                let mut sector = [0; 2048];
                let len = (size - pos).min(2048) as usize;
                directory.read_exact(&mut sector[..len])?;
                pos += len as u64;
                let mut records = &sector[..len];
                while !records.is_empty() && records[0] != 0 {
                    let n = records[0] as usize;
                    let record = records.get(..n).context("Truncated ISO entry")?;
                    records = &records[n..];
                    let (offset, length) = extent(record)?;
                    let Some(name) = name(record, joliet)? else {
                        continue;
                    };
                    let path = base.join(name);
                    let folder = record[25] & 2 != 0;
                    ensure!(
                        offset + length <= source.len()
                            && entries.len() < 500000
                            && path.as_os_str().len() <= 4096,
                        "Invalid or oversized ISO index"
                    );
                    ensure!(
                        entries
                            .insert(path.clone(), (folder, offset, length))
                            .is_none(),
                        "Duplicate ISO entry"
                    );
                    if folder {
                        pending.push((path, (offset, length)))
                    }
                }
            }
        }
        Ok(Box::new(Disc { source, entries }))
    }
}
impl ArchiveReader for Disc {
    fn visit_entries(&self, visit: &mut dyn FnMut(Entry) -> Result<()>) -> Result<()> {
        for (path, &(directory, _, size)) in &self.entries {
            visit(Entry {
                path: path.to_string_lossy().replace('\\', "/"),
                directory,
                symlink: false,
                encrypted: false,
                size,
                modified: 0.,
            })?;
        }
        Ok(())
    }
    fn seekable_member(&self, path: &Path) -> Result<Option<VirtualFile>> {
        let &(folder, start, size) = self.entries.get(path).context("Missing ISO member")?;
        ensure!(!folder, "Expected a file");
        Ok(Some(self.source.clone().slice(start, size)?))
    }
    fn with_member(
        &self,
        path: &Path,
        _: &dyn PasswordAccess,
        read: &mut dyn FnMut(&mut dyn Read) -> Result<()>,
    ) -> Result<()> {
        read(&mut self.seekable_member(path)?.context("Missing member")?)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    struct NoPassword;
    impl PasswordAccess for NoPassword {
        fn unlock(&self, _: &Path, _: &mut dyn FnMut(&[u8]) -> Result<bool>) -> Result<Password> {
            unreachable!()
        }
    }
    fn image(name: &[u8]) -> VirtualFile {
        let mut b = vec![0; 20 * 2048];
        for (i, kind) in [(16, 1), (17, 255)] {
            b[i * 2048] = kind;
            b[i * 2048 + 1..i * 2048 + 6].copy_from_slice(b"CD001");
        }
        b[16 * 2048 + 129] = 8;
        let root = 16 * 2048 + 156;
        b[root + 2] = 18;
        b[root + 11] = 8;
        let file = 18 * 2048;
        b[file] = (33 + name.len()) as u8;
        b[file + 2] = 19;
        b[file + 10] = 3;
        b[file + 32] = name.len() as u8;
        b[file + 33..file + 33 + name.len()].copy_from_slice(name);
        b[19 * 2048..19 * 2048 + 3].copy_from_slice(b"abc");
        VirtualFile::memory(b)
    }
    #[test]
    fn reads_only_member_extent_and_rejects_traversal() -> Result<()> {
        let disc = ISO.open(image(b"FILE.TXT;1"), &NoPassword)?;
        let file = disc.seekable_member(Path::new("FILE.TXT"))?.unwrap();
        assert_eq!(std::io::read_to_string(file)?, "abc");
        assert!(ISO.open(image(b"../bad"), &NoPassword).is_err());
        Ok(())
    }
}
