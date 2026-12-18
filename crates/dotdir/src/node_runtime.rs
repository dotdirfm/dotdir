//! Node runtimes are shared by windows. Only binaries installed here are owned by DotDir.
use anyhow::{Context, Result, bail, ensure};
use node_semver::{Range, Version};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::Mutex,
    time::SystemTime,
};
pub const OFFICIAL: &str = "https://nodejs.org/dist";
const EXE: &str = if cfg!(windows) { "node.exe" } else { "node" };
const MARK: &str = ".dotdir-node";
pub fn has_downloads() -> bool {
    root().is_dir()
}
fn root() -> PathBuf {
    crate::profile::config().join("runtimes/node")
}
#[derive(Clone, Debug)]
pub struct Runtime {
    pub version: Version,
    pub path: PathBuf,
    pub managed: bool,
}
fn supported(v: &Version) -> bool {
    !v.is_prerelease() && (v.major, v.minor) >= (22, 15)
}
pub fn probe(path: &Path) -> Option<Version> {
    static CACHE: Mutex<BTreeMap<PathBuf, (SystemTime, u64, Version)>> =
        Mutex::new(BTreeMap::new());
    let meta = path.metadata().ok()?;
    let time = meta.modified().ok()?;
    if let Some((t, size, v)) = CACHE.lock().ok()?.get(path)
        && *t == time
        && *size == meta.len()
    {
        return Some(v.clone());
    }
    use std::{
        process::Stdio,
        time::{Duration, Instant},
    };
    let mut child = crate::extension_adapter::background_command(path)
        .env_remove("NODE_OPTIONS")
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return None,
            Ok(None) if start.elapsed() < Duration::from_secs(4) => {
                std::thread::sleep(Duration::from_millis(10))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut stdout = vec![];
    child
        .stdout
        .take()?
        .take(256)
        .read_to_end(&mut stdout)
        .ok()?;
    let v = Version::parse(
        std::str::from_utf8(&stdout)
            .ok()?
            .trim()
            .trim_start_matches('v'),
    )
    .ok()?;
    CACHE
        .lock()
        .ok()?
        .insert(path.into(), (time, meta.len(), v.clone()));
    Some(v)
}
fn children(dir: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
}
fn owned(path: &Path) -> bool {
    path.parent().is_some_and(|p| {
        p.parent() == Some(root().as_path())
            && !p.is_symlink()
            && !p.join(MARK).is_symlink()
            && p.join(MARK).is_file()
            && path == p.join(EXE)
    })
}
pub fn inventory(preferred: Option<&Path>) -> Vec<Runtime> {
    let mut paths = preferred
        .into_iter()
        .map(Path::to_owned)
        .collect::<Vec<_>>();
    paths.extend(
        env::split_paths(&env::var_os("PATH").unwrap_or_default())
            .filter(|p| p.is_absolute())
            .map(|p| p.join(EXE)),
    );
    paths.extend(
        ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"].map(|p| Path::new(p).join(EXE)),
    );
    for key in ["ProgramFiles", "NVM_SYMLINK", "NVM_HOME"] {
        if let Some(dir) = env::var_os(key).map(PathBuf::from) {
            paths.push(dir.join(EXE));
            paths.push(dir.join("nodejs").join(EXE));
            if key == "NVM_HOME" {
                paths.extend(children(&dir).map(|p| p.join(EXE)))
            }
        }
    }
    if let Some(nvm) = env::var_os("NVM_DIR")
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|p| p.join(".nvm")))
    {
        paths.extend(children(&nvm.join("versions/node")).map(|p| p.join("bin").join(EXE)));
    }
    paths.extend(children(&root()).map(|p| p.join(EXE)).filter(|p| {
        owned(p)
            && p.parent()
                .unwrap()
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|s| Version::parse(s).is_ok())
    }));
    let mut seen = BTreeSet::new();
    let mut result = paths
        .into_iter()
        .filter_map(|p| {
            let canonical = p.canonicalize().ok()?;
            if !seen.insert(canonical) {
                return None;
            }
            Some(Runtime {
                version: probe(&p)?,
                managed: owned(&p),
                path: p,
            })
        })
        .collect::<Vec<_>>();
    result.sort_by(|a, b| b.version.cmp(&a.version).then(a.managed.cmp(&b.managed)));
    result
}
pub fn matches(v: &Version, ranges: &[String]) -> Result<bool> {
    let mut ok = supported(v);
    for s in ranges {
        let r = Range::parse(s).with_context(|| {
            crate::tr!(
                "node-runtime-matches-invalid-engines-node-range",
                s = s.to_string()
            )
        })?;
        ok &= v.satisfies(&r);
    }
    Ok(ok)
}
pub fn choose<'a>(
    all: &'a [Runtime],
    preferred: Option<&Path>,
    ranges: &[String],
) -> Result<Option<&'a Runtime>> {
    let mut common = Range::parse(">=22.15.0")?;
    for s in ranges {
        let range = Range::parse(s).with_context(|| {
            crate::tr!(
                "node-runtime-choose-invalid-engines-node-range",
                s = s.to_string()
            )
        })?;
        common = common.intersect(&range).with_context(|| {
            crate::tr!(
                "node-runtime-choose-conflicting-node-js-requirements-dotdir-needs-22-15",
                ranges = format!("{ranges:?}")
            )
        })?;
    }
    Ok(all
        .iter()
        .filter(|r| supported(&r.version) && r.version.satisfies(&common))
        .max_by_key(|r| (Some(r.path.as_path()) == preferred, &r.version, !r.managed)))
}

// Some consumers own only a Command, so retain shared leases until this app exits.
// Other processes can clean a retired version on their next inventory refresh.
pub fn retain(path: &Path) -> Result<()> {
    if owned(path) {
        static LEASES: Mutex<BTreeMap<PathBuf, File>> = Mutex::new(BTreeMap::new());
        let mut leases = LEASES.lock().unwrap();
        if !leases.contains_key(path) {
            let f = File::open(path.parent().unwrap().join(MARK))?;
            f.try_lock_shared()?;
            leases.insert(path.into(), f);
        }
    }
    Ok(())
}
pub fn remove(runtime: &Runtime) -> Result<()> {
    let path = &runtime.path;
    ensure!(
        runtime.managed && owned(path),
        "Only DotDir downloads can be removed"
    );
    let dir = path.parent().unwrap();
    let marker = dir.join(MARK);
    let lock = File::open(&marker)?;
    lock.try_lock()
        .context("Node.js is in use. Retry after restarting DotDir")?;
    fs::remove_file(path)?;
    fs::remove_file(marker)?;
    drop(lock);
    let _ = fs::remove_dir(dir);
    Ok(())
}
pub fn cleanup(all: &[Runtime], used: &BTreeSet<PathBuf>) {
    for r in all.iter().filter(|r| r.managed) {
        let marker = r.path.parent().unwrap().join(MARK);
        if used.contains(&r.path) {
            if fs::read_to_string(&marker).as_deref().ok() != Some("assigned") {
                let _ = fs::write(marker, "assigned");
            }
        } else if fs::read_to_string(marker).as_deref().ok() == Some("assigned") {
            let _ = remove(r);
        }
    }
}

fn platform() -> Result<String> {
    let os = match env::consts::OS {
        "macos" => "darwin",
        "windows" => "win",
        "linux" => "linux",
        other => bail!("Unsupported OS {other}"),
    };
    let arch = match env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => bail!("Unsupported CPU {other}"),
    };
    Ok(format!("{os}-{arch}"))
}
fn archive(v: &Version) -> Result<String> {
    Ok(format!(
        "node-v{v}-{}.{}",
        platform()?,
        if cfg!(windows) { "zip" } else { "tar.gz" }
    ))
}
fn fetch(base: &str, name: &str, limit: u64) -> Result<Vec<u8>> {
    crate::policy::current().policy.distribution.node()?;
    let url = format!("{}/{name}", base.trim_end_matches('/'));
    ensure!(
        url::Url::parse(&url)?.scheme() == "https",
        "Use an HTTPS Node distribution URL"
    );
    let mut bytes = vec![];
    crate::downloads::download(
        || crate::policy::current().policy.distribution.node(),
        &url,
        limit,
        &mut bytes,
    )?;
    crate::policy::current().policy.distribution.node()?;
    Ok(bytes)
}
pub fn releases(base: &str, ranges: &[String]) -> Result<Vec<(Version, bool)>> {
    let index: Vec<Value> = serde_json::from_slice(&fetch(base, "index.json", 16 << 20)?)?;
    let target = platform()?.replace("darwin", "osx");
    let target = match env::consts::OS {
        "windows" => format!("{target}-zip"),
        "macos" => format!("{target}-tar"),
        _ => target,
    };
    let mut out = vec![];
    for entry in index {
        let Ok(v) = Version::parse(
            entry["version"]
                .as_str()
                .unwrap_or_default()
                .trim_start_matches('v'),
        ) else {
            continue;
        };
        if matches(&v, ranges)?
            && entry["files"]
                .as_array()
                .is_some_and(|a| a.iter().any(|f| f == &target))
        {
            out.push((v, entry["lts"].is_string()))
        }
    }
    out.sort_by(|a, b| b.1.cmp(&a.1).then(b.0.cmp(&a.0)));
    ensure!(
        !out.is_empty(),
        "No compatible Node release for {target} and {ranges:?}"
    );
    Ok(out)
}
fn verify_release_signature(sums: &[u8], signature: &[u8], now: u64) -> Result<()> {
    use irongall::{cert, document, keyring::Keyring, policy::Policy};

    // Only the bundled public keys establish trust, even for offline installs.
    let keys: Keyring = cert::certificates(include_bytes!("../../../assets/node/release-keys.gpg"))
        .collect::<Result<_, _>>()
        .context("Invalid bundled Node release keyring")?;
    let sig = document::detached(signature).context("Invalid Node checksum signature")?;
    keys.verify(&Policy::new(), now, sig.signatures(), sums)
        .context("Node checksum signature did not match a bundled release key")?;
    Ok(())
}

fn verify(sums: &[u8], signature: &[u8], name: &str, bytes: &[u8]) -> Result<()> {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)?
        .as_secs();
    verify_release_signature(sums, signature, now)?;
    let digest = format!("{:x}", Sha256::digest(bytes));
    ensure!(
        std::str::from_utf8(sums)?
            .lines()
            .any(|line| line.split_whitespace().eq([digest.as_str(), name])),
        "Node archive checksum mismatch"
    );
    Ok(())
}
pub fn download(base: &str, v: &Version) -> Result<PathBuf> {
    let name = archive(v)?;
    let base = format!("{}/v{v}", base.trim_end_matches('/'));
    install(
        v,
        &fetch(&base, "SHASUMS256.txt", 2 << 20)?,
        &fetch(&base, "SHASUMS256.txt.sig", 1 << 20)?,
        &fetch(&base, &name, 200 << 20)?,
    )
}
pub fn offline(path: &Path, ranges: &[String]) -> Result<PathBuf> {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .context("Missing archive name")?;
    let v = Version::parse(
        name.strip_prefix("node-v")
            .and_then(|s| s.split('-').next())
            .context("Select an official Node archive")?,
    )?;
    ensure!(
        archive(&v)? == name && matches(&v, ranges)?,
        "Expected a compatible {} Node archive",
        platform()?
    );
    let dir = path.parent().unwrap();
    install(
        &v,
        &fs::read(dir.join("SHASUMS256.txt")).context("Place SHASUMS256.txt beside the archive")?,
        &fs::read(dir.join("SHASUMS256.txt.sig"))
            .context("Place SHASUMS256.txt.sig beside the archive")?,
        &fs::read(path)?,
    )
}
fn install(v: &Version, sums: &[u8], sig: &[u8], bytes: &[u8]) -> Result<PathBuf> {
    ensure!(supported(v), "Unsupported Node version");
    let name = archive(v)?;
    verify(sums, sig, &name, bytes)?;
    let base = root();
    fs::create_dir_all(&base)?;
    let stage = tempfile::tempdir_in(&base)?;
    let path = stage.path().join(EXE);
    let mut file = File::create(&path)?;
    let input = io::Cursor::new(bytes);
    if cfg!(windows) {
        let mut zip = zip::ZipArchive::new(input)?;
        io::copy(
            &mut zip.by_name(&format!("{}/{EXE}", name.trim_end_matches(".zip")))?,
            &mut file,
        )?;
    } else {
        let expected = format!("{}/bin/node", name.trim_end_matches(".tar.gz"));
        for entry in tar::Archive::new(flate2::read::GzDecoder::new(input)).entries()? {
            let mut entry = entry?;
            if entry.path()?.as_ref() == Path::new(&expected)
                && entry.header().entry_type().is_file()
            {
                io::copy(&mut entry, &mut file)?;
                break;
            }
        }
    }
    drop(file);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
    }
    ensure!(
        probe(&path).as_ref() == Some(v),
        "Extracted Node executable failed version check"
    );
    fs::write(stage.path().join(MARK), "new")?;
    let dest = base.join(v.to_string());
    fs::rename(stage.path(), &dest).context("Cannot install Node version (already installed?)")?;
    Ok(dest.join(EXE))
}

// Dependency exports are live JS objects. Resolve the whole connected component together.
pub fn requirements(
    extensions: &[crate::extension_adapter::Extension],
    id: &str,
    settings: &crate::extension_adapter::Settings,
) -> Vec<String> {
    let mut ids = BTreeSet::from([id.to_lowercase()]);
    loop {
        let before = ids.len();
        for e in extensions
            .iter()
            .filter(|e| e.id == id || settings.enabled(&e.id))
        {
            if ids.contains(&e.id) || e.dependencies.iter().any(|d| ids.contains(d)) {
                ids.insert(e.id.clone());
                ids.extend(e.dependencies.iter().cloned());
            }
        }
        if before == ids.len() {
            break;
        }
    }
    extensions
        .iter()
        .filter(|e| ids.contains(&e.id))
        .filter_map(|e| e.engine.clone())
        .collect()
}
pub fn resolve(preferred: Option<&Path>, ranges: &[String]) -> Result<PathBuf> {
    let all = inventory(preferred);
    let runtime = choose(&all, preferred, ranges)?.with_context(|| {
        crate::tr!(
            "node-runtime-resolve-no-installed-node-js-matches-22-15-and",
            ranges = format!("{ranges:?}")
        )
    })?;
    retain(&runtime.path)?;
    Ok(runtime.path.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires the installed Go and Vira packages and compatible runtimes"]
    fn installed_requirements() {
        let settings = crate::extension_adapter::Settings::default();
        let packages = crate::extension_adapter::discover(
            &crate::profile::config().join("extensions"),
            &settings,
        );
        let all = inventory(None);
        for (id, expected) in [
            ("golang.go", ">=22.22.0"),
            ("vira.vsc-vira-theme", "24.18.x"),
        ] {
            let e = packages.iter().find(|e| e.id == id).expect(id);
            assert_eq!(e.engine.as_deref(), Some(expected));
            let runtime = choose(&all, None, &e.ranges).unwrap().unwrap();
            assert!(runtime.version.satisfies(&Range::parse(expected).unwrap()));
            println!("{id} -> {}", runtime.version);
        }
    }
    #[test]
    fn npm_ranges_and_preference() {
        let all = ["20.6.0", "24.13.1", "24.18.0", "26.0.0"].map(|s| Runtime {
            version: Version::parse(s).unwrap(),
            path: s.into(),
            managed: false,
        });
        let pick = |preferred: Option<&Path>, ranges: &[&str]| {
            choose(
                &all,
                preferred,
                &ranges.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
            )
            .unwrap()
            .map(|r| r.version.to_string())
        };
        assert_eq!(pick(None, &[]).unwrap(), "26.0.0");
        assert_eq!(
            pick(Some(Path::new("24.13.1")), &[">=22.22.0"]).unwrap(),
            "24.13.1"
        );
        assert_eq!(
            pick(None, &["^22 || ~24.18.0", "24.18.x"]).unwrap(),
            "24.18.0"
        );
        assert!(choose(&all, None, &["^20".into()]).is_err());
        assert!(choose(&all, None, &["^24".into(), "^26".into()]).is_err());
        assert!(choose(&all, None, &["invalid".into()]).is_err());
    }
    #[test]
    #[ignore = "downloads an official release into an isolated profile"]
    fn official_install() {
        assert!(env::var_os("DOTDIR_CONFIG_DIR").is_some());
        let base = env::var("DOTDIR_TEST_NODE_MIRROR").unwrap_or_else(|_| OFFICIAL.into());
        let list = releases(&base, &["24.18.x".into()]).unwrap();
        assert!(list[0].1);
        let path = download(&base, &list[0].0).unwrap();
        assert_eq!(probe(&path).as_ref(), Some(&list[0].0));
    }
    #[test]
    fn official_node_release_signatures() {
        // Check at 2026-07-01 so key expiration does not make fixtures flaky.
        const WHEN: u64 = 1_782_864_000;
        for (sums, signature) in [
            (
                include_bytes!("../tests/fixtures/node/v24.18.0/SHASUMS256.txt").as_slice(),
                include_bytes!("../tests/fixtures/node/v24.18.0/SHASUMS256.txt.sig").as_slice(),
            ),
            (
                include_bytes!("../tests/fixtures/node/v24.15.0/SHASUMS256.txt").as_slice(),
                include_bytes!("../tests/fixtures/node/v24.15.0/SHASUMS256.txt.sig").as_slice(),
            ),
        ] {
            verify_release_signature(sums, signature, WHEN).unwrap();
            let mut altered = sums.to_vec();
            altered[0] ^= 1;
            assert!(verify_release_signature(&altered, signature, WHEN).is_err());
            let mut forged = signature.to_vec();
            *forged.last_mut().unwrap() ^= 1;
            assert!(verify_release_signature(sums, &forged, WHEN).is_err());
            assert!(verify_release_signature(sums, &signature[..8], WHEN).is_err());
        }
    }

    #[test]
    #[ignore = "requires official archive and detached checksums in an isolated profile"]
    fn signed_install() {
        assert!(env::var_os("DOTDIR_CONFIG_DIR").is_some());
        let dir = PathBuf::from(env::var_os("DOTDIR_NODE_FIXTURE").unwrap());
        let v = Version::parse("24.18.0").unwrap();
        let name = archive(&v).unwrap();
        let path = offline(&dir.join(&name), &["24.18.x".into()]).unwrap();
        assert_eq!(probe(&path), Some(v.clone()));
        let sums = fs::read(dir.join("SHASUMS256.txt")).unwrap();
        let sig = fs::read(dir.join("SHASUMS256.txt.sig")).unwrap();
        assert!(verify(&sums, &sig, &name, b"changed").is_err());
        assert!(verify(b"changed", &sig, &name, b"changed").is_err());
        let runtime = Runtime {
            path: path.clone(),
            version: v,
            managed: true,
        };
        cleanup(
            std::slice::from_ref(&runtime),
            &BTreeSet::from([path.clone()]),
        );
        let lease = File::open(path.parent().unwrap().join(MARK)).unwrap();
        lease.lock_shared().unwrap();
        assert!(remove(&runtime).is_err());
        drop(lease);
        cleanup(&[runtime], &BTreeSet::new());
        assert!(!path.exists());
    }
}
