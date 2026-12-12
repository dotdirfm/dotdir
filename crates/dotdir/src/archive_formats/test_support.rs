use crate::archive::ArchiveFormats;
use std::sync::LazyLock;

/// Real archive implementations linked only into unit-test builds.
pub(crate) static TEST_FORMATS: LazyLock<ArchiveFormats> = LazyLock::new(|| {
    // The isolated marketplace probe must discover only the signed worker.
    // Storage is a normal dependency here, so its cfg(test) is disabled.
    if std::env::var_os("DOTDIR_TEST_IMAGE").is_some() {
        return ArchiveFormats::with_installed(&[], crate::archive_registry::formats);
    }
    static LINKED: &[&dyn dotdir_archive_api::ArchiveFormat] = &[
        &dotdir_zip::ZIP,
        &dotdir_sevenz::SEVEN_ZIP,
        &dotdir_tar::TAR,
    ];
    ArchiveFormats::with_installed(LINKED, crate::archive_registry::formats)
});
