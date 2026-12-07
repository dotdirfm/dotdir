//! Host-owned filesystem boundary. Importers receive JSON, never an instruction
//! to execute the discovered package or a path supplied by another extension.
use anyhow::{Result, ensure};
use dotdir_extension_api::adapter::{self, Importer};
use serde_json::Value;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub fn importer(filename: &str) -> Result<&'static Importer> {
    adapter::resolve(filename, adapter::PROTOCOL)
}

/// A nested VSIX takes precedence even if its manifest is malformed. Falling
/// back to a different outer package in that case could change the owner.
pub fn package_root(directory: &Path) -> Result<PathBuf> {
    let nested = directory.join("extension");
    match nested
        .join(importer("package.json")?.filename)
        .symlink_metadata()
    {
        Ok(_) => {
            ensure!(
                nested
                    .canonicalize()?
                    .starts_with(directory.canonicalize()?),
                "Nested package escapes its installation directory"
            );
            Ok(nested)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(directory.to_owned()),
        Err(e) => Err(e.into()),
    }
}

pub fn read(root: &Path, importer: &Importer) -> Result<Value> {
    let path = root.join(importer.filename).canonicalize()?;
    ensure!(
        path.starts_with(root.canonicalize()?) && path.is_file(),
        "Extension manifest escapes its root or is not a file"
    );
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    #[test]
    fn allow_linked_installation_but_reject_escaping_nested_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("package");
        let link = dir.path().join("profile-link");
        let outside = dir.path().join("outside");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("package.json"), "{}").unwrap();
        symlink(&root, &link).unwrap();
        assert_eq!(package_root(&link).unwrap(), link);
        symlink(&outside, root.join("extension")).unwrap();
        assert!(package_root(&link).is_err());
    }
}
