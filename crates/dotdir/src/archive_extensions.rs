use crate::{archive::ArchiveFormats, bundled::Linked};
use std::sync::LazyLock;

// Reserve identities even when a build omits the corresponding implementation.
macro_rules! bind_archives {
    ($($folder:literal, $feature:literal => $provider:expr),+ $(,)?) => {
        pub(crate) static PACKAGES: LazyLock<Vec<Linked>> = LazyLock::new(||vec![$(
            Linked::new(include_str!(concat!("../../../extensions/embedded/", $folder, "/extension.json")),cfg!(feature=$feature))
        ),+]);
        pub(crate) static BUNDLED:ArchiveFormats=ArchiveFormats::new(&[
            $(#[cfg(feature=$feature)] $provider),+
        ]);
    };
}

bind_archives! {
    "iso", "iso-extension" => &dotdir_iso::ISO,
    "dmg", "dmg-extension" => &dotdir_dmg::DMG,
    "zip", "zip-extension" => &dotdir_zip::ZIP,
    "sevenz", "sevenz-extension" => &dotdir_sevenz::SEVEN_ZIP,
    "tar", "tar-extension" => &dotdir_tar::TAR,
}

// Preserve signature routing for renamed and nested images, including old
// sessions whose single disk image provider used the ISO key for both formats.
#[cfg(all(feature = "iso-extension", feature = "dmg-extension"))]
pub(crate) fn image_reader(
    format: &'static dyn dotdir_archive_api::ArchiveFormat,
    source: &mut dotdir_archive_api::VirtualFile,
) -> anyhow::Result<&'static dyn dotdir_archive_api::ArchiveFormat> {
    if !matches!(format.info().id, "iso" | "dmg") {
        return Ok(format);
    }
    if dotdir_dmg::matches(source)? {
        Ok(&dotdir_dmg::DMG)
    } else {
        Ok(&dotdir_iso::ISO)
    }
}
