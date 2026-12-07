use crate::archive::ArchiveFormats;

// Only compiled bindings can supply an ArchiveFormat. Reserve the same package
// identities in builds where an optional format has been switched off.
macro_rules! bind_archives {
    ($($(#[$feature:meta])* $id:literal => $provider:expr),+ $(,)?) => {
        pub(crate) const OWNERS:&[&str]=&[$($id),+];
        pub(crate) static BUNDLED:ArchiveFormats=ArchiveFormats::new(&[
            $($(#[$feature])* $provider),+
        ]);
    };
}

bind_archives! {
    "dotdir.disk-images" => &dotdir_disk_images::DISK_IMAGES,
    #[cfg(feature="zip-extension")]
    "dotdir.zip" => &dotdir_zip::ZIP,
    #[cfg(feature="sevenz-extension")]
    "dotdir.7z" => &dotdir_sevenz::SEVEN_ZIP,
    #[cfg(feature="tar-extension")]
    "dotdir.tar" => &dotdir_tar::TAR,
}
