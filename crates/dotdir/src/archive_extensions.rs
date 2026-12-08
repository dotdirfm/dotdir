use crate::{archive::ArchiveFormats, bundled::Linked};
use std::sync::LazyLock;

// Reserve identities even when a build omits the corresponding implementation.
macro_rules! bind_archives {
    ($($folder:literal, $feature:literal => $provider:expr),+ $(,)?) => {
        pub(crate) static PACKAGES: LazyLock<Vec<Linked>> = LazyLock::new(||vec![$(
            Linked::new(include_str!(concat!("../../../extensions/embedded/", $folder, "/extension.yaml")),cfg!(feature=$feature))
        ),+]);
        pub(crate) static BUNDLED:ArchiveFormats=ArchiveFormats::with_installed(&[
            $(#[cfg(feature=$feature)] $provider),+
        ]);
    };
}

bind_archives! {
    "iso", "iso-extension" => &ISO,
    "dmg", "dmg-extension" => &DMG,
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
    use std::io::{Read, Seek, SeekFrom};
    let mut magic = [0; 4];
    if source.len() >= 512 {
        source.seek(SeekFrom::End(-512))?;
        source.read_exact(&mut magic)?;
        source.rewind()?;
    }
    if &magic == b"koly" {
        Ok(&DMG)
    } else {
        Ok(&ISO)
    }
}

#[cfg(feature = "iso-extension")]
static ISO_INFO: std::sync::OnceLock<FormatInfo> = std::sync::OnceLock::new();
#[cfg(feature = "iso-extension")]
static ISO: Native = Native::new(
    include_str!("../../../extensions/embedded/iso/extension.yaml"),
    &ISO_INFO,
);
#[cfg(feature = "dmg-extension")]
static DMG_INFO: std::sync::OnceLock<FormatInfo> = std::sync::OnceLock::new();
#[cfg(feature = "dmg-extension")]
static DMG: Native = Native::new(
    include_str!("../../../extensions/embedded/dmg/extension.yaml"),
    &DMG_INFO,
);

use anyhow::{Context, Result, ensure};
use dotdir_archive_api::*;
use std::path::{Path, PathBuf};
#[derive(Debug)]
struct Native {
    manifest: &'static str,
    info: &'static std::sync::OnceLock<FormatInfo>,
}
impl Native {
    const fn new(manifest: &'static str, info: &'static std::sync::OnceLock<FormatInfo>) -> Self {
        Self { manifest, info }
    }
    fn binary(&self) -> Result<PathBuf> {
        let exe = std::env::current_exe()?;
        let dir = exe.parent().context("Missing application directory")?;
        let id = self.info().id;
        let name = format!("dotdir-{id}{}", std::env::consts::EXE_SUFFIX);
        if let Some(profile) = Path::new(env!("OUT_DIR"))
            .ancestors()
            .find(|p| p.ends_with("build"))
            .and_then(Path::parent)
            .and_then(|p| p.canonicalize().ok())
            && dir.starts_with(&profile)
        {
            let program = profile.join(name);
            ensure!(
                program.is_file(),
                "Build the archive provider with cargo build -p dotdir-{id}"
            );
            return Ok(program);
        }
        let root = if cfg!(target_os = "macos") {
            dir.join("../Resources")
        } else {
            dir.to_owned()
        };
        let folder = root.join("providers").join(id);
        let program = folder.join(name);
        let mut manifest: serde_json::Value = dotdir_extension_api::manifest_bytes(
            &crate::native_package::bytes(&folder.join("extension.yaml"), 1024 * 1024)?,
        )?;
        let platform =
            crate::open_vsx::target_platform().context("Unsupported archive platform")?;
        let hashes = manifest["native"]
            .as_object_mut()
            .and_then(|m| m.remove("platforms"))
            .context("Missing archive provider hashes")?;
        ensure!(
            manifest == dotdir_extension_api::manifest_str(self.manifest)?
                && hashes[platform] == crate::native_package::hash(&program)?,
            "Mismatched {id} archive package"
        );
        Ok(program)
    }
}
impl ArchiveFormat for Native {
    fn info(&self) -> &'static FormatInfo {
        self.info.get_or_init(|| {
            FormatInfo::from_manifest(self.manifest).expect("bundled archive manifest")
        })
    }
    fn open(
        &self,
        source: VirtualFile,
        access: &dyn PasswordAccess,
    ) -> Result<Box<dyn ArchiveReader>> {
        worker::open(&self.binary()?, self.info().id, source, access)
    }
}
