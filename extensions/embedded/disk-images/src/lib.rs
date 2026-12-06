//! Read-only disk images. Dispatch by signature so nested images work too.
mod dmg;
mod iso;

use anyhow::Result;
use dotdir_archive_api::*;
use std::io::{Read, Seek, SeekFrom};

#[derive(Debug)]
pub struct DiskImages;
pub static DISK_IMAGES: DiskImages = DiskImages;

impl ArchiveFormat for DiskImages {
    fn info(&self) -> &'static FormatInfo {
        &FormatInfo {
            id: "iso", // Preserve existing provider preferences.
            name: "Disk Images",
            version: env!("CARGO_PKG_VERSION"),
            suffixes: &["iso", "dmg"],
            writable: false,
        }
    }
    fn open(
        &self,
        mut source: VirtualFile,
        _: &dyn PasswordAccess,
    ) -> Result<Box<dyn ArchiveReader>> {
        if source.len() >= 512 {
            source.seek(SeekFrom::End(-512))?;
            let mut magic = [0; 4];
            source.read_exact(&mut magic)?;
            if &magic == b"koly" {
                return dmg::open(source);
            }
        }
        iso::open(source)
    }
}
