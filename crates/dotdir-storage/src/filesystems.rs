#[path = "extension_filesystems.rs"]
pub mod extension_fs;
use extension_fs::ExtensionProvider;

use crate::{
    archive::PREVIEW_LIMIT,
    archive_passwords::{ArchiveAccess, ArchiveKey, ArchivePasswords, PasswordScope},
    extension_logs::ExtensionLogs,
};
use anyhow::{Context, Result, bail, ensure};
use dotdir_core::copy::CancelToken;
use dotdir_remote::{
    Connection, EditTarget, NativeTransfer, ObjectVersion, Profile, RemoteFile, Upload,
};
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    io::{Cursor, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

pub const BUNDLED_SCHEME: &str = "bundled";
pub const LOG_SCHEME: &str = "ext-logs";
const LOG_FILE: &str = "output.log";
const LIST_LIMIT: usize = 8 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const SEGMENT_ENCODING: &percent_encoding::AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~')
    .remove(b':');

#[derive(schemars::JsonSchema, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ProviderPath {
    scheme: String,
    parts: Vec<String>,
}

impl TryFrom<String> for ProviderPath {
    type Error = anyhow::Error;

    fn try_from(uri: String) -> Result<Self> {
        Self::parse(&uri)?.context("Expected a filesystem protocol URI")
    }
}

impl From<ProviderPath> for String {
    fn from(path: ProviderPath) -> Self {
        path.to_string()
    }
}

fn valid_scheme(scheme: &str) -> bool {
    let mut bytes = scheme.bytes();
    bytes.next().is_some_and(|b| b.is_ascii_alphabetic())
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
}

fn valid_component(name: &str) -> bool {
    !name.is_empty()
        && !matches!(name, "." | "..")
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\'))
}

impl ProviderPath {
    pub fn mount_root(&self) -> Option<Self> {
        Some(Self::root(&self.scheme).child(self.parts.first()?.clone()))
    }
    pub fn relative_to(&self, root: &Self) -> Option<&[String]> {
        (self.scheme == root.scheme)
            .then(|| self.parts.strip_prefix(root.parts.as_slice()))
            .flatten()
    }
    pub fn parse(uri: &str) -> Result<Option<Self>> {
        let Some((scheme, rest)) = uri.split_once("://") else {
            return Ok(None);
        };
        // Local paths can contain the same punctuation in a directory name.
        if scheme.starts_with(['/', '.']) || scheme.contains(['/', '\\']) {
            return Ok(None);
        }
        ensure!(valid_scheme(scheme), "Invalid filesystem protocol");
        ensure!(
            !rest.contains(['?', '#', '@']),
            "Encode special characters in filesystem locations"
        );
        let rest = rest.trim_matches('/');
        let mut parts = Vec::new();
        if !rest.is_empty() {
            for part in rest.split('/') {
                let part = percent_decode_str(part).decode_utf8()?.into_owned();
                ensure!(valid_component(&part), "Invalid filesystem path component");
                parts.push(part);
            }
        }
        Ok(Some(Self {
            scheme: scheme.to_ascii_lowercase(),
            parts,
        }))
    }

    pub fn root(scheme: &str) -> Self {
        Self {
            scheme: scheme.into(),
            parts: Vec::new(),
        }
    }

    pub fn name(&self) -> Option<&str> {
        self.parts.last().map(String::as_str)
    }

    pub fn scheme(&self) -> &str {
        &self.scheme
    }

    pub fn is_log(&self) -> bool {
        self.scheme == LOG_SCHEME
    }

    pub fn parent(&self) -> Option<Self> {
        let (_, parts) = self.parts.split_last()?;
        Some(Self {
            scheme: self.scheme.clone(),
            parts: parts.to_vec(),
        })
    }

    pub fn child(&self, name: String) -> Self {
        let mut child = self.clone();
        child.parts.push(name);
        child
    }

    pub fn checked_child(&self, name: &str) -> Result<Self> {
        ensure!(valid_component(name), "Invalid remote filename: {name:?}");
        Ok(self.child(name.to_owned()))
    }

    pub fn resolve(&self, relative: &str) -> Result<Self> {
        let mut path = self.clone();
        for part in relative.trim_end_matches('/').split('/') {
            match part {
                ".." => {
                    path.parts.pop();
                }
                "." => {}
                _ => {
                    let part = percent_decode_str(part).decode_utf8()?.into_owned();
                    ensure!(valid_component(&part), "Invalid filesystem path component");
                    path.parts.push(part);
                }
            }
        }
        Ok(path)
    }
}

impl std::fmt::Display for ProviderPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}://", self.scheme)?;
        for (i, part) in self.parts.iter().enumerate() {
            if i > 0 {
                write!(f, "/")?;
            }
            write!(f, "{}", utf8_percent_encode(part, SEGMENT_ENCODING))?;
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderEntry {
    pub name: String,
    #[serde(default)]
    pub directory: bool,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub modified_ms: u64,
}

#[derive(Clone)]
pub struct RemotePackage {
    /// Only the signed Remote Connections worker may request SSH credentials.
    pub ssh_prompts: bool,
    pub binary: Arc<dyn Fn() -> Result<PathBuf> + Send + Sync>,
}

#[derive(Clone)]
pub enum RemoteDocument {
    Remote {
        profile: Profile,
        target: Arc<dyn EditTarget>,
    },
    Extension(extension_fs::ExtensionDocument),
}

trait Provider: Send + Sync {
    fn read_directory(
        &self,
        path: &ProviderPath,
        cancel: &CancelToken,
    ) -> Result<Vec<ProviderEntry>>;
    fn read_file(&self, path: &ProviderPath, limit: usize, cancel: &CancelToken)
    -> Result<Vec<u8>>;
}

// Native language servers may expose read-only standard-library declarations.
// The same signed executable serves the files and the language server.
pub trait LibrarySource: Send + Sync {
    fn list(&self) -> Result<Vec<u8>>;
    fn read(&self, name: &str) -> Result<Vec<u8>>;
}

pub struct LibraryMount {
    pub scheme: String,
    pub directory: String,
    pub source: Arc<dyn LibrarySource>,
}

struct NativeLibraries {
    source: Arc<dyn LibrarySource>,
    directory: String,
}

impl Provider for NativeLibraries {
    fn read_directory(&self, path: &ProviderPath, _: &CancelToken) -> Result<Vec<ProviderEntry>> {
        match path.parts.as_slice() {
            [] => Ok(vec![ProviderEntry {
                name: self.directory.clone(),
                directory: true,
                size: 0,
                modified_ms: 0,
            }]),
            [dir] if dir == &self.directory => Ok(serde_json::from_slice(&self.source.list()?)?),
            _ => bail!("Unknown library directory {path}"),
        }
    }
    fn read_file(&self, path: &ProviderPath, limit: usize, _: &CancelToken) -> Result<Vec<u8>> {
        let [dir, name] = path.parts.as_slice() else {
            bail!("Expected a library file")
        };
        ensure!(dir == &self.directory, "Unknown library directory {dir}");
        let text = self.source.read(name)?;
        ensure!(text.len() <= limit, "Library exceeds read limit");
        Ok(text)
    }
}

#[derive(Clone)]
pub struct Filesystems {
    providers: Arc<HashMap<String, Arc<dyn Provider>>>,
    native_library_schemes: HashSet<String>,
    extension_providers: Arc<Mutex<HashMap<String, ExtensionProvider>>>,
    remote: Arc<HashMap<String, RemoteProvider>>,
    remote_archive_cache_limit: Arc<Mutex<u64>>,
    remote_archive_cache_dir: PathBuf,
    node_resolver: NodeResolver,
    node_cache: PathBuf,
    archive_generation: ArchiveGeneration,
    pub ssh_prompt: Option<dotdir_remote::askpass::Handler>,
    pub archive_passwords: Arc<ArchivePasswords>,
    password_scope: Option<Arc<PasswordScope>>,
    interactive: bool,
}

pub type NodeResolver = Arc<dyn Fn(Option<&Path>) -> Option<PathBuf> + Send + Sync>;
pub type ArchiveGeneration = Arc<dyn Fn() -> u64 + Send + Sync>;

impl Filesystems {
    pub fn new(logs: ExtensionLogs) -> Self {
        Self {
            providers: Self::builtin_providers(logs),
            native_library_schemes: Default::default(),
            remote: Arc::new(HashMap::new()),
            remote_archive_cache_limit: Arc::new(Mutex::new(0)),
            remote_archive_cache_dir: PathBuf::new(),
            node_resolver: Arc::new(|configured| configured.map(Path::to_path_buf)),
            node_cache: PathBuf::new(),
            archive_generation: Arc::new(|| 0),
            extension_providers: Default::default(),
            ssh_prompt: None,
            archive_passwords: Arc::new(ArchivePasswords::unattended()),
            password_scope: None,
            interactive: true,
        }
    }

    fn builtin_providers(logs: ExtensionLogs) -> Arc<HashMap<String, Arc<dyn Provider>>> {
        Arc::new(HashMap::from([(
            LOG_SCHEME.into(),
            Arc::new(logs) as Arc<dyn Provider>,
        )]))
    }

    pub fn configure_library_mounts(&mut self, mounts: Vec<LibraryMount>) {
        let mut providers = (*self.providers).clone();
        for scheme in &self.native_library_schemes {
            providers.remove(scheme);
        }
        self.native_library_schemes.clear();
        for mount in mounts {
            providers.insert(
                mount.scheme.clone(),
                Arc::new(NativeLibraries {
                    source: mount.source,
                    directory: mount.directory,
                }),
            );
            self.native_library_schemes.insert(mount.scheme);
        }
        self.providers = Arc::new(providers);
    }

    pub fn rebuild_providers(&self, logs: ExtensionLogs) -> Self {
        Self {
            providers: Self::builtin_providers(logs),
            ..self.clone()
        }
    }

    pub fn archive_search(&self) -> Self {
        let mut fs = self.clone();
        let mut scope = PasswordScope::default();
        scope.1 = Some(Default::default());
        fs.password_scope = Some(Arc::new(scope));
        fs
    }
    pub fn archive_operation(&self) -> Self {
        let mut filesystems = self.clone();
        filesystems
            .password_scope
            .get_or_insert_with(Default::default);
        filesystems
    }

    pub fn without_password_prompts(&self) -> Self {
        let mut filesystems = self.clone();
        filesystems.interactive = false;
        filesystems
    }

    pub fn password_access<'a>(
        &'a self,
        key: &'a ArchiveKey,
        cancel: &'a CancelToken,
    ) -> ArchiveAccess<'a> {
        ArchiveAccess {
            service: &self.archive_passwords,
            scope: self.password_scope.as_deref(),
            key,
            cancel,
            interactive: self.interactive,
            requested: Default::default(),
        }
    }

    fn provider(&self, path: &ProviderPath) -> Result<&dyn Provider> {
        if let Some(provider) = self.remote.get(&path.scheme) {
            return Ok(provider);
        }
        self.providers
            .get(&path.scheme)
            .map(Arc::as_ref)
            .with_context(|| format!("No filesystem provider for {}://", path.scheme))
    }

    pub fn check(&self, path: &ProviderPath) -> Result<()> {
        if self.extension_provider(&path.scheme).is_some() {
            return Ok(());
        }
        self.provider(path).map(|_| ())
    }

    pub fn configure_remote_archive_cache(&mut self, megabytes: u64) {
        *self.remote_archive_cache_limit.lock().unwrap() =
            megabytes.min(512).saturating_mul(1024 * 1024);
    }

    pub fn configure_remote_archive_cache_dir(&mut self, directory: PathBuf) {
        self.remote_archive_cache_dir = directory;
    }

    pub fn remote_archive_cache_dir(&self) -> &Path {
        &self.remote_archive_cache_dir
    }

    pub fn configure_node(&mut self, resolver: NodeResolver, cache: PathBuf) {
        self.node_resolver = resolver;
        self.node_cache = cache;
    }

    pub fn configure_archive_generation(&mut self, generation: ArchiveGeneration) {
        self.archive_generation = generation;
    }

    pub fn archive_generation(&self) -> u64 {
        (self.archive_generation)()
    }

    pub fn remote_archive_cache_limit(&self) -> u64 {
        *self.remote_archive_cache_limit.lock().unwrap()
    }

    pub fn remote_identity(&self, path: &ProviderPath) -> Option<String> {
        let (mount, _) = self.remote.get(&path.scheme)?.mount(path).ok()?;
        let profile = &mount.profile;
        if profile.protocol == "sftp" {
            return Some(format!(
                "sftp\0{}\0{}\0{}\0{}\0{}",
                profile.field("host"),
                profile.field("port"),
                profile.user(),
                profile.root(),
                path
            ));
        }
        Some(format!(
            "{}\0{}\0{}\0{}\0{}",
            profile.protocol,
            profile.endpoint(),
            profile.share(),
            profile.root(),
            path
        ))
    }

    pub fn read_directory(&self, path: &ProviderPath) -> Result<Vec<ProviderEntry>> {
        self.read_directory_cancellable(path, &CancelToken::new())
    }

    pub fn read_directory_cancellable(
        &self,
        path: &ProviderPath,
        cancel: &CancelToken,
    ) -> Result<Vec<ProviderEntry>> {
        let entries = if let Some(provider) = self.extension_provider(&path.scheme) {
            provider.read_directory(path, cancel)?
        } else {
            self.provider(path)?.read_directory(path, cancel)?
        };
        let mut names = HashSet::new();
        for entry in &entries {
            ensure!(
                valid_component(&entry.name),
                "Invalid provider entry name: {:?}",
                entry.name
            );
            ensure!(
                names.insert(&entry.name),
                "Duplicate provider entry: {:?}",
                entry.name
            );
        }
        Ok(entries)
    }

    pub fn read_file(
        &self,
        path: &ProviderPath,
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<u8>> {
        ensure!(!cancel.is_cancelled(), "File read cancelled");
        let data = if let Some(provider) = self.extension_provider(&path.scheme) {
            provider.read_file(path, limit, cancel)?
        } else {
            self.provider(path)?.read_file(path, limit, cancel)?
        };
        ensure!(
            data.len() <= limit,
            "Files over 16 MiB require the streaming viewer"
        );
        Ok(data)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_remote_profiles(&mut self, profiles: &[Profile], settings_path: &Path) {
        self.configure_remote(profiles, settings_path, Default::default())
    }
    pub fn configure_remote(
        &mut self,
        profiles: &[Profile],
        settings_path: &Path,
        packages: std::collections::BTreeMap<String, RemotePackage>,
    ) {
        let namespace = credential_namespace(settings_path);
        let mut schemes: std::collections::BTreeSet<String> = packages.keys().cloned().collect();
        schemes.extend(profiles.iter().map(|profile| profile.protocol.clone()));
        self.remote = Arc::new(
            schemes
                .into_iter()
                .map(|scheme| {
                    let mounts = profiles
                        .iter()
                        .filter(|profile| profile.protocol == scheme)
                        .map(|profile| {
                            (
                                profile.name.clone(),
                                Mount {
                                    profile: profile.clone(),
                                    connection: Mutex::default(),
                                },
                            )
                        })
                        .collect();
                    (
                        scheme.clone(),
                        RemoteProvider {
                            prompt: self.ssh_prompt.clone(),
                            package: packages.get(&scheme).cloned(),
                            namespace: namespace.clone(),
                            mounts,
                        },
                    )
                })
                .collect(),
        );
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn install_test_connection(&self, path: &ProviderPath, connection: Connection) {
        let mount = self.session_mount(path).unwrap();
        *mount.connection.lock().unwrap().worker.lock().unwrap() = Some(connection);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn use_test_remote_credentials(&self, profiles: &[Profile], secret: &str) -> Result<()> {
        let cancel = CancelToken::new();
        for profile in profiles {
            let provider = &self.remote[&profile.protocol];
            *provider.mounts[&profile.name]
                .connection
                .lock()
                .expect("test connection lock")
                .worker
                .lock()
                .unwrap() =
                Some(profile.connect_with_secret(&test_remote_binary(), secret, &cancel)?);
        }
        Ok(())
    }

    fn session_mount(&self, path: &ProviderPath) -> Option<&Mount> {
        self.remote
            .get(path.scheme())?
            .mounts
            .get(path.parts.first()?)
    }
    // Rendering must never wait for DNS, host verification or password entry.
    pub fn mount_status(&self, path: &ProviderPath) -> Option<MountStatus> {
        let session = self.session_mount(path)?.connection.lock().ok()?.clone();
        Some(
            if session
                .authenticating
                .load(std::sync::atomic::Ordering::Acquire)
            {
                MountStatus::Authenticating
            } else {
                match session.worker.try_lock() {
                    Ok(slot) if slot.as_ref().is_some_and(|s| s.0.metadata_connected()) => {
                        MountStatus::Connected
                    }
                    Err(std::sync::TryLockError::WouldBlock) => MountStatus::Connecting,
                    _ => MountStatus::Disconnected,
                }
            },
        )
    }

    // Rotate the cache only. Existing operations retain their original worker
    // and revision tokens. Never retry a write or block the UI on child exit.
    pub fn reset_mount(&self, path: &ProviderPath) -> bool {
        let Some(mount) = self.session_mount(path) else {
            return false;
        };
        let old = std::mem::take(&mut *mount.connection.lock().unwrap());
        std::thread::spawn(move || drop(old));
        true
    }

    pub fn connected_mount(&self, path: &ProviderPath) -> bool {
        self.remote
            .get(&path.scheme)
            .is_some_and(|provider| provider.mount(path).is_ok())
    }

    pub fn has_remote_provider(&self) -> bool {
        self.remote.values().any(|p| p.package.is_some())
    }
    pub fn is_remote(&self, path: &ProviderPath) -> bool {
        self.remote.contains_key(&path.scheme)
    }

    pub fn can_edit_remote(&self, path: &ProviderPath) -> bool {
        if let Some(provider) = self.extension_provider(&path.scheme) {
            return provider.writable && path.name().is_some();
        }
        self.can_create_remote_file(path) && path.parts.len() > 1
    }

    pub fn can_create_remote_file(&self, directory: &ProviderPath) -> bool {
        self.extension_provider(&directory.scheme)
            .is_some_and(|p| p.writable)
            || self.can_upload_to(directory)
    }

    pub fn can_upload_to(&self, path: &ProviderPath) -> bool {
        self.remote
            .get(&path.scheme)
            .and_then(|provider| provider.mount(path).ok())
            .is_some()
    }

    pub fn can_change_remote(&self, path: &ProviderPath) -> bool {
        self.can_upload_to(path) && path.parts.len() > 1
    }

    fn upload_target<'a>(
        &'a self,
        path: &'a ProviderPath,
        cancel: &CancelToken,
    ) -> Result<(Connection, &'a [String])> {
        ensure!(
            self.can_change_remote(path),
            "Choose an entry inside a remote connection"
        );
        let provider = &self.remote[&path.scheme];
        let (mount, parts) = provider.mount(path)?;
        Ok((provider.connection(mount, cancel)?, parts))
    }

    pub fn upload_version(
        &self,
        path: &ProviderPath,
        cancel: &CancelToken,
    ) -> Result<Option<ObjectVersion>> {
        let (connection, parts) = self.upload_target(path, cancel)?;
        connection.upload_version(parts, cancel)
    }

    pub fn open_remote_snapshot(
        &self,
        path: &ProviderPath,
        version: &ObjectVersion,
        cancel: &CancelToken,
    ) -> Result<RemoteFile> {
        let (connection, parts) = self.upload_target(path, cancel)?;
        connection.open_snapshot(parts, version, cancel)
    }

    pub fn upload(
        &self,
        path: &ProviderPath,
        upload: Upload<'_>,
        cancel: &CancelToken,
    ) -> Result<()> {
        let (connection, parts) = self.upload_target(path, cancel)?;
        connection.upload(parts, upload, cancel)
    }

    pub fn open_or_create_remote_file(
        &self,
        path: &ProviderPath,
        cancel: &CancelToken,
    ) -> Result<()> {
        if let Some(provider) = self.extension_provider(&path.scheme) {
            let uri = extension_fs::panel_uri(path);
            match provider.call(json!({"method":"stat","uri":uri}), cancel) {
                Ok(stat) => {
                    ensure!(
                        stat["type"].as_u64().unwrap_or(0) & 2 == 0,
                        "A folder already uses this name"
                    );
                }
                Err(error) if error.to_string() == "FileNotFound" => {
                    provider.call(json!({"method":"writeFile","uri":uri,"data":"","options":{"create":true,"overwrite":false}}), cancel)?;
                }
                Err(error) => return Err(error),
            }
            return Ok(());
        }
        ensure!(
            self.can_edit_remote(path),
            "Choose a file inside a remote connection"
        );
        let (connection, parts) = self.upload_target(path, cancel)?;
        if let Some(existing) = connection.upload_version(parts, cancel)? {
            ensure!(!existing.directory, "A folder already uses this name");
            return Ok(());
        }
        connection.upload(
            parts,
            Upload {
                reader: &mut Cursor::new([]),
                size: 0,
                previous: None,
                progress: &mut |_| {},
            },
            cancel,
        )
    }

    pub fn create_remote_dir(&self, path: &ProviderPath, cancel: &CancelToken) -> Result<()> {
        if let Some(provider) = self.extension_provider(&path.scheme) {
            ensure!(provider.writable, "Destination filesystem is read-only");
            provider.call(
                json!({"method":"createDirectory","uri":extension_fs::panel_uri(path)}),
                cancel,
            )?;
            return Ok(());
        }
        let (connection, parts) = self.upload_target(path, cancel)?;
        connection.create_dir(parts, cancel)
    }

    pub fn remove_remote(
        &self,
        path: &ProviderPath,
        version: &ObjectVersion,
        cancel: &CancelToken,
    ) -> Result<()> {
        let (connection, parts) = self.upload_target(path, cancel)?;
        connection.remove(parts, version, cancel)
    }

    pub fn native_transfer(
        &self,
        from: &ProviderPath,
        to: &ProviderPath,
        operation: NativeTransfer<'_>,
        cancel: &CancelToken,
    ) -> Result<bool> {
        if !self.same_remote_connection(from, to) {
            return Ok(false);
        }
        let (connection, parts) = self.upload_target(from, cancel)?;
        ensure!(
            self.can_change_remote(to),
            "Choose an entry inside a remote connection"
        );
        connection.transfer(parts, &to.parts[1..], operation, cancel)
    }

    pub fn same_remote_connection(&self, from: &ProviderPath, to: &ProviderPath) -> bool {
        from.scheme == to.scheme && from.parts.first() == to.parts.first() && self.is_remote(from)
    }

    pub fn remote_within(&self, child: &ProviderPath, ancestor: &ProviderPath) -> bool {
        if child.scheme != ancestor.scheme {
            return false;
        }
        let Some(provider) = self.remote.get(&child.scheme) else {
            return false;
        };
        let (Ok((child_mount, child_parts)), Ok((parent_mount, parent_parts))) =
            (provider.mount(child), provider.mount(ancestor))
        else {
            return false;
        };
        let a = &child_mount.profile;
        let b = &parent_mount.profile;
        if a.endpoint().trim_end_matches('/') != b.endpoint().trim_end_matches('/')
            || !a.share().eq_ignore_ascii_case(b.share())
        {
            return false;
        }
        let rooted = |root: &str, parts: &[String]| {
            root.split('/')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .chain(parts.iter().cloned())
                .collect::<Vec<_>>()
        };
        let child = rooted(a.root(), child_parts);
        let parent = rooted(b.root(), parent_parts);
        child.len() >= parent.len()
            && child.iter().zip(&parent).all(|(a, b)| {
                a == b || child_mount.profile.protocol == "smb" && a.eq_ignore_ascii_case(b)
            })
    }

    pub fn is_webdav(&self, path: &ProviderPath) -> bool {
        path.scheme == "webdav" && self.is_remote(path)
    }

    pub fn open_remote_document(
        &self,
        path: &ProviderPath,
        cancel: &CancelToken,
    ) -> Result<(RemoteFile, Option<RemoteDocument>)> {
        if let Some(provider) = self.extension_provider(&path.scheme) {
            return provider.open_document(path, cancel);
        }
        let provider = self
            .remote
            .get(&path.scheme)
            .context("Expected a remote connection")?;
        let (mount, parts) = provider.mount(path)?;
        let (file, target) = provider
            .connection(mount, cancel)?
            .open_document(parts, cancel)?;
        Ok((
            file,
            target.map(|target| RemoteDocument::Remote {
                profile: mount.profile.clone(),
                target,
            }),
        ))
    }

    pub fn save_remote_document(
        &self,
        path: &ProviderPath,
        document: RemoteDocument,
        bytes: Vec<u8>,
        cancel: &CancelToken,
    ) -> Result<RemoteDocument> {
        ensure!(
            bytes.len() as u64 <= PREVIEW_LIMIT,
            "The file exceeds the 16 MiB text editor limit. Your edits are still open."
        );
        let (profile, target) = match document {
            RemoteDocument::Extension(target) => return target.save(self, path, bytes, cancel),
            RemoteDocument::Remote { profile, target } => (profile, target),
        };
        #[cfg(not(test))]
        {
            let root = self
                .remote
                .get(&path.scheme)
                .and_then(|p| p.package.as_ref())
                .context("Remote Connections is disabled. Your edits are still open.")?;
            (root.binary)()?;
        }
        let current = self
            .remote
            .get(&path.scheme)
            .and_then(|provider| provider.mount(path).ok());
        ensure!(
            current.is_some_and(|(mount, _)| mount.profile == profile),
            "The remote connection changed. Your edits are still open."
        );
        Ok(RemoteDocument::Remote {
            profile,
            target: target.save(bytes, cancel)?,
        })
    }

    pub fn open_remote(&self, path: &ProviderPath, cancel: &CancelToken) -> Result<RemoteFile> {
        self.remote
            .get(&path.scheme)
            .context("Expected a remote connection")?
            .open(path, cancel)
    }

    pub fn register(
        &mut self,
        package: NodeManifest,
        root: &Path,
        node: Option<PathBuf>,
        logs: ExtensionLogs,
    ) -> Result<()> {
        ensure!(
            package.api_version == 1 && valid_component(&package.id),
            "Invalid filesystem extension manifest"
        );
        ensure!(
            !package.filesystems.is_empty(),
            "Filesystem extension has no protocols"
        );
        let root = root.canonicalize()?;
        let entry = root
            .join(package.main)
            .canonicalize()
            .context("Find filesystem extension entry point")?;
        ensure!(
            entry.starts_with(&root) && entry.is_file(),
            "Filesystem extension entry point must be inside its package"
        );
        let mut schemes = HashSet::new();
        for scheme in &package.filesystems {
            ensure!(
                valid_scheme(scheme) && scheme == &scheme.to_ascii_lowercase() && scheme != "file",
                "Invalid filesystem protocol: {scheme}"
            );
            ensure!(
                schemes.insert(scheme)
                    && !self.providers.contains_key(scheme)
                    && !self.remote.contains_key(scheme),
                "Filesystem protocol is already registered: {scheme}"
            );
        }
        logs.register(&package.id);
        let provider = Arc::new(NodeProvider {
            id: package.id,
            entry,
            root,
            node,
            node_resolver: self.node_resolver.clone(),
            node_cache: self.node_cache.clone(),
            logs,
        });
        let providers = Arc::make_mut(&mut self.providers);
        for scheme in package.filesystems {
            providers.insert(scheme, provider.clone());
        }
        Ok(())
    }
}

pub fn credential_namespace(settings_path: &Path) -> String {
    format!(
        "{:x}",
        Sha256::digest(settings_path.as_os_str().as_encoded_bytes())
    )
}

struct Mount {
    profile: Profile,
    connection: Mutex<Arc<Session>>,
}

#[derive(Default)]
struct Session {
    worker: Mutex<Option<Connection>>,
    authenticating: std::sync::atomic::AtomicBool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum MountStatus {
    Connecting,
    Authenticating,
    Connected,
    Disconnected,
}

struct RemoteProvider {
    prompt: Option<dotdir_remote::askpass::Handler>,
    package: Option<RemotePackage>,
    namespace: String,
    mounts: std::collections::BTreeMap<String, Mount>,
}

impl RemoteProvider {
    fn mount<'a>(&'a self, path: &'a ProviderPath) -> Result<(&'a Mount, &'a [String])> {
        let (name, parts) = path
            .parts
            .split_first()
            .context("Select a saved connection")?;
        let mount = self
            .mounts
            .get(name)
            .with_context(|| format!("Unknown connection: {name}"))?;
        Ok((mount, parts))
    }

    fn connection(&self, mount: &Mount, cancel: &CancelToken) -> Result<Connection> {
        let session = mount.connection.lock().unwrap().clone();
        let mut slot = session
            .worker
            .lock()
            .map_err(|_| anyhow::anyhow!("Remote connection is unavailable"))?;
        ensure!(
            !cancel.is_cancelled() && Arc::ptr_eq(&session, &mount.connection.lock().unwrap()),
            "Connection cancelled"
        );
        if let Some(connection) = &*slot {
            return Ok(connection.clone());
        }
        #[cfg(not(test))]
        let binary = (self
            .package
            .as_ref()
            .context("Install and enable a provider for this protocol in F11 → .dir")?
            .binary)()?;
        #[cfg(test)]
        let binary = if let Some(package) = &self.package {
            (package.binary)()?
        } else {
            test_remote_binary()
        };
        let connection = if mount.profile.protocol == "sftp"
            && self
                .package
                .as_ref()
                .is_some_and(|package| package.ssh_prompts)
            && let Some(handler) = &self.prompt
            && std::env::var_os("SSH_ASKPASS").is_none()
            && std::env::var_os("SSH_ASKPASS_REQUIRE").as_deref()
                != Some(std::ffi::OsStr::new("never"))
        {
            dotdir_remote::askpass::connect(&binary, &mount.profile, &self.namespace, cancel, {
                let session = Arc::downgrade(&session);
                let handler = handler.clone();
                Arc::new(move |prompt| {
                    if let Some(s) = session.upgrade()
                        && s.worker.try_lock().is_err()
                    {
                        s.authenticating
                            .store(true, std::sync::atomic::Ordering::Release);
                    }
                    handler(prompt);
                })
            })
            .inspect(|_| {
                session
                    .authenticating
                    .store(false, std::sync::atomic::Ordering::Release)
            })
            .inspect_err(|_| {
                session
                    .authenticating
                    .store(false, std::sync::atomic::Ordering::Release)
            })?
        } else {
            mount.profile.connect(&binary, &self.namespace, cancel)?
        };
        ensure!(
            !cancel.is_cancelled() && Arc::ptr_eq(&session, &mount.connection.lock().unwrap()),
            "Connection cancelled"
        );
        *slot = Some(connection.clone());
        Ok(connection)
    }

    fn open(&self, path: &ProviderPath, cancel: &CancelToken) -> Result<RemoteFile> {
        let (mount, parts) = self.mount(path)?;
        self.connection(mount, cancel)?.open(parts, cancel)
    }
}

impl Provider for RemoteProvider {
    fn read_directory(
        &self,
        path: &ProviderPath,
        cancel: &CancelToken,
    ) -> Result<Vec<ProviderEntry>> {
        if path.parts.is_empty() {
            return Ok(self
                .mounts
                .keys()
                .map(|name| ProviderEntry {
                    name: name.clone(),
                    directory: true,
                    size: 0,
                    modified_ms: 0,
                })
                .collect());
        }
        let (mount, parts) = self.mount(path)?;
        let session = mount.connection.lock().unwrap().clone();
        let entries = self.connection(mount, cancel)?.entries(parts, cancel)?;
        ensure!(
            !cancel.is_cancelled() && Arc::ptr_eq(&session, &mount.connection.lock().unwrap()),
            "Connection cancelled"
        );
        Ok(entries
            .into_iter()
            .map(|entry| ProviderEntry {
                name: entry.name,
                directory: entry.directory,
                size: entry.size,
                modified_ms: entry.modified_ms,
            })
            .collect())
    }

    fn read_file(
        &self,
        path: &ProviderPath,
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<u8>> {
        let (mount, _) = self.mount(path)?;
        let session = mount.connection.lock().unwrap().clone();
        let file = self.open(path, cancel)?;
        ensure!(
            file.size <= limit as u64,
            "Remote file exceeds the preview limit"
        );
        let mut data = Vec::with_capacity(file.size as usize);
        file.reader.take(file.size).read_to_end(&mut data)?;
        ensure!(
            data.len() as u64 == file.size,
            "Remote file changed during the read"
        );
        ensure!(
            !cancel.is_cancelled() && Arc::ptr_eq(&session, &mount.connection.lock().unwrap()),
            "Connection cancelled"
        );
        Ok(data)
    }
}

impl Provider for ExtensionLogs {
    fn read_directory(&self, path: &ProviderPath, _: &CancelToken) -> Result<Vec<ProviderEntry>> {
        match path.parts.as_slice() {
            [] => Ok(self
                .groups()
                .into_iter()
                .filter(|name| valid_component(name))
                .map(|name| ProviderEntry {
                    name,
                    directory: true,
                    size: 0,
                    modified_ms: 0,
                })
                .collect()),
            [group] => {
                let output = self
                    .group_output(group)
                    .context("Extension log folder does not exist")?;
                Ok(vec![ProviderEntry {
                    name: LOG_FILE.into(),
                    directory: false,
                    size: output.len() as u64,
                    modified_ms: 0,
                }])
            }
            _ => bail!("Extension log folder does not exist"),
        }
    }

    fn read_file(&self, path: &ProviderPath, _: usize, _: &CancelToken) -> Result<Vec<u8>> {
        let [group, file] = path.parts.as_slice() else {
            bail!("Extension log file does not exist")
        };
        ensure!(file == LOG_FILE, "Extension log file does not exist");
        Ok(self
            .group_output(group)
            .context("Extension log file does not exist")?
            .into_bytes())
    }
}

#[derive(Deserialize)]
pub struct NodeManifest {
    pub id: String,
    api_version: u32,
    main: PathBuf,
    filesystems: Vec<String>,
}

struct NodeProvider {
    id: String,
    entry: PathBuf,
    root: PathBuf,
    node: Option<PathBuf>,
    node_resolver: NodeResolver,
    node_cache: PathBuf,
    logs: ExtensionLogs,
}

fn host_command(node: &Path, cache: &Path, script: &str) -> Command {
    let mut command = dotdir_core::process::background_command(node);
    command.env_remove("NODE_OPTIONS");
    if let Ok(exe) = std::env::current_exe() {
        command.env("DOTDIR_WEBVIEW_EXE", exe);
    }
    command
        .args(["--input-type=module", "--eval", script])
        .env_remove("DOTDIR_VSCODE_LANGUAGE")
        .env("NODE_COMPILE_CACHE", cache);
    command
}

impl NodeProvider {
    fn request(&self, operation: &str, path: &ProviderPath, limit: usize) -> Result<Vec<u8>> {
        let node = (self.node_resolver)(self.node.as_deref())
            .context("Node.js 22.15 or newer is required for filesystem extensions")?;
        let address =
            json!({"uri": path.to_string(), "scheme": path.scheme, "segments": path.parts})
                .to_string();
        let mut child = host_command(
            &node,
            &self.node_cache,
            include_str!("../node-hosts/dist/filesystem_host.mjs"),
        )
        .arg("--")
        .arg(&self.entry)
        .arg(operation)
        .arg(address)
        .arg(limit.to_string())
        .current_dir(&self.root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("Starting filesystem extension {}", self.id))?;
        self.logs
            .capture(self.id.clone(), child.stderr.take().expect("piped stderr"));
        let output = child.stdout.take().expect("piped stdout");
        let (tx, rx) = mpsc::channel();
        let capacity = limit.max(8192) + 2;
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let result = output
                .take(capacity as u64)
                .read_to_end(&mut bytes)
                .map(|_| bytes);
            let _ = tx.send(result);
        });
        let deadline = Instant::now() + REQUEST_TIMEOUT;
        let result = (|| -> Result<Vec<u8>> {
            let bytes = rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .context("Filesystem provider request timed out")??;
            ensure!(
                bytes.len() < capacity,
                "Provider result exceeds the size limit"
            );
            let status = loop {
                if let Some(status) = child.try_wait()? {
                    break status;
                }
                ensure!(
                    Instant::now() < deadline,
                    "Filesystem provider request timed out"
                );
                std::thread::sleep(Duration::from_millis(5));
            };
            ensure!(status.success(), "Filesystem provider exited with {status}");
            let (kind, bytes) = bytes
                .split_first()
                .context("Filesystem provider returned no response")?;
            if *kind == 1 {
                bail!("{}", String::from_utf8_lossy(bytes));
            }
            ensure!(
                *kind == 0 && bytes.len() <= limit,
                "Invalid filesystem provider response"
            );
            Ok(bytes.to_vec())
        })();
        if let Err(error) = &result {
            let _ = child.kill();
            let _ = child.wait();
            self.logs
                .append(&self.id, &format!("{operation} {}: {error:#}", path));
        }
        result
    }
}

impl Provider for NodeProvider {
    fn read_directory(&self, path: &ProviderPath, _: &CancelToken) -> Result<Vec<ProviderEntry>> {
        let data = self.request("readDirectory", path, LIST_LIMIT)?;
        Ok(serde_json::from_slice(&data)
            .context("Invalid filesystem provider directory entries")?)
    }

    fn read_file(&self, path: &ProviderPath, limit: usize, _: &CancelToken) -> Result<Vec<u8>> {
        self.request("readFile", path, limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::{ArchiveFormats, Location, SavedLocation};

    fn address(uri: &str) -> ProviderPath {
        ProviderPath::parse(uri).unwrap().unwrap()
    }

    #[test]
    fn reconnect_rotates_only_the_selected_mount_without_waiting_for_auth() {
        let mut fs = Filesystems::new(Default::default());
        let profiles = ["one", "two"].map(|name| Profile {
            protocol: "sftp".into(),
            name: name.into(),
            fields: Default::default(),
            credential_id: None,
        });
        fs.set_remote_profiles(&profiles, Path::new("settings.json"));
        let [one, two] = ["one", "two"].map(|name| ProviderPath::root("sftp").child(name.into()));
        let session = |p: &ProviderPath| {
            fs.session_mount(p)
                .unwrap()
                .connection
                .lock()
                .unwrap()
                .clone()
        };
        let old = session(&one);
        let other = session(&two);
        let _busy = old.worker.lock().unwrap();
        assert_eq!(fs.mount_status(&one), Some(MountStatus::Connecting));
        old.authenticating
            .store(true, std::sync::atomic::Ordering::Release);
        assert_eq!(fs.mount_status(&one), Some(MountStatus::Authenticating));
        assert!(fs.reset_mount(&one));
        assert_eq!(fs.mount_status(&one), Some(MountStatus::Disconnected));
        assert!(!Arc::ptr_eq(&old, &session(&one)));
        assert!(Arc::ptr_eq(&other, &session(&two)));
    }

    #[test]
    fn remote_archive_cache_limit_is_bounded() {
        let mut filesystems = Filesystems::new(crate::extension_logs::ExtensionLogs::default());
        filesystems.configure_remote_archive_cache(16);
        assert_eq!(filesystems.remote_archive_cache_limit(), 16 * 1024 * 1024);
        filesystems.configure_remote_archive_cache(2048);
        assert_eq!(filesystems.remote_archive_cache_limit(), 512 * 1024 * 1024);
    }

    #[test]
    fn provider_paths_roundtrip_and_keep_components_inside_the_scheme() {
        let path = address("EXAMPLE://server:2222/work%20files/%E2%98%83%23.log");
        assert_eq!(path.name(), Some("☃#.log"));
        assert_eq!(
            path.to_string(),
            "example://server:2222/work%20files/%E2%98%83%23.log"
        );
        assert_eq!(
            path.resolve("../next").unwrap().to_string(),
            "example://server:2222/work%20files/next"
        );
        assert!(address("example://").parent().is_none());
        assert!(
            ProviderPath::parse("/local/example://files")
                .unwrap()
                .is_none()
        );
        for uri in [
            "example://dir/%2E%2E",
            "example://dir/%2Ftmp",
            "example://dir//file",
        ] {
            assert!(ProviderPath::parse(uri).is_err(), "{uri}");
        }
        let location = Location::Provider(path);
        let json = serde_json::to_string(&SavedLocation::from(&location)).unwrap();
        let restored = serde_json::from_str::<SavedLocation>(&json)
            .unwrap()
            .restore(&ArchiveFormats::new(&[]))
            .unwrap();
        assert_eq!(restored, location);
        assert!(restored.local().is_none());
        assert!(restored.host_path().is_none());
    }

    #[test]
    fn extension_logs_are_organized_as_read_only_files_in_a_panel() {
        let logs = ExtensionLogs::default();
        logs.register("disabled.extension");
        logs.source("fixture.typescript", "TypeScript #2")
            .append("Language client ready");
        logs.append("another.extension", "other output");
        let filesystems = Filesystems::new(logs.clone());

        let entries = filesystems.read_directory(&address("ext-logs://")).unwrap();
        assert_eq!(
            entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
            [
                "another.extension",
                "disabled.extension",
                "fixture.typescript"
            ]
        );
        assert!(entries.iter().all(|e| e.directory));

        let folder = address("ext-logs://fixture.typescript");
        let files = filesystems.read_directory(&folder).unwrap();
        assert_eq!(files[0].name, "output.log");
        let file = Location::Provider(folder.child(files[0].name.clone()));
        let content = String::from_utf8(file.read_preview(&filesystems).unwrap()).unwrap();
        assert!(content.ends_with("[TypeScript #2] Language client ready"));
        assert!(!content.contains("other output"));
        assert_eq!(files[0].size, content.len() as u64);
        let empty = Location::Provider(address("ext-logs://disabled.extension/output.log"));
        assert!(empty.read_preview(&filesystems).unwrap().is_empty());
        assert!(filesystems.check(&address("uninstalled://")).is_err());
    }

    #[test]
    #[ignore = "requires Node.js"]
    fn installed_node_provider_lists_and_reads_files() {
        let package = tempfile::tempdir().unwrap();
        std::fs::write(package.path().join("main.mjs"), r#"
            export async function readDirectory({ segments }) {
                console.log('Listing fixture');
                if (segments[0] === 'error') throw new Error('Fixture request failed');
                if (segments[0] === 'invalid') return [{ name: '../escape' }];
                return segments.length ? [{name: 'data #1.bin', size: 3}]
                    : [{name: 'folder', directory: true}];
            }
            export async function readFile({ uri }, limit) {
                if (uri !== 'fixture://folder/data%20%231.bin' || limit < 3) throw new Error('Bad file request');
                return new Uint8Array([0, 28, 255]);
            }
        "#).unwrap();
        let logs = ExtensionLogs::default();
        let mut filesystems = Filesystems::new(logs.clone());
        filesystems.configure_node(
            Arc::new(|configured| {
                configured.map(Path::to_path_buf).or_else(|| {
                    let executable = format!("node{}", std::env::consts::EXE_SUFFIX);
                    std::env::var_os("PATH")
                        .into_iter()
                        .flat_map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>())
                        .map(|directory| directory.join(&executable))
                        .find(|path| path.is_file())
                })
            }),
            std::env::temp_dir().join("dotdir-node-test-cache"),
        );
        let manifest = |schemes: &[&str]| {
            serde_json::from_value(json!({
                "id": "fixture", "api_version": 1, "main": "main.mjs", "filesystems": schemes
            }))
            .unwrap()
        };
        assert!(
            filesystems
                .register(
                    manifest(&["other", "ext-logs"]),
                    package.path(),
                    None,
                    logs.clone()
                )
                .is_err()
        );
        assert!(filesystems.check(&address("other://")).is_err());
        filesystems
            .register(manifest(&["fixture"]), package.path(), None, logs.clone())
            .unwrap();
        let root = address("fixture://");
        let folder = filesystems.read_directory(&root).unwrap().remove(0);
        assert!(folder.directory);
        let folder = root.child(folder.name);
        let file = filesystems.read_directory(&folder).unwrap().remove(0);
        assert_eq!(file.size, 3);
        assert_eq!(
            filesystems
                .read_file(&folder.child(file.name), 3, &CancelToken::new())
                .unwrap(),
            [0, 28, 255]
        );
        assert!(
            filesystems
                .read_directory(&address("fixture://invalid"))
                .is_err()
        );
        let error = filesystems
            .read_directory(&address("fixture://error"))
            .err()
            .unwrap();
        assert_eq!(error.to_string(), "Fixture request failed");
        let output = logs.group_output("fixture").unwrap();
        assert!(output.contains("Listing fixture") && output.contains("Fixture request failed"));
    }
}

#[cfg(any(test, feature = "test-support"))]
fn test_remote_binary() -> std::path::PathBuf {
    let name = format!("dotdir-remote{}", std::env::consts::EXE_SUFFIX);
    // The TypeScript WebDAV probe supplies the app path. Its workers are
    // siblings of the app, independent of Cargo's test executable layout.
    if let Some(app) = std::env::var_os("DOTDIR_TEST_BINARY") {
        return std::path::PathBuf::from(app).with_file_name(name);
    }
    let executable = std::env::current_exe().unwrap();
    executable
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .join(name)
}
