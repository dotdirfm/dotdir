use crate::{
    open_vsx_features::{Features, features},
    open_vsx_media::{IconSource, Readme},
    vscode_nls::Locale,
};
use anyhow::{Context, Result, ensure};
use dotdir_extension_api::package::{self, valid_name};
use gpui_kit::ScrollHandle;
use serde::{Deserialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek},
    path::{Component, Path, PathBuf},
    sync::Arc,
};
use url::Url;
use zip::ZipArchive;

const REGISTRY: &str = "https://open-vsx.org";
const DOTDIR: &str = "https://extensions.dotdir.dev";
fn origin(raw: &str) -> Option<String> {
    let u = Url::parse(raw).ok()?;
    (u.scheme() == "https"
        && u.username().is_empty()
        && u.password().is_none()
        && u.path() == "/"
        && u.query().is_none()
        && u.fragment().is_none())
    .then(|| u.origin().ascii_serialization())
}
pub(crate) fn registry(namespace: &str) -> String {
    let policy = crate::policy::current();
    if let Some(base) = &policy.policy.distribution.marketplace {
        return origin(base).unwrap_or_default();
    }
    if Provider::for_id(namespace) == Provider::DotDir {
        DOTDIR.into()
    } else {
        REGISTRY.into()
    }
}
pub(crate) fn managed_sources() -> bool {
    let policy = crate::policy::current();
    let d = &policy.policy.distribution;
    d.marketplace.is_some() || d.allowed_marketplaces.is_some()
}
fn permitted_origin(url: &Url, d: &crate::policy::Distribution) -> bool {
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    let actual = url.origin().ascii_serialization();
    let selected = match &d.marketplace {
        Some(private) => origin(private).as_ref() == Some(&actual),
        None => [REGISTRY, DOTDIR].contains(&actual.as_str()),
    };
    selected
        && d.allowed_marketplaces
            .as_ref()
            .is_none_or(|list| list.iter().any(|v| origin(v).as_ref() == Some(&actual)))
}
pub(crate) fn known_origin(url: &Url) -> bool {
    permitted_origin(url, &crate::policy::current().policy.distribution)
}
#[test]
fn private_registry_is_exclusive_and_denies_cross_origin_assets() {
    let mut d = crate::policy::Distribution::default();
    let permits =
        |d: &crate::policy::Distribution, url: &str| permitted_origin(&Url::parse(url).unwrap(), d);
    assert!(permits(&d, REGISTRY));
    d.marketplace = Some("https://catalog.example:8443/".into());
    assert!(permits(&d, "https://catalog.example:8443/api/-/search"));
    for url in [
        REGISTRY,
        DOTDIR,
        "https://catalog.example",
        "https://user:pass@catalog.example:8443",
        "https://catalog.example.evil:8443",
        "http://catalog.example:8443",
    ] {
        assert!(!permits(&d, url));
    }
    d.allowed_marketplaces = Some(vec![]);
    assert!(!permits(&d, "https://catalog.example:8443"));
}
const PAGE_SIZE: usize = 24;
const MAX_DOWNLOAD: u64 = 512 * 1024 * 1024;
const MAX_UNPACKED: u64 = 1024 * 1024 * 1024;
const REGISTRY_MANIFEST: &str = ".dotdir-vsixmanifest";
const VSIX_MANIFEST: &str = "extension.vsixmanifest";
const MAX_VSIX_MANIFEST: u64 = 1024 * 1024;

#[path = "extension_install.rs"]
mod extension_install;
pub(crate) mod publication;
pub(super) use extension_install::{InstallRequest, dependents, install_with_runtime};

mod filter;
mod operations;
mod provider;
pub(crate) use filter::Filter;
pub(crate) mod zed;
pub(crate) use operations::InstallSource;
pub(crate) use provider::Provider;

pub(crate) enum Event {
    Searched(u64, Provider, Result<SearchPage>),
    Selected(u64, Result<Box<Detail>>),
    Features(u64, Result<ManifestDetails>),
    Installed(operations::Ticket, Result<Box<Installed>>, Vec<String>),
    Uninstalled(operations::Ticket, Result<Vec<PathBuf>>),
}

#[derive(Clone, serde::Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Entry {
    pub namespace: String,
    pub name: String,
    pub display_name: Option<String>,
    pub description: Option<String>,
    pub version: String,
    #[serde(default)]
    pub download_count: Option<u64>,
    pub average_rating: Option<f64>,
    #[serde(default)]
    pub pre_release: bool,
    pub target_platform: Option<String>,
    repository: Option<String>,
    #[serde(default)]
    files: Files,
}

pub(crate) struct ManifestDetails {
    pub services: Vec<(String, crate::open_vsx_features::GuestService)>,
    pub groups: Features,
    pub node: Option<Vec<String>>,
}
impl Entry {
    pub(crate) fn bundled(m: &crate::bundled::Linked) -> Self {
        let (namespace, name) = m.id().split_once('.').expect("validated package ID");
        Self {
            namespace: namespace.into(),
            name: name.into(),
            display_name: Some(m.name().into()),
            description: match m.id() {
                "dotdir.image-viewer" => Some(crate::tr!("media-description")),
                "dotdir.temporary-panel" => Some(crate::tr!("temporary-description")),
                _ => m.description.clone(),
            },
            version: m.version.clone(),
            download_count: None,
            average_rating: None,
            pre_release: false,
            target_platform: None,
            repository: None,
            files: Files::default(),
        }
    }

    pub fn id(&self) -> String {
        dotdir_extension_api::package_id(&self.namespace, &self.name)
    }

    pub fn icon(&self) -> Option<IconSource> {
        self.files
            .icon
            .as_ref()
            .map(|url| IconSource::Registry(url.clone()))
    }

    pub fn features(&self, local: Option<&Path>, locale: Option<&str>) -> Result<ManifestDetails> {
        let manifest = if let Some(root) = local {
            let mut manifest = dotdir_extension_host::discovery::inventory(root)?;
            Locale::detect(locale)
                .manifest(root)
                .localize(&mut manifest);
            manifest
        } else if let Some(item) = zed::lookup(&self.id()) {
            item.preview()
        } else {
            json(
                self.files
                    .manifest
                    .as_deref()
                    .context("The registry did not provide a feature manifest for this release")?,
            )?
        };
        let node = package::runtimes(&manifest)
            .into_iter()
            .find_map(|runtime| match runtime {
                dotdir_extension_api::Runtime::Node { main, engine } if !main.is_empty() => {
                    Some(engine.into_iter().collect())
                }
                _ => None,
            });
        Ok(ManifestDetails {
            services: crate::open_vsx_features::services(&manifest),
            groups: features(&manifest),
            node,
        })
    }

    pub fn title(&self) -> &str {
        let title = self.display_name.as_deref().unwrap_or(&self.name);
        if self.namespace != "dotdirfm" {
            return title;
        }
        match (self.name.as_str(), title) {
            ("astro", "Astro for .dir") => tr_static!("listing-astro-name"),
            ("dmg", "DMG Images") => tr_static!("listing-dmg-name"),
            ("font", "Font Viewer") => tr_static!("listing-font-name"),
            ("iso", "ISO Images") => tr_static!("listing-iso-name"),
            ("json-language", "JSON Language Service") => tr_static!("listing-json-language-name"),
            ("json", "JSON and JSON5") => tr_static!("listing-json-name"),
            ("material-icons", "Material Icons for DotDir") => {
                tr_static!("listing-material-icons-name")
            }
            ("npm", "npm Dependency Manager") => tr_static!("listing-npm-name"),
            ("pdf", "PDF Viewer") => tr_static!("listing-pdf-name"),
            ("processes", "Processes") => tr_static!("listing-processes-name"),
            ("remote", "Remote Connections") => tr_static!("listing-remote-name"),
            ("rust", "Rust for .dir") => tr_static!("listing-rust-name"),
            ("sevenz", "7-Zip Archives") => tr_static!("listing-sevenz-name"),
            ("sqlite", "SQLite Browser") => tr_static!("listing-sqlite-name"),
            ("svelte", "Svelte for .dir") => tr_static!("listing-svelte-name"),
            ("svn", "Subversion for DotDir") => tr_static!("listing-svn-name"),
            ("tar", "TAR Archives") => tr_static!("listing-tar-name"),
            ("textmate", "TextMate Languages") => tr_static!("listing-textmate-name"),
            ("tree-sitter", "Tree-sitter Languages") => tr_static!("listing-tree-sitter-name"),
            ("typescript", "TypeScript and JavaScript for .dir") => {
                tr_static!("listing-typescript-name")
            }
            ("vscode-adapter", "VS Code Compatibility") => {
                tr_static!("listing-vscode-adapter-name")
            }
            ("vue", "Vue for .dir") => tr_static!("listing-vue-name"),
            ("zip", "ZIP Archives") => tr_static!("listing-zip-name"),
            _ => title,
        }
    }

    // Registry search results arrive before package.nls files are available.
    // Keep newer descriptions and third-party text exactly as supplied.
    pub fn summary(&self) -> Option<&str> {
        let text = self.description.as_deref()?;
        if self.namespace != "dotdirfm" {
            return Some(text);
        }
        Some(match (self.name.as_str(), text) {
            (
                "astro",
                "Astro syntax highlighting and native TypeScript navigation, completion and diagnostics. No Node.js required.",
            ) => tr_static!("listing-astro-description"),
            ("dmg", "Browse Apple disk images as read-only folders using 7-Zip.") => {
                tr_static!("listing-dmg-description")
            }
            ("font", "Open ttf, otf, ttc, otc, woff, woff2 files in the Font Viewer with F3.") => {
                tr_static!("listing-font-description")
            }
            ("git", "Show repository status, inspect changes and manage commits.") => {
                tr_static!("listing-git-description")
            }
            ("iso", "Browse ISO 9660 images as read-only folders.") => {
                tr_static!("listing-iso-description")
            }
            (
                "json-language",
                "Validate JSON, JSONC and JSON Lines against schemas and provide completions and hover information.",
            ) => tr_static!("listing-json-language-description"),
            (
                "json",
                "JSON5 completion, hover, diagnostics, outline and semantic tokens, plus JSON and JSONC schema support from JSON Language Service.",
            ) => tr_static!("listing-json-description"),
            (
                "material-icons",
                "Unofficial Material Icon Theme port with framework packs, custom colors and file associations.",
            ) => tr_static!("listing-material-icons-description"),
            (
                "npm",
                "Complete package.json and pnpm catalog versions, compare installed and locked dependencies, and review security fixes for npm and pnpm.",
            ) => tr_static!("listing-npm-description"),
            ("pdf", "Open pdf files in the PDF Viewer with F3.") => {
                tr_static!("listing-pdf-description")
            }
            (
                "processes",
                "Inspect running processes, CPU and memory usage, and terminate selected processes.",
            ) => tr_static!("listing-processes-description"),
            ("remote", "Browse, edit and transfer files over FTP, FTPS, WebDAV, SMB and S3.") => {
                tr_static!("listing-remote-description")
            }
            (
                "rust",
                "Rust navigation, diagnostics, completion and semantic highlighting with the installed rust-analyzer. Native syntax highlighting comes from Tree-sitter Languages.",
            ) => tr_static!("listing-rust-description"),
            ("sevenz", "Browse, create and edit 7-Zip archives as folders.") => {
                tr_static!("listing-sevenz-description")
            }
            ("sqlite", "Open db, db3, sqlite, sqlite3 files in the SQLite Browser with F3.") => {
                tr_static!("listing-sqlite-description")
            }
            (
                "svelte",
                "Navigate Svelte scripts, runes, components and template expressions with native TypeScript. No Node.js required.",
            ) => tr_static!("listing-svelte-description"),
            (
                "svn",
                "Subversion working copy status, diffs, history, update and commit in DotDir. Requires the svn command-line client.",
            ) => tr_static!("listing-svn-description"),
            ("tar", "Browse TAR archives, including compressed archives.") => {
                tr_static!("listing-tar-description")
            }
            (
                "textmate",
                "Syntax highlighting for over 250 languages, including XML, C#, SQL, Ruby and JSX.",
            ) => tr_static!("listing-textmate-description"),
            (
                "toml",
                "TOML validation, schema completion, hover, formatting and navigation with a bundled native language server.",
            ) => tr_static!("listing-toml-description"),
            ("tree-sitter", "Native syntax highlighting and structural parsing.") => {
                tr_static!("listing-tree-sitter-description")
            }
            (
                "typescript",
                "Native language intelligence for TypeScript, JavaScript, JSX and projected documents. No Node.js required.",
            ) => tr_static!("listing-typescript-description"),
            ("vscode-adapter", "Runs VS Code extensions in supervised Node.js sessions.") => {
                tr_static!("listing-vscode-adapter-description")
            }
            (
                "vue",
                "Navigate Vue scripts, props, components and template expressions with native TypeScript. No Node.js required.",
            ) => tr_static!("listing-vue-description"),
            (
                "yaml",
                "YAML validation, schema completion, hover, formatting and navigation with a bundled native language server.",
            ) => tr_static!("listing-yaml-description"),
            ("zip", "Browse and create ZIP archives.") => tr_static!("listing-zip-description"),
            _ => text,
        })
    }

    pub fn page_url(&self) -> String {
        if let Some(item) = zed::lookup(&self.id()) {
            return item.repository();
        }
        format!(
            "{}/extension/{}/{}",
            registry(&self.namespace),
            self.namespace,
            self.name
        )
    }
}

#[derive(Clone, Default, serde::Serialize, Deserialize)]
struct Files {
    download: Option<String>,
    sha256: Option<String>,
    readme: Option<String>,
    icon: Option<String>,
    manifest: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SearchPage {
    pub extensions: Vec<Entry>,
    pub total_size: usize,
    #[serde(skip)]
    pub query: Option<String>,
    #[serde(skip)]
    pub offset: usize,
    /// In All, one step advances every catalog by PAGE_SIZE.
    #[serde(skip)]
    pub largest_catalog: Option<usize>,
}

pub(crate) struct Detail {
    pub release: Entry,
    pub readme: Option<Arc<Readme>>,
}

#[derive(Clone)]
pub(crate) struct Installed {
    catalog: Option<Provider>,
    pub projected: bool,
    pub verification_failed: bool,
    pub incompatible: bool,
    pub entry: Entry,
    pub root: PathBuf,
    pub color_theme: bool,
    pub icon_theme: bool,
    pub requires_enablement: bool,
    pub local_vsix: bool,
    pub icon: Option<PathBuf>,
}

#[derive(Default)]
pub(crate) struct Market {
    pub dismissed_suggestions: HashSet<String>,
    pub filter: Filter,
    pub update_revision: u64,
    pub query: String,
    pub page: SearchPage,
    pub installed: BTreeMap<String, Installed>,
    pub selected: Option<Entry>,
    pub detail: Option<Detail>,
    pub show_features: bool,
    pub features: Option<Result<ManifestDetails, String>>,
    pub feature_request: Option<u64>,
    pub feature_group: usize,
    pub icons: HashSet<IconSource>,
    pub video: Option<crate::marketplace::MarketVideo>,
    pub search_request: Option<provider::SearchRequest>,
    pub detail_request: Option<u64>,
    pub operations: operations::Operations,
    pub search_error: Option<String>,
    pub detail_error: Option<String>,
    pub install_error: Option<(String, String)>,
    pub vsix_result: Option<Result<String, String>>,
    pub results_scroll: ScrollHandle,
    pub details_scroll: ScrollHandle,
}

impl Market {
    pub fn reset_catalog(&mut self) {
        *self = Self {
            operations: std::mem::take(&mut self.operations),
            ..Self::default()
        };
    }
}

fn registry_search(query: &str, offset: usize, provider: &Provider) -> Result<SearchPage> {
    let dotdir = matches!(provider, Provider::DotDir);
    if offset == 0
        && let Some((namespace, name)) = extension_id(query)
        && (crate::policy::current()
            .policy
            .distribution
            .marketplace
            .is_some()
            || &Provider::for_id(&namespace) == provider)
        && let Some(entry) = release(&namespace, &name)?
    {
        return Ok(SearchPage {
            extensions: vec![entry],
            total_size: 1,
            query: Some(query.into()),
            offset,
            ..Default::default()
        });
    }
    let base = registry(if dotdir { "dotdirfm" } else { "" });
    let mut url = Url::parse(&format!("{base}/api/-/search"))?;
    url.query_pairs_mut()
        .append_pair("size", &PAGE_SIZE.to_string())
        .append_pair("offset", &offset.to_string())
        .append_pair(
            if query.is_empty() { "sortBy" } else { "query" },
            if query.is_empty() {
                "downloadCount"
            } else {
                query
            },
        );
    if dotdir {
        url.query_pairs_mut()
            .append_pair("targetPlatform", target_platform().unwrap_or("universal"));
    }
    let mut page: SearchPage = json(url.as_str())?;
    page.extensions.retain(|entry| {
        Provider::for_id(&entry.namespace) != Provider::Zed
            && registry(&entry.namespace) == base
            && valid_name(&entry.namespace)
            && valid_name(&entry.name)
    });
    page.query = Some(query.into());
    page.offset = offset;
    Ok(page)
}

pub(crate) fn details(entry: &Entry) -> Result<Detail> {
    let release =
        release(&entry.namespace, &entry.name)?.context("No registry release is available")?;
    if let Some(item) = zed::lookup(&release.id()) {
        return item.detail();
    }
    let readme = release.files.readme.as_deref().and_then(|url| {
        let body = String::from_utf8(bytes(url, 512 * 1024).ok()?).ok()?;
        Some(Arc::new(Readme::new(
            body,
            Url::parse(url).ok()?,
            release.repository.as_deref(),
        )))
    });
    Ok(Detail { release, readme })
}

impl SearchPage {
    pub fn next_offset(&self) -> Option<usize> {
        let next = self.offset.checked_add(PAGE_SIZE)?;
        (next < self.largest_catalog.unwrap_or(self.total_size)).then_some(next)
    }

    pub fn previous_offset(&self) -> Option<usize> {
        self.offset.checked_sub(PAGE_SIZE)
    }
}

pub(crate) fn release(namespace: &str, name: &str) -> Result<Option<Entry>> {
    ensure!(
        valid_name(namespace) && valid_name(name),
        "Invalid extension identifier"
    );
    if Provider::for_id(namespace) == Provider::Zed {
        zed::allowed()?;
        return Ok(zed::lookup(&format!("{namespace}.{name}")).map(zed::Item::entry));
    }
    let base = registry(namespace);
    let parse = |data: &[u8]| -> Result<Entry> {
        let entry: Entry = serde_json::from_slice(data)?;
        ensure!(
            entry.namespace.eq_ignore_ascii_case(namespace)
                && entry.name.eq_ignore_ascii_case(name),
            "Registry returned a different extension"
        );
        Ok(entry)
    };
    let mut best = None;
    for platform in target_platform().into_iter().chain(["universal"]) {
        let url = format!("{base}/api/{namespace}/{name}/{platform}/latest");
        if let Some(data) = crate::downloads::optional(&url, 2 * 1024 * 1024)
            .context("registry release lookup failed")?
        {
            let entry = parse(&data)?;
            if entry
                .target_platform
                .as_deref()
                .is_none_or(|target| target == platform)
            {
                if !namespace.eq_ignore_ascii_case("dotdirfm") {
                    return Ok(Some(entry));
                }
                if prefer_release(&entry, best.as_ref()) {
                    best = Some(entry);
                }
            }
        }
    }
    if best.is_some() {
        return Ok(best);
    }
    // Show metadata for an extension published only for other platforms.
    let url = format!("{base}/api/{namespace}/{name}/latest");
    crate::downloads::optional(&url, 2 * 1024 * 1024)
        .context("registry release lookup failed")?
        .map(|bytes| parse(&bytes))
        .transpose()
}

include!("target_platform.rs");

impl Entry {
    pub fn installable(&self) -> bool {
        self.files.download.is_some() && supports_platform(self.target_platform.as_deref())
    }
}

fn prefer_release(candidate: &Entry, previous: Option<&Entry>) -> bool {
    let rank = |e: &Entry| {
        (
            crate::extension_adapter::version_key(&e.version),
            e.target_platform
                .as_deref()
                .is_some_and(|p| p != "universal"),
        )
    };
    supports_platform(candidate.target_platform.as_deref())
        && previous.is_none_or(|old| rank(candidate) > rank(old))
}

fn supports_platform(target: Option<&str>) -> bool {
    target.is_none_or(|target| target == "universal" || Some(target) == target_platform())
}

pub(crate) fn extension_id(query: &str) -> Option<(String, String)> {
    let (namespace, name) = if let Ok(url) = Url::parse(query)
        && known_origin(&url)
    {
        let mut segments = url.path_segments()?;
        (segments.next()? == "extension").then_some(())?;
        (segments.next()?.to_owned(), segments.next()?.to_owned())
    } else {
        let (namespace, name) = query.split_once('.')?;
        (namespace.into(), name.into())
    };
    (valid_name(&namespace) && valid_name(&name)).then_some((namespace, name))
}

fn asset_url(url: &str) -> Result<()> {
    let url = Url::parse(url)?;
    ensure!(
        known_origin(&url) && url.path().starts_with("/api/"),
        "Unexpected registry asset URL"
    );
    Ok(())
}

pub(crate) fn read_bytes(reader: impl Read, limit: u64) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    reader.take(limit + 1).read_to_end(&mut data)?;
    ensure!(
        data.len() as u64 <= limit,
        "Registry response exceeds the size limit"
    );
    Ok(data)
}

pub(super) fn bytes(url: &str, limit: u64) -> Result<Vec<u8>> {
    asset_url(url)?;
    let mut bytes = Vec::new();
    crate::downloads::market_download(url, limit, &mut bytes)?;
    Ok(bytes)
}

pub(crate) fn json<T: DeserializeOwned>(url: &str) -> Result<T> {
    Ok(serde_json::from_slice(&bytes(url, 4 * 1024 * 1024)?)?)
}

fn check_replacement(dir: &Path, entry: &Entry) -> Result<()> {
    let p = crate::policy::current();
    if p.policy.distribution.extensions().is_ok() || !dir.try_exists()? {
        return Ok(());
    }
    for item in fs::read_dir(dir)? {
        if let Some(old) = maintained_package(&item?.path())
            && old.entry.id() == entry.id()
            && old.entry.version != entry.version
        {
            return p.policy.distribution.extensions();
        }
    }
    Ok(())
}
pub(crate) fn install(entry: &Entry, directory: &Path) -> Result<Installed> {
    install_with_dependencies(entry, directory, &mut |_| Ok(()))
}

fn install_with_dependencies(
    entry: &Entry,
    directory: &Path,
    before_publish: &mut dyn FnMut(&Installed) -> Result<()>,
) -> Result<Installed> {
    let started = crate::policy::current();
    started.check(entry)?;
    check_replacement(directory, entry)?;
    ensure!(
        entry.installable(),
        "This release is unavailable for this platform"
    );
    let destination = install_destination(entry, directory)?;
    if destination.exists() {
        let package = existing_install(&destination.join("extension"), entry)?;
        before_publish(&package)?;
        return Ok(package);
    }
    let staging = stage_install(directory)?;
    let mut download = tempfile::tempfile_in(staging.path())?;
    if Provider::for_id(&entry.namespace) == Provider::Zed {
        let item = zed::lookup(&entry.id()).context("Unknown catalog entry")?;
        ensure!(item.version == entry.version, "Unreviewed release");
        item.download(&mut download)?;
    } else {
        registry_package(entry, &mut download)?;
    }
    ensure!(
        started.policy.distribution == crate::policy::current().policy.distribution,
        "Marketplace policy changed during download"
    );
    install_package_with_dependencies(
        download,
        directory,
        staging.path(),
        Some(entry),
        crate::policy::current,
        before_publish,
    )
}

fn registry_package(entry: &Entry, mut download: &mut File) -> Result<()> {
    let url = entry
        .files
        .download
        .as_deref()
        .context("No downloadable VSIX")?;
    asset_url(url)?;
    let origin = Url::parse(&registry(&entry.namespace))?.origin();
    ensure!(
        Url::parse(url)?.origin() == origin,
        "Package registry mismatch"
    );
    if registry(&entry.namespace) == DOTDIR {
        let checksum = entry
            .files
            .sha256
            .as_deref()
            .context("Missing DotDir checksum")?;
        ensure!(
            Url::parse(checksum)?.origin() == origin,
            "Checksum registry mismatch"
        );
    }
    crate::downloads::market_download(url, MAX_DOWNLOAD, &mut download)?;
    download.rewind()?;
    if let Some(url) = &entry.files.sha256 {
        let digest = String::from_utf8(bytes(url, 1024)?)?;
        let mut hash = Sha256::new();
        io::copy(&mut download, &mut hash)?;
        ensure!(
            digest
                .split_whitespace()
                .next()
                .is_some_and(|value| value.eq_ignore_ascii_case(&format!("{:x}", hash.finalize()))),
            "The VSIX checksum did not match the registry"
        );
        download.rewind()?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn install_from_vsix(path: &Path, directory: &Path) -> Result<Installed> {
    install_vsix(path, directory, &mut |_| Ok(()))
}

fn install_vsix(
    path: &Path,
    directory: &Path,
    before_publish: &mut dyn FnMut(&Installed) -> Result<()>,
) -> Result<Installed> {
    crate::policy::current().check_local()?;
    ensure!(
        crate::callback::is_dotdir_package(path)
            || path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("vsix")),
        "Choose a .dotdirext or .vsix file"
    );
    ensure!(path.is_file(), "Choose a regular extension package file");
    let file = File::open(path).context("Could not open the extension package")?;
    ensure!(
        file.metadata()?.len() <= MAX_DOWNLOAD,
        "Extension package exceeds the size limit"
    );
    let staging = stage_install(directory)?;
    install_package_with_dependencies(
        file,
        directory,
        staging.path(),
        None,
        crate::policy::current,
        before_publish,
    )
}

pub(crate) fn stage_install(directory: &Path) -> Result<tempfile::TempDir> {
    fs::create_dir_all(directory)?;
    tempfile::Builder::new()
        .prefix(".dotdir-vsix-")
        .tempdir_in(directory.parent().context("Missing profile directory")?)
        .context("Could not create the VSIX staging directory")
}

pub(crate) fn install_destination(entry: &Entry, directory: &Path) -> Result<PathBuf> {
    ensure!(
        valid_name(&entry.namespace) && valid_name(&entry.name),
        "Invalid extension identifier"
    );
    ensure!(
        !entry.version.is_empty()
            && entry.version.len() <= 128
            && entry
                .version
                .bytes()
                .all(|byte| { byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'+') }),
        "Invalid extension version"
    );
    let platform = entry.target_platform.as_deref();
    ensure!(
        supports_platform(platform),
        "This VSIX targets {}",
        platform.unwrap_or_default()
    );
    let suffix = platform
        .filter(|target| *target != "universal")
        .map_or_else(String::new, |target| format!("-{target}"));
    let name = format!("{}-{}{suffix}", entry.id(), entry.version);
    ensure!(valid_file_name(&name), "Invalid extension directory name");
    Ok(directory.join(name))
}

#[cfg(test)]
fn install_package(
    file: File,
    directory: &Path,
    staging: &Path,
    expected: Option<&Entry>,
    policy: impl Fn() -> std::sync::Arc<crate::policy::Snapshot>,
) -> Result<Installed> {
    install_package_with_dependencies(file, directory, staging, expected, policy, &mut |_| Ok(()))
}

fn install_package_with_dependencies(
    file: File,
    directory: &Path,
    staging: &Path,
    expected: Option<&Entry>,
    policy: impl Fn() -> std::sync::Arc<crate::policy::Snapshot>,
    before_publish: &mut dyn FnMut(&Installed) -> Result<()>,
) -> Result<Installed> {
    let initial = policy();
    if expected.is_none() {
        initial.check_local()?;
    }
    let mut file = file;
    if initial.requires_archive() {
        let digest = archive_digest(&mut file)?;
        ensure!(
            initial
                .policy
                .distribution
                .extension_package_hashes
                .as_ref()
                .is_some_and(|pins| pins.values().any(|v| v.eq_ignore_ascii_case(&digest))),
            "The VSIX SHA-256 is not approved by organization policy"
        );
    }
    let mut archive = ZipArchive::new(file).context("Invalid VSIX archive")?;
    let metadata = read_vsix_manifest(&mut archive)?;
    let unpacked = staging.join("package");
    let root = unpacked.join("extension");
    fs::create_dir_all(&root)?;
    fs::write(
        unpacked.join(if expected.is_some() {
            REGISTRY_MANIFEST
        } else {
            VSIX_MANIFEST
        }),
        metadata,
    )?;
    unpack(&mut archive, &root)?;
    if let Some(entry) = expected {
        fs::write(
            unpacked.join(".dotdir-open-vsx"),
            if entry.pre_release {
                "preview"
            } else {
                "stable"
            },
        )?;
    }
    let mut package = if let Some(expected) = expected {
        check_manifest(&root, expected)?
    } else {
        read_installed(&root)?
    };
    ensure!(
        supports_platform(package.entry.target_platform.as_deref()),
        "This VSIX targets {}",
        package.entry.target_platform.as_deref().unwrap_or_default()
    );
    let approvals = policy();
    if expected.is_none() {
        approvals.check_local()?;
    }
    approvals.check(&package.entry)?;
    if approvals.requires_archive() {
        let mut file = archive.into_inner();
        approvals.verify_digest(&package.entry, &archive_digest(&mut file)?)?;
        io::copy(&mut file, &mut File::create(unpacked.join(RECEIPT))?)?;
        verify_install(&package, &approvals)?;
    }
    ensure!(
        *policy() == *approvals && *initial == *approvals,
        "Extension policy changed during installation. Try again."
    );
    let manifest: serde_json::Value = dotdir_extension_host::discovery::inventory(&root)?;
    if manifest["dotdirNative"]["component"].is_object()
        || manifest["contributes"]["componentRuntime"].is_object()
        || manifest["contributes"]["languageService"].is_object()
        || manifest["contributes"]["archiveFormat"].is_object()
        || manifest["contributes"]["dotdirViewer"].is_object()
        || manifest["contributes"]["treeSitterGrammars"].is_array()
        || manifest["contributes"]["remoteProtocols"].is_object()
        || manifest["contributes"]["virtualPanel"].is_object()
        || manifest["contributes"]["dotdirSourceControl"].is_object()
        || manifest["contributes"]["dotdirVirtualDocuments"]
            .as_array()
            .is_some_and(|rules| rules.iter().any(|r| r["native"] == true))
    {
        crate::native_package::check_provider(&root, &package.entry.id(), &package.entry.version)?;
    }
    if package.projected {
        crate::native_package::probe(&root, &package.entry.id(), &package.entry.version)?;
        ensure!(
            *policy() == *approvals,
            "Extension policy changed during provider validation"
        );
    }
    before_publish(&package)?;
    ensure!(
        *policy() == *approvals,
        "Extension policy changed while installing dependencies"
    );
    let entry = expected.unwrap_or(&package.entry);
    let destination = install_destination(entry, directory)?;
    if destination.exists() {
        return existing_install(&destination.join("extension"), entry);
    }
    check_replacement(directory, entry)?;
    match fs::rename(&unpacked, &destination) {
        Ok(()) => {
            package.root = destination.join("extension");
            Ok(package)
        }
        Err(_) if destination.is_dir() => existing_install(&destination.join("extension"), entry),
        Err(error) => Err(error).context("Could not finish installing the extension"),
    }
}

fn read_vsix_manifest(archive: &mut ZipArchive<File>) -> Result<String> {
    let mut metadata = String::new();
    archive
        .by_name(VSIX_MANIFEST)
        .context("Missing extension.vsixmanifest")?
        .take(MAX_VSIX_MANIFEST + 1)
        .read_to_string(&mut metadata)
        .context("Could not read the VSIX manifest")?;
    ensure!(
        metadata.len() as u64 <= MAX_VSIX_MANIFEST,
        "VSIX manifest exceeds the size limit"
    );
    Ok(metadata)
}

fn unpack(archive: &mut ZipArchive<File>, root: &Path) -> Result<()> {
    let mut remaining = MAX_UNPACKED;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index)?;
        if !entry.name()?.starts_with("extension/") {
            continue;
        }
        let path = entry.enclosed_name().context("Invalid path in VSIX")?;
        let path = path.strip_prefix("extension")?;
        ensure!(
            path.components().all(|part| {
                matches!(part, Component::Normal(name) if valid_file_name(&name.to_string_lossy()))
            }),
            "Invalid extension file path"
        );
        let destination = root.join(path);
        let mode = entry.unix_mode().unwrap_or(0);
        ensure!(
            matches!(mode & 0o170000, 0 | 0o100000 | 0o040000),
            "Unsupported file type in VSIX"
        );
        if entry.is_dir() {
            fs::create_dir_all(destination)?;
            continue;
        }
        let limit = entry.size();
        ensure!(limit <= remaining, "VSIX exceeds the extraction size limit");
        fs::create_dir_all(
            destination
                .parent()
                .context("Missing extension file parent")?,
        )?;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(if mode & 0o111 != 0 { 0o755 } else { 0o644 });
        }
        let written = io::copy(
            &mut (&mut entry).take(limit + 1),
            &mut options.open(destination)?,
        )?;
        ensure!(
            written == limit,
            "VSIX file size did not match its directory entry"
        );
        remaining -= written;
    }
    Ok(())
}

fn valid_file_name(name: &str) -> bool {
    if name.contains(['\\', ':']) || name.ends_with(['.', ' ']) {
        return false;
    }
    if cfg!(windows) {
        let stem = name
            .split('.')
            .next()
            .unwrap_or(name)
            .trim_end()
            .to_ascii_uppercase();
        if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || ["COM", "LPT"].into_iter().any(|prefix| {
                stem.strip_prefix(prefix).is_some_and(|suffix| {
                    matches!(
                        suffix,
                        "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                    )
                })
            })
        {
            return false;
        }
    }
    true
}

const RECEIPT: &str = ".dotdir-approved.vsix";

fn archive_digest(file: &mut File) -> Result<String> {
    file.rewind()?;
    ensure!(
        file.metadata()?.len() <= MAX_DOWNLOAD,
        "VSIX exceeds size limit"
    );
    let mut hash = Sha256::new();
    io::copy(file, &mut hash)?;
    file.rewind()?;
    Ok(format!("{:x}", hash.finalize()))
}

fn tree_digest(root: &Path) -> Result<BTreeMap<PathBuf, String>> {
    let mut pending = vec![root.to_owned()];
    let mut result = BTreeMap::new();
    let mut remaining = MAX_UNPACKED;
    while let Some(path) = pending.pop() {
        let meta = fs::symlink_metadata(&path)?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            ensure!(
                meta.file_attributes() & 0x400 == 0,
                "Reparse point in extension"
            );
        }
        if meta.is_dir() {
            for child in fs::read_dir(&path)? {
                pending.push(child?.path());
            }
        } else {
            ensure!(
                meta.is_file(),
                "Unexpected link or special file in extension"
            );
            ensure!(meta.len() <= remaining, "Installed package too large");
            remaining -= meta.len();
            let mut hash = Sha256::new();
            io::copy(&mut File::open(&path)?.take(meta.len() + 1), &mut hash)?;
            result.insert(
                path.strip_prefix(root)?.to_owned(),
                format!("{:x}", hash.finalize()),
            );
        }
    }
    Ok(result)
}

pub(crate) fn check_host_package(root: &Path) -> Result<()> {
    let policy = crate::policy::current();
    if policy.restricts_packages() {
        verify_install(&read_installed(root)?, &policy)?;
    }
    Ok(())
}

pub(crate) fn verify_install(package: &Installed, policy: &crate::policy::Snapshot) -> Result<()> {
    policy.check(&package.entry)?;
    if !policy.requires_archive() {
        return Ok(());
    }
    let parent = package.root.parent().context("Missing package directory")?;
    ensure!(
        package.root.ends_with("extension")
            && (!package.local_vsix || policy.check_local().is_ok()),
        "An approved marketplace installation is required"
    );
    ensure!(
        [parent, package.root.as_path()]
            .iter()
            .all(|p| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())),
        "Linked package directories are not allowed"
    );
    let path = parent.join(RECEIPT);
    ensure!(
        fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()),
        "Reinstall this extension from the approved marketplace"
    );
    let mut file = tempfile::tempfile()?;
    io::copy(&mut File::open(path)?.take(MAX_DOWNLOAD + 1), &mut file)?;
    policy.verify_digest(&package.entry, &archive_digest(&mut file)?)?;
    let mut archive = ZipArchive::new(file)?;
    ensure!(
        read_vsix_manifest(&mut archive)?
            == fs::read_to_string(parent.join(if package.local_vsix {
                VSIX_MANIFEST
            } else {
                REGISTRY_MANIFEST
            }))?,
        "Modified package identity"
    );
    let temp = tempfile::tempdir()?;
    unpack(&mut archive, temp.path())?;
    ensure!(
        tree_digest(temp.path())? == tree_digest(&package.root)?,
        "Installed extension files differ from the approved package"
    );
    Ok(())
}

fn existing_install(root: &Path, expected: &Entry) -> Result<Installed> {
    let package = check_manifest(root, expected)?;
    verify_install(&package, &crate::policy::current())?;
    Ok(package)
}

fn check_manifest(root: &Path, expected: &Entry) -> Result<Installed> {
    let installed = read_installed(root)?;
    ensure!(
        installed.entry.id() == expected.id()
            && installed.entry.version == expected.version
            && expected.target_platform.as_ref().is_none_or(|p| installed
                .entry
                .target_platform
                .as_ref()
                == Some(p)),
        "VSIX package identity differs from the expected extension"
    );
    crate::policy::current().check(&installed.entry)?;
    Ok(installed)
}

pub(crate) fn allowed_manifest(
    policy: &crate::policy::Snapshot,
    root: &Path,
    manifest: &serde_json::Value,
) -> bool {
    if !crate::native_package::valid_projection_inventory(root, manifest) {
        return false;
    }
    if !policy.restricts_packages() {
        return true;
    }
    let Ok(package) = read_installed(root) else {
        return false;
    };
    let entry = &package.entry;
    manifest["publisher"] == entry.namespace
        && manifest["name"] == entry.name
        && manifest["version"] == entry.version
        && verify_install(&package, policy).is_ok()
}

pub(crate) fn check_theme(path: &Path, policy: &crate::policy::Snapshot) -> Result<()> {
    if !policy.restricts_packages() {
        return Ok(());
    }
    let path = path.canonicalize()?;
    let root = path
        .ancestors()
        .find(|p| p.join("package.json").is_file() || p.join("extension.yaml").is_file())
        .context("An extension approval list requires a theme with a package identity")?;
    verify_install(&read_installed(root)?, policy)
}

#[test]
fn theme_approval_checks_enclosing_package_and_version() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("theme.json");
    fs::write(&file, "{}").unwrap();
    let mut policy = crate::policy::Snapshot::default();
    check_theme(&file, &policy).unwrap();
    policy.policy.allowed = Some(serde_json::from_str(r#"{"sample.theme":["1.0.0"]}"#).unwrap());
    assert!(check_theme(&file, &policy).is_err());
    for version in ["1.0.0", "2.0.0"] {
        fs::write(
            dir.path().join("package.json"),
            serde_json::json!({"publisher":"sample","name":"theme","version":version}).to_string(),
        )
        .unwrap();
        for path in [dir.path(), file.as_path()] {
            assert_eq!(check_theme(path, &policy).is_ok(), version == "1.0.0");
        }
    }
}

fn read_installed(root: &Path) -> Result<Installed> {
    read_package(root, ReadFor::Activation).map(|(package, _)| package)
}

// Preserve the original manifest for localization and services still consuming
// VS Code data. Inventory and activation must agree on the very same bytes.
enum ReadFor {
    Activation,
    Maintenance,
    Removal,
}

fn read_package(root: &Path, purpose: ReadFor) -> Result<(Installed, serde_json::Value)> {
    let verify_identity = !matches!(purpose, ReadFor::Removal);
    let mut incompatible = false;
    use dotdir_extension_host::discovery;
    let manifest = discovery::inventory(root)?;
    if verify_identity {
        discovery::check_manifest(root, &manifest)?;
        ensure!(
            crate::native_package::valid_projection_inventory(root, &manifest),
            "Invalid projected service identity or signature"
        );
        if !crate::native_package::projected_service(&manifest)
            && manifest["dotdirManifestSha256"].is_string()
            && manifest["dotdirNative"].is_object()
        {
            incompatible = !crate::native_package::inventory_compatible(root, &manifest)?;
            ensure!(
                !incompatible || matches!(purpose, ReadFor::Maintenance),
                "Incompatible native provider"
            );
        }
    }
    let identity = dotdir_extension_api::package::identity(&manifest)?;
    if verify_identity {
        crate::bundled::check_external(&dotdir_extension_api::package_id(
            &identity.publisher,
            &identity.name,
        ))?;
    }
    let namespace = identity.publisher;
    let name = identity.name;
    let version = identity.version;
    let contributes = &manifest["contributes"];
    let has = |name| {
        contributes[name]
            .as_array()
            .is_some_and(|items| !items.is_empty())
    };
    let local_vsix = root.ends_with("extension")
        && root
            .parent()
            .is_some_and(|p| p.join(VSIX_MANIFEST).is_file());
    let catalog = root
        .join("extension.yaml")
        .is_file()
        .then(|| {
            Provider::collection(
                &format!("{namespace}.{name}"),
                &contributes["marketplaceCollection"],
            )
        })
        .flatten();
    let mut installed = Installed {
        catalog,
        projected: crate::native_package::projected_service(&manifest),
        verification_failed: false,
        incompatible,
        entry: Entry {
            namespace,
            name,
            version,
            display_name: manifest["displayName"].as_str().map(str::to_owned),
            description: manifest["description"].as_str().map(str::to_owned),
            download_count: None,
            average_rating: None,
            pre_release: root
                .parent()
                .and_then(|p| fs::read_to_string(p.join(".dotdir-open-vsx")).ok())
                .as_deref()
                == Some("preview"),
            target_platform: None,
            repository: None,
            files: Files::default(),
        },
        root: root.to_path_buf(),
        color_theme: has("themes"),
        icon_theme: has("iconThemes"),
        requires_enablement: contributes["componentRuntime"].is_object()
            || manifest["dotdirNative"]["component"].is_object()
            || contributes["wasmGrammars"].is_array()
            || contributes["editorSnippets"].is_array()
            || contributes["marketplaceCollection"].is_array()
            || manifest["dotdirAdapter"].is_object()
            || manifest["main"].is_string()
            || manifest["dotdirQuickJs"].is_string()
            || contributes["languageService"].is_object()
            || contributes["archiveFormat"].is_object()
            || contributes["dotdirViewer"].is_object()
            || contributes["treeSitterGrammars"].is_array()
            || contributes["remoteProtocols"].is_object()
            || contributes["virtualPanel"].is_object()
            || contributes["dotdirSourceControl"].is_object()
            || contributes["dotdirVirtualDocuments"]
                .as_array()
                .is_some_and(|rules| {
                    rules
                        .iter()
                        .any(|rule| rule["script"].is_string() || rule["native"] == true)
                }),
        icon: manifest["icon"].as_str().map(PathBuf::from).or_else(|| {
            (root.join("extension.yaml").is_file() && root.join("icon.png").is_file())
                .then(|| PathBuf::from("icon.png"))
        }),
        local_vsix,
    };
    installed.entry.pre_release |=
        manifest["__metadata"]["isPreReleaseVersion"].as_bool() == Some(true);
    if verify_identity
        && root.ends_with("extension")
        && let Some(parent) = root.parent()
    {
        let path = parent.join(if local_vsix {
            VSIX_MANIFEST
        } else {
            REGISTRY_MANIFEST
        });
        if path.try_exists()? {
            let xml = String::from_utf8(read_bytes(File::open(path)?, MAX_VSIX_MANIFEST)?)?;
            apply_package_identity(&mut installed.entry, &xml)?;
        }
    }
    if verify_identity && installed.entry.id() == crate::extension_adapter::adapter::ID {
        crate::extension_adapter::adapter::verify(
            root,
            &manifest,
            installed.entry.target_platform.as_deref(),
        )?;
    }
    if incompatible {
        ensure!(
            crate::updates::managed(root, &installed.entry)
                && !local_vsix
                && root
                    .parent()
                    .is_some_and(|outer| outer.join(REGISTRY_MANIFEST).is_file())
                && installed.entry.target_platform.as_deref() == target_platform(),
            "Incompatible provider is not a managed package for this platform"
        );
    }
    Ok((installed, manifest))
}

fn apply_package_identity(entry: &mut Entry, xml: &str) -> Result<()> {
    let doc = roxmltree::Document::parse(xml).context("Invalid VSIX manifest")?;
    let metadata = doc
        .root_element()
        .children()
        .find(|n| n.has_tag_name("Metadata"))
        .context("Missing VSIX metadata")?;
    let identity = metadata
        .children()
        .find(|n| n.has_tag_name("Identity"))
        .context("Missing VSIX identity")?;
    ensure!(
        identity
            .attribute("Publisher")
            .is_some_and(|v| v.eq_ignore_ascii_case(&entry.namespace))
            && identity
                .attribute("Id")
                .is_some_and(|v| v.eq_ignore_ascii_case(&entry.name))
            && identity.attribute("Version") == Some(entry.version.as_str()),
        "The VSIX identity does not match the extension manifest"
    );
    entry.target_platform = Some(
        identity
            .attribute("TargetPlatform")
            .unwrap_or("universal")
            .to_owned(),
    );
    entry.pre_release |= metadata.descendants().any(|n| {
        n.has_tag_name("Property")
            && n.attribute("Id") == Some("Microsoft.VisualStudio.Code.PreRelease")
            && n.attribute("Value")
                .is_some_and(|v| v.eq_ignore_ascii_case("true"))
    });
    Ok(())
}

impl Installed {
    pub fn localize_labels(&mut self, locale: &Locale) {
        if let Some(item) = zed::lookup(&self.entry.id()) {
            self.entry.description = item.entry().description;
        }
        let labels = [&mut self.entry.display_name, &mut self.entry.description];
        if !labels
            .iter()
            .any(|label| label.as_deref().is_some_and(|v| v.starts_with('%')))
        {
            return;
        }
        let messages = locale.manifest(&self.root);
        for label in labels.into_iter().flatten() {
            *label = messages.translate(label).to_owned();
        }
    }
}

pub(crate) fn package_in(directory: &Path) -> Option<Installed> {
    discover_package(directory).map(|(package, _)| package)
}

/// The maintenance view never hands out a manifest for activation.
pub(crate) fn maintained_package(directory: &Path) -> Option<Installed> {
    let root = dotdir_extension_host::discovery::package_root(directory).ok()?;
    read_package(&root, ReadFor::Maintenance)
        .ok()
        .map(|(package, _)| package)
}

pub(crate) fn discover_package(directory: &Path) -> Option<(Installed, serde_json::Value)> {
    let root = dotdir_extension_host::discovery::package_root(directory).ok()?;
    read_package(&root, ReadFor::Activation).ok()
}

pub(crate) fn uninstall(directory: &Path, id: &str) -> Result<Vec<PathBuf>> {
    let lock = publication::gate(directory);
    let _publish = lock.write().unwrap();
    ensure!(
        extension_install::dependents_unlocked(directory, id).is_empty(),
        "Another installed extension requires {id}"
    );
    let mut packages = Vec::new();
    let mut roots = Vec::new();
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        // A damaged or mismatched VSIX must still be removable.
        if let Some(package) = [path.join("extension"), path.clone()]
            .into_iter()
            .find_map(|root| {
                read_package(&root, ReadFor::Removal)
                    .ok()
                    .map(|(package, _)| package)
            })
            && package.entry.id() == id
        {
            let canonical = package.root.canonicalize()?;
            if canonical != package.root {
                roots.push(canonical);
            }
            roots.push(package.root);
            // Move the profile entry itself to Trash, including when it is a symlink.
            packages.push(path);
        }
    }
    ensure!(!packages.is_empty(), "Extension is no longer installed");
    let trash = trash::TrashContext::new();
    #[cfg(target_os = "macos")]
    let trash = {
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        // Uninstall should not require permission to send Apple Events to Finder.
        let mut trash = trash;
        trash.set_delete_method(DeleteMethod::NsFileManager);
        trash
    };
    trash
        .delete_all(packages)
        .context("Could not move the extension to Trash")?;
    Ok(roots)
}

pub(crate) fn installed(directory: &Path) -> BTreeMap<String, Installed> {
    let lock = publication::gate(directory);
    let _read = lock.read().unwrap();
    installed_unlocked(directory)
}

pub(crate) fn installed_unlocked(directory: &Path) -> BTreeMap<String, Installed> {
    let policy = crate::policy::current();
    let mut packages = BTreeMap::<String, Installed>::new();
    for item in fs::read_dir(directory).into_iter().flatten().flatten() {
        let Some(mut package) = maintained_package(&item.path()) else {
            continue;
        };
        package.verification_failed =
            policy.requires_archive() && verify_install(&package, &policy).is_err();
        let id = package.entry.id();
        if packages.get(&id).is_none_or(|old| {
            // Prefer an approved version, but keep blocked packages visible for uninstall.
            let allowed = !package.verification_failed && policy.check(&package.entry).is_ok();
            let old_allowed = !old.verification_failed && policy.check(&old.entry).is_ok();
            if allowed != old_allowed {
                return allowed;
            }
            if package.incompatible != old.incompatible {
                return !package.incompatible;
            }
            (
                crate::extension_adapter::version_key(&package.entry.version),
                &package.root,
            ) > (
                crate::extension_adapter::version_key(&old.entry.version),
                &old.root,
            )
        }) {
            packages.insert(id, package);
        }
    }
    packages
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_release_preference() {
        let Some(host) = target_platform() else {
            return;
        };
        let entry = |version: &str, platform: &str| {
            serde_json::from_value::<Entry>(serde_json::json!({
            "namespace":"dotdirfm","name":"test","version":version,"targetPlatform":platform,"files":{}
        })).unwrap()
        };
        let native = entry("1.0.0", host);
        let universal = entry("1.0.0", "universal");
        assert!(prefer_release(&native, Some(&universal)));
        assert!(!prefer_release(&universal, Some(&native)));
        assert!(prefer_release(&entry("1.1.0", "universal"), Some(&native)));
        assert!(!prefer_release(&entry("2.0.0", "foreign"), None));
        assert!(prefer_release(
            &entry("1.0.0+build.7", host),
            Some(&universal)
        ));
        assert!(prefer_release(
            &entry("1.2.3-beta.10", "universal"),
            Some(&entry("1.2.3-beta.2", host))
        ));
        assert!(!prefer_release(
            &entry("not-a-version", host),
            Some(&universal)
        ));
    }
    use std::io::Write;
    use zip::{ZipWriter, write::SimpleFileOptions};

    #[test]
    fn runtime_details_distinguish_declarative_and_executable_extensions() {
        let root = tempfile::tempdir().unwrap();
        let entry: Entry = serde_json::from_value(
            serde_json::json!({"namespace":"fixture","name":"sample","version":"1"}),
        )
        .unwrap();
        for (manifest, expected) in [
            (
                serde_json::json!({"scripts":{"build":"node build.js"},"engines":{"node":"^20"}}),
                None,
            ),
            (serde_json::json!({"browser":"web.js"}), None),
            (serde_json::json!({"main":"index.js"}), Some(vec![])),
            (
                serde_json::json!({"main":"index.js","engines":{"node":">=22.22.0"}}),
                Some(vec![">=22.22.0".to_owned()]),
            ),
        ] {
            std::fs::write(root.path().join("package.json"), manifest.to_string()).unwrap();
            assert_eq!(
                entry.features(Some(root.path()), None).unwrap().node,
                expected
            );
        }
    }
    #[test]
    fn accepts_registry_identifiers_and_page_urls() {
        let expected = Some(("Tyriar".into(), "sort-lines".into()));
        assert_eq!(extension_id("Tyriar.sort-lines"), expected);
        assert_eq!(
            extension_id("https://open-vsx.org/extension/Tyriar/sort-lines"),
            expected
        );
        assert!(extension_id("https://example.com/extension/Tyriar/sort-lines").is_none());
        assert!(extension_id("sort lines").is_none());
    }

    #[test]
    fn registry_boundaries() {
        assert_eq!(registry("DotDirFM"), DOTDIR);
        assert_eq!(registry("dotdirfm-other"), REGISTRY);
        assert!(asset_url("https://extensions.dotdir.dev.evil.example/api/x").is_err());
        assert!(asset_url("https://extensions.dotdir.dev/api/x").is_ok());
    }
    #[test]
    #[ignore = "live DotDir registry"]
    fn dotdir_registry_install() {
        let page = Provider::DotDir.search("midnight", 0).unwrap();
        let entry = page
            .extensions
            .iter()
            .find(|e| e.id() == "dotdirfm.midnight")
            .unwrap();
        let detail = details(entry).unwrap();
        assert!(detail.readme.is_some());
        assert!(
            detail
                .release
                .features(None, None)
                .unwrap()
                .groups
                .contains_key("Themes")
        );
        let dir = tempfile::tempdir().unwrap();
        assert!(install(&detail.release, dir.path()).unwrap().color_theme);
        assert!(
            !crate::updates::versions(&entry.id(), None)
                .unwrap()
                .is_empty()
        );
    }
    #[test]
    #[ignore = "uses the public Open VSX registry"]
    fn marketplace_first_page() {
        let page = Provider::OpenVsx.search("", 0).unwrap();
        assert!(!page.extensions.is_empty());
        assert_eq!(page.next_offset(), Some(PAGE_SIZE));
    }

    #[test]
    #[ignore = "uses the public Open VSX registry"]
    fn registry_features_icons_and_readme() {
        let ayu = release("teabyii", "ayu").unwrap().unwrap();
        let catalog = ayu.features(None, None).unwrap();
        let themes = &catalog.groups["Themes"];
        assert!(themes.iter().any(|row| row.label == "Ayu Light"));
        assert!(themes.iter().any(|row| row.section == "File Icon Themes"));
        let python = release("ms-python", "python").unwrap().unwrap();
        let python = details(&python).unwrap();
        let features = python.release.features(None, None).unwrap();
        assert!(
            features.groups["Debuggers"]
                .iter()
                .all(|f| f.support == crate::open_vsx_features::Support::Unsupported)
        );
        let body = &python.readme.unwrap().body;
        assert!(body.contains(r#"InterpreterSelectionZoom.gif" width="280""#));
        let results = Provider::OpenVsx.search("", 0).unwrap();
        for entry in results
            .extensions
            .iter()
            .filter(|e| e.icon().is_some())
            .take(3)
        {
            let data = bytes(entry.files.icon.as_deref().unwrap(), 2 * 1024 * 1024).unwrap();
            assert!(!data.is_empty());
        }
        assert!(
            results
                .extensions
                .iter()
                .filter(|e| e.icon().is_some())
                .count()
                >= 3
        );
    }

    fn package_file(entries: &[(&str, &str)]) -> File {
        let mut archive = ZipWriter::new(tempfile::tempfile().unwrap());
        for (path, data) in entries {
            archive
                .start_file(*path, SimpleFileOptions::default())
                .unwrap();
            archive.write_all(data.as_bytes()).unwrap();
        }
        let mut file = archive.finish().unwrap();
        file.rewind().unwrap();
        file
    }

    #[test]
    #[ignore = "moves a temporary extension package to the system Trash"]
    fn uninstall_trashes_only_the_selected_extension() -> Result<()> {
        let dir = tempfile::tempdir()?;
        for name in ["remove", "keep"] {
            let root = dir
                .path()
                .join(format!("dotdir-test-{name}"))
                .join("extension");
            fs::create_dir_all(&root)?;
            fs::write(
                root.join("package.json"),
                serde_json::json!({
                    "publisher":"fixture", "name":name, "version":"1.0.0"
                })
                .to_string(),
            )?;
        }
        let removed = dir.path().join("dotdir-test-remove");
        let roots = uninstall(dir.path(), "fixture.remove")?;
        assert!(roots.contains(&removed.join("extension")));
        assert!(!removed.exists());
        assert!(installed(dir.path()).contains_key("fixture.keep"));
        Ok(())
    }

    #[test]
    fn installed_labels_use_locale_and_default_bundle() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("package.json"), r#"{"publisher":"example","name":"graph","version":"1.0.0","displayName":"%displayName%","description":"%extension.description%"}"#).unwrap();
        fs::write(
            root.join("package.nls.json"),
            r#"{"displayName":"Graph","extension.description":"Git history"}"#,
        )
        .unwrap();
        fs::write(
            root.join("package.nls.fr.json"),
            r#"{"displayName":"Graphe"}"#,
        )
        .unwrap();
        let mut package = read_installed(root).unwrap();
        package.localize_labels(&Locale::detect(Some("fr-CA")));
        assert_eq!(package.entry.title(), "Graphe");
        assert_eq!(package.entry.description.as_deref(), Some("Git history"));
    }

    #[test]
    fn extracts_and_discover_packages_in_the_installed_layout() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("example.package-1.2.0/extension");
        fs::create_dir_all(&root).unwrap();
        let manifest = r#"{"publisher":"example","name":"package","version":"1.2.0","contributes":{"themes":[{}]}}"#;
        let mut archive = ZipArchive::new(package_file(&[
            ("extension/package.json", manifest),
            ("extension/themes/colors.json", "{}"),
            ("[Content_Types].xml", "<ignored/>"),
        ]))
        .unwrap();
        unpack(&mut archive, &root).unwrap();
        let packages = installed(dir.path());
        let package = &packages["example.package"];
        assert_eq!(package.root, root);
        assert_eq!(package.entry.version, "1.2.0");
        assert!(package.color_theme);
        assert!(root.join("themes/colors.json").is_file());
        assert!(!root.join("[Content_Types].xml").exists());
    }

    #[test]
    fn rejects_paths_outside_the_staged_extension() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("extension");
        fs::create_dir(&root).unwrap();
        let mut archive =
            ZipArchive::new(package_file(&[("extension/../package.json", "{}")])).unwrap();
        assert!(unpack(&mut archive, &root).is_err());
        assert!(!root.join("../package.json").exists());
    }

    fn save_vsix(path: &Path, version: &str, target: &str, package_version: &str) {
        let metadata = format!(
            r#"<PackageManifest xmlns="http://schemas.microsoft.com/developer/vsx-schema/2011"><Metadata><Identity Publisher="Example" Id="package" Version="{version}" TargetPlatform="{target}"/></Metadata></PackageManifest>"#
        );
        let manifest = serde_json::json!({
            "publisher": "example", "name": "package",
            "version": package_version, "main": "./main.js",
            "activationEvents": ["onLanguage:typescript"],
        })
        .to_string();
        let mut source = package_file(&[
            (VSIX_MANIFEST, &metadata),
            ("extension/package.json", &manifest),
            ("extension/main.js", "exports.activate = () => {};"),
        ]);
        io::copy(&mut source, &mut File::create(path).unwrap()).unwrap();
    }

    #[test]
    fn managed_distribution_rejects_sideloads_and_unverified_copies() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let directory = dir.path().join("extensions");
        let path = dir.path().join("sample.vsix");
        save_vsix(&path, "1.0.0", "universal", "1.0.0");
        let digest = archive_digest(&mut File::open(&path)?)?;
        let mut rules = crate::policy::Snapshot::default();
        rules.policy.distribution.allow_local = Some(false);
        rules
            .policy
            .distribution
            .extension_package_hashes
            .get_or_insert_with(Default::default)
            .insert("example.package@1.0.0@universal".into(), digest);
        let policy = Arc::new(rules);
        let stage = stage_install(&directory)?;
        assert!(
            install_package(File::open(&path)?, &directory, stage.path(), None, || {
                policy.clone()
            })
            .is_err()
        );
        assert_eq!(fs::read_dir(&directory)?.count(), 0);
        let expected: Entry = serde_json::from_value(
            serde_json::json!({"namespace":"example","name":"package","version":"1.0.0","targetPlatform":"universal"}),
        )?;
        let stage = stage_install(&directory)?;
        let package = install_package(
            File::open(&path)?,
            &directory,
            stage.path(),
            Some(&expected),
            || policy.clone(),
        )?;
        verify_install(&package, &policy)?;
        let receipt = package.root.parent().unwrap().join(RECEIPT);
        fs::remove_file(&receipt)?;
        assert!(verify_install(&package, &policy).is_err());
        fs::copy(&path, &receipt)?;
        fs::write(package.root.join("main.js"), "changed")?;
        assert!(verify_install(&package, &policy).is_err());
        Ok(())
    }

    #[test]
    fn pinned_offline_archive_rejects_substitution_and_recovers() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let directory = dir.path().join("extensions");
        let path = dir.path().join("sample.vsix");
        save_vsix(&path, "1.0.0", "universal", "1.0.0");
        let digest = archive_digest(&mut File::open(&path)?)?;
        let mut policy = crate::policy::Snapshot::default();
        policy.policy.distribution.extension_package_hashes = Some(BTreeMap::from([(
            "example.package@1.0.0@universal".into(),
            digest,
        )]));
        let stage = stage_install(&directory)?;
        let package = install_package(File::open(&path)?, &directory, stage.path(), None, || {
            Arc::new(policy.clone())
        })?;
        let root = &package.root;
        verify_install(&package, &policy)?;
        let extra = root.join("extra.js");
        fs::write(&extra, "unexpected")?;
        assert!(verify_install(&package, &policy).is_err());
        fs::remove_file(&extra)?;
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("main.js"), &extra)?;
            assert!(verify_install(&package, &policy).is_err());
            fs::remove_file(&extra)?;
        }
        let receipt = root.parent().unwrap().join(RECEIPT);
        fs::write(&receipt, "forged receipt")?;
        assert!(verify_install(&package, &policy).is_err());
        fs::copy(&path, &receipt)?;
        verify_install(&package, &policy)?;
        policy.policy.distribution.extension_package_hashes = Some(BTreeMap::new());
        assert!(verify_install(&package, &policy).is_err());
        let stage = stage_install(&directory)?;
        assert!(
            install_package(File::open(&path)?, &directory, stage.path(), None, || {
                Arc::new(policy.clone())
            })
            .is_err()
        );
        assert!(!stage.path().join("package").exists());
        Ok(())
    }

    #[test]
    fn managed_install_checks_embedded_channel_before_publication() {
        let dir = tempfile::tempdir().unwrap();
        let extensions = dir.path().join("extensions");
        let stage = stage_install(&extensions).unwrap();
        let xml = r#"<PackageManifest><Metadata><Identity Publisher="Example" Id="package" Version="1.0.0"/><Properties><Property Id="Microsoft.VisualStudio.Code.PreRelease" Value="true"/></Properties></Metadata></PackageManifest>"#;
        let file = package_file(&[
            (VSIX_MANIFEST, xml),
            (
                "extension/package.json",
                r#"{"publisher":"example","name":"package","version":"1.0.0"}"#,
            ),
        ]);
        let result = install_package(file, &extensions, stage.path(), None, || {
            std::sync::Arc::new(crate::policy::Snapshot {
                policy: serde_json::from_str(r#"{"AllowedExtensions":{"example":"stable"}}"#)
                    .unwrap(),
                error: None,
            })
        });
        assert!(
            result
                .err()
                .unwrap()
                .to_string()
                .contains("AllowedExtensions")
        );
        assert!(!extensions.join("example.package-1.0.0").exists());
    }

    #[test]
    #[ignore = "runs the Python package CLI"]
    fn portable_offline_upgrade_and_quickjs_activation() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let extensions = dir.join("extensions");
        let id = "example.tools";
        fs::write(
            dir.join("main.js"),
            "dotdir.registerCommand('hello','Hello',c=>({message:'hello'}));",
        )?;
        let pack = |version: &str| -> Result<PathBuf> {
            let value = serde_json::json!({"format":1,"api_version":1,"id":id,"name":"Tools","version":version,"runtime":"quickjs","main":"main.js",
                "contributes":{"commands":[{"command":"hello","title":"Say hello","enablement":"isWorkspaceTrusted"}],
                "keybindings":[{"command":"hello","key":"ctrl+h"}]}});
            fs::write(dir.join("extension.yaml"), value.to_string())?;
            let status = std::process::Command::new("python3")
                .arg("-B")
                .arg(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../scripts/dotdir_package.py"
                ))
                .arg(dir)
                .arg("--out")
                .arg(dir)
                .status()?;
            ensure!(status.success(), "Packaging failed");
            Ok(dir.join(format!("{id}-{version}-universal.dotdirext")))
        };
        let first = install_from_vsix(&pack("1.0.0")?, &extensions)?;
        assert!(first.requires_enablement);
        let (_, disabled) =
            crate::extension_adapter::discover_with_catalog(&extensions, &Default::default());
        assert!(disabled.portable_scripts.is_empty());
        assert!(disabled.script_actions.is_empty());
        let settings = crate::extension_adapter::Settings {
            enabled: vec![id.into()],
            ..Default::default()
        };
        let lookup = || {
            crate::extension_adapter::discover_with_catalog(&extensions, &settings)
                .1
                .portable_scripts[id]
                .clone()
        };
        assert_eq!(lookup(), first.root.canonicalize()?);
        let (node, catalog) =
            crate::extension_adapter::discover_with_catalog(&extensions, &settings);
        assert!(node.is_empty());
        let command = &catalog.script_actions[id].commands[0];
        assert_eq!(command.id, "quickjs:example.tools:hello");
        assert_eq!(command.shortcuts[0].key, "ctrl-h");
        assert!(!command.in_palette(&Default::default()));
        let newer = install_from_vsix(&pack("2.0.0")?, &extensions)?;
        install_from_vsix(&pack("1.5.0")?, &extensions)?;
        assert_eq!(lookup(), newer.root.canonicalize()?);
        let host = dotdir_extension_host::ExtensionHost::new(dir.join("cache"));
        assert!(
            host.load_for(lookup(), Some("wrong.owner".into()))
                .recv()?
                .is_err()
        );
        host.load_for(lookup(), Some(id.into())).recv()??;
        let reply = host
            .invoke(
                id.into(),
                "hello".into(),
                serde_json::Value::Null,
                serde_json::Value::Null,
            )
            .recv()??;
        assert_eq!(reply.message.as_deref(), Some("hello"));
        fs::write(newer.root.join("extension.yaml"), "{}")?;
        assert!(lookup().ends_with("example.tools-1.5.0/extension"));
        Ok(())
    }

    #[test]
    fn imports_a_local_vsix_and_discovers_its_extension() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("package.VSIX");
        let extensions = dir.path().join("extensions");
        save_vsix(&path, "1.0.0", "universal", "1.0.0");
        let package = install_from_vsix(&path, &extensions).unwrap();
        assert_eq!(
            package.root,
            extensions.join("example.package-1.0.0/extension")
        );
        assert!(installed(&extensions)["example.package"].local_vsix);
        let extensions_found = crate::extension_adapter::discover(&extensions, &Default::default());
        assert_eq!(extensions_found[0].id, "example.package");
        assert_eq!(
            install_from_vsix(&path, &extensions).unwrap().root,
            package.root
        );
    }

    #[test]
    fn rejects_incompatible_and_mismatched_local_packages_before_publishing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("package.vsix");
        let extensions = dir.path().join("extensions");
        save_vsix(&path, "1.0.0", "other-platform", "1.0.0");
        assert!(
            install_from_vsix(&path, &extensions)
                .err()
                .unwrap()
                .to_string()
                .contains("targets other-platform")
        );
        save_vsix(&path, "2.0.0", "universal", "1.0.0");
        assert!(
            install_from_vsix(&path, &extensions)
                .err()
                .unwrap()
                .to_string()
                .contains("identity")
        );
        assert_eq!(fs::read_dir(extensions).unwrap().count(), 0);
    }
}

#[cfg(test)]
mod discovery_tests {
    use super::*;
    use serde_json::json;

    fn manifest(name: &str) -> String {
        json!({"publisher":"Example","name":name,"version":"1.0.0","main":"missing.js"}).to_string()
    }

    #[test]
    fn inventory_and_activation_agree_on_nested_identity_without_running_code() {
        let dir = tempfile::tempdir().unwrap();
        let outer = dir.path().join("installed");
        let inner = outer.join("extension");
        fs::create_dir_all(&inner).unwrap();
        fs::write(outer.join("package.json"), manifest("outer")).unwrap();
        let policy = crate::policy::Snapshot::default();
        let approved =
            || crate::extension_inventory::approved_packages(dir.path(), None, &policy).0;
        assert!(approved().contains_key("example.outer"));
        fs::write(inner.join("package.json"), "{").unwrap();
        assert!(package_in(&outer).is_none() && approved().is_empty());
        fs::write(inner.join("package.json"), manifest("inner")).unwrap();
        assert_eq!(package_in(&outer).unwrap().entry.id(), "example.inner");
        assert!(approved().contains_key("example.inner"));
        fs::write(outer.join(VSIX_MANIFEST),r#"<PackageManifest><Metadata><Identity Publisher="Example" Id="other" Version="1.0.0"/></Metadata></PackageManifest>"#).unwrap();
        assert!(package_in(&outer).is_none() && approved().is_empty());
        // A mismatched archive can still be identified for removal.
        assert_eq!(
            read_package(&inner, ReadFor::Removal).unwrap().0.entry.id(),
            "example.inner"
        );
    }

    #[cfg(unix)]
    #[test]
    fn rejects_manifest_links_outside_the_package() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("pkg");
        fs::create_dir(&root).unwrap();
        let outside = dir.path().join("outside.json");
        fs::write(&outside, manifest("external")).unwrap();
        std::os::unix::fs::symlink(outside, root.join("package.json")).unwrap();
        assert!(package_in(&root).is_none());
    }

    #[test]
    fn update_candidates_cannot_claim_another_package_id() {
        let dir = tempfile::tempdir().unwrap();
        let raw = serde_json::from_str(&manifest("actual")).unwrap();
        assert!(
            crate::extension_adapter::validate_dependency_update(
                dir.path(),
                "example.claimed",
                dir.path(),
                &raw,
                &Default::default()
            )
            .is_err()
        );
    }
}
