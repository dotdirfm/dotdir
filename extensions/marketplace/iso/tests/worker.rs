use anyhow::Result;
use dotdir_archive_api::*;
use std::{io::Read, path::Path};
struct NoPassword;
impl PasswordAccess for NoPassword {
    fn unlock(&self, _: &Path, _: &mut dyn FnMut(&[u8]) -> Result<bool>) -> Result<Password> {
        unreachable!()
    }
}
fn image(name: &[u8]) -> VirtualFile {
    let mut b = vec![0; 20 * 2048];
    for (i, kind) in [(16, 1), (17, 255)] {
        b[i * 2048] = kind;
        b[i * 2048 + 1..i * 2048 + 6].copy_from_slice(b"CD001");
    }
    b[16 * 2048 + 129] = 8;
    let root = 16 * 2048 + 156;
    b[root + 2] = 18;
    b[root + 11] = 8;
    let file = 18 * 2048;
    b[file] = (33 + name.len()) as u8;
    b[file + 2] = 19;
    b[file + 10] = 3;
    b[file + 32] = name.len() as u8;
    b[file + 33..file + 33 + name.len()].copy_from_slice(name);
    b[19 * 2048..19 * 2048 + 3].copy_from_slice(b"abc");
    VirtualFile::memory(b)
}
#[test]
fn reads_only_member_extent_and_rejects_traversal() -> Result<()> {
    let program = Path::new(env!("CARGO_BIN_EXE_dotdir-iso"));
    let disc = worker::open(
        program,
        "iso",
        image(b"FILE.TXT;1").mark_protected(),
        &NoPassword,
    )?;
    let file = disc.seekable_member(Path::new("FILE.TXT"))?.unwrap();
    assert!(file.is_protected());
    assert_eq!(std::io::read_to_string(file)?, "abc");
    assert!(worker::open(program, "iso", image(b"../bad"), &NoPassword).is_err());
    assert!(worker::open(program, "wrong", image(b"ok"), &NoPassword).is_err());
    let mut padded = vec![0; 31];
    image(b"NESTED;1").read_to_end(&mut padded)?;
    let nested = VirtualFile::memory(padded).slice(31, 20 * 2048)?;
    let archive = worker::open(program, "iso", nested, &NoPassword)?;
    archive.with_member(Path::new("NESTED"), &NoPassword, &mut |r| {
        assert_eq!(std::io::read_to_string(r)?, "abc");
        Ok(())
    })?;
    Ok(())
}
