use crate::archive::ArchiveFormats;
use anyhow::Context;

// Unit fixtures exercise archive operations without requiring installed packages.
pub(crate) static BUNDLED: ArchiveFormats = ArchiveFormats::with_installed(&[
    #[cfg(test)]
    &dotdir_zip::ZIP,
    #[cfg(test)]
    &dotdir_sevenz::SEVEN_ZIP,
    #[cfg(test)]
    &dotdir_tar::TAR,
]);

// Preserve signature routing for renamed and nested images, including old
// sessions whose single disk image provider used the ISO key for both formats.
pub(crate) fn image_reader(
    format: &'static dyn dotdir_archive_api::ArchiveFormat,
    source: &mut dotdir_archive_api::VirtualFile,
) -> anyhow::Result<&'static dyn dotdir_archive_api::ArchiveFormat> {
    if !matches!(format.info().id, "iso" | "dmg") {
        return Ok(format);
    }
    use std::io::{Read, Seek, SeekFrom};
    let mut magic = [0; 4];
    if source.len() >= 512 {
        source.seek(SeekFrom::End(-512))?;
        source.read_exact(&mut magic)?;
        source.rewind()?;
    }
    let id = if &magic == b"koly" { "dmg" } else { "iso" };
    BUNDLED.by_id(id).with_context(|| {
        format!(
            "Install and enable the {} Images extension in F11",
            id.to_uppercase()
        )
    })
}
