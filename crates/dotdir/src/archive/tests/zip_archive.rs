use super::*;
use crate::archive_formats::test_support::TEST_FORMATS;
use dotdir_zip::ZIP;
use std::io::Cursor;
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

fn mount_zip(path: PathBuf) -> Location {
    Archive::mount_location(path.into(), &ZIP).unwrap()
}

fn fixture(path: &Path) {
    let mut zip = ZipWriter::new(File::create(path).unwrap());
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    zip.add_directory("empty/", options).unwrap();
    for (name, bytes) in [
        ("docs/hello.txt", b"hello".as_slice()),
        ("sibling.txt", b"world".as_slice()),
        ("../outside.txt", b"outside".as_slice()),
    ] {
        zip.start_file(name, options).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn zip_save_rebuilds_the_nested_member_and_preserves_siblings() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("source.zip");
    let mut child = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    child.start_file("main.ts", options).unwrap();
    child.write_all(b"const count = 1;").unwrap();
    child.start_file("lib.ts", options).unwrap();
    child.write_all(b"export {};").unwrap();
    let child = child.finish().unwrap().into_inner();
    let mut outer = ZipWriter::new(File::create(&path).unwrap());
    outer.set_comment("archive comment").unwrap();
    outer.start_file("inner.zip", options).unwrap();
    outer.write_all(&child).unwrap();
    outer.start_file("sibling.txt", options).unwrap();
    outer.write_all(b"unchanged").unwrap();
    outer.finish().unwrap();

    let fs = Filesystems::new(Default::default());
    let root = mount_zip(path.clone());
    let inner =
        Archive::mount_location(root.resolve_archive_member("inner.zip").unwrap(), &ZIP).unwrap();
    let file = inner.resolve_archive_member("main.ts").unwrap();
    assert_eq!(file.read_preview(&fs).unwrap(), b"const count = 1;");
    file.save_archive_member(
        crate::document::ContentHash::new(b"const count = 1;"),
        "const count = 2;",
        &fs,
    )
    .unwrap();
    assert_eq!(file.read_preview(&fs).unwrap(), b"const count = 2;");
    assert_eq!(
        inner
            .resolve_archive_member("lib.ts")
            .unwrap()
            .read_preview(&fs)
            .unwrap(),
        b"export {};"
    );
    assert_eq!(
        root.resolve_archive_member("sibling.txt")
            .unwrap()
            .read_preview(&fs)
            .unwrap(),
        b"unchanged"
    );
    assert_eq!(
        ZipArchive::new(File::open(&path).unwrap())
            .unwrap()
            .comment(),
        b"archive comment"
    );
    // Rewriting an outer container must never silently split a hard link.
    let alias = temp.path().join("alias.zip");
    std::fs::hard_link(&path, &alias).unwrap();
    let before = std::fs::read(&path).unwrap();
    let error = file
        .save_archive_member(
            crate::document::ContentHash::new(b"const count = 2;"),
            "new contents",
            &fs,
        )
        .unwrap_err();
    assert!(format!("{error:#}").contains("hard links"), "{error:#}");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_file(alias).unwrap();
    let saved = std::fs::read(&path).unwrap();
    assert!(
        file.save_archive_member(
            crate::document::ContentHash::new(b"const count = 1;"),
            "stale edit",
            &fs
        )
        .is_err()
    );
    assert_eq!(std::fs::read(&path).unwrap(), saved);
}

#[test]
fn stored_and_compressed_members_open_as_bounded_seekable_files() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("media.zip");
    let mut zip = ZipWriter::new(File::create(&path).unwrap());
    for (name, method) in [
        ("stored.mp4", CompressionMethod::Stored),
        ("compressed.mp4", CompressionMethod::Deflated),
    ] {
        zip.start_file(
            name,
            SimpleFileOptions::default().compression_method(method),
        )
        .unwrap();
        zip.write_all(b"0123456789").unwrap();
    }
    zip.finish().unwrap();
    let Location::Archive { archive, .. } = mount_zip(path) else {
        panic!()
    };
    let fs = Filesystems::new(Default::default());
    let cancel = CancelToken::new();
    let stored = archive
        .open_member(Path::new("stored.mp4"), &fs, &cancel, 4)
        .unwrap();
    assert_eq!(stored.memory_usage(), 0);
    let compressed = archive
        .open_member(Path::new("compressed.mp4"), &fs, &cancel, 10)
        .unwrap();
    assert_eq!(compressed.memory_usage(), 10);
    for mut reader in [stored, compressed] {
        assert_eq!(reader.len(), 10);
        reader.seek(SeekFrom::End(-3)).unwrap();
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"789");
        reader.seek(SeekFrom::Start(0)).unwrap();
        let mut prefix = [0; 3];
        reader.read_exact(&mut prefix).unwrap();
        assert_eq!(&prefix, b"012");
    }
    assert!(
        archive
            .open_member(Path::new("compressed.mp4"), &fs, &cancel, 4)
            .is_err()
    );
}

#[test]
fn nested_zip_locations_restore_and_return_to_their_parent_directory() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("outer!.zip");
    let mut child = ZipWriter::new(Cursor::new(Vec::new()));
    child
        .start_file("images/photo.png", SimpleFileOptions::default())
        .unwrap();
    child.write_all(b"picture").unwrap();
    let child = child.finish().unwrap().into_inner();
    let mut zip = ZipWriter::new(File::create(&path).unwrap());
    for (name, method) in [
        ("folder/inner-stored.zip", CompressionMethod::Stored),
        ("folder/inner-compressed.zip", CompressionMethod::Deflated),
    ] {
        zip.start_file(
            name,
            SimpleFileOptions::default().compression_method(method),
        )
        .unwrap();
        zip.write_all(&child).unwrap();
    }
    zip.finish().unwrap();
    let path = path.canonicalize().unwrap();
    let Location::Archive { archive, .. } = mount_zip(path.clone()) else {
        panic!()
    };
    let fs = Filesystems::new(Default::default());
    let folder = archive.location("folder".into());
    for (entry, _) in archive.list(Path::new("folder"), &fs).unwrap() {
        let inner = Archive::mount_location(entry, &ZIP).unwrap();
        assert_eq!(inner.parent(), Some(folder.clone()));
        let expected = SavedLocation::from(&inner);
        let saved: SavedLocation =
            serde_json::from_str(&serde_json::to_string(&expected).unwrap()).unwrap();
        let restored = saved.restore(&TEST_FORMATS).unwrap();
        assert_eq!(restored, inner);
        let Location::Archive { archive, .. } = restored else {
            panic!()
        };
        let files = archive.list(Path::new("images"), &fs).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].0.read_preview(&fs).unwrap(), b"picture");
    }
}

#[test]
fn archive_nesting_has_a_depth_limit() {
    let mut location = mount_zip("outer.zip".into());
    for _ in 1..MAX_ARCHIVE_DEPTH {
        let Location::Archive { archive, .. } = location else {
            panic!()
        };
        location = Archive::mount_location(archive.location("nested.zip".into()), &ZIP).unwrap();
    }
    assert!(Archive::mount_location(location, &ZIP).is_err());
}

#[test]
fn zip_lists_implicit_folders_reads_members_and_round_trips_locations() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("test.ZIP");
    fixture(&path);
    let root = mount_zip(path);
    assert_eq!(
        root.parent(),
        Some(temp.path().canonicalize().unwrap().into())
    );
    let Location::Archive { archive, member } = &root else {
        panic!()
    };
    let fs = Filesystems::new(Default::default());
    let children = archive.list(member, &fs).unwrap();
    assert_eq!(
        children
            .iter()
            .map(|(_, entry)| entry.name.as_str())
            .collect::<Vec<_>>(),
        ["docs", "empty", "sibling.txt"]
    );
    assert!(children[0].1.directory);
    let nested = archive.list(Path::new("docs"), &fs).unwrap();
    let (file, _) = &nested[0];
    assert_eq!(
        file.read_preview(&Filesystems::new(Default::default()))
            .unwrap(),
        b"hello"
    );
    assert_eq!(file.parent(), Some(children[0].0.clone()));
    let restored: SavedLocation =
        serde_json::from_slice(&serde_json::to_vec(&SavedLocation::from(file)).unwrap()).unwrap();
    assert_eq!(restored.restore(&TEST_FORMATS).unwrap(), *file);
    let previous: SavedLocation = serde_json::from_str(r#""/tmp""#).unwrap();
    assert_eq!(
        previous.restore(&TEST_FORMATS).unwrap().local(),
        Some(Path::new("/tmp"))
    );
}

#[cfg(target_os = "macos")]
#[test]
fn extraction_quarantine_option_only_affects_the_copy() {
    use crate::operations::{Operation, OperationEvent, OperationKind};
    use dotdir_core::copy::CopyOptions;
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("download.zip");
    fixture(&path);
    dotdir_core::provenance::mark_downloaded(&path, None).unwrap();
    let root = mount_zip(path.clone());
    let Location::Archive { archive, .. } = root else {
        panic!()
    };
    let marked = |file: &Path| {
        std::process::Command::new("/usr/bin/xattr")
            .arg("-p")
            .arg("com.apple.quarantine")
            .arg(file)
            .output()
            .unwrap()
            .status
            .success()
    };
    for remove in [false, true] {
        let dest = tmp.path().join(format!("copy-{remove}"));
        fs::create_dir(&dest).unwrap();
        let source = Location::Archive {
            archive: archive.clone(),
            member: PathBuf::from("docs/hello.txt"),
        };
        let op = Operation::transfer(
            1,
            OperationKind::Extract,
            vec![source],
            dest.clone().into(),
            CopyOptions {
                remove_quarantine: remove,
                ..Default::default()
            },
            Filesystems::new(Default::default()),
            false,
        );
        loop {
            if let OperationEvent::Settled(result) = op
                .events
                .recv_timeout(std::time::Duration::from_secs(10))
                .unwrap()
            {
                result.unwrap();
                break;
            }
        }
        let copy = dest.join("hello.txt");
        assert_eq!(fs::read(&copy).unwrap(), b"hello");
        assert_eq!(marked(&copy), !remove);
    }
    assert!(marked(&path));
}

#[test]
fn zip_extraction_streams_selected_trees_and_respects_conflicts() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("example.zip");
    let dest = temp.path().join("dest");
    fs::create_dir(&dest).unwrap();
    fixture(&path);
    let Location::Archive { archive, .. } = mount_zip(path.clone()) else {
        panic!()
    };
    let extract = |policy, conflict: &dyn Fn(&Path, &Path) -> ConflictResolution| {
        archive
            .extract(
                vec!["docs".into(), "empty".into()],
                &dest,
                false,
                policy,
                &crate::archive_ops::TransferContext {
                    removed: &|_| {},
                    moved: &|_| {},
                    root_name: None,
                    filesystems: &Filesystems::new(Default::default()),
                    cancel: &CancelToken::new(),
                    emit: &|_| {},
                    conflict,
                    remove_quarantine: false,
                },
            )
            .unwrap();
    };
    let original = fs::read(&path).unwrap();
    extract(ConflictPolicy::Ask, &|_, _| panic!("no conflict expected"));
    assert_eq!(fs::read(dest.join("docs/hello.txt")).unwrap(), b"hello");
    assert!(dest.join("empty").is_dir());
    assert!(!dest.join("sibling.txt").exists());
    assert!(!temp.path().join("outside.txt").exists());
    fs::write(dest.join("docs/hello.txt"), b"keep").unwrap();
    extract(ConflictPolicy::Ask, &|_, _| ConflictResolution::SkipAll);
    assert_eq!(fs::read(dest.join("docs/hello.txt")).unwrap(), b"keep");
    extract(ConflictPolicy::Ask, &|_, _| {
        ConflictResolution::OverwriteAll
    });
    assert_eq!(fs::read(dest.join("docs/hello.txt")).unwrap(), b"hello");
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[cfg(unix)]
#[test]
fn zip_extraction_rejects_a_symlink_directory_in_the_destination() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("example.zip");
    let dest = temp.path().join("dest");
    let outside = temp.path().join("outside");
    fs::create_dir(&dest).unwrap();
    fs::create_dir(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, dest.join("docs")).unwrap();
    fixture(&path);
    let Location::Archive { archive, .. } = mount_zip(path) else {
        panic!()
    };
    assert!(
        archive
            .extract(
                vec!["docs".into()],
                &dest,
                false,
                ConflictPolicy::Overwrite,
                &crate::archive_ops::TransferContext {
                    removed: &|_| {},
                    moved: &|_| {},
                    root_name: None,
                    filesystems: &Filesystems::new(Default::default()),
                    cancel: &CancelToken::new(),
                    emit: &|_| {},
                    conflict: &|_, _| unreachable!(),
                    remove_quarantine: false
                },
            )
            .is_err()
    );
    assert!(fs::read_dir(outside).unwrap().next().is_none());
}
