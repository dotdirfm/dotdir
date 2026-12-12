//! Resolve the installed, signed VS Code Compatibility adapter.
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
#[cfg(test)]
use std::fs;
use std::{io::Write, path::Path};

pub(crate) const ID: &str = "dotdirfm.vscode-adapter";
pub(crate) fn provides_dependency(id: &str) -> bool {
    matches!(id, "vscode.git" | "vscode.git-base")
}
// Adapter feature compatibility is independent of the shared service envelope.
// Version 2 requires editor registration routing and per-document editing rules.
const ADAPTER_PROTOCOL: u64 = 3;
#[cfg(test)]
const MANIFEST: &[u8] =
    include_bytes!("../../../../extensions/marketplace/vscode-adapter/extension.yaml");
fn compatible(manifest: &[u8]) -> Result<()> {
    let raw = dotdir_extension_api::manifest_bytes(manifest)?;
    let package = dotdir_extension_api::adapter::resolve(
        "extension.yaml",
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
            .is_some_and(|versions| versions.iter().any(|v| v == ADAPTER_PROTOCOL)),
        "No compatible VS Code adapter protocol"
    );
    Ok(())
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
    let declaration = crate::native_package::bytes(
        &dotdir_extension_host::discovery::portable_path(root)?,
        256 * 1024,
    )?;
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

pub(crate) fn program(installed: Option<&Path>) -> Result<tempfile::TempPath> {
    let root = installed.context("VS Code Compatibility is not installed")?;
    crate::open_vsx::check_host_package(root)?;
    let (_, bytes) = signed(root).context("Checking installed VS Code Compatibility")?;
    snapshot(&bytes)
}

#[cfg(test)]
pub(crate) fn install_fixture(root: &Path, settings: &mut super::Settings) -> Result<()> {
    let der = fs::read(std::env::var("DOTDIR_TEST_PUBLIC_DER")?)?;
    crate::native_package::FIXTURE_KEY.with(|key| *key.borrow_mut() = Some(der[12..].to_vec()));
    crate::open_vsx::install_from_vsix(Path::new(&std::env::var("DOTDIR_TEST_VSIX")?), root)?;
    settings.enabled.push(ID.into());
    Ok(())
}

#[test]
fn adapter_requires_marketplace_installation() -> Result<()> {
    assert!(program(None).is_err());
    let mut manifest: serde_json::Value = dotdir_extension_api::manifest_bytes(MANIFEST)?;
    manifest["contributes"]["extensionAdapters"][0]["protocols"] = serde_json::json!([1]);
    assert!(compatible(&serde_json::to_vec(&manifest)?).is_err());
    Ok(())
}

#[test]
#[ignore = "run scripts/test-vscode-adapter.py with an ephemeral Ed25519 key"]
fn signed_offline_adapter_roundtrip() -> Result<()> {
    use crate::{native_package::FIXTURE_KEY, open_vsx};
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path().join("extensions");
    use std::path::PathBuf;
    let archive = PathBuf::from(std::env::var("DOTDIR_TEST_VSIX")?);
    assert!(open_vsx::install_from_vsix(&archive, &dir).is_err());
    let der = fs::read(std::env::var("DOTDIR_TEST_PUBLIC_DER")?)?;
    FIXTURE_KEY.with(|k| *k.borrow_mut() = Some(der[12..].to_vec()));
    // A pre-adapter profile already owns its VSIX and enablement settings.
    let client = dir.join("example.client");
    fs::create_dir_all(&client)?;
    fs::write(
        client.join("package.json"),
        r#"{"publisher":"example","name":"client","version":"1.0.0","main":"main.js"}"#,
    )?;
    fs::write(client.join("main.js"), "exports.activate = () => {};")?;
    let mut settings = super::Settings::default();
    settings.enabled.push("example.client".into());
    let check_client = |settings: &super::Settings| {
        let (extensions, _) = super::discover_with_catalog(&dir, settings);
        assert!(
            extensions
                .iter()
                .any(|e| e.id == "example.client" && settings.enabled(&e.id))
        );
    };
    check_client(&settings);
    let package = open_vsx::install_from_vsix(&archive, &dir)?;
    assert!(package.requires_enablement);
    let root = package.root.canonicalize()?;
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
    let probe = |label: &str, script: &Path, digest: String| -> Result<()> {
        println!("{label} / adapter protocol {ADAPTER_PROTOCOL} / SHA-256 {digest}");
        let status = std::process::Command::new(
            std::env::var_os("DOTDIR_TEST_PYTHON").context("Python interpreter")?,
        )
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/adapter-parity.py"))
        .arg(script)
        .arg(digest)
        .status()?;
        ensure!(status.success(), "Adapter parity fixture failed");
        Ok(())
    };
    assert!(program(None).is_err());
    program(selected(&settings).as_deref())?;
    let upgrade = PathBuf::from(std::env::var("DOTDIR_TEST_UPGRADE")?);
    let next = open_vsx::install_from_vsix(&upgrade, &dir)?
        .root
        .canonicalize()?;
    assert_eq!(selected(&settings).as_ref(), Some(&next));
    check_client(&settings);
    let upgraded = program(selected(&settings).as_deref())?;
    let digest = signed(&next)?.0["dotdirAdapter"]["sha256"]
        .as_str()
        .unwrap()
        .to_owned();
    probe(
        "Installed signed upgrade, fallback unavailable",
        &upgraded,
        digest,
    )?;
    super::tests::exercise_trust(Some(&upgrade))?;
    settings.enabled.retain(|id| id != ID);
    assert_eq!(selected(&settings), None);
    check_client(&settings);
    settings.enabled.push(ID.into());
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
    assert!(program(None).is_err());
    check_client(&settings);
    fs::write(root.join("adapter.mjs"), b"restored adapter")?;
    fs::write(root.join("extension.sig"), [0; 64])?;
    assert!(program(Some(&root)).is_err());
    assert_eq!(selected(&settings), None);
    FIXTURE_KEY.with(|k| *k.borrow_mut() = None);
    Ok(())
}

pub(crate) fn git_request(
    folder: Option<&Path>,
    trusted: bool,
    params: &serde_json::Value,
) -> Result<serde_json::Value> {
    let Some(mut worker) = crate::git_client::adapter_worker(folder, "vscode.git", 1)? else {
        ensure!(
            params["action"].is_null(),
            "Enable a provider for the VS Code Git API"
        );
        return Ok(serde_json::json!([]));
    };
    worker
        .request::<Result<serde_json::Value, String>>(
            &serde_json::json!({"Extension":[folder,trusted,params]}),
            std::time::Duration::from_secs(120),
            &Default::default(),
        )
        .map_err(|e| anyhow::anyhow!("Git API interrupted. Outcome unknown: {e:#}"))?
        .map_err(|e| anyhow::anyhow!(e))
}

#[test]
#[ignore = "Set DOTDIR_PUBLIC_ADAPTER to the published package for this platform"]
fn install_published_adapter() -> Result<()> {
    let profile = tempfile::tempdir()?;
    let dir = profile.path().join("extensions");
    let archive = std::env::var("DOTDIR_PUBLIC_ADAPTER")?;
    let installed = crate::open_vsx::install_from_vsix(Path::new(&archive), &dir)?;
    let mut settings = super::Settings::default();
    settings.enabled.push(ID.into());
    let (_, catalog) = super::discover_with_catalog(&dir, &settings);
    assert_eq!(catalog.vscode_adapter, Some(installed.root.canonicalize()?));
    let script = program(catalog.vscode_adapter.as_deref())?;
    assert!(!fs::read(&script)?.is_empty());
    settings.enabled.clear();
    assert!(
        super::discover_with_catalog(&dir, &settings)
            .1
            .vscode_adapter
            .is_none()
    );
    assert!(program(None).is_err());
    Ok(())
}
