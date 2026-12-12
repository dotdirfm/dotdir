use anyhow::{Result, bail};
use dotdir_archive_api::*;
use std::{io::Cursor, path::Path};
struct Keys;
impl PasswordAccess for Keys {
    fn unlock(&self, _: &Path, verify: &mut dyn FnMut(&[u8]) -> Result<bool>) -> Result<Password> {
        assert!(!verify(b"wrong")?);
        assert!(verify(b"correct")?);
        Ok(Password::new(b"correct".to_vec()))
    }
}
struct Cancel;
impl PasswordAccess for Cancel {
    fn check_cancelled(&self) -> Result<()> {
        bail!("cancelled")
    }
    fn unlock(&self, _: &Path, _: &mut dyn FnMut(&[u8]) -> Result<bool>) -> Result<Password> {
        unreachable!()
    }
}
fn input<'a>(name: &str, data: &'a [u8]) -> Input<'a> {
    Input {
        path: name.into(),
        size: data.len() as u64,
        modified: None,
        unix_mode: None,
        contents: Some(Box::new(move |read| read(&mut &data[..]))),
    }
}
fn extract(reader: &dyn ArchiveReader, name: &str) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    reader.with_member(Path::new(name), &Keys, &mut |r| {
        r.read_to_end(&mut bytes)?;
        Ok(())
    })?;
    Ok(bytes)
}
#[test]
fn worker_roundtrip() -> Result<()> {
    let path = Path::new(WORKER);
    let id = FORMAT.info().id;
    let data = vec![43; 320_000];
    let mut opts = CreationOptions::new();
    if FORMAT.info().writable {
        opts.insert(
            "password",
            OptionValue::Secret(Password::new(b"correct".to_vec())),
        );
    } else {
        opts.insert("compression", OptionValue::Text("gzip".into()));
    }
    let mut output = Cursor::new(vec![]);
    worker::create(
        path,
        id,
        &[input("folder/file", &data), input("empty", b"")],
        &opts,
        &mut output,
    )?;
    let bytes = output.into_inner();
    let open = |b| worker::open(path, id, VirtualFile::memory(b), &Keys);
    let reader = open(bytes.clone())?;
    assert_eq!(extract(&*reader, "folder/file")?, data);
    assert!(extract(&*reader, "empty")?.is_empty());
    let mut outer = Cursor::new(vec![]);
    worker::create(
        path,
        id,
        &[input("nested", &bytes)],
        &Default::default(),
        &mut outer,
    )?;
    let nested = open(extract(&*open(outer.into_inner())?, "nested")?)?;
    assert_eq!(extract(&*nested, "folder/file")?, data);
    if FORMAT.info().writable {
        let mut revised = Cursor::new(vec![]);
        let remove = ["empty".into()];
        let write = [input("folder/file", b"replacement")];
        let changes = || Changes {
            remove: &remove,
            write: &write,
        };
        assert!(reader.rewrite(changes(), &Cancel, &mut revised).is_err());
        reader.rewrite(changes(), &Keys, &mut revised)?;
        let updated = open(revised.into_inner())?;
        assert_eq!(extract(&*updated, "folder/file")?, b"replacement");
        assert!(extract(&*updated, "empty").is_err());
        assert_eq!(extract(&*reader, "folder/file")?, data);
    }
    Ok(())
}
#[test]
fn rejects_partial_source_and_failed_destination() {
    let mut broken = input("bad", b"partial");
    broken.size += 1;
    assert!(
        worker::create(
            Path::new(WORKER),
            FORMAT.info().id,
            &[broken],
            &Default::default(),
            &mut Cursor::new(vec![])
        )
        .is_err()
    );
    let mut tiny = [0u8; 2];
    assert!(
        worker::create(
            Path::new(WORKER),
            FORMAT.info().id,
            &[input("file", b"data")],
            &Default::default(),
            &mut Cursor::new(&mut tiny[..])
        )
        .is_err()
    );
}
