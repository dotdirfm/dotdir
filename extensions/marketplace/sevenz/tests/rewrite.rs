use anyhow::{Result, ensure};
use dotdir_archive_api::{ArchiveFormat, Changes, Input, Password, PasswordAccess, VirtualFile};
use dotdir_sevenz::SEVEN_ZIP;
use sevenz_rust2::{
    ArchiveEntry, ArchiveWriter, EncoderMethod, SourceReader, encoder_options::AesEncoderOptions,
};
use std::{io::Cursor, path::Path};

struct Access;
impl PasswordAccess for Access {
    fn unlock(&self, _: &Path, verify: &mut dyn FnMut(&[u8]) -> Result<bool>) -> Result<Password> {
        ensure!(verify(b"secret")?, "bad key");
        Ok(Password::new(b"secret".to_vec()))
    }
}

fn file(name: &str, bytes: &'static [u8]) -> Input<'static> {
    Input {
        path: name.into(),
        size: bytes.len() as u64,
        modified: None,
        unix_mode: None,
        contents: Some(Box::new(move |read| read(&mut &bytes[..]))),
    }
}

fn rewrite(bytes: Vec<u8>, changes: Changes<'_>) -> Result<Vec<u8>> {
    assert!(SEVEN_ZIP.info().writable);
    let reader = SEVEN_ZIP.open(VirtualFile::memory(bytes), &Access)?;
    let mut out = Cursor::new(Vec::new());
    reader.rewrite(changes, &Access, &mut out)?;
    Ok(out.into_inner())
}

fn fixture(encrypted: bool) -> Result<Vec<u8>> {
    let mut writer = ArchiveWriter::new(Cursor::new(Vec::new()))?;
    if encrypted {
        writer.set_content_methods(vec![
            AesEncoderOptions::new("secret".into()).into(),
            EncoderMethod::LZMA2.into(),
        ]);
    }
    writer.push_archive_entry::<std::io::Empty>(ArchiveEntry::new_directory("empty"), None)?;
    writer.push_archive_entries(
        ["remove/a", "keep", "edit"]
            .map(ArchiveEntry::new_file)
            .to_vec(),
        [b"a", b"b", b"c"]
            .into_iter()
            .map(|b| SourceReader::new(&b[..]))
            .collect(),
    )?;
    writer.push_archive_entry(ArchiveEntry::new_file("untouched"), Some(&b"raw"[..]))?;
    Ok(writer.finish()?.into_inner())
}

#[test]
fn edits_solid_blocks_preserves_siblings_and_encryption() -> Result<()> {
    for encrypted in [false, true] {
        let bytes = rewrite(
            fixture(encrypted)?,
            Changes {
                remove: &["remove".into()],
                write: &[file("edit", b"edited"), file("new", b"added")],
            },
        )?;
        let header =
            sevenz_rust2::ArchiveReader::new(Cursor::new(&bytes), sevenz_rust2::Password::empty());
        assert_eq!(
            matches!(header, Err(sevenz_rust2::Error::PasswordRequired)),
            encrypted
        );
        let reader = SEVEN_ZIP.open(VirtualFile::memory(bytes), &Access)?;
        let mut names = vec![];
        reader.visit_entries(&mut |entry| {
            if !entry.directory {
                assert_eq!(entry.encrypted, encrypted);
            }
            names.push(entry.path);
            Ok(())
        })?;
        names.sort();
        assert_eq!(names, ["edit", "empty", "keep", "new", "untouched"]);
        for (path, expected) in [
            ("edit", "edited"),
            ("new", "added"),
            ("keep", "b"),
            ("untouched", "raw"),
        ] {
            let mut text = String::new();
            reader.with_member(Path::new(path), &Access, &mut |stream| {
                stream.read_to_string(&mut text)?;
                Ok(())
            })?;
            assert_eq!(text, expected);
        }
    }
    Ok(())
}

#[test]
fn rejects_short_inputs_and_appended_payloads() -> Result<()> {
    let mut short = file("edit", b"x");
    short.size = 2;
    assert!(
        rewrite(
            fixture(false)?,
            Changes {
                remove: &[],
                write: &[short]
            }
        )
        .unwrap_err()
        .to_string()
        .contains("changed size")
    );
    let mut wrapped = fixture(false)?;
    wrapped.push(42);
    assert!(
        rewrite(
            wrapped,
            Changes {
                remove: &[],
                write: &[]
            }
        )
        .unwrap_err()
        .to_string()
        .contains("wrapped")
    );
    Ok(())
}

#[test]
#[ignore = "requires the independent 7zz executable"]
fn interoperates_with_7zip() -> Result<()> {
    use std::{fs, process::Command};
    let dir = tempfile::tempdir()?;
    for name in ["edit", "keep", "third"] {
        fs::write(dir.path().join(name), name)?;
    }
    for (name, options) in [
        ("plain.7z", vec![]),
        ("encrypted.7z", vec!["-psecret", "-mhe=on"]),
        ("visible.7z", vec!["-psecret"]),
    ] {
        let run = |args: &[&str]| {
            Command::new("7zz")
                .current_dir(dir.path())
                .args(args)
                .output()
        };
        assert!(
            Command::new("7zz")
                .current_dir(dir.path())
                .args(["a", "-ms=on", name, "edit", "keep", "third"])
                .args(options)
                .output()?
                .status
                .success()
        );
        let path = dir.path().join(name);
        for key in ["edit", "new"] {
            fs::write(
                &path,
                rewrite(
                    fs::read(&path)?,
                    Changes {
                        remove: &[],
                        write: &[file(key, b"changed")],
                    },
                )?,
            )?;
            let test = run(&["t", "-psecret", name])?;
            assert!(test.status.success(), "{test:?}");
            assert_eq!(
                run(&["x", "-so", "-psecret", name, key])?.stdout,
                b"changed"
            );
            assert_eq!(
                run(&["x", "-so", "-psecret", name, "keep"])?.stdout,
                b"keep"
            );
        }
    }
    Ok(())
}

#[test]
fn deleting_last_members_allows_reuse_without_losing_protection() -> Result<()> {
    for encrypted in [false, true] {
        let removed = ["empty", "remove", "keep", "edit", "untouched"].map(Into::into);
        let empty = rewrite(
            fixture(encrypted)?,
            Changes {
                remove: &removed,
                write: &[],
            },
        )?;
        let restored = rewrite(
            empty,
            Changes {
                remove: &[],
                write: &[file("fresh", b"data")],
            },
        )?;
        let reader = SEVEN_ZIP.open(VirtualFile::memory(restored), &Access)?;
        let mut count = 0;
        reader.visit_entries(&mut |entry| {
            assert_eq!(entry.path, "fresh");
            assert_eq!(entry.encrypted, encrypted);
            count += 1;
            Ok(())
        })?;
        assert_eq!(count, 1);
    }
    Ok(())
}

#[test]
fn refuses_mixed_encryption() -> Result<()> {
    let mut writer = ArchiveWriter::new(Cursor::new(Vec::new()))?;
    writer.push_archive_entry(ArchiveEntry::new_file("plain"), Some(&b"plain"[..]))?;
    writer.set_content_methods(vec![
        AesEncoderOptions::new("secret".into()).into(),
        EncoderMethod::LZMA2.into(),
    ]);
    writer.set_encrypt_header(false);
    writer.push_archive_entry(ArchiveEntry::new_file("private"), Some(&b"private"[..]))?;
    let bytes = writer.finish()?.into_inner();
    assert!(
        rewrite(
            bytes,
            Changes {
                remove: &[],
                write: &[file("new", b"value")]
            }
        )
        .unwrap_err()
        .to_string()
        .contains("mixed encryption")
    );
    Ok(())
}
