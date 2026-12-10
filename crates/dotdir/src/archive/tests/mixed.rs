use super::*;
use crate::archive_formats::test_support::TEST_FORMATS;
use crate::archive_passwords::ArchivePasswords;
use dotdir_archive_api::Password;
use sevenz_rust2::{
    ArchiveEntry, ArchiveWriter, EncoderMethod, encoder_options::AesEncoderOptions,
};
use std::{
    io::Cursor,
    sync::atomic::{AtomicUsize, Ordering},
};
use zip::{ZipWriter, write::SimpleFileOptions};

fn mount(source: Location) -> Location {
    let format = TEST_FORMATS.for_path(source.name_path()).unwrap();
    Archive::mount_location(source, format).unwrap()
}

fn member(root: &Location, name: &str) -> Location {
    root.resolve_archive_member(name).unwrap()
}

fn tar_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut archive = tar::Builder::new(Vec::new());
    for (path, bytes) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        archive.append_data(&mut header, path, *bytes).unwrap();
    }
    archive.into_inner().unwrap()
}

#[test]
fn nested_sevenz_save_and_failed_rewrite_preserve_outer_archive() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("outer.zip");
    let fs = Filesystems::new(Default::default());
    for wrapped in [false, true] {
        let mut writer = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
        writer
            .push_archive_entry(ArchiveEntry::new_file("note"), Some(&b"before"[..]))
            .unwrap();
        let mut bytes = writer.finish().unwrap().into_inner();
        if wrapped {
            bytes.extend_from_slice(b"trailer");
        }
        let mut zip = ZipWriter::new(File::create(&path).unwrap());
        zip.start_file("nested.7z", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&bytes).unwrap();
        zip.finish().unwrap();
        let original = fs::read(&path).unwrap();
        let note = member(
            &mount(member(&mount(path.clone().into()), "nested.7z")),
            "note",
        );
        let result =
            note.save_archive_member(crate::document::ContentHash::new(b"before"), "after", &fs);
        if wrapped {
            assert!(result.is_err());
            assert_eq!(fs::read(&path).unwrap(), original);
        } else {
            result.unwrap();
            assert_eq!(note.read_preview(&fs).unwrap(), b"after");
        }
    }
}

#[test]
fn mixed_archives_restore_and_preview_through_virtual_files() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("outer.zip");
    let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gzip.write_all(&tar_bytes(&[
        ("./media/picture.png", b"image fixture"),
        ("./media/clip.mp4", b"video fixture"),
    ]))
    .unwrap();
    let gzip = gzip.finish().unwrap();

    let mut sevenz = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    sevenz
        .push_archive_entry(
            ArchiveEntry::new_file("files.TAR.GZ"),
            Some(gzip.as_slice()),
        )
        .unwrap();
    let sevenz = sevenz.finish().unwrap().into_inner();
    let mut zip = ZipWriter::new(File::create(&path).unwrap());
    zip.start_file("nested.7z", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(&sevenz).unwrap();
    zip.finish().unwrap();

    let filesystems = Filesystems::new(Default::default());
    let outer = mount(path.into());
    let archive_7z = mount(member(&outer, "nested.7z"));
    let archive_tar = mount(member(&archive_7z, "files.TAR.GZ"));
    assert_eq!(archive_tar.parent(), Some(archive_7z));
    let media = member(&archive_tar, "media");
    let serialized = serde_json::to_vec(&SavedLocation::from(&media)).unwrap();
    let saved: SavedLocation = serde_json::from_slice(&serialized).unwrap();
    let restored = saved.restore(&TEST_FORMATS).unwrap();
    assert_eq!(restored, media);
    let image = member(&restored, "media/picture.png");
    assert_eq!(image.read_preview(&filesystems).unwrap(), b"image fixture");
    assert!(!image.editable());
    let mut video = member(&restored, "media/clip.mp4")
        .open_seekable(&filesystems, &CancelToken::new())
        .unwrap();
    video.seek(SeekFrom::End(-7)).unwrap();
    let mut tail = Vec::new();
    video.read_to_end(&mut tail).unwrap();
    assert_eq!(tail, b"fixture");

    let Location::Archive { archive, .. } = restored else {
        unreachable!()
    };
    archive
        .extract(
            vec!["media".into()],
            temp.path(),
            false,
            ConflictPolicy::Ask,
            &crate::archive_ops::TransferContext {
                removed: &|_| {},
                moved: &|_| {},
                root_name: None,
                filesystems: &filesystems,
                cancel: &CancelToken::new(),
                emit: &|_| {},
                conflict: &|_, _| unreachable!(),
                remove_quarantine: false,
            },
        )
        .unwrap();
    assert_eq!(
        fs::read(temp.path().join("media/picture.png")).unwrap(),
        b"image fixture"
    );
}

#[test]
fn plain_tar_and_stored_7z_supply_direct_seek_ranges() {
    let temp = tempfile::tempdir().unwrap();
    let mut sevenz = ArchiveWriter::new(Cursor::new(Vec::new())).unwrap();
    sevenz.set_content_methods(vec![EncoderMethod::COPY.into()]);
    sevenz
        .push_archive_entry(
            ArchiveEntry::new_file("clip.mp4"),
            Some(b"0123456789".as_slice()),
        )
        .unwrap();
    let sevenz = sevenz.finish().unwrap().into_inner();
    let path = temp.path().join("bundle.tar");
    fs::write(&path, tar_bytes(&[("video.7z", &sevenz)])).unwrap();

    let filesystems = Filesystems::new(Default::default());
    let root = mount(path.into());
    let embedded = member(&root, "video.7z");
    let zip = mount(embedded.clone());
    let cancel = CancelToken::new();
    let direct = embedded.open_seekable(&filesystems, &cancel).unwrap();
    assert_eq!(direct.memory_usage(), 0);
    let Location::Archive { archive, .. } = zip else {
        unreachable!()
    };
    let mut clip = archive
        .open_member(Path::new("clip.mp4"), &filesystems, &cancel, 2)
        .unwrap();
    assert_eq!(clip.memory_usage(), 0);
    clip.seek(SeekFrom::Start(5)).unwrap();
    let mut bytes = Vec::new();
    clip.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, b"56789");
}

#[test]
fn encrypted_7z_uses_the_shared_password_prompt_and_cache() {
    let temp = tempfile::tempdir().unwrap();
    for encrypted_header in [false, true] {
        let path = temp.path().join(format!("{encrypted_header}.7z"));
        let mut writer = ArchiveWriter::new(File::create(&path).unwrap()).unwrap();
        writer.set_content_methods(vec![
            AesEncoderOptions::new("test-archive-key".into()).into(),
            EncoderMethod::LZMA2.into(),
        ]);
        writer.set_encrypt_header(encrypted_header);
        writer
            .push_archive_entry(
                ArchiveEntry::new_file("readme.txt"),
                Some(b"protected".as_slice()),
            )
            .unwrap();
        writer.finish().unwrap();

        let prompts = Arc::new(AtomicUsize::new(0));
        let calls = prompts.clone();
        let mut filesystems = Filesystems::new(Default::default());
        filesystems.archive_passwords = Arc::new(ArchivePasswords::new(15, move |request| {
            let count = calls.fetch_add(1, Ordering::Relaxed);
            assert!(count < 2);
            assert_eq!(request.incorrect, count == 1);
            assert_eq!(request.member.as_os_str().is_empty(), encrypted_header);
            let bytes = if count == 0 {
                b"wrong".as_slice()
            } else {
                b"test-archive-key"
            };
            request.reply.send(Password::new(bytes.to_vec())).unwrap();
        }));
        let root = mount(path.into());
        let file = member(&root, "readme.txt");
        assert_eq!(file.read_preview(&filesystems).unwrap(), b"protected");
        assert_eq!(file.read_preview(&filesystems).unwrap(), b"protected");
        assert_eq!(prompts.load(Ordering::Relaxed), 2);
        file.save_archive_member(
            crate::document::ContentHash::new(b"protected"),
            "edited",
            &filesystems,
        )
        .unwrap();
        assert_eq!(file.read_preview(&filesystems).unwrap(), b"edited");
        assert_eq!(prompts.load(Ordering::Relaxed), 2);
        filesystems.archive_passwords.set_minutes(0);
        assert!(
            file.read_preview(&filesystems.without_password_prompts())
                .unwrap_err()
                .is::<UnlockRequired>()
        );
    }
}
