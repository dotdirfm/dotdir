//! Bundled adapter resolution. Never search the workspace, PATH or user
//! extensions for a replacement for a missing bundled program.
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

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
        package.identity.id() == "dotdirfm.vscode-adapter"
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
    // Execute the exact verified bytes. The owning session removes the snapshot
    // on shutdown, including when Node crashes or fails to start.
    let mut script = tempfile::Builder::new()
        .prefix("dotdir-vscode-")
        .suffix(".mjs")
        .tempfile()?;
    script.write_all(&bytes)?;
    Ok(script.into_temp_path())
}

pub(super) fn program() -> Result<tempfile::TempPath> {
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
