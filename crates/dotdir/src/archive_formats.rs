//! Archive formats compiled into the desktop.

#[cfg(not(test))]
use crate::archive::ArchiveFormats;

/// Formats compiled into the desktop plus workers from installed packages.
/// The linked list is empty in production; archive support comes from the
/// signed marketplace packages. Tests link real implementations so archive
/// behavior is covered without installing packages.
#[cfg(not(test))]
pub(crate) static ARCHIVE_FORMATS: ArchiveFormats =
    ArchiveFormats::with_installed(&[], crate::archive_registry::formats);
#[cfg(test)]
pub(crate) use test_support::TEST_FORMATS as ARCHIVE_FORMATS;
#[cfg(test)]
pub(crate) mod test_support;
