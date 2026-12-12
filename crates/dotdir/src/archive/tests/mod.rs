//! Archive behavior tests kept out of `archive.rs` so the production module
//! stays focused on archive operations.

use super::*;

pub(crate) static TEST_FORMATS: ArchiveFormats = ArchiveFormats::new(&[
    &dotdir_zip::ZIP,
    &dotdir_sevenz::SEVEN_ZIP,
    &dotdir_tar::TAR,
]);

mod formats;
mod mixed;
mod remote_reads;
mod zip_archive;
