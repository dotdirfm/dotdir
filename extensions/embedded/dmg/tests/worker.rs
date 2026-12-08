#![cfg(target_os = "macos")]
use anyhow::{Context, Result, ensure};
use dotdir_archive_api::*;
use std::{path::Path, process::Command};
#[cfg(target_os = "macos")]
#[test]
#[ignore = "requires hdiutil and modern 7-Zip"]
fn reads_compressed_hfs_and_apfs_without_mounting() -> Result<()> {
    struct NoPassword;
    impl PasswordAccess for NoPassword {
        fn unlock(&self, _: &Path, _: &mut dyn FnMut(&[u8]) -> Result<bool>) -> Result<Password> {
            unreachable!()
        }
    }
    let tmp = tempfile::tempdir()?;
    let src = tmp.path().join("src");
    std::fs::create_dir_all(src.join("nested"))?;
    std::fs::write(src.join("nested/a [1].txt"), b"disk image contents")?;
    std::os::unix::fs::symlink("/Applications", src.join("Applications"))?;
    for fs in ["HFS+", "APFS"] {
        let file = tmp.path().join(format!("{fs}.dmg"));
        ensure!(
            Command::new("/usr/bin/hdiutil")
                .args([
                    "create",
                    "-quiet",
                    "-format",
                    "UDZO",
                    "-fs",
                    fs,
                    "-volname",
                    "Example",
                    "-srcfolder"
                ])
                .arg(&src)
                .arg(&file)
                .status()?
                .success(),
            "Creating fixture"
        );
        let image = worker::open(
            Path::new(env!("CARGO_BIN_EXE_dotdir-dmg")),
            "dmg",
            VirtualFile::memory(std::fs::read(file)?),
            &NoPassword,
        )?;
        let mut entries = vec![];
        image.visit_entries(&mut |e| {
            entries.push(e);
            Ok(())
        })?;
        assert!(
            entries
                .iter()
                .any(|e| e.directory && e.path.ends_with("nested"))
        );
        assert!(!entries.iter().any(|e| e.path.ends_with("Applications")));
        let entry = entries
            .iter()
            .find(|e| e.path.ends_with("nested/a [1].txt"))
            .context("Missing test file")?;
        image.with_member(Path::new(&entry.path), &NoPassword, &mut |_| Ok(()))?;
        let mut bytes = vec![];
        image.with_member(Path::new(&entry.path), &NoPassword, &mut |r| {
            r.read_to_end(&mut bytes)?;
            Ok(())
        })?;
        assert_eq!(bytes, b"disk image contents");
    }
    Ok(())
}
