use crate::archive::ArchiveFormats;

/// Real archive implementations linked only into unit-test builds.
pub(crate) static TEST_FORMATS: ArchiveFormats = ArchiveFormats::with_installed(
    &[
        &dotdir_zip::ZIP,
        &dotdir_sevenz::SEVEN_ZIP,
        &dotdir_tar::TAR,
    ],
    crate::archive_registry::formats,
);
