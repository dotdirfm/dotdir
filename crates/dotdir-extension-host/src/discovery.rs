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
    let file = if nested.join("package.json").try_exists()? {
        "package.json"
    } else {
        "extension.yaml"
    };
    match nested.join(file).symlink_metadata() {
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

pub fn portable_path(root: &Path) -> Result<PathBuf> {
    for name in ["extension.json", "package.json", "package.sig"] {
        ensure!(
            !root.join(name).try_exists()?,
            "Unexpected file in DotDir package: {name}"
        );
    }
    Ok(root.join("extension.yaml"))
}
/// Project the single portable declaration into the existing inventory view.
/// Only explicitly mapped fields are exposed. A QuickJS entry must never start Node.
pub fn inventory_bytes(raw: &[u8]) -> Result<Value> {
    use sha2::{Digest, Sha256};
    let m = dotdir_extension_api::manifest_bytes(raw)?;
    ensure!(
        m["format"] == 1 && m["runtime"] != "node",
        "Expected a portable package"
    );
    dotdir_extension_api::ExtensionManifest::dotdir(m.clone())?;
    let (publisher, name) = m["id"].as_str().unwrap().split_once('.').unwrap();
    let mut v = serde_json::json!({"publisher":publisher,"name":name,"displayName":m["name"],"version":m["version"],
        "description":m["description"],
        "dotdirManifestSha256":format!("{:x}",Sha256::digest(raw)),
        "contributes":m.get("contributes").cloned().unwrap_or_else(||serde_json::json!({}))});
    for (from, to) in [
        ("native", "dotdirNative"),
        ("permissions", "dotdirPermissions"),
        ("adapter", "dotdirAdapter"),
        ("dependencies", "dotdirDependencies"),
        ("main", "dotdirQuickJs"),
    ] {
        if let Some(value) = m.get(from) {
            v[to] = value.clone();
        }
    }
    Ok(v)
}

/// Select by the manifest on disk. A VSIX importer never receives the
/// normalized inventory view of a DotDir manifest.
pub fn installed(root: &Path) -> Result<dotdir_extension_api::ExtensionManifest> {
    let source = if root.join("package.json").try_exists()? {
        importer("package.json")?
    } else {
        importer("extension.yaml")?
    };
    let raw = read(root, source)?;
    if source.filename == "package.json" {
        check_manifest(root, &raw)?;
    }
    source.import(raw)
}

pub fn inventory(root: &Path) -> Result<Value> {
    if !root.join("package.json").try_exists()? && root.ends_with("extension") {
        let path = portable_path(root)?;
        let meta = path.symlink_metadata()?;
        ensure!(
            meta.is_file() && meta.len() <= 256 * 1024,
            "Invalid portable manifest"
        );
        return inventory_bytes(&fs::read(path)?);
    }
    read(root, importer("package.json")?)
}
pub fn read(root: &Path, importer: &Importer) -> Result<Value> {
    let portable = importer.filename == "extension.yaml";
    let path = if portable {
        portable_path(root)?
    } else {
        root.join(importer.filename)
    }
    .canonicalize()?;
    ensure!(
        path.starts_with(root.canonicalize()?) && path.is_file(),
        "Extension manifest escapes its root or is not a file"
    );
    if portable {
        return dotdir_extension_api::manifest_bytes(&fs::read(path)?);
    }
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}

/// VSIX and DotDir are disjoint inputs. Only the YAML reader can supply
/// privileged DotDir entry points and the corresponding inventory digest.
pub fn check_manifest(root: &Path, manifest: &Value) -> Result<()> {
    if root.join("package.json").try_exists()? {
        for name in [
            "extension.yaml",
            "extension.json",
            "package.sig",
            "extension.sig",
        ] {
            ensure!(
                !root.join(name).try_exists()?,
                "Ambiguous extension package"
            );
        }
        for key in [
            "dotdirManifestSha256",
            "dotdirQuickJs",
            "dotdirPermissions",
            "dotdirDependencies",
            "dotdirNative",
            "dotdirAdapter",
        ] {
            ensure!(
                manifest.get(key).is_none(),
                "Reserved DotDir field in VSIX: {key}"
            );
        }
        return Ok(());
    }
    let path = portable_path(root)?;
    ensure!(
        path.symlink_metadata()?.is_file(),
        "Expected regular manifest"
    );
    use std::io::Read;
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(256 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    let current = inventory_bytes(&bytes)?;
    ensure!(&current == manifest, "DotDir manifest changed");
    if let Some(main) = current["dotdirQuickJs"].as_str() {
        let file = root.join(main).canonicalize()?;
        ensure!(
            file.starts_with(root.canonicalize()?) && file.is_file(),
            "Invalid QuickJS entry"
        );
    }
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

#[test]
fn reject_legacy_and_bind_exact_yaml_bytes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("extension");
    fs::create_dir(&root)?;
    let raw=br#"{"format":1,"api_version":1,"id":"example.tools","name":"Tools","version":"1.0.0","runtime":"declarative","contributes":{}}"#;
    let manifest = inventory_bytes(raw)?;
    fs::write(root.join("extension.json"), raw)?;
    assert!(check_manifest(&root, &manifest).is_err());
    fs::write(root.join("extension.yaml"), raw)?;
    assert!(check_manifest(&root, &manifest).is_err());
    fs::remove_file(root.join("extension.json"))?;
    check_manifest(&root, &manifest)?;
    fs::write(
        root.join("extension.yaml"),
        [raw.as_slice(), b"\n"].concat(),
    )?;
    assert!(check_manifest(&root, &manifest).is_err());
    Ok(())
}
