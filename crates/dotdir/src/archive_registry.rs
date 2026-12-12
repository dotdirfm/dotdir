//! Installed archive workers share the same session and suffix routing as linked formats.
use crate::{archive_formats::ARCHIVE_FORMATS, native_package};
use anyhow::{Context, Result, ensure};
use dotdir_archive_api::{
    ArchiveFormat, ArchiveReader, FormatInfo, PasswordAccess, VirtualFile, worker,
};
use serde_json::Value;
use std::{
    borrow::Cow,
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex, RwLock},
};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Declaration {
    package: String,
    id: String,
    name: String,
    version: String,
    suffixes: Vec<String>,
    writable: bool,
    creation: Option<dotdir_archive_api::CreationSpec>,
}

impl Declaration {
    fn parse(package: &str, m: &Value) -> Result<Self> {
        let f = &m["contributes"]["archiveFormat"];
        let id = f["sessionId"]
            .as_str()
            .context("Missing archive session ID")?;
        ensure!(
            !id.is_empty()
                && id.len() <= 128
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b)),
            "Invalid archive session ID"
        );
        let writable = f["writable"]
            .as_bool()
            .context("Missing archive access mode")?;
        let creation: Option<dotdir_archive_api::CreationSpec> =
            serde_json::from_value(f["creation"].clone())?;
        let version = f.get("workerVersion").cloned().unwrap_or(1.into());
        ensure!(
            version == 2 || (version == 1 && !writable && creation.is_none()),
            "Unsupported archive worker version or capabilities"
        );
        if let Some(spec) = &creation {
            spec.validate()?;
        }
        let suffixes: Vec<String> = serde_json::from_value(f["suffixes"].clone())?;
        ensure!(
            !suffixes.is_empty()
                && suffixes.len() <= 128
                && suffixes.iter().all(|s| !s.is_empty()
                    && s.len() <= 128
                    && !s.starts_with('.')
                    && !s.contains(['/', '\\'])
                    && !s.chars().any(char::is_whitespace)),
            "Invalid archive suffix list"
        );
        let name = m["displayName"].as_str().unwrap_or(package);
        ensure!(name.len() <= 512, "Archive name too long");
        Ok(Self {
            package: package.into(),
            id: id.into(),
            name: name.into(),
            version: m["version"].as_str().context("Missing version")?.into(),
            suffixes,
            writable,
            creation,
        })
    }

    // Archive locations retain static descriptors. Intern only verified metadata,
    // once per distinct declaration. Never retain a binary or grant in this pool.
    fn descriptor(self) -> Result<&'static Installed> {
        static POOL: Mutex<BTreeMap<Declaration, &'static Installed>> = Mutex::new(BTreeMap::new());
        let mut pool = POOL.lock().unwrap();
        if let Some(existing) = pool.get(&self) {
            return Ok(*existing);
        }
        ensure!(
            pool.len() < 512,
            "Too many distinct archive providers in this session. Restart DotDir."
        );
        let key = self.clone();
        let package = self.package;
        let info = FormatInfo {
            id: self.id.leak(),
            name: self.name.leak(),
            version: self.version.leak(),
            suffixes: Cow::Owned(self.suffixes.into_iter().map(|s| &*s.leak()).collect()),
            writable: self.writable,
        };
        let provider = &*Box::leak(Box::new(Installed {
            package,
            creation: self.creation.map(|c| c.intern()),
            info: Box::leak(Box::new(info)),
        }));
        pool.insert(key, provider);
        Ok(provider)
    }
}

pub(crate) fn validate(id: &str, m: &Value) -> Result<()> {
    Declaration::parse(id, m).map(drop)
}

#[derive(Debug)]
struct Installed {
    package: String,
    info: &'static FormatInfo,
    creation: Option<&'static dotdir_archive_api::Creation>,
}
#[derive(Default)]
struct Registry {
    active: BTreeMap<&'static str, (&'static Installed, PathBuf)>,
    generation: u64,
}
static REGISTRY: LazyLock<RwLock<Registry>> = LazyLock::new(Default::default);

pub(crate) fn generation() -> u64 {
    REGISTRY.read().unwrap().generation
}
pub(crate) fn formats() -> Vec<&'static dyn ArchiveFormat> {
    REGISTRY
        .read()
        .unwrap()
        .active
        .values()
        .map(|(p, _)| *p as &dyn ArchiveFormat)
        .collect()
}

impl Installed {
    fn binary(&self) -> Result<PathBuf> {
        let root = REGISTRY
            .read()
            .unwrap()
            .active
            .get(self.info.id)
            .filter(|(p, _)| std::ptr::eq(*p, self))
            .map(|(_, root)| root.clone())
            .context("Archive extension is no longer enabled")?;
        native_package::provider_binary(
            &root,
            &self.package,
            crate::native_package::Capability::Archive,
        )
    }
}
impl ArchiveFormat for Installed {
    fn creation(&self) -> Option<&'static dotdir_archive_api::Creation> {
        self.creation
    }
    fn create(
        &self,
        entries: &[dotdir_archive_api::Input<'_>],
        options: &dotdir_archive_api::CreationOptions,
        output: &mut dyn dotdir_archive_api::WriteSeek,
    ) -> Result<()> {
        ensure!(self.creation.is_some(), "Archive creation unavailable");
        worker::create(&self.binary()?, self.info.id, entries, options, output)
    }

    fn info(&self) -> &'static FormatInfo {
        // The trait requires a static descriptor even from a short borrow.
        self.info
    }
    fn open(
        &self,
        source: VirtualFile,
        access: &dyn PasswordAccess,
    ) -> Result<Box<dyn ArchiveReader>> {
        let binary = self.binary()?;
        worker::open(&binary, self.info.id, source, access)
    }
}

pub(crate) fn refresh(directory: &Path, enabled: &[String]) -> Result<()> {
    let (packages, _) =
        crate::extension_inventory::approved_packages(directory, None, &crate::policy::current());
    let mut next = Registry::default();
    let mut errors = Vec::new();
    for (id, (_, root, m)) in packages {
        if !enabled.iter().any(|e| e.eq_ignore_ascii_case(&id))
            || !m["contributes"]["archiveFormat"].is_object()
        {
            continue;
        }
        let result = (|| -> Result<()> {
            native_package::check_inventory(&root, &m)?;
            native_package::check_provider(
                &root,
                &id,
                m["version"].as_str().context("Missing version")?,
            )?;
            let declaration = Declaration::parse(&id, &m)?;
            let existing = ARCHIVE_FORMATS
                .static_formats()
                .map(|p| p.info())
                .chain(next.active.values().map(|(p, _)| p.info));
            for info in existing {
                ensure!(
                    info.id != declaration.id
                        && !info.suffixes.iter().any(|s| declaration
                            .suffixes
                            .iter()
                            .any(|other| other.eq_ignore_ascii_case(s))),
                    "Archive ID or suffix conflicts with {}",
                    info.name
                );
            }
            let provider = declaration.descriptor()?;
            next.active.insert(provider.info.id, (provider, root));
            Ok(())
        })();
        if let Err(e) = result {
            errors.push(format!("{id}: {e:#}"));
        }
    }
    let mut registry = REGISTRY.write().unwrap();
    next.generation = registry.generation.wrapping_add(1);
    *registry = next;
    ensure!(errors.is_empty(), "{}", errors.join(", "));
    Ok(())
}

#[test]
fn legacy_declarations_are_read_only_and_reuse_descriptors() {
    let mut m = serde_json::json!({"version":"1.0.0","contributes":{"archiveFormat":{"sessionId":"example","suffixes":["tar.demo"],"writable":false}}});
    let parse = |m: &Value| Declaration::parse("dotdirfm.example", m);
    let p = parse(&m).unwrap().descriptor().unwrap();
    assert!(std::ptr::eq(p, parse(&m).unwrap().descriptor().unwrap()));
    m["contributes"]["archiveFormat"]["writable"] = true.into();
    assert!(parse(&m).is_err());
    m["contributes"]["archiveFormat"]["writable"] = false.into();
    m["contributes"]["archiveFormat"]["suffixes"] = serde_json::json!(["../bad"]);
    assert!(parse(&m).is_err());
}

#[test]
#[ignore = "run in isolation because this replaces the process-wide archive inventory"]
fn signed_discovery_enable_disable_and_tamper() -> Result<()> {
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use std::fs;
    let temp = tempfile::tempdir()?;
    let directory = temp.path();
    let root = directory.join("dotdirfm.example-1.0.0/extension");
    let target = crate::open_vsx::target_platform().unwrap();
    let bin = root.join("bin").join(target);
    fs::create_dir_all(&bin)?;
    let binary = bin.join(format!("dotdir-example{}", std::env::consts::EXE_SUFFIX));
    fs::write(&binary, b"fixture")?;
    let raw = format!(
        "format: 1\napi_version: 1\nid: dotdirfm.example\nname: Example\nversion: 1.0.0\nruntime: native\nnative:\n  protocol: 1\n  capabilities: [archive]\n  platforms:\n    {target}: '{}'\ncontributes:\n  archiveFormat:\n    sessionId: example\n    suffixes: [tar.demo]\n    writable: false\n",
        native_package::hash(&binary)?
    );
    let pair = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
    native_package::FIXTURE_KEY
        .with(|k| *k.borrow_mut() = Some(pair.public_key().as_ref().to_vec()));
    fs::write(root.join("extension.yaml"), &raw)?;
    fs::write(
        root.join("extension.sig"),
        pair.sign(
            &[
                b"dotdir.native.package.v1\0yaml\0".as_slice(),
                raw.as_bytes(),
            ]
            .concat(),
        )
        .as_ref(),
    )?;
    let enabled = ["dotdirfm.example".to_owned()];
    let lookup = || ARCHIVE_FORMATS.for_path(Path::new("example.TAR.DEMO"));
    refresh(directory, &enabled)?;
    assert_eq!(lookup().unwrap().info().id, "example");
    refresh(directory, &[])?;
    assert!(lookup().is_none());
    fs::write(binary, b"tampered")?;
    assert!(refresh(directory, &enabled).is_err());
    assert!(lookup().is_none());
    native_package::FIXTURE_KEY.with(|k| *k.borrow_mut() = None);
    Ok(())
}

#[test]
#[ignore = "run scripts/test-archive-marketplace.py in a disposable profile"]
fn installed_image_roundtrip() -> Result<()> {
    use crate::{
        archive::{Archive, Location, SavedLocation},
        filesystems::Filesystems,
    };
    let root = crate::profile::config();
    let dir = root.join("extensions");
    let der = std::fs::read(root.join("public.der"))?;
    native_package::FIXTURE_KEY.with(|key| *key.borrow_mut() = Some(der[12..].to_vec()));
    let name = std::env::var("DOTDIR_TEST_IMAGE")?;
    let package = crate::open_vsx::install_from_vsix(&root.join("image.dotdirext"), &dir)?;
    assert!(package.requires_enablement);
    if matches!(name.as_str(), "zip" | "tar" | "sevenz") {
        assert_eq!(package.icon.as_deref(), Some(Path::new("icon.png")));
    }
    let suffix = if name == "sevenz" { "7z" } else { &name };
    let path = root.join(format!("fixture.{suffix}"));
    refresh(&dir, &[])?;
    assert!(ARCHIVE_FORMATS.for_path(&path).is_none());
    refresh(&dir, &[package.entry.id()])?;
    let format = ARCHIVE_FORMATS.for_path(&path).context("Not discovered")?;
    if matches!(name.as_str(), "zip" | "tar" | "sevenz") {
        assert!(
            ARCHIVE_FORMATS
                .creators()
                .any(|f| f.info().id == format.info().id)
        );
        let input = dotdir_archive_api::Input {
            path: "note.txt".into(),
            size: 16,
            modified: None,
            unix_mode: None,
            contents: Some(Box::new(|read| read(&mut &b"archive contents"[..]))),
        };
        format.create(
            &[input],
            &Default::default(),
            &mut std::fs::File::create(&path)?,
        )?;
    }
    let mounted = Archive::mount_location(path.into(), format)?;
    let saved = SavedLocation::from(&mounted);
    let Location::Archive { archive, .. } =
        saved.restore(&ARCHIVE_FORMATS).context("Restore image")?
    else {
        unreachable!()
    };
    let mut fs = Filesystems::new(Default::default());
    // Match desktop startup so disabling a worker invalidates cached mounts.
    fs.configure_archive_generation(std::sync::Arc::new(generation));
    let mut dirs = vec![PathBuf::new()];
    let mut found = false;
    while let Some(dir) = dirs.pop() {
        for (location, metadata) in archive.list(&dir, &fs)? {
            if metadata.directory {
                if let Location::Archive { member, .. } = location {
                    dirs.push(member);
                }
            } else if location
                .name_path()
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("note.txt"))
            {
                assert_eq!(location.read_preview(&fs)?, b"archive contents");
                found = true;
            }
        }
    }
    assert!(found);
    refresh(&dir, &[])?;
    assert!(archive.list(Path::new(""), &fs).is_err());
    Ok(())
}
