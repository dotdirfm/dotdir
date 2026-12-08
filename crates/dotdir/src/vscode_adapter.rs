//! Resolve an approved, signed adapter update or the build-pinned bundled program.
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub(crate) const ID: &str = "dotdirfm.vscode-adapter";
const MANIFEST: &[u8] =
    include_bytes!("../../../extensions/embedded/vscode-adapter/extension.json");
const DIGEST: &[u8; 32] = include_bytes!(concat!(env!("OUT_DIR"), "/adapter.sha256"));

fn directory() -> Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let parent = exe.parent().context("Missing application directory")?;
    let resources = if cfg!(target_os = "macos") && parent.ends_with("Contents/MacOS") {
        parent.parent().unwrap().join("Resources")
    } else {
        parent.to_owned()
    };
    let bundled = resources.join("vscode-adapter");
    // Cargo runs and tests use build output. Packaged executables always use
    // their own resources, including debug application bundles.
    let out = Path::new(env!("OUT_DIR"));
    if resources == parent
        && !bundled.exists()
        && let Some(profile) = out
            .ancestors()
            .find(|p| p.ends_with("build"))
            .and_then(Path::parent)
        && let Ok(profile) = profile.canonicalize()
        && parent.starts_with(profile)
    {
        return Ok(out.join("vscode-adapter"));
    }
    Ok(bundled)
}

fn compatible(manifest: &[u8]) -> Result<()> {
    let raw = serde_json::from_slice(manifest)?;
    let package = dotdir_extension_api::adapter::resolve(
        "extension.json",
        dotdir_extension_api::adapter::PROTOCOL,
    )?
    .import(raw)?;
    let adapter = package
        .contributions
        .get("extensionAdapters")
        .and_then(|a| a.get(0))
        .context("Missing adapter declaration")?;
    ensure!(
        package.identity.id() == ID
            && adapter["format"] == "vsix"
            && adapter["runtime"] == "node"
            && adapter["main"] == "adapter.mjs",
        "Invalid VS Code adapter declaration"
    );
    ensure!(
        adapter["protocols"]
            .as_array()
            .is_some_and(|versions| versions
                .iter()
                .any(|v| v == dotdir_extension_api::services::VERSION)),
        "No compatible VS Code adapter protocol"
    );
    Ok(())
}

fn load(dir: &Path) -> Result<tempfile::TempPath> {
    let manifest = fs::read(dir.join("extension.json"))?;
    ensure!(
        manifest == MANIFEST,
        "Bundled adapter manifest differs from this build"
    );
    compatible(&manifest)?;
    let bytes = fs::read(dir.join("adapter.mjs"))?;
    ensure!(
        &Sha256::digest(&bytes)[..] == DIGEST,
        "Bundled adapter integrity check failed"
    );
    snapshot(&bytes)
}

fn snapshot(bytes: &[u8]) -> Result<tempfile::TempPath> {
    // Execute the exact verified bytes. The owning session removes the snapshot
    // on shutdown, including when Node crashes or fails to start.
    let mut script = tempfile::Builder::new()
        .prefix("dotdir-vscode-")
        .suffix(".mjs")
        .tempfile()?;
    script.write_all(bytes)?;
    Ok(script.into_temp_path())
}

fn signed(root: &Path) -> Result<(serde_json::Value, Vec<u8>)> {
    let signed = crate::native_package::adapter_manifest(root)?;
    dotdir_extension_host::discovery::check_manifest(root, &signed)?;
    let declaration = crate::native_package::bytes(&root.join("extension.json"), 256 * 1024)?;
    ensure!(
        signed["dotdirManifestSha256"] == format!("{:x}", Sha256::digest(&declaration)),
        "Adapter declaration changed"
    );
    compatible(&declaration)?;
    let target = signed["dotdirAdapter"]["platform"]
        .as_str()
        .context("Missing adapter platform")?;
    ensure!(
        target == "universal" || Some(target) == crate::open_vsx::target_platform(),
        "Incompatible adapter platform"
    );
    let bytes = crate::native_package::bytes(&root.join("adapter.mjs"), 16 * 1024 * 1024)?;
    ensure!(
        signed["dotdirAdapter"]["sha256"] == format!("{:x}", Sha256::digest(&bytes)),
        "Adapter program integrity check failed"
    );
    Ok((signed, bytes))
}

pub(crate) fn verify(
    root: &Path,
    observed: &serde_json::Value,
    platform: Option<&str>,
) -> Result<()> {
    let (manifest, _) = signed(root)?;
    ensure!(
        &manifest == observed
            && manifest["dotdirAdapter"]["platform"] == platform.unwrap_or("universal"),
        "Adapter identity changed"
    );
    Ok(())
}

pub(super) fn program(installed: Option<&Path>) -> Result<tempfile::TempPath> {
    if let Some(root) = installed {
        crate::open_vsx::check_host_package(root)?;
        let (_, bytes) = signed(root).context("Checking installed VS Code Compatibility")?;
        return snapshot(&bytes);
    }
    let dir = directory()?;
    load(&dir).with_context(|| format!("Loading VS Code Compatibility from {}", dir.display()))
}

#[test]
fn adapter_requires_compatible_verified_resources() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    assert!(load(root).is_err());
    fs::write(root.join("extension.json"), MANIFEST)?;
    fs::write(root.join("adapter.mjs"), "modified")?;
    assert!(load(root).is_err());
    fs::write(root.join("adapter.mjs"), super::bundle::HOST)?;
    let script = load(root)?;
    fs::write(root.join("adapter.mjs"), "changed after validation")?;
    assert_eq!(fs::read(&script)?, super::bundle::HOST.as_bytes());
    let path = script.to_path_buf();
    drop(script);
    assert!(!path.exists());
    let mut manifest: serde_json::Value = serde_json::from_slice(MANIFEST)?;
    manifest["contributes"]["extensionAdapters"][0]["protocols"] = serde_json::json!([999]);
    assert!(compatible(&serde_json::to_vec(&manifest)?).is_err());
    Ok(())
}

#[test]
#[ignore = "run scripts/test-vscode-adapter.py with an ephemeral Ed25519 key"]
fn signed_offline_adapter_roundtrip() -> Result<()> {
    use crate::{native_package::FIXTURE_KEY, open_vsx};
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("extensions");
    let archive = PathBuf::from(std::env::var("DOTDIR_TEST_VSIX")?);
    assert!(open_vsx::install_from_vsix(&archive, &dir).is_err());
    let der = fs::read(std::env::var("DOTDIR_TEST_PUBLIC_DER")?)?;
    FIXTURE_KEY.with(|k| *k.borrow_mut() = Some(der[12..].to_vec()));
    let package = open_vsx::install_from_vsix(&archive, &dir)?;
    assert!(package.requires_enablement);
    let root = package.root.canonicalize()?;
    let mut settings = super::Settings::default();
    let selected = |settings: &super::Settings| {
        super::discover_with_catalog(&dir, settings)
            .1
            .vscode_adapter
            .clone()
    };
    assert_eq!(selected(&settings), None);
    settings.enabled.push(ID.into());
    assert_eq!(selected(&settings).as_ref(), Some(&root));
    let mut policy = crate::policy::Snapshot::default();
    policy.policy = serde_json::from_str(r#"{"AllowedExtensions":{}}"#)?;
    assert!(
        super::discover_permitted(&dir, &settings, None, &policy)
            .1
            .vscode_adapter
            .is_none()
    );
    let script = program(Some(&root))?;
    assert_eq!(fs::read(&script)?, super::bundle::HOST.as_bytes());
    let upgrade = PathBuf::from(std::env::var("DOTDIR_TEST_UPGRADE")?);
    let next = open_vsx::install_from_vsix(&upgrade, &dir)?
        .root
        .canonicalize()?;
    assert_eq!(selected(&settings).as_ref(), Some(&next));
    let upgraded = program(Some(&next))?;
    assert!(fs::read_to_string(&upgraded)?.contains("// upgraded adapter"));
    let mut child = super::extension_node(Path::new("node"))
        .env_remove("DOTDIR_VSCODE_LANGUAGE")
        .arg(&*upgraded)
        .current_dir(tmp.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()?;
    writeln!(
        child.stdin.take().unwrap(),
        "{}",
        serde_json::json!({"type":"initialize","packages":[]})
    )?;
    let output = child.wait_with_output()?;
    assert!(output.status.success());
    assert!(String::from_utf8(output.stdout)?.contains("catalog"));
    // Simulate offline removal without touching the user's Trash.
    fs::rename(next.parent().unwrap(), tmp.path().join("removed"))?;
    assert_eq!(selected(&settings).as_ref(), Some(&root));
    fs::write(root.join("adapter.mjs"), "tampered")?;
    assert!(program(Some(&root)).is_err());
    assert_eq!(selected(&settings), None);
    assert!(program(None).is_ok());
    fs::write(root.join("adapter.mjs"), super::bundle::HOST)?;
    fs::write(root.join("package.sig"), [0; 64])?;
    assert!(program(Some(&root)).is_err());
    assert_eq!(selected(&settings), None);
    FIXTURE_KEY.with(|k| *k.borrow_mut() = None);
    Ok(())
}
