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

/// The compatibility manifest is signed over its original bytes. When it
/// advertises a portable manifest, require both readers to see the same package.
pub fn check_manifest(root: &Path, legacy: &serde_json::Value) -> Result<()> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let Some(expected) = legacy.get("dotdirManifestSha256") else {
        ensure!(
            legacy.get("dotdirQuickJs").is_none(),
            "Missing portable QuickJS manifest"
        );
        return Ok(());
    };
    let path = root.join("extension.json");
    ensure!(
        path.symlink_metadata()?.is_file(),
        "Expected regular portable manifest"
    );
    let mut raw = Vec::new();
    fs::File::open(path)?
        .take(256 * 1024 + 1)
        .read_to_end(&mut raw)?;
    ensure!(raw.len() <= 256 * 1024, "Oversized portable manifest");
    ensure!(
        expected.as_str() == Some(format!("{:x}", Sha256::digest(&raw)).as_str()),
        "DotDir manifest digest mismatch"
    );
    let value: serde_json::Value = serde_json::from_slice(&raw)?;
    ensure!(value["format"] == 1, "Missing portable manifest version");
    let portable = dotdir_extension_api::ExtensionManifest::dotdir(value)?;
    let mut compat = dotdir_extension_api::package::import(legacy.clone())?;
    if let Some(main) = legacy.get("dotdirQuickJs") {
        let main = main
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("Invalid QuickJS entry"))?;
        ensure!(compat.runtimes.is_empty(), "Ambiguous package runtime");
        compat
            .runtimes
            .push(dotdir_extension_api::Runtime::QuickJs { main: main.into() });
        let file = root.join(main).canonicalize()?;
        ensure!(
            file.starts_with(root.canonicalize()?) && file.is_file(),
            "Invalid QuickJS entry"
        );
    }
    ensure!(
        portable.identity.id() == compat.identity.id()
            && portable.identity.version() == compat.identity.version()
            && portable.display_name == compat.display_name
            && portable.description == compat.description
            && portable.runtimes == compat.runtimes
            && portable.dependencies == compat.dependencies
            && portable.contributions == compat.contributions,
        "Conflicting DotDir and compatibility manifests"
    );
    Ok(())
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
