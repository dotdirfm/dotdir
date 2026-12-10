use super::*;
use dotdir_archive_api::Entry;

#[derive(Debug)]
struct FixtureFormat {
    info: &'static FormatInfo,
    member: &'static str,
}

impl ArchiveFormat for FixtureFormat {
    fn info(&self) -> &'static FormatInfo {
        self.info
    }

    fn open(
        &self,
        source: VirtualFile,
        _access: &dyn dotdir_archive_api::PasswordAccess,
    ) -> Result<Box<dyn ArchiveReader>> {
        Ok(Box::new(FixtureReader {
            source,
            member: self.member,
        }))
    }
}

#[derive(Debug)]
struct FixtureReader {
    source: VirtualFile,
    member: &'static str,
}

impl ArchiveReader for FixtureReader {
    fn visit_entries(&self, visit: &mut dyn FnMut(Entry) -> Result<()>) -> Result<()> {
        visit(Entry {
            path: self.member.into(),
            directory: false,
            symlink: false,
            encrypted: false,
            size: self.source.len(),
            modified: 0.,
        })
    }

    fn with_member(
        &self,
        path: &Path,
        _passwords: &dyn dotdir_archive_api::PasswordAccess,
        read: &mut dyn FnMut(&mut dyn Read) -> Result<()>,
    ) -> Result<()> {
        ensure!(path == Path::new(self.member), "Unknown fixture entry");
        read(&mut self.source.clone())
    }
}

static FIXTURES: [FormatInfo; 2] = [
    FormatInfo {
        id: "fixture.outer",
        name: "Outer fixture",
        version: "1",
        suffixes: std::borrow::Cow::Borrowed(&["bundle"]),
        writable: false,
    },
    FormatInfo {
        id: "fixture.inner",
        name: "Inner fixture",
        version: "1",
        suffixes: std::borrow::Cow::Borrowed(&["data.bundle"]),
        writable: false,
    },
];

#[test]
fn registered_formats_can_nest_and_restore_without_zip() {
    static OUTER: FixtureFormat = FixtureFormat {
        info: &FIXTURES[0],
        member: "inner.DATA.BUNDLE",
    };
    static INNER: FixtureFormat = FixtureFormat {
        info: &FIXTURES[1],
        member: "src/code.ts",
    };
    static FORMATS: ArchiveFormats = ArchiveFormats::new(&[&OUTER, &INNER]);
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("outer.bundle");
    fs::write(&path, b"source").unwrap();
    let format = FORMATS.for_path(&path).unwrap();
    assert_eq!(format.info().id, "fixture.outer");
    let outer = Archive::mount_location(path.into(), format).unwrap();
    let filesystems = Filesystems::new(Default::default());
    let Location::Archive { archive, member } = &outer else {
        panic!("expected an archive location");
    };
    let entries = archive.list(member, &filesystems).unwrap();
    let nested = &entries[0].0;
    let format = FORMATS.for_path(nested.name_path()).unwrap();
    assert_eq!(format.info().id, "fixture.inner");
    let inner = Archive::mount_location(nested.clone(), format).unwrap();
    let saved = serde_json::to_vec(&SavedLocation::from(&inner)).unwrap();
    let saved: SavedLocation = serde_json::from_slice(&saved).unwrap();
    assert!(saved.clone().restore(&ArchiveFormats::new(&[])).is_none());
    let restored = saved.restore(&FORMATS).unwrap();
    assert_eq!(restored, inner);
    assert_eq!(restored.parent(), Some(outer));
    let code = restored.resolve_archive_member("src/code.ts").unwrap();
    assert_eq!(code.read_preview(&filesystems).unwrap(), b"source");
    assert!(!code.editable());
    assert!(
        code.save_archive_member(
            crate::document::ContentHash::new(b"source"),
            "edit",
            &filesystems
        )
        .is_err()
    );
}
