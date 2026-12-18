//! The signed payload binds the product, channel, version and exact package bytes.
//! URLs and installation commands are never supplied by the feed or workspace.
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
const MIRROR: &str = "https://downloads.dotdir.dev";
const GH: &str = "https://github.com/dotdirfm/dotdir/releases";
const KEY: &str = include_str!("../../../scripts/update-public.pem");
#[derive(Deserialize)]
struct Envelope {
    payload: String,
    signature: String,
}
#[derive(Deserialize)]
struct Feed {
    product: String,
    channel: String,
    version: String,
    packages: HashMap<String, Package>,
}
#[derive(Clone, Deserialize)]
struct Package {
    size: u64,
    sha256: String,
}
#[derive(Clone)]
pub struct Update {
    pub version: String,
    package: Package,
    pub file: Option<PathBuf>,
}
fn version(s: &str) -> Result<[u64; 3]> {
    let parts = s
        .split('.')
        .map(str::parse)
        .collect::<Result<Vec<u64>, _>>()?;
    let v: [u64; 3] = parts
        .try_into()
        .map_err(|_| anyhow::anyhow!("Invalid release version"))?;
    ensure!(
        format!("{}.{}.{}", v[0], v[1], v[2]) == s,
        "Invalid release version"
    );
    Ok(v)
}
fn package_name() -> Result<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => Ok("DotDir-macOS-arm64.dmg"),
        ("windows", "x86_64") => Ok("DotDir-Windows-x64-Setup.exe"),
        ("linux", "x86_64") => Ok("DotDir-Linux-x86_64.AppImage"),
        _ => bail!("No official DotDir package for this platform"),
    }
}
fn parse(raw: &[u8], key: &[u8], name: &str, current: &str) -> Result<Option<Update>> {
    let e: Envelope = serde_json::from_slice(raw)?;
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
        .verify(e.payload.as_bytes(), &STANDARD.decode(e.signature)?)
        .map_err(|_| anyhow::anyhow!("Invalid DotDir update signature"))?;
    let mut f: Feed = serde_json::from_str(&e.payload)?;
    ensure!(
        f.product == "dev.dotdir.native" && f.channel == "stable",
        "Wrong product or channel"
    );
    if version(&f.version)? <= version(current)? {
        return Ok(None);
    }
    let package = f
        .packages
        .remove(name)
        .context("Missing platform package")?;
    ensure!(
        (1..=1024 * 1024 * 1024).contains(&package.size) && package.sha256.len() == 64,
        "Invalid package metadata"
    );
    Ok(Some(Update {
        version: f.version,
        package,
        file: None,
    }))
}
fn verify(path: &Path, p: &Package) -> Result<()> {
    let mut file = fs::File::open(path)?;
    ensure!(
        file.metadata()?.len() == p.size,
        "Incomplete DotDir package"
    );
    let mut hash = Sha256::new();
    std::io::copy(&mut file, &mut hash)?;
    ensure!(
        format!("{:x}", hash.finalize()) == p.sha256,
        "DotDir package checksum mismatch"
    );
    Ok(())
}
pub fn directory() -> PathBuf {
    crate::profile::config().join("desktop-updates")
}
pub fn check(download: bool, manual: bool) -> Result<Option<Update>> {
    let mut result = check_at(download, env!("CARGO_PKG_VERSION"), &directory(), manual)?;
    if !official()
        && let Some(update) = &mut result
    {
        update.file = None;
    }
    Ok(result)
}
fn check_at(download: bool, current: &str, cache: &Path, manual: bool) -> Result<Option<Update>> {
    let name = package_name()?;
    let der = STANDARD.decode(KEY.lines().nth(1).context("Missing signing key")?)?;
    let key = der.get(12..).context("Invalid signing key")?;
    let mut raw = Vec::new();
    crate::policy::current()
        .policy
        .distribution
        .desktop(manual)?;
    if crate::downloads::download(
        move || crate::policy::current().policy.distribution.desktop(manual),
        &format!("{MIRROR}/updates/stable.json"),
        65536,
        &mut raw,
    )
    .is_err()
    {
        crate::policy::current()
            .policy
            .distribution
            .desktop(manual)?;
        raw.clear();
        crate::downloads::download(
            move || crate::policy::current().policy.distribution.desktop(manual),
            &format!("{GH}/latest/download/stable.json"),
            65536,
            &mut raw,
        )?;
    }
    let Some(mut update) = parse(&raw, key, name, current)? else {
        return Ok(None);
    };
    let tag = format!("v{}", update.version);
    let dir = cache.join(&tag);
    let path = dir.join(name);
    if verify(&path, &update.package).is_err() {
        if !download {
            return Ok(Some(update));
        }
        fs::create_dir_all(&dir)?;
        let fetch = |url: &str| -> Result<()> {
            crate::policy::current()
                .policy
                .distribution
                .desktop(manual)?;
            let mut tmp = tempfile::NamedTempFile::new_in(&dir)?;
            crate::downloads::download(
                move || crate::policy::current().policy.distribution.desktop(manual),
                url,
                update.package.size,
                tmp.as_file_mut(),
            )?;
            tmp.as_file().sync_all()?;
            verify(tmp.path(), &update.package)?;
            crate::policy::current()
                .policy
                .distribution
                .desktop(manual)?;
            tmp.persist(&path)?;
            Ok(())
        };
        if let Err(first) = fetch(&format!("{MIRROR}/{tag}/{name}")) {
            fetch(&format!("{GH}/download/{tag}/{name}")).with_context(|| {
                crate::tr!(
                    "desktop-update-check-at-mirror-failed-github-fallback",
                    first = first.to_string()
                )
            })?;
        }
    }
    update.file = Some(path);
    Ok(Some(update))
}
pub fn official() -> bool {
    option_env!("DOTDIR_OFFICIAL_RELEASE") == Some("1") && !cfg!(debug_assertions)
}
pub fn notes(v: &str) -> String {
    format!("{GH}/tag/v{v}")
}
pub fn install(update: &Update) -> Result<()> {
    crate::policy::current().policy.distribution.desktop(true)?;
    ensure!(
        official(),
        "Local builds cannot replace themselves. Install the official package from dotdir.dev."
    );
    let file = update
        .file
        .as_ref()
        .context("Download the update first")?
        .canonicalize()?;
    verify(&file, &update.package)?;
    let exe = std::env::current_exe()?.canonicalize()?;
    let target: PathBuf;
    let mut cmd: Command;
    #[cfg(target_os = "macos")]
    {
        target = exe
            .ancestors()
            .nth(3)
            .context("Not an application bundle")?
            .to_owned();
        ensure!(
            target.extension().is_some_and(|e| e == "app")
                && exe.ends_with("Contents/MacOS/dotdir")
                && !target.starts_with("/Volumes")
                && !target.to_string_lossy().contains("/AppTranslocation/"),
            "Move DotDir to Applications before updating"
        );
        tempfile::tempdir_in(target.parent().context("Missing installation folder")?)?;
        cmd = Command::new("/bin/sh");
        cmd.args(["-c", include_str!("update-macos.sh")]);
    }
    #[cfg(target_os = "linux")]
    {
        let _ = exe;
        target = PathBuf::from(
            std::env::var_os("APPIMAGE")
                .context("Only installed AppImages can update automatically")?,
        )
        .canonicalize()?;
        ensure!(target.is_file(), "Missing AppImage");
        tempfile::tempdir_in(target.parent().context("Missing installation folder")?)?;
        cmd = Command::new("/bin/sh");
        cmd.args(["-c", include_str!("update-linux.sh")]);
        for k in [
            "APPIMAGE",
            "APPDIR",
            "ARGV0",
            "LD_LIBRARY_PATH",
            "LD_PRELOAD",
        ] {
            cmd.env_remove(k);
        }
        if let Some(cwd) = std::env::var_os("OWD") {
            cmd.current_dir(cwd);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        target = exe;
        cmd = Command::new(
            PathBuf::from(std::env::var_os("SystemRoot").context("Missing SystemRoot")?)
                .join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
        );
        let script: Vec<u8> = include_str!("update-windows.ps1")
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        cmd.creation_flags(0x08000000).args([
            "-NoProfile",
            "-NonInteractive",
            "-EncodedCommand",
            &STANDARD.encode(script),
        ]);
    }
    #[cfg(windows)]
    let (file, target) = (
        crate::archive::display_local_path(&file),
        crate::archive::display_local_path(&target),
    );
    let log = fs::File::create(directory().join("install.log"))?;
    // The next launch can report a failed installer even after the original UI exits.
    crate::policy::current().policy.distribution.desktop(true)?;
    let pending = directory().join("pending-version");
    fs::write(&pending, &update.version)?;
    let launched = cmd
        .env("DD_SHA256", &update.package.sha256)
        .env("DD_PID", std::process::id().to_string())
        .env("DD_PACKAGE", file)
        .env("DD_TARGET", target)
        .env("DD_VERSION", &update.version)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .spawn();
    if let Err(e) = launched {
        let _ = fs::remove_file(pending);
        return Err(e).context("Starting update installer");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const FEED: &[u8] = include_bytes!("../tests/data/update-070.json");
    #[test]
    fn signed_release_and_tampering() {
        let der = STANDARD.decode(KEY.lines().nth(1).unwrap()).unwrap();
        let read = |raw: &[u8], name: &str, v: &str| parse(raw, &der[12..], name, v);
        for name in [
            "DotDir-macOS-arm64.dmg",
            "DotDir-Windows-x64-Setup.exe",
            "DotDir-Linux-x86_64.AppImage",
        ] {
            assert_eq!(read(FEED, name, "0.6.0").unwrap().unwrap().version, "0.7.0");
            assert!(read(FEED, name, "0.7.0").unwrap().is_none());
            assert!(read(FEED, name, "0.10.0").unwrap().is_none());
            let bad = std::str::from_utf8(FEED).unwrap().replace("0.7.0", "9.7.0");
            assert!(read(bad.as_bytes(), name, "0.6.0").is_err());
        }
        assert!(read(FEED, "unsupported", "0.6.0").is_err());
        assert!(version("../1.2.3").is_err());
    }
    #[test]
    fn rejects_corruption_and_truncation() {
        let f = tempfile::NamedTempFile::new().unwrap();
        let p = Package {
            size: 3,
            sha256: format!("{:x}", Sha256::digest(b"abc")),
        };
        for bytes in ["ab", "xyz", "abcd", "abc"] {
            fs::write(f.path(), bytes).unwrap();
            assert_eq!(verify(f.path(), &p).is_ok(), bytes == "abc");
        }
    }
    #[test]
    #[ignore = "requires the public update service"]
    fn live_feed() {
        let cache = tempfile::tempdir().unwrap();
        let get = |download| {
            check_at(download, "0.0.0", cache.path(), true)
                .unwrap()
                .unwrap()
                .file
        };
        assert!(get(false).is_none());
        let path = get(true).unwrap();
        assert_eq!(get(false).as_ref(), Some(&path));
        fs::write(&path, b"broken").unwrap();
        assert!(get(false).is_none());
        assert_eq!(get(true), Some(path));
    }
}
