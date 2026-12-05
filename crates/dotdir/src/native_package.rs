//! Native code is authorized by a product signature, independently of the registry.
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};
pub const ID: &str = "dotdirfm.typescript";
pub const MANIFEST: &str = include_str!("../../../extensions/typescript/package.json");
const DOMAIN: &[u8] = b"dotdir.native.package.v1\0";

pub struct Verified {
    pub binary: PathBuf,
    pub digest: String,
}
fn regular(path: &Path, limit: u64) -> Result<fs::File> {
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.is_file() && meta.len() <= limit,
        "Invalid native package file {}",
        path.display()
    );
    Ok(fs::File::open(path)?)
}
fn bytes(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    regular(path, limit)?
        .take(limit + 1)
        .read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= limit, "Oversized native metadata");
    Ok(data)
}
pub fn hash(path: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    std::io::copy(&mut regular(path, 512 * 1024 * 1024)?, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}
#[cfg(test)]
thread_local! { pub(crate) static FIXTURE_KEY: std::cell::RefCell<Option<Vec<u8>>> = const { std::cell::RefCell::new(None) }; }

pub fn verify(root: &Path, version: &str) -> Result<Verified> {
    verify_provider(root, version, ID)
}
fn verify_provider(root: &Path, version: &str, id: &str) -> Result<Verified> {
    #[cfg(test)]
    if let Some(key) = FIXTURE_KEY.with(|k| k.borrow().clone()) {
        return verify_with_id(
            id,
            root,
            version,
            crate::open_vsx::target_platform().unwrap(),
            &key,
        );
    }
    let der = STANDARD.decode(
        include_str!("../../../scripts/update-public.pem")
            .lines()
            .nth(1)
            .context("Missing publisher key")?,
    )?;
    verify_with_id(
        id,
        root,
        version,
        crate::open_vsx::target_platform().context("Unsupported provider platform")?,
        der.get(12..).context("Invalid publisher key")?,
    )
}
fn verify_with_id(
    id: &str,
    root: &Path,
    version: &str,
    target: &str,
    key: &[u8],
) -> Result<Verified> {
    let raw = bytes(&root.join("package.json"), 256 * 1024)?;
    let signature = bytes(&root.join("package.sig"), 64)?;
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
        .verify(&[DOMAIN, &raw].concat(), &signature)
        .map_err(|_| anyhow::anyhow!("Invalid provider publisher signature"))?;
    let m: serde_json::Value = serde_json::from_slice(&raw)?;
    let name = id
        .strip_prefix("dotdirfm.")
        .filter(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
        .context("Expected a signed .dir provider")?;
    ensure!(
        m["publisher"] == "dotdirfm" && m["name"] == name && m["version"] == version,
        "Signed provider package identity mismatch"
    );
    node_semver::Version::parse(version)?;
    let native = &m["dotdirNative"];
    let viewer = id != ID && m["contributes"]["dotdirViewer"].is_object();
    let capability = if viewer {
        "viewer"
    } else if id == ID {
        "projectedDocuments"
    } else {
        "projection"
    };
    if id != ID && !viewer {
        let rules = m["contributes"]["dotdirVirtualDocuments"]
            .as_array()
            .context("Missing projection rules")?;
        ensure!(
            rules.iter().any(|r| r["native"] == true) && rules.iter().all(|r| r["version"] == 1),
            "Unsupported native projection version"
        );
    }
    ensure!(
        native["protocol"] == 1
            && native["capabilities"]
                .as_array()
                .is_some_and(|c| c.iter().any(|x| x == capability)),
        "Incompatible native provider protocol"
    );
    let expected = native["platforms"][target]
        .as_str()
        .with_context(|| format!("No provider binary for {target}"))?;
    let bin = root.join("bin");
    let platform = bin.join(target);
    for dir in [root, bin.as_path(), platform.as_path()] {
        ensure!(
            dir.symlink_metadata()?.is_dir(),
            "Linked native package directories are not allowed"
        );
    }
    let binary = platform.join(format!("dotdir-{name}{}", std::env::consts::EXE_SUFFIX));
    let digest = hash(&binary)?;
    ensure!(
        digest == expected,
        "provider executable does not match the signed package"
    );
    Ok(Verified { binary, digest })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    #[test]
    fn binds_identity_protocol_platform_and_executable() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let bin = root.join("bin/test");
        fs::create_dir_all(&bin)?;
        let path = bin.join(format!("dotdir-typescript{}", std::env::consts::EXE_SUFFIX));
        fs::write(&path, b"fixture")?;
        let mut m: serde_json::Value = serde_json::from_str(MANIFEST)?;
        m["dotdirNative"]["platforms"]["test"] = hash(&path)?.into();
        let version = m["version"].as_str().unwrap().to_owned();
        let pair = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        let key = pair.public_key().as_ref();
        let sign = |m: &serde_json::Value| -> Result<()> {
            let raw = serde_json::to_vec(m)?;
            fs::write(root.join("package.json"), &raw)?;
            fs::write(
                root.join("package.sig"),
                pair.sign(&[DOMAIN, &raw].concat()).as_ref(),
            )?;
            Ok(())
        };
        sign(&m)?;
        let verified = verify_with_id(ID, root, &version, "test", key)?;
        assert_eq!(verified.binary, path);
        assert_eq!(verified.digest, hash(&path)?);
        assert!(verify_with_id(ID, root, "9.9.9", "test", key).is_err());
        assert!(verify_with_id(ID, root, &version, "other", key).is_err());
        assert!(verify_with_id(ID, root, &version, "test", &[0; 32]).is_err());
        fs::write(&path, b"changed")?;
        assert!(verify_with_id(ID, root, &version, "test", key).is_err());
        fs::write(&path, b"fixture")?;
        m["dotdirNative"]["protocol"] = 2.into();
        sign(&m)?;
        assert!(verify_with_id(ID, root, &version, "test", key).is_err());
        Ok(())
    }
}

pub const BUILTIN: &str = "dotdirfm.typescript-1.0.0-builtin";

pub fn disabled(dir: &Path) -> bool {
    !matches!(dir.join(".typescript-disabled").try_exists(), Ok(false))
}

pub fn set_disabled(dir: &Path, value: bool) -> Result<()> {
    let marker = dir.join(".typescript-disabled");
    if value {
        fs::write(marker, b"")?;
    } else if marker.try_exists()? {
        fs::remove_file(marker)?;
    }
    Ok(())
}

pub fn provision(dir: &Path, restore: bool) -> Result<()> {
    fs::create_dir_all(dir)?;
    let marker = dir.join(".typescript-initialized");
    if !restore && marker.try_exists()? {
        return Ok(());
    }
    let dest = dir.join(BUILTIN);
    if !dest.try_exists()? && (restore || !crate::open_vsx::installed(dir).contains_key(ID)) {
        let stage = tempfile::tempdir_in(dir.parent().context("Missing profile")?)?;
        let root = stage.path().join("extension");
        fs::create_dir(&root)?;
        fs::write(root.join("package.json"), MANIFEST)?;
        fs::write(
            root.join("README.md"),
            include_str!("../../../extensions/typescript/README.md"),
        )?;
        fs::rename(stage.path(), dest)?;
    }
    fs::write(marker, b"")?;
    Ok(())
}

pub fn resolve(dir: &Path, sibling: PathBuf) -> Result<PathBuf> {
    ensure!(
        !disabled(dir),
        "TypeScript is disabled. Enable it in Extensions."
    );
    provision(dir, false)?;
    let package = crate::open_vsx::installed(dir)
        .remove(ID)
        .context("Install dotdirfm.typescript or restore bundled TypeScript in Extensions")?;
    crate::open_vsx::verify_install(&package, &crate::policy::current())?;
    if package.root == dir.join(BUILTIN).join("extension") {
        ensure!(
            fs::read(package.root.join("package.json"))? == MANIFEST.as_bytes(),
            "Invalid bundled TypeScript descriptor"
        );
        return Ok(sibling);
    }
    let verified = verify(&package.root, &package.entry.version)?;
    cache_binary(dir, verified)
}
pub fn provider_binary(root: &Path, id: &str) -> Result<PathBuf> {
    let parent = root.parent().context("Missing package directory")?;
    let package =
        crate::open_vsx::package_in(parent).context("Missing installed native package")?;
    ensure!(
        package.root == root && package.entry.id() == id && id != ID,
        "Projection identity mismatch"
    );
    crate::open_vsx::verify_install(&package, &crate::policy::current())?;
    let verified = verify_provider(root, &package.entry.version, id)?;
    cache_binary(&crate::node_runtime::config().join("extensions"), verified)
}
pub fn check_provider(root: &Path, id: &str, version: &str) -> Result<()> {
    ensure!(id != ID, "Invalid projection identity");
    verify_provider(root, version, id)?;
    Ok(())
}
fn cache_binary(dir: &Path, verified: Verified) -> Result<PathBuf> {
    // Keep running executables outside the install tree so Windows can replace packages.
    let cache = dir
        .parent()
        .context("Missing profile")?
        .join("native-cache");
    fs::create_dir_all(&cache)?;
    let target = cache.join(format!(
        "provider-{}{}",
        verified.digest,
        std::env::consts::EXE_SUFFIX
    ));
    if !target.try_exists()? {
        let temp = tempfile::NamedTempFile::new_in(&cache)?;
        fs::copy(verified.binary, temp.path())?;
        ensure!(
            hash(temp.path())? == verified.digest,
            "Provider changed during installation"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(temp.path(), fs::Permissions::from_mode(0o700))?;
        }
        if let Err(e) = temp.persist_noclobber(&target)
            && !target.try_exists()?
        {
            return Err(e.error.into());
        }
    }
    ensure!(
        hash(&target)? == verified.digest,
        "Cached provider failed verification"
    );
    Ok(target)
}

#[test]
fn default_install_respects_disable_removal_restore_and_tampering() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("extensions");
    let run = || resolve(&dir, PathBuf::from("sibling"));
    assert_eq!(run()?, PathBuf::from("sibling"));
    set_disabled(&dir, true)?;
    assert!(run().is_err());
    set_disabled(&dir, false)?;
    fs::remove_dir_all(dir.join(BUILTIN))?;
    assert!(run().is_err());
    provision(&dir, true)?;
    assert!(run().is_ok());
    fs::rename(dir.join(BUILTIN), dir.join("unsigned"))?;
    assert!(run().is_err());
    Ok(())
}

// Probe a private executable copy only after policy and signature checks.
// The unpacked package stays byte-for-byte identical to its receipt.
pub fn probe(root: &Path, version: &str) -> Result<()> {
    let verified = verify(root, version)?;
    let dir = tempfile::tempdir_in(root.parent().context("Missing staging directory")?)?;
    let exe = dir
        .path()
        .join(format!("provider{}", std::env::consts::EXE_SUFFIX));
    fs::copy(verified.binary, &exe)?;
    ensure!(
        hash(&exe)? == verified.digest,
        "Provider changed while staging"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o700))?;
    }
    describe(&exe, version)
}

fn describe(exe: &Path, version: &str) -> Result<()> {
    use std::{
        process::Stdio,
        time::{Duration, Instant},
    };
    let mut child = crate::vscode::background_command(exe)
        .args([dotdir_language_protocol::PROTOCOL, "describe"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .context("Cannot start the new TypeScript provider")?;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > Duration::from_secs(10) {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("TypeScript provider startup timed out");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    ensure!(
        status.success(),
        "TypeScript startup check failed ({status})"
    );
    let info: serde_json::Value = serde_json::from_reader(
        child
            .stdout
            .take()
            .context("Missing provider response")?
            .take(4096),
    )?;
    ensure!(
        info["id"] == ID
            && info["version"] == version
            && info["protocol"] == 1
            && [
                "projectedDocuments",
                "standardLibraries",
                "readOnlyWorkspace"
            ]
            .iter()
            .all(|required| info["capabilities"]
                .as_array()
                .is_some_and(|a| a.iter().any(|v| v == *required))),
        "TypeScript provider reported incompatible identity, version or capabilities"
    );
    Ok(())
}

#[test]
#[ignore = "requires packaged TypeScript server"]
fn check_upgrade_handshake() -> Result<()> {
    let app = PathBuf::from(std::env::var("DOTDIR_TEST_BINARY")?);
    let exe = app.with_file_name(format!("dotdir-typescript{}", std::env::consts::EXE_SUFFIX));
    let manifest: serde_json::Value = serde_json::from_str(MANIFEST)?;
    describe(&exe, manifest["version"].as_str().unwrap())?;
    assert!(describe(&exe, "0.0.0").is_err());
    Ok(())
}

#[test]
#[ignore = "requires an ephemeral signed VSIX and its test public key"]
fn offline_provider_roundtrip() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("extensions");
    provision(&dir, false)?;
    let archive = PathBuf::from(std::env::var("DOTDIR_TEST_VSIX")?);
    // An arbitrary test publisher must be rejected by the production trust root.
    assert!(crate::open_vsx::install_from_vsix(&archive, &dir).is_err());
    let der = fs::read(std::env::var("DOTDIR_TEST_PUBLIC_DER")?)?;
    FIXTURE_KEY.with(|k| *k.borrow_mut() = Some(der[12..].to_vec()));
    let package = crate::open_vsx::install_from_vsix(&archive, &dir)?;
    let run = || resolve(&dir, PathBuf::from("unused"));
    let exe = run()?;
    describe(&exe, &package.entry.version)?;
    set_disabled(&dir, true)?;
    assert!(run().is_err());
    set_disabled(&dir, false)?;
    fs::write(package.root.join("package.sig"), [0; 64])?;
    assert!(run().is_err());
    FIXTURE_KEY.with(|k| *k.borrow_mut() = None);
    Ok(())
}
