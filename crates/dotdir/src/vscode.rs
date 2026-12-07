use crate::{
    extension_logs::ExtensionLogs,
    filesystems::vscode_fs::Endpoint,
    notifications::{MessageRequest, MessageRequests, Toast},
    vscode_nls::{ExtensionLocalization, Locale},
    vscode_when::Rule,
};
use anyhow::{Context as _, Result, bail, ensure};
use gpui_kit::{
    Context, EntityInputHandler, Window,
    component::input::{EditorState, Rope, RopeExt},
};
use lsp_types::Position;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, BufWriter, Read, Write},
    ops::Range,
    path::{Component, Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

pub(crate) const API_VERSION: &str = include_str!("vscode-version.txt").trim_ascii();
const HOST: &str = concat!(
    "const compatibilityVersion = `",
    include_str!("vscode-version.txt"),
    "`.trim();",
    include_str!("vscode_memento.mjs"),
    "\n",
    include_str!("vscode_configuration.mjs"),
    "\n",
    include_str!("vscode_fs.mjs"),
    "\n",
    include_str!("vscode_prompts.mjs"),
    "\n",
    include_str!("provider_commands.mjs"),
    "\n",
    include_str!("extension_commands.mjs"),
    include_str!("extension_documents.mjs"),
    "\n",
    include_str!("extension_trees.mjs"),
    "\n",
    include_str!("timeline.mjs"),
    "\n",
    include_str!("file_decorations.mjs"),
    "\n",
    include_str!("extension_transfers.mjs"),
    "\n",
    include_str!("extension_window.mjs"),
    "\n",
    include_str!("extension_tasks.mjs"),
    "\n",
    include_str!("extension_scm.mjs"),
    "\n",
    include_str!("extension_accounts.mjs"),
    "\n",
    include_str!("extension_webviews.mjs"),
    "\n",
    include_str!("extension_custom.mjs"),
    "\n",
    include_str!("vscode_git.mjs"),
    "\n",
    include_str!("chat.mjs"),
    "\n",
    include_str!("models.mjs"),
    "\n",
    include_str!("vscode_host.mjs")
);
const LANGUAGE_HOST: &str = concat!(
    "const compatibilityVersion = `",
    include_str!("vscode-version.txt"),
    "`.trim();",
    include_str!("vscode_configuration.mjs"),
    "\n",
    include_str!("vscode_fs.mjs"),
    "\n",
    include_str!("vscode_prompts.mjs"),
    "\n",
    include_str!("vscode_memento.mjs"),
    "\n",
    include_str!("hierarchy.mjs"),
    "\n",
    include_str!("vscode_language.mjs"),
    "\n",
    include_str!("provider_commands.mjs"),
    "\n",
    include_str!("extension_commands.mjs"),
    include_str!("extension_documents.mjs"),
    "\n",
    include_str!("extension_trees.mjs"),
    "\n",
    include_str!("timeline.mjs"),
    "\n",
    include_str!("file_decorations.mjs"),
    "\n",
    include_str!("extension_transfers.mjs"),
    "\n",
    include_str!("extension_window.mjs"),
    "\n",
    include_str!("extension_tasks.mjs"),
    "\n",
    include_str!("extension_scm.mjs"),
    "\n",
    include_str!("extension_accounts.mjs"),
    "\n",
    include_str!("extension_webviews.mjs"),
    "\n",
    include_str!("extension_custom.mjs"),
    "\n",
    include_str!("vscode_git.mjs"),
    "\n",
    include_str!("chat.mjs"),
    "\n",
    include_str!("models.mjs"),
    "\n",
    include_str!("vscode_host.mjs")
);
const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_REPLY_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(crate) enum LanguageCommandResult {
    GoToLocation { location: lsp_types::Location },
    Status { message: String },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct QuickPick {
    pub title: Option<String>,
    pub place_holder: Option<String>,
    pub items: Vec<QuickPickItem>,
    #[serde(default)]
    pub match_on_description: bool,
    #[serde(default)]
    pub match_on_detail: bool,
}

#[derive(Deserialize)]
pub(crate) struct QuickPickItem {
    pub label: String,
    pub description: Option<String>,
    pub detail: Option<String>,
    #[serde(default)]
    pub separator: bool,
}

impl QuickPick {
    pub fn matches(&self, query: &str) -> Vec<usize> {
        let query = query.to_lowercase();
        self.items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                if item.separator {
                    return None;
                }
                let label = item.label.to_lowercase();
                let description = item
                    .description
                    .as_deref()
                    .filter(|_| self.match_on_description)
                    .map(str::to_lowercase);
                let detail = item
                    .detail
                    .as_deref()
                    .filter(|_| self.match_on_detail)
                    .map(str::to_lowercase);
                query
                    .split_whitespace()
                    .all(|word| {
                        label.contains(word)
                            || description.as_ref().is_some_and(|text| text.contains(word))
                            || detail.as_ref().is_some_and(|text| text.contains(word))
                    })
                    .then_some(index)
            })
            .collect()
    }
}

#[derive(schemars::JsonSchema, Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
#[schemars(rename = "VSCodeSettings", deny_unknown_fields)]
pub(crate) struct Settings {
    pub node: Option<PathBuf>,
    pub updates: crate::updates::Preferences,
    pub node_mirror: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locale: Option<String>,
    pub enabled: Vec<String>,
    #[schemars(with = "BTreeMap<String, Value>")]
    pub configuration: Map<String, Value>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[schemars(with = "BTreeMap<PathBuf, BTreeMap<String, Value>>")]
    pub workspaces: BTreeMap<PathBuf, Map<String, Value>>,
    #[serde(skip)]
    pub project_layers: BTreeMap<PathBuf, Map<String, Value>>,
}

const SHOW_INLAYS: &str = "editor.inlayHints.enabled";

impl Settings {
    pub fn workspace_layer(&self, root: &Path) -> Option<std::borrow::Cow<'_, Map<String, Value>>> {
        use std::borrow::Cow;
        match (self.workspaces.get(root), self.project_layers.get(root)) {
            (Some(fallback), Some(file)) if !fallback.is_empty() => Some(Cow::Owned(
                crate::project_settings::layer(Some(fallback), file),
            )),
            (fallback, file) => file.or(fallback).map(Cow::Borrowed),
        }
    }

    pub fn initial_layer(&self, root: &Path) -> Map<String, Value> {
        match crate::project_settings::read(root) {
            Ok(values) => crate::project_settings::layer(self.workspaces.get(root), &values),
            Err(_) => self
                .workspace_layer(root)
                .map(|v| v.into_owned())
                .unwrap_or_default(),
        }
    }

    pub fn show_inlay_hints(&self) -> bool {
        match self.configuration.get(SHOW_INLAYS) {
            Some(Value::Bool(enabled)) => *enabled,
            Some(Value::String(mode)) => mode != "off",
            _ => true,
        }
    }

    pub fn set_show_inlay_hints(&mut self, enabled: bool) {
        self.configuration.insert(
            SHOW_INLAYS.into(),
            Value::from(if enabled { "on" } else { "off" }),
        );
    }

    pub fn requires_host_reload(&self, next: &Self) -> bool {
        if self == next {
            return false;
        }
        // DotDir handles these changes directly without restarting unrelated servers.
        let mut previous = self.clone();
        previous.updates.clone_from(&next.updates);
        previous.project_layers.clone_from(&next.project_layers);
        // Both extension hosts receive user settings live. Restarting here would
        // interrupt the extension awaiting its own configuration update.
        previous.configuration.clone_from(&next.configuration);
        previous != *next
    }

    pub fn enabled(&self, id: &str) -> bool {
        self.enabled
            .iter()
            .any(|entry| entry.eq_ignore_ascii_case(id))
    }
}

pub(crate) fn language_extension<'a>(
    extensions: &'a [Extension],
    settings: &Settings,
    path: &Path,
) -> Option<(&'a Extension, &'a str)> {
    matching_language_extension(extensions, settings, path, |_| true)
}

pub(crate) fn matching_language_extension<'a>(
    extensions: &'a [Extension],
    settings: &Settings,
    path: &Path,
    eligible: impl Fn(&Extension) -> bool,
) -> Option<(&'a Extension, &'a str)> {
    extensions
        .iter()
        .rev() // Keep discovery order for equally specific matches.
        .filter(|extension| settings.enabled(&extension.id) && eligible(extension))
        .filter_map(|extension| {
            let (score, language) = extension.language_match(path)?;
            // Incidental activation is useful alongside a language server, but
            // must never displace the bundled JS/TS implementation.
            if score < 2 && crate::typescript::language(path).is_some() {
                return None;
            }
            Some((score, extension, language))
        })
        .max_by_key(|(score, _, _)| *score)
        .map(|(_, extension, language)| (extension, language))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    name: String,
    publisher: String,
    display_name: Option<String>,
    version: String,
    main: Option<PathBuf>,
    l10n: Option<PathBuf>,
    #[serde(default)]
    activation_events: Vec<String>,
    #[serde(default)]
    contributes: Contributions,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Contributions {
    commands: Vec<ManifestCommand>,
    menus: ManifestMenus,
    #[serde(deserialize_with = "manifest_bindings")]
    keybindings: Vec<ManifestBinding>,
    languages: Vec<ManifestLanguage>,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct ManifestMenus {
    command_palette: Vec<PaletteItem>,
}

#[derive(Debug, Deserialize)]
struct PaletteItem {
    command: Option<String>,
    when: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ManifestBinding {
    command: String,
    key: Option<String>,
    mac: Option<String>,
    win: Option<String>,
    linux: Option<String>,
    when: Option<String>,
    args: Option<Value>,
}

fn manifest_bindings<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> Result<Vec<ManifestBinding>, D::Error> {
    let value = Value::deserialize(de)?;
    let items = match value {
        Value::Array(items) => items,
        other => vec![other],
    };
    Ok(items
        .into_iter()
        .filter_map(|v| serde_json::from_value(v).ok())
        .collect())
}

impl ManifestBinding {
    fn shortcut(&self, namespace: &str, order: usize) -> Option<Shortcut> {
        let platform = if cfg!(target_os = "macos") {
            &self.mac
        } else if cfg!(target_os = "windows") {
            &self.win
        } else {
            &self.linux
        };
        Some(Shortcut {
            key: binding_key(platform.as_ref().or(self.key.as_ref())?)?,
            marker: format!("VSKey{namespace}_{order}"),
            order,
            when: Rule::parse(self.when.as_deref()),
            args: self.args.clone(),
        })
    }
}

pub(crate) struct Shortcut {
    pub order: usize,
    pub key: String,
    pub marker: String,
    pub when: Rule,
    pub args: Option<Value>,
}

fn binding_key(value: &str) -> Option<String> {
    let strokes = value
        .split_whitespace()
        .map(|stroke| {
            let stroke = stroke.to_ascii_lowercase();
            let (modifiers, key) = stroke.rsplit_once('+').unwrap_or(("", &stroke));
            let mut parts = Vec::new();
            for modifier in modifiers.split('+').filter(|s| !s.is_empty()) {
                parts.push(match modifier {
                    "cmd" | "meta" | "win" => "cmd",
                    "ctrl" => "ctrl",
                    "alt" | "option" => "alt",
                    "shift" => "shift",
                    _ => return None,
                });
            }
            parts.push(match key {
                "" => return None,
                "esc" => "escape",
                "return" => "enter",
                k => k,
            });
            Some(parts.join("-"))
        })
        .collect::<Option<Vec<_>>>()?;
    (!strokes.is_empty()).then(|| strokes.join(" "))
}

#[derive(Debug, Deserialize)]
struct ManifestLanguage {
    id: String,
    #[serde(default)]
    extensions: Vec<String>,
    #[serde(default)]
    filenames: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct ManifestCommand {
    command: String,
    title: String,
    category: Option<String>,
    enablement: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum RestrictedSupport {
    Full,
    Limited,
    Disabled,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct TrustDeclaration {
    supported: Value,
    description: Option<String>,
    restricted_configurations: Vec<String>,
}

impl TrustDeclaration {
    fn from_manifest(manifest: &Value) -> Self {
        Self::deserialize(&manifest["capabilities"]["untrustedWorkspaces"]).unwrap_or_default()
    }

    fn support(&self) -> RestrictedSupport {
        match &self.supported {
            Value::Bool(true) => RestrictedSupport::Full,
            value if value.as_str() == Some("limited") => RestrictedSupport::Limited,
            _ => RestrictedSupport::Disabled,
        }
    }
}

pub(crate) struct Extension {
    pub custom_editors: Vec<Value>,
    trust: TrustDeclaration,
    blocked_dependency: Option<String>,
    pub id: String,
    pub title: String,
    pub version: String,
    pub commands: Vec<ExtensionCommand>,
    pub engine: Option<String>,
    pub dependencies: Vec<String>,
    pub ranges: Vec<String>,
    dependency_packages: Vec<(CommandPackage, bool)>,
    pub menus: crate::app::resource_menus::Menus,
    pub configuration_context_keys: std::collections::BTreeSet<String>,
    root: PathBuf,
    main: PathBuf,
    pub(crate) catalog: Arc<crate::configuration::Catalog>,
    pub markers: crate::activation::Markers,
    activation_events: Vec<String>,
    languages: Vec<ManifestLanguage>,
    localization: ExtensionLocalization,
}

pub(crate) struct ExtensionCommand {
    pub id: String,
    pub title: String,
    pub original_title: Option<String>,
    pub enabled: Rule,
    pub palette_rules: Vec<Rule>,
    pub shortcuts: Vec<Shortcut>,
    pub command: String,
}

impl ExtensionCommand {
    pub(crate) fn in_palette(&self, values: &Map<String, Value>) -> bool {
        self.enabled.test(values)
            && (self.palette_rules.is_empty() || self.palette_rules.iter().any(|r| r.test(values)))
    }
}

#[cfg(test)]
pub(crate) fn discover(directory: &Path, settings: &Settings) -> Vec<Extension> {
    discover_with_catalog(directory, settings).0
}

pub(crate) fn discover_with_catalog(
    directory: &Path,
    settings: &Settings,
) -> (Vec<Extension>, Arc<crate::configuration::Catalog>) {
    discover_candidate(directory, settings, None)
}
pub(crate) fn discover_candidate(
    directory: &Path,
    settings: &Settings,
    candidate: Option<(&str, &Path, Value)>,
) -> (Vec<Extension>, Arc<crate::configuration::Catalog>) {
    discover_permitted(directory, settings, candidate, &crate::policy::current())
}
type Packages = BTreeMap<String, ((Vec<u32>, bool), PathBuf, Value)>;

pub(crate) fn approved_packages(
    directory: &Path,
    candidate: Option<(&str, &Path, Value)>,
    policy: &crate::policy::Snapshot,
) -> (Packages, BTreeMap<String, String>) {
    let mut packages = BTreeMap::new();
    let mut denied = BTreeMap::new();
    for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
        if entry.file_name() == crate::native_package::LEGACY_BUILTIN {
            continue;
        }
        let dir = entry.path();
        if policy.requires_archive() && (dir.is_symlink() || dir.join("extension").is_symlink()) {
            continue;
        }
        let Some((root, manifest)) = [dir.join("extension"), dir].into_iter().find_map(|p| {
            let root = p.canonicalize().ok()?;
            let manifest: Value =
                serde_json::from_slice(&fs::read(root.join("package.json")).ok()?).ok()?;
            Some((root, manifest))
        }) else {
            continue;
        };
        let (Some(publisher), Some(name), Some(version)) = (
            manifest["publisher"].as_str(),
            manifest["name"].as_str(),
            manifest["version"].as_str(),
        ) else {
            continue;
        };
        let id = format!("{publisher}.{name}").to_lowercase();
        if !crate::open_vsx::allowed_manifest(policy, &root, &manifest) {
            denied.insert(id.clone(), format!("{id} is blocked by extension policy"));
            continue;
        }
        let version = version_key(version);
        if packages
            .get(&id)
            .is_none_or(|(v, p, _)| (&version, &root) > (v, p))
        {
            packages.insert(id, (version, root, manifest));
        }
    }
    if let Some((id, root, manifest)) = candidate
        && crate::open_vsx::allowed_manifest(policy, root, &manifest)
    {
        packages.insert(
            id.to_owned(),
            (
                version_key(manifest["version"].as_str().unwrap_or_default()),
                root.to_owned(),
                manifest,
            ),
        );
    }
    // A rejected newer version must not poison an approved installed version.
    denied.retain(|id, _| {
        !packages.contains_key(id) && !matches!(id.as_str(), "vscode.git" | "vscode.git-base")
    });
    let mut dependency_blocks = BTreeMap::new();
    // Required dependencies propagate denial. Extension pack members are optional
    // and are checked individually. Do not remove unrelated cycles or built-ins.
    loop {
        let before = packages.len();
        packages.retain(|id, (_, _, manifest)| {
            let reason = manifest["extensionDependencies"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .find_map(|dep| denied.get(&dep.to_ascii_lowercase()).cloned());
            if let Some(reason) = reason {
                let chain = format!("{id} requires {reason}");
                dependency_blocks.insert(id.clone(), chain.clone());
                denied.insert(id.clone(), chain);
                false
            } else {
                true
            }
        });
        if packages.len() == before {
            break;
        }
    }
    (packages, dependency_blocks)
}

// Interactive installation resolves required packages before publication.
// Discovery still checks availability, compatibility and enablement.
fn dependency_errors(
    directory: &Path,
    packages: &Packages,
    settings: &Settings,
) -> BTreeMap<String, String> {
    fn visit(
        id: &str,
        directory: &Path,
        packages: &Packages,
        settings: &Settings,
        stack: &mut Vec<String>,
        done: &mut std::collections::HashSet<String>,
    ) -> anyhow::Result<()> {
        if done.contains(id) {
            return Ok(());
        }
        anyhow::ensure!(stack.len() < 64, "Dependency chain too deep at {id}");
        anyhow::ensure!(
            !stack.iter().any(|s| s == id),
            "Circular dependency {} → {id}",
            stack.join(" → ")
        );
        let manifest = &packages[id].2;
        let Some(deps) = manifest.get("dotdirDependencies") else {
            return Ok(());
        };
        stack.push(id.to_owned());
        for (name, range) in deps
            .as_object()
            .ok_or_else(|| anyhow::anyhow!("Invalid dotdirDependencies in {id}"))?
        {
            let dep = name.to_ascii_lowercase();
            let range = range
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("Invalid version requirement for {name}"))?;
            let constraint = node_semver::Range::parse(range)?;
            let (_,_,m)=packages.get(&dep).ok_or_else(||anyhow::anyhow!("{id} requires {name} {range}. Install an approved copy from Extensions or VSIX."))?;
            let version = m["version"].as_str().unwrap_or_default();
            anyhow::ensure!(
                node_semver::Version::parse(version)?.satisfies(&constraint),
                "{id} requires {name} {range}. Installed version is {version}. Choose a compatible version in Extensions."
            );
            let enabled = if dep == crate::native_package::ID {
                !crate::native_package::disabled(directory)
            } else {
                (!m["main"].is_string()
                    && !m["contributes"]["dotdirVirtualDocuments"]
                        .as_array()
                        .is_some_and(|rules| {
                            rules
                                .iter()
                                .any(|r| r["script"].is_string() || r["native"] == true)
                        }))
                    || settings.enabled(&dep)
            };
            anyhow::ensure!(enabled, "Enable {name} in Extensions to use {id}.");
            visit(&dep, directory, packages, settings, stack, done)?;
        }
        stack.pop();
        done.insert(id.to_owned());
        Ok(())
    }
    let mut done = std::collections::HashSet::new();
    packages
        .keys()
        .filter_map(|id| {
            visit(id, directory, packages, settings, &mut vec![], &mut done)
                .err()
                .map(|e| (id.clone(), e.to_string()))
        })
        .collect()
}

pub(crate) fn validate_dependency_update(
    directory: &Path,
    id: &str,
    root: &Path,
    manifest: &Value,
    settings: &Settings,
) -> anyhow::Result<()> {
    let policy = crate::policy::current();
    let (before, _) = approved_packages(directory, None, &policy);
    let previous = dependency_errors(directory, &before, settings);
    let (after, _) = approved_packages(directory, Some((id, root, manifest.clone())), &policy);
    for (key, error) in dependency_errors(directory, &after, settings) {
        anyhow::ensure!(
            key != id && previous.contains_key(&key),
            "Update paused. {error}"
        );
    }
    Ok(())
}

#[test]
fn native_dependency_graph_checks_versions_cycles_and_disablement() -> anyhow::Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let mut packages = Packages::new();
    let settings = Settings::default();
    let provider = crate::native_package::ID;
    let package = |deps: Value| {
        (
            version_key("1.2.0"),
            dir.to_owned(),
            serde_json::json!({"version":"1.2.0","dotdirDependencies":deps}),
        )
    };
    packages.insert("a".into(), package(serde_json::json!({"b":"^1"})));
    packages.insert(
        "b".into(),
        package(serde_json::json!({(provider):">=1 <2"})),
    );
    let errors = || dependency_errors(dir, &packages, &settings);
    assert_eq!(errors().len(), 2);
    packages.insert(provider.into(), package(serde_json::json!({})));
    assert!(dependency_errors(dir, &packages, &settings).is_empty());
    crate::native_package::set_disabled(dir, true)?;
    assert_eq!(dependency_errors(dir, &packages, &settings).len(), 2);
    crate::native_package::set_disabled(dir, false)?;
    packages.insert(provider.into(), package(serde_json::json!({"a":"^1"})));
    assert!(dependency_errors(dir, &packages, &settings)["a"].contains("Circular"));
    packages.insert(provider.into(), package(serde_json::json!({"a":"^2"})));
    assert!(dependency_errors(dir, &packages, &settings)["a"].contains("compatible"));
    Ok(())
}

fn discover_permitted(
    directory: &Path,
    settings: &Settings,
    candidate: Option<(&str, &Path, Value)>,
    policy: &crate::policy::Snapshot,
) -> (Vec<Extension>, Arc<crate::configuration::Catalog>) {
    let locale = Locale::detect(settings.locale.as_deref());
    let (mut packages, denied) = approved_packages(directory, candidate, policy);
    let mut catalog = crate::configuration::Catalog::builtin();
    catalog.policy_blocks = denied;
    for (id, (_, _, manifest)) in &packages {
        if let Some(deps) = manifest["dotdirDependencies"].as_object() {
            catalog.native_requirements.insert(
                id.clone(),
                deps.iter()
                    .map(|(name, range)| {
                        (
                            name.to_ascii_lowercase(),
                            range.as_str().unwrap_or_default().to_owned(),
                        )
                    })
                    .collect(),
            );
        }
    }
    for (id, error) in dependency_errors(directory, &packages, settings) {
        packages.remove(&id);
        catalog.policy_blocks.insert(id, error);
    }
    let mut overrides = Vec::new();
    for (id, (_, root, manifest)) in &packages {
        let contributions = &manifest["contributes"];
        catalog.associations.register(id, root, contributions);
        if let Some(v) = contributions.get("dotdirViewer")
            && let (Some(label), Some(exts)) = (v["label"].as_str(), v["extensions"].as_array())
        {
            for ext in exts.iter().filter_map(|x| x.as_str()) {
                catalog.viewers.insert(
                    ext.trim_start_matches('.').to_ascii_lowercase(),
                    (id.clone(), root.clone(), label.into()),
                );
            }
        }
        if let Some(rules) = contributions.get("dotdirVirtualDocuments") {
            catalog
                .projections
                .insert(id.clone(), (root.clone(), rules.clone()));
        }
        let messages = locale.manifest(root);
        if let Some(entries) = contributions.get("dotdirShellPrompts")
            && !crate::native_package::disabled(root)
            && (!manifest["main"].is_string() || settings.enabled(id))
        {
            let mut entries = entries.clone();
            messages.localize(&mut entries);
            catalog.prompts.register(id, &entries);
        }
        let title = messages.translate(manifest["displayName"].as_str().unwrap_or(id));
        catalog
            .languages
            .register(root, &manifest["contributes"]["languages"]);
        catalog.json.register(root, &manifest["contributes"]);
        let mut schema = manifest["contributes"]["configuration"].clone();
        messages.localize(&mut schema);
        catalog
            .restricted
            .extend(TrustDeclaration::from_manifest(manifest).restricted_configurations);
        catalog.declare(manifest["name"].as_str().unwrap_or(id), title, &schema);
        overrides.push((
            title.to_string(),
            &manifest["contributes"]["configurationDefaults"],
        ));
    }
    for (title, values) in overrides {
        catalog.contribute(&title, values);
    }
    // A package cannot offer Restricted Mode if a required executable dependency cannot activate.
    let mut blocked: BTreeMap<_, _> = packages
        .iter()
        .filter(|(_, (_, _, manifest))| {
            manifest["main"].is_string()
                && TrustDeclaration::from_manifest(manifest).support()
                    == RestrictedSupport::Disabled
        })
        .map(|(id, _)| (id.clone(), None))
        .collect();
    loop {
        let before = blocked.len();
        for (id, (_, _, manifest)) in &packages {
            if !blocked.contains_key(id)
                && let Some(dep) = manifest["extensionDependencies"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_ascii_lowercase)
                    .find(|dep| blocked.contains_key(dep))
            {
                blocked.insert(id.clone(), Some(dep));
            }
        }
        if before == blocked.len() {
            break;
        }
    }
    for (id, (_, root, manifest)) in &packages {
        if manifest["main"].is_string() && !settings.enabled(id) {
            continue;
        }
        let mut package = manifest.clone();
        locale.manifest(root).localize(&mut package);
        catalog.registry.push((
            blocked.contains_key(id),
            serde_json::json!({"id":id,"root":root,"packageJSON":package}),
        ));
    }
    if !policy.restricts_packages() {
        let mut paths = fs::read_dir(directory)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path().join("extension.json"))
            .collect::<Vec<_>>();
        paths.sort();
        for path in paths {
            let Some(m) = fs::read(path)
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            else {
                continue;
            };
            if m["runtime"] == "declarative"
                && m["api_version"] == 1
                && let Some(id) = m["id"].as_str()
            {
                catalog.prompts.register(id, &m["shellPrompts"]);
            }
        }
    }
    catalog.refresh_prompt_choices();
    let catalog = Arc::new(catalog);
    let mut extensions: Vec<_> = packages
        .into_iter()
        .filter_map(|(id, (_, root, manifest))| {
            read_extension(
                root,
                manifest,
                &locale,
                catalog.clone(),
                blocked.remove(&id).flatten(),
            )
        })
        .collect();
    for i in 0..extensions.len() {
        extensions[i].ranges =
            crate::node_runtime::requirements(&extensions, &extensions[i].id, settings);
        if !extensions[i].provides_language() {
            continue;
        }
        let mut todo = extensions[i].dependencies.clone();
        let mut seen = std::collections::BTreeSet::from([extensions[i].id.clone()]);
        while let Some(id) = todo.pop() {
            if !seen.insert(id.clone()) || !settings.enabled(&id) {
                continue;
            }
            if let Some(dep) = extensions.iter().find(|e| e.id == id) {
                todo.extend(dep.dependencies.clone());
                let pair = (dep.package(), dep.available(false));
                extensions[i].dependency_packages.push(pair);
            }
        }
    }
    (extensions, catalog)
}

fn read_extension(
    root: PathBuf,
    mut package_json: Value,
    locale: &Locale,
    catalog: Arc<crate::configuration::Catalog>,
    blocked_dependency: Option<String>,
) -> Option<Extension> {
    let mut manifest = Manifest::deserialize(&package_json).ok()?;
    for view in package_json["contributes"]["views"]
        .as_object()
        .into_iter()
        .flat_map(|groups| groups.values())
        .filter_map(Value::as_array)
        .flatten()
    {
        if let (Some(id), Some(name)) = (view["id"].as_str(), view["name"].as_str()) {
            manifest.contributes.commands.push(ManifestCommand {
                command: format!("dotdir.view.{id}"),
                title: name.into(),
                category: Some("View".into()),
                enablement: None,
            });
        }
    }
    for participant in package_json["contributes"]["chatParticipants"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if let Some(id) = participant["id"].as_str() {
            let label = participant["fullName"]
                .as_str()
                .or_else(|| participant["name"].as_str())
                .unwrap_or(id);
            manifest.contributes.commands.push(ManifestCommand {
                command: format!("dotdir.chat.{id}"),
                title: format!("Chat with {label}…"),
                category: Some("Chat".into()),
                enablement: None,
            });
        }
    }
    for provider in package_json["contributes"]["mcpServerDefinitionProviders"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if let Some(id) = provider["id"].as_str() {
            let label = provider["label"].as_str().unwrap_or(id);
            manifest.contributes.commands.push(ManifestCommand {
                command: format!("dotdir.mcp.{id}"),
                title: format!("Inspect {label} Definitions…"),
                category: Some("MCP".into()),
                enablement: None,
            });
        }
    }
    for definition in package_json["contributes"]["taskDefinitions"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if let Some(kind) = definition["type"].as_str() {
            manifest.contributes.commands.push(ManifestCommand {
                command: format!("dotdir.task.{kind}"),
                title: format!("Run {kind} Task…"),
                category: Some("Tasks".into()),
                enablement: None,
            });
        }
    }
    let custom_editors = package_json["contributes"]["customEditors"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    for editor in &custom_editors {
        if let (Some(kind), Some(name)) =
            (editor["viewType"].as_str(), editor["displayName"].as_str())
        {
            manifest.contributes.commands.push(ManifestCommand {
                command: format!("dotdir.custom.{kind}"),
                title: name.into(),
                category: Some("Open With".into()),
                enablement: None,
            });
        }
    }
    let main = manifest.main?;
    if main.as_os_str().is_empty()
        || main
            .components()
            .any(|part| !matches!(part, Component::CurDir | Component::Normal(_)))
    {
        return None;
    }
    let messages = locale.manifest(&root);
    let id = format!("{}.{}", manifest.publisher, manifest.name).to_ascii_lowercase();
    let namespace = id.bytes().map(|b| format!("{b:02x}")).collect::<String>();
    let mut shortcuts: BTreeMap<String, Vec<Shortcut>> = BTreeMap::new();
    for (index, binding) in manifest.contributes.keybindings.iter().enumerate() {
        if let Some(shortcut) = binding.shortcut(&namespace, index) {
            shortcuts
                .entry(binding.command.clone())
                .or_default()
                .push(shortcut);
        }
    }
    let mut commands: Vec<_> = manifest
        .contributes
        .commands
        .into_iter()
        .filter(|command| !command.command.is_empty() && !command.title.is_empty())
        .map(|command| {
            let title = command_title(
                command.category.as_deref().map(|s| messages.translate(s)),
                messages.translate(&command.title),
            );
            let original = command_title(
                command.category.as_deref().map(|s| messages.original(s)),
                messages.original(&command.title),
            );
            ExtensionCommand {
                id: format!("vscode:{id}:{}", command.command),
                enabled: Rule::parse(command.enablement.as_deref()),
                palette_rules: manifest
                    .contributes
                    .menus
                    .command_palette
                    .iter()
                    .filter(|item| item.command.as_ref() == Some(&command.command))
                    .map(|item| Rule::parse(item.when.as_deref()))
                    .collect(),
                shortcuts: shortcuts.remove(&command.command).unwrap_or_default(),
                original_title: (original != title).then_some(original),
                title,
                command: command.command,
            }
        })
        .collect();
    // A private registered command can have a shortcut without an F1 contribution.
    commands.extend(
        shortcuts
            .into_iter()
            .map(|(command, shortcuts)| ExtensionCommand {
                id: format!("vscode:{id}:{command}"),
                title: command.clone(),
                original_title: None,
                command,
                enabled: Rule::Always,
                palette_rules: vec![Rule::Never],
                shortcuts,
            }),
    );
    let mut configuration_context_keys = std::collections::BTreeSet::new();
    for command in &commands {
        command
            .enabled
            .configuration_keys(&mut configuration_context_keys);
        for rule in command
            .palette_rules
            .iter()
            .chain(command.shortcuts.iter().map(|s| &s.when))
        {
            rule.configuration_keys(&mut configuration_context_keys);
        }
    }
    messages.localize(&mut package_json);
    let extension = Extension {
        custom_editors,
        ranges: vec![],
        dependency_packages: vec![],
        engine: package_json["engines"]["node"].as_str().map(String::from),
        dependencies: package_json["extensionDependencies"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_lowercase))
            .collect(),
        menus: crate::app::resource_menus::Menus::read(
            &package_json,
            &mut configuration_context_keys,
        ),
        trust: TrustDeclaration::from_manifest(&package_json),
        blocked_dependency,
        id,
        title: messages
            .translate(manifest.display_name.as_deref().unwrap_or(&manifest.name))
            .into(),
        version: manifest.version,
        commands,
        configuration_context_keys,
        localization: locale.extension(&root, manifest.l10n.as_deref(), package_json),
        root,
        main,
        catalog,
        markers: crate::activation::Markers::new(
            manifest
                .activation_events
                .iter()
                .filter_map(|e| e.strip_prefix("workspaceContains:")),
        ),
        activation_events: manifest.activation_events,
        languages: manifest.contributes.languages,
    };
    Some(extension)
}

fn command_title(category: Option<&str>, title: &str) -> String {
    match category {
        Some(category) => format!("{category}: {title}"),
        None => title.into(),
    }
}

pub(crate) fn version_key(version: &str) -> (Vec<u32>, bool) {
    let (stable, prerelease) = version.split_once('-').unwrap_or((version, ""));
    (
        stable
            .split('.')
            .map(|part| part.parse().unwrap_or(0))
            .collect(),
        prerelease.is_empty(),
    )
}

impl Extension {
    pub fn directory(&self) -> &Path {
        &self.root
    }

    pub fn filesystem_schemes(&self) -> impl Iterator<Item = &str> {
        self.activation_events
            .iter()
            .filter_map(|event| event.strip_prefix("onFileSystem:"))
    }

    pub fn on_startup(&self) -> bool {
        self.activation_events
            .iter()
            .any(|e| e == "*" || e == "onStartupFinished")
    }

    pub fn provides_language(&self) -> bool {
        !self.languages.is_empty()
            || self
                .activation_events
                .iter()
                .any(|event| event == "onLanguage" || event.starts_with("onLanguage:"))
    }

    pub fn language_for<'a>(&'a self, path: &Path) -> Option<&'a str> {
        self.language_match(path).map(|(_, language)| language)
    }

    pub(crate) fn companion_language(&self, path: &Path) -> Option<&str> {
        let (score, language) = self.language_match(path)?;
        // A dedicated JS/TS implementation is selected by the provider setting.
        (score < 2 || crate::typescript::language(path).is_none()).then_some(language)
    }

    pub(crate) fn language_match(&self, path: &Path) -> Option<(u8, &str)> {
        let name = path.file_name()?.to_str()?;
        let lower = name.to_ascii_lowercase();
        if let Some(language) = self.languages.iter().find(|language| {
            language.filenames.iter().any(|file| file == name)
                || language
                    .extensions
                    .iter()
                    .any(|suffix| lower.ends_with(&suffix.to_ascii_lowercase()))
        }) {
            return Some((3, &language.id));
        }
        self.match_id(language_id(path))
    }
    pub(crate) fn match_id<'a>(&self, language: &'a str) -> Option<(u8, &'a str)> {
        if self.languages.iter().any(|l| l.id == language) {
            return Some((3, language));
        }
        if self
            .activation_events
            .iter()
            .any(|e| e.strip_prefix("onLanguage:") == Some(language))
        {
            // Some clients also activate on their host language to install plugins.
            // Prefer a dedicated client over one contributing other file types.
            let broad_activation = crate::typescript::by_id(language).is_some()
                && self.activation_events.iter().any(|event| {
                    event == "onLanguage"
                        || event.strip_prefix("onLanguage:").is_some_and(|id| {
                            !matches!(
                                id,
                                "typescript" | "typescriptreact" | "javascript" | "javascriptreact"
                            )
                        })
                });
            let dedicated = (self.languages.is_empty() && !broad_activation)
                || self.languages.iter().any(|l| l.id == language);
            return Some((if dedicated { 2 } else { 1 }, language));
        }
        self.activation_events
            .iter()
            .any(|e| e == "onLanguage")
            .then_some((0, language))
    }

    pub fn restricted_support(&self) -> RestrictedSupport {
        if self.blocked_dependency.is_some() {
            RestrictedSupport::Disabled
        } else {
            self.trust.support()
        }
    }

    pub fn available(&self, trusted: bool) -> bool {
        trusted || self.restricted_support() != RestrictedSupport::Disabled
    }

    pub fn restricted_description(&self) -> Option<String> {
        self.blocked_dependency
            .as_ref()
            .map(|id| format!("Requires {id}, which is disabled in Restricted Mode."))
            .or_else(|| self.trust.description.clone())
    }

    pub fn restricted_settings(&self) -> &[String] {
        &self.trust.restricted_configurations
    }

    fn package(&self) -> CommandPackage {
        CommandPackage {
            extension: self.id.clone(),
            root: self.root.clone(),
            main: self.main.clone(),
            localization: self.localization.clone(),
        }
    }
    pub fn language_launch(
        &self,
        settings: &Settings,
        config: &Path,
        trusted: bool,
    ) -> crate::lsp::Launch {
        let cache = crate::profile::cache().join("node");
        let roots = std::iter::once(self.root.clone())
            .chain(
                self.dependency_packages
                    .iter()
                    .filter(|(_, allowed)| trusted || *allowed)
                    .map(|(p, _)| p.root.clone()),
            )
            .collect::<Vec<_>>();
        let configured_node = settings.node.clone();
        let ranges = self.ranges.clone();
        crate::lsp::Launch {
            protocol: crate::lsp::Protocol::ExtensionHost,
            name: self.title.clone(),
            script: Some(LANGUAGE_HOST),
            command: Box::new(move || {
                for root in &roots {
                    crate::open_vsx::check_host_package(root)?;
                }
                let node = crate::node_runtime::resolve(configured_node.as_deref(), &ranges)?;
                let mut command = extension_node(&node);
                command
                    .env("DOTDIR_VSCODE_LANGUAGE", "1")
                    .env("NODE_COMPILE_CACHE", &cache);
                Ok(command)
            }),
            options: json!({
                "extension": self.id,
                "dependencies":self.dependency_packages.iter().filter(|(_,allowed)|trusted||*allowed).map(|(p,_)|p).collect::<Vec<_>>(),
                "root": self.root,
                "main": self.main,
                "localization": self.localization,
                "configuration": self.catalog.defaults,
                "configurationOverrides": settings.configuration,
                "restrictedConfigurations": self.catalog.restricted,
                "stateDatabase": config.join(crate::state_db::FILENAME),
                "storage": config.join("vscode-storage"),
            }),
        }
    }

    pub fn invocation(
        &self,
        command: &ExtensionCommand,
        id: u64,
        editor: impl Into<Option<Snapshot>>,
    ) -> Invocation {
        Invocation {
            args: None,
            id,
            extension: self.id.clone(),
            command: command.command.clone(),
            editor: editor.into(),
        }
    }
}

pub(crate) fn language_id(path: &Path) -> &'static str {
    let language = crate::syntax::language_for(path);
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("astro") => "astro",
        Some("jsx") => "javascriptreact",
        Some("tsx") => "typescriptreact",
        _ if language == "text" => {
            crate::syntax::bundled_textmate(path).map_or("plaintext", |(id, _)| id)
        }
        _ => language,
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Snapshot {
    file_name: PathBuf,
    language_id: &'static str,
    version: u64,
    text: String,
    anchor: Position,
    active: Position,
}

impl Snapshot {
    pub fn new(
        path: &Path,
        version: u64,
        text: &Rope,
        selection: Range<usize>,
        reversed: bool,
    ) -> Self {
        let (anchor, active) = if reversed {
            (selection.end, selection.start)
        } else {
            (selection.start, selection.end)
        };
        Self {
            file_name: path.into(),
            language_id: language_id(path),
            version,
            text: text.to_string(),
            anchor: position_at(text, anchor),
            active: position_at(text, active),
        }
    }
}

fn line_content(text: &Rope, row: usize) -> Range<usize> {
    let start = text.line_start_offset(row);
    let mut end = text.line_end_offset(row);
    if start < end && row + 1 < text.lines_len() && text.char_at(end - 1) == Some('\r') {
        end -= 1;
    }
    start..end
}

fn position_at(text: &Rope, offset: usize) -> Position {
    let point = text.offset_to_point(offset);
    let line = text.slice(line_content(text, point.row));
    let column = line.byte_to_utf16_idx(point.column.min(line.len()));
    Position::new(point.row as u32, column as u32)
}

pub(crate) fn offset_at(text: &Rope, position: Position) -> Option<usize> {
    let row = position.line as usize;
    if row >= text.lines_len() {
        return None;
    }
    let range = line_content(text, row);
    let line = text.slice(range.clone());
    let column = position.character as usize;
    if column > line.len_utf16() {
        return None;
    }
    let byte = line.utf16_to_byte_idx(column);
    (line.byte_to_utf16_idx(byte) == column).then_some(range.start + byte)
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum WorkspaceChange {
    Resource(ResourceEdit),
    Text(WorkspaceTextEdit),
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(crate) enum ResourceEdit {
    Create {
        uri: lsp_types::Uri,
        options: ResourceOptions,
        contents: Option<String>,
    },
    Rename {
        uri: lsp_types::Uri,
        #[serde(rename = "newUri")]
        new_uri: lsp_types::Uri,
        options: ResourceOptions,
    },
    Delete {
        uri: lsp_types::Uri,
        options: ResourceOptions,
    },
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct ResourceOptions {
    pub overwrite: bool,
    pub ignore_if_exists: bool,
    pub ignore_if_not_exists: bool,
    pub recursive: bool,
}

#[derive(Deserialize)]
pub(crate) struct WorkspaceTextEdit {
    pub uri: lsp_types::Uri,
    pub digest: [u8; 32],
    pub edits: Vec<lsp_types::TextEdit>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct Edit {
    start: Position,
    end: Position,
    text: String,
}

impl From<lsp_types::TextEdit> for Edit {
    fn from(edit: lsp_types::TextEdit) -> Self {
        Self {
            start: edit.range.start,
            end: edit.range.end,
            text: edit.new_text,
        }
    }
}

pub(crate) struct EditBatch {
    edits: Vec<(Range<usize>, String)>,
    pub range: Range<usize>,
    pub text: String,
}

impl EditBatch {
    pub fn prepare(source: &Rope, edits: Vec<Edit>) -> Option<Self> {
        let mut edits = edits
            .into_iter()
            .map(|edit| {
                let start = offset_at(source, edit.start)?;
                let end = offset_at(source, edit.end)?;
                (start <= end).then_some((start..end, edit.text))
            })
            .collect::<Option<Vec<_>>>()?;
        edits.sort_by_key(|(range, _)| (range.start, range.end));
        let start = edits.first()?.0.start;
        let mut end = start;
        let mut text = String::new();
        for (range, replacement) in &edits {
            if range.start < end {
                return None;
            }
            text.extend(source.slice(end..range.start).chunks());
            text.push_str(replacement);
            end = range.end;
        }
        Some(Self {
            edits,
            range: start..end,
            text,
        })
    }

    pub fn translate(&self, offset: usize) -> usize {
        let mut delta = 0isize;
        for (range, text) in &self.edits {
            if offset < range.start {
                break;
            }
            if offset < range.end {
                return range.start.saturating_add_signed(delta)
                    + (offset - range.start).min(text.len());
            }
            delta += text.len() as isize - range.len() as isize;
        }
        offset.saturating_add_signed(delta)
    }

    pub(crate) fn apply(
        self,
        editor: &mut EditorState,
        window: &mut Window,
        cx: &mut Context<EditorState>,
    ) -> bool {
        if editor
            .text()
            .slice(self.range.clone())
            .bytes()
            .eq(self.text.bytes())
        {
            return false;
        }
        let selection = editor.selected_range();
        let reversed = editor.is_selection_reversed();
        let translated = self.translate(selection.start)..self.translate(selection.end);
        editor.unmark_text(window, cx);
        editor.set_selected_range(self.range, cx);
        editor.replace(self.text, window, cx);
        editor.set_selected_range_with_direction(translated, reversed, cx);
        true
    }
}

// Optional API consumers need live JavaScript objects, including callbacks and
// synchronous methods. Load the provider like a declared dependency, only on demand.
pub(crate) fn optional_packages(
    extensions: &[Extension],
    settings: &Settings,
    id: &str,
    trusted: bool,
    node: &str,
) -> Result<Value> {
    let version = node_semver::Version::parse(node)?;
    let mut pending = vec![id];
    let mut seen = std::collections::HashSet::new();
    let mut packages = Vec::new();
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let ext = extensions
            .iter()
            .find(|e| e.id == id && settings.enabled(id) && e.available(trusted))
            .with_context(|| format!("{id} is unavailable in this workspace"))?;
        ensure!(
            crate::node_runtime::matches(&version, &ext.ranges)?,
            "{id} is incompatible with Node {node}"
        );
        crate::open_vsx::check_host_package(&ext.root)?;
        pending.extend(
            ext.dependencies
                .iter()
                .filter(|dep| {
                    !matches!(dep.as_str(), "vscode.git" | "vscode.git-base")
                        || settings.enabled(dep)
                })
                .map(String::as_str),
        );
        packages.push(ext.package());
    }
    Ok(serde_json::to_value(packages)?)
}

#[derive(Serialize)]
struct CommandPackage {
    extension: String,
    root: PathBuf,
    main: PathBuf,
    localization: ExtensionLocalization,
}

#[derive(Serialize)]
pub(crate) struct Invocation {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub args: Option<Value>,
    id: u64,
    extension: String,
    command: String,
    editor: Option<Snapshot>,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Request {
    Window {
        event: Value,
    },
    WillSave {
        id: u64,
        editor: Snapshot,
        dirty: bool,
    },
    PromptEvent {
        event: Value,
    },
    CancelProgress {
        id: u64,
    },
    MessageChoice {
        id: u64,
        choice: Option<usize>,
    },
    Filesystem {
        message: Value,
    },
    Initialize {
        #[serde(rename = "stateDatabase")]
        state_database: PathBuf,
        packages: Vec<CommandPackage>,
        #[serde(rename = "isTrusted")]
        trusted: bool,
        #[serde(rename = "restrictedConfigurations")]
        restricted: Vec<String>,
        configuration: Map<String, Value>,
        overrides: Map<String, Value>,
    },
    UserConfiguration {
        overrides: Map<String, Value>,
    },
    ConfigurationResult {
        id: u64,
        result: Value,
    },
    Workspace {
        directory: Option<PathBuf>,
        values: Map<String, Value>,
    },
    RestorePanel(Value),
    UriCallback {
        extension: String,
        uri: String,
    },
    Activate {
        extension: String,
    },
    Run(Invocation),
    Ack {
        id: u64,
        serial: u64,
        editor: Option<Snapshot>,
    },
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub(crate) enum Reply {
    Window {
        event: crate::extension_window::Event,
    },
    UpdateUserConfiguration {
        id: u64,
        update: crate::project_settings::Update,
    },
    SaveListeners {
        active: bool,
    },
    SaveEdits {
        id: u64,
        batches: SaveEdits,
    },
    UpdateConfiguration {
        id: u64,
        directory: PathBuf,
        update: crate::project_settings::Update,
    },
    Prompt {
        request: crate::prompts::Request,
    },
    Progress {
        request: crate::extension_progress::Request,
    },
    ShowMessage {
        request: MessageRequest,
    },
    Filesystem {
        message: Value,
    },
    Context {
        key: String,
        value: Option<Value>,
    },
    Log {
        extension: String,
        message: String,
    },
    Edit {
        id: u64,
        serial: u64,
        version: u64,
        edits: Vec<Edit>,
    },
    WorkspaceEdit {
        id: u64,
        serial: u64,
        version: u64,
        files: Vec<WorkspaceChange>,
    },
    Done {
        id: u64,
        error: Option<CommandError>,
    },
}

#[derive(Deserialize)]
pub(crate) struct CommandError {
    message: String,
    stack: Option<String>,
}

impl From<CommandError> for anyhow::Error {
    fn from(error: CommandError) -> Self {
        host_error(&error.message, error.stack.as_deref())
    }
}

pub(crate) fn host_error(message: &str, stack: Option<&str>) -> anyhow::Error {
    match stack.filter(|stack| !stack.is_empty()) {
        Some(stack) => anyhow::anyhow!("{stack}").context(message.to_owned()),
        None => anyhow::anyhow!("{message}"),
    }
}

pub(crate) struct Event {
    pub process: u64,
    pub reply: Result<Reply>,
}

pub(crate) struct Pending {
    pub id: u64,
    pub document: Option<u64>,
    pub version: u64,
    pub text: Rope,
    pub extension: String,
    pub command: String,
    deadline: Instant,
}

pub(crate) type SaveEdits = Vec<Vec<lsp_types::TextEdit>>;

pub(crate) struct Host {
    listeners: std::collections::BTreeSet<u64>,
    save_id: u64,
    save_reply: Option<async_channel::Sender<SaveEdits>>,
    pub trusted: bool,
    excluded: Vec<String>,
    directory: Option<PathBuf>,
    initialized: bool,
    saving_process: u64,
    next_process: u64,
    processes: BTreeMap<u64, Process>,
    routes: BTreeMap<String, u64>,
    unavailable: BTreeMap<String, String>,
    current: u64,
    pub pending: Option<Pending>,
    notify: Arc<dyn Fn(Event) + Send + Sync>,
    cache: PathBuf,
    state_database: PathBuf,
    logs: ExtensionLogs,
}

impl Host {
    pub fn new(
        cache: PathBuf,
        state_database: PathBuf,
        logs: ExtensionLogs,
        notify: impl Fn(Event) + Send + Sync + 'static,
    ) -> Self {
        Self {
            initialized: false,
            saving_process: 0,
            directory: None,
            trusted: false,
            excluded: Vec::new(),
            next_process: 0,
            listeners: Default::default(),
            save_id: 0,
            save_reply: None,
            processes: Default::default(),
            routes: Default::default(),
            unavailable: Default::default(),
            current: 0,
            pending: None,
            notify: Arc::new(notify),
            cache,
            state_database,
            logs,
        }
    }

    pub fn start(&mut self, settings: &Settings, extensions: &[Extension]) -> Result<()> {
        if self.initialized {
            return Ok(());
        }
        let preferred = settings.node.as_deref();
        let all = crate::node_runtime::inventory(preferred);
        let mut groups: BTreeMap<PathBuf, Vec<CommandPackage>> = BTreeMap::new();
        self.unavailable.clear();
        // A dependency may contribute languages and still export an API needed
        // by a command extension. Those JS objects must live in the same host.
        let eligible: BTreeMap<_, _> = extensions
            .iter()
            .filter(|e| settings.enabled(&e.id) && e.available(self.trusted))
            .map(|e| (e.id.as_str(), e))
            .collect();
        let mut pending: Vec<_> = eligible
            .values()
            .copied()
            .filter(|e| !e.provides_language())
            .collect();
        let mut included = std::collections::BTreeSet::new();
        while let Some(ext) = pending.pop() {
            if included.insert(ext.id.as_str()) {
                pending.extend(
                    ext.dependencies
                        .iter()
                        .filter_map(|id| eligible.get(id.as_str()).copied()),
                );
            }
        }
        for ext in extensions
            .iter()
            .filter(|e| included.contains(e.id.as_str()))
        {
            crate::open_vsx::check_host_package(&ext.root)?;
            if self.routes.contains_key(&ext.id) {
                continue;
            }
            match crate::node_runtime::choose(&all, preferred, &ext.ranges) {
                Ok(Some(r)) => groups
                    .entry(r.path.clone())
                    .or_default()
                    .push(ext.package()),
                result => {
                    let reason=result.err().map(|e|format!("{e:#}")).unwrap_or_else(||format!("No installed Node.js matches >=22.15 and {:?}. Open Manage Node.js Runtimes.",ext.ranges));
                    self.unavailable.insert(ext.id.clone(), reason);
                }
            }
        }
        self.excluded = extensions
            .first()
            .map(|e| e.catalog.excluded_workspace_keys(self.trusted))
            .unwrap_or_default();
        for (node, packages) in groups {
            self.next_process += 1;
            let id = self.next_process;
            let process = match crate::node_runtime::retain(&node)
                .and_then(|_| Process::start(id, &node, &self.cache, &self.logs, &self.notify))
            {
                Ok(p) => p,
                Err(e) => {
                    for p in packages {
                        self.unavailable.insert(p.extension, format!("{e:#}"));
                    }
                    continue;
                }
            };
            for p in &packages {
                self.routes.insert(p.extension.clone(), id);
            }
            self.processes.insert(id, process);
            self.current = id;
            self.send(Request::Initialize {
                state_database: self.state_database.clone(),
                packages,
                trusted: self.trusted,
                restricted: self.excluded.clone(),
                configuration: extensions
                    .first()
                    .map(|e| e.catalog.defaults.clone())
                    .unwrap_or_default(),
                overrides: settings.configuration.clone(),
            })?;
        }
        self.initialized = true;
        self.refresh_configuration(
            self.directory
                .as_deref()
                .map(|p| settings.initial_layer(p))
                .unwrap_or_default(),
        )
    }
    pub fn select_extension(&mut self, id: &str) -> Result<()> {
        if let Some(error) = self.unavailable.get(id) {
            bail!("{id}: {error}")
        }
        self.current = *self
            .routes
            .get(id)
            .with_context(|| format!("Extension {id} is unavailable in this workspace"))?;
        Ok(())
    }
    pub fn select_process(&mut self, id: u64) -> bool {
        if !self.is_current(id) {
            return false;
        }
        self.current = id;
        true
    }
    fn broadcast(&self, request: impl Fn() -> Request) -> Result<()> {
        for p in self.processes.values() {
            p.input
                .send(request())
                .map_err(|_| anyhow::anyhow!("VS Code extension host disconnected"))?;
        }
        Ok(())
    }
    pub fn refresh_configuration(&mut self, values: Map<String, Value>) -> Result<()> {
        self.broadcast(|| Request::Workspace {
            directory: self.directory.clone(),
            values: values.clone(),
        })
    }
    pub fn refresh_user_configuration(&mut self, settings: &Settings) -> Result<()> {
        self.broadcast(|| Request::UserConfiguration {
            overrides: settings.configuration.clone(),
        })
    }
    pub fn configuration_result(&mut self, id: u64, result: Value) -> Result<()> {
        self.send(Request::ConfigurationResult { id, result })
    }

    pub fn update_configuration(
        &mut self,
        id: u64,
        root: &Path,
        update: crate::project_settings::Update,
        settings: &Settings,
    ) -> Result<()> {
        let result = if self.workspace() == Some(root) {
            update.reply(Some(root), settings.workspaces.get(root), &self.excluded)
        } else {
            serde_json::json!({"error":"Workspace changed"})
        };
        self.send(Request::ConfigurationResult { id, result })
    }

    pub fn workspace(&self) -> Option<&Path> {
        self.directory.as_deref()
    }

    pub fn set_workspace(
        &mut self,
        directory: Option<PathBuf>,
        trusted: bool,
        settings: &Settings,
    ) -> Result<()> {
        if self.trusted != trusted {
            self.reset();
            self.trusted = trusted;
        }
        if self.directory == directory {
            return Ok(());
        }
        self.save_reply = None;
        self.directory = directory.clone();
        if !self.processes.is_empty() {
            let values = directory
                .as_ref()
                .map(|p| settings.initial_layer(p))
                .unwrap_or_default();
            self.refresh_configuration(values)?;
        }
        Ok(())
    }

    pub fn restore_panel(
        &mut self,
        settings: &Settings,
        extensions: &[Extension],
        id: &str,
        data: Value,
    ) -> Result<()> {
        self.start(settings, extensions)?;
        self.select_extension(id)?;
        self.send(Request::RestorePanel(data))
    }
    pub fn callback_root(&self) -> Option<PathBuf> {
        self.directory.clone()
    }
    pub fn callback(
        &mut self,
        settings: &Settings,
        extensions: &[Extension],
        extension: String,
        uri: String,
    ) -> Result<()> {
        self.start(settings, extensions)?;
        self.select_extension(&extension)?;
        self.send(Request::UriCallback { extension, uri })
    }
    pub fn activate(
        &mut self,
        settings: &Settings,
        extensions: &[Extension],
        id: &str,
    ) -> Result<()> {
        self.start(settings, extensions)?;
        self.select_extension(id)?;
        self.send(Request::Activate {
            extension: id.into(),
        })
    }

    pub fn filesystem(&self) -> Option<Arc<Endpoint>> {
        Some(self.processes.get(&self.current)?.filesystem.clone())
    }

    pub fn run(
        &mut self,
        settings: &Settings,
        extensions: &[Extension],
        invocation: Invocation,
        document: impl Into<Option<u64>>,
        text: Rope,
    ) -> Result<()> {
        ensure!(
            self.pending.is_none(),
            "A VS Code extension command is already running"
        );
        self.start(settings, extensions)?;
        self.select_extension(&invocation.extension)?;
        let id = invocation.id;
        let version = invocation
            .editor
            .as_ref()
            .map_or(0, |editor| editor.version);
        self.logs
            .source(&invocation.extension, "VS Code commands")
            .append(&format!("Running {}", invocation.command));
        let extension = invocation.extension.clone();
        let command = invocation.command.clone();
        self.send(Request::Run(invocation))?;
        self.pending = Some(Pending {
            id,
            document: document.into(),
            version,
            text,
            extension,
            command,
            deadline: Instant::now() + TIMEOUT,
        });
        Ok(())
    }

    pub fn window_peer(&self) -> Option<crate::extension_window::Peer> {
        self.processes
            .get(&self.current)
            .map(|p| Arc::downgrade(&p.window))
    }
    pub fn process_id(&self) -> Option<u64> {
        self.processes.get(&self.current).map(|p| p.id)
    }
    pub fn is_current(&self, process: u64) -> bool {
        self.processes.contains_key(&process)
    }
    pub fn save_listener(&mut self, active: bool) {
        if active {
            self.listeners.insert(self.current);
        } else {
            self.listeners.remove(&self.current);
        }
    }
    pub fn next_save_host(&mut self, after: u64) -> Option<u64> {
        let id = *self.listeners.range((after + 1)..).next()?;
        self.current = id;
        Some(id)
    }
    pub fn prompt(&mut self, request: crate::prompts::Request) -> Option<crate::prompts::Update> {
        self.processes
            .get_mut(&self.current)?
            .prompts
            .receive(request)
    }

    pub fn progress(
        &mut self,
        request: crate::extension_progress::Request,
    ) -> Option<crate::extension_progress::Task> {
        let process = self.processes.get_mut(&self.current)?;
        let input = process.input.clone();
        process.progress.receive(request, move |id| {
            let _ = input.send(Request::CancelProgress { id });
        })
    }

    pub fn notification(&mut self, request: MessageRequest) -> Option<Toast> {
        request.log_to(&self.logs.source(&request.extension, "VS Code commands"));
        Some(
            self.processes
                .get_mut(&self.current)?
                .messages
                .open(request),
        )
    }

    pub fn expire(&mut self) -> Option<Pending> {
        for process in self.processes.values_mut() {
            if let Some(pending) = &mut self.pending
                && (process.messages.waiting_on_command(pending.id)
                    || process.prompts.waiting(pending.id)
                    || process.progress.waiting(pending.id)
                    || process.window.waiting_for_path())
            {
                pending.deadline = Instant::now() + TIMEOUT;
            }
            for (id, choice) in process.messages.take_answers() {
                let _ = process.input.send(Request::MessageChoice { id, choice });
            }
        }
        if Instant::now() < self.pending.as_ref()?.deadline {
            return None;
        }
        let id = *self.routes.get(&self.pending.as_ref()?.extension)?;
        self.disconnect(id)
    }

    pub fn will_save(
        &mut self,
        editor: Snapshot,
        dirty: bool,
    ) -> Result<async_channel::Receiver<SaveEdits>> {
        self.save_id += 1;
        let (reply, receiver) = async_channel::bounded(1);
        self.send(Request::WillSave {
            id: self.save_id,
            editor,
            dirty,
        })?;
        self.saving_process = self.current;
        self.save_reply = Some(reply);
        Ok(receiver)
    }

    pub fn receive_save_edits(&mut self, id: u64, edits: SaveEdits) {
        if self.current == self.saving_process
            && self.save_id == id
            && let Some(reply) = self.save_reply.take()
        {
            let _ = reply.try_send(edits);
        }
    }

    pub fn context(&self) -> Map<String, Value> {
        let mut values = Map::new();
        for p in self.processes.values() {
            values.extend(p.context.clone())
        }
        values
    }
    pub fn set_context(&mut self, key: String, value: Option<Value>) {
        if let Some(p) = self.processes.get_mut(&self.current) {
            if let Some(value) = value {
                p.context.insert(key, value);
            } else {
                p.context.remove(&key);
            }
        }
    }
    pub fn disconnect(&mut self, id: u64) -> Option<Pending> {
        let pending = self
            .pending
            .take_if(|p| self.routes.get(&p.extension) == Some(&id));
        self.processes.remove(&id);
        self.routes.retain(|_, owner| *owner != id);
        self.listeners.remove(&id);
        if self.saving_process == id {
            self.save_reply = None;
        }
        self.initialized = false;
        pending
    }
    // A command host normally dies immediately on reset. Let the queued lifecycle event
    // reach its listeners before retiring it. Revocations never take this path.
    pub fn finish_transitions(&mut self, peers: &[crate::extension_window::Peer]) {
        let retiring: Vec<_> = self
            .processes
            .extract_if(.., |_, p| {
                peers
                    .iter()
                    .any(|peer| peer.ptr_eq(&Arc::downgrade(&p.window)))
            })
            .collect();
        if !retiring.is_empty() {
            std::thread::spawn(move || {
                let mut retiring = retiring;
                for _ in 0..100 {
                    retiring.retain_mut(|(_, p)| matches!(p.child.try_wait(), Ok(None)));
                    if retiring.is_empty() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            });
        }
    }
    pub fn reset(&mut self) {
        self.listeners.clear();
        self.save_reply = None;
        self.initialized = false;
        self.pending = None;
        self.processes.clear();
        self.routes.clear();
        self.unavailable.clear();
    }

    pub fn acknowledge(&mut self, id: u64, serial: u64, editor: Option<Snapshot>) -> Result<()> {
        self.send(Request::Ack { id, serial, editor })
    }

    fn send(&mut self, request: Request) -> Result<()> {
        let sent = self
            .processes
            .get(&self.current)
            .is_some_and(|process| process.input.send(request).is_ok());
        if !sent {
            self.disconnect(self.current);
            bail!("VS Code extension host disconnected");
        }
        Ok(())
    }
}

struct Process {
    context: Map<String, Value>,
    window: Arc<crate::extension_window::Endpoint>,
    messages: MessageRequests,
    progress: crate::extension_progress::Host,
    prompts: crate::prompts::Host,
    filesystem: Arc<Endpoint>,
    id: u64,
    child: Child,
    input: mpsc::Sender<Request>,
}

impl Process {
    fn start(
        id: u64,
        node: &Path,
        cache: &Path,
        logs: &ExtensionLogs,
        notify: &Arc<dyn Fn(Event) + Send + Sync>,
    ) -> Result<Self> {
        // A file manager can be launched from any directory, including an untrusted project.
        std::fs::create_dir_all(cache).context("Preparing the extension host directory")?;
        // Like the language host, the shared command host exceeds OS argument limits.
        let mut script = tempfile::Builder::new()
            .prefix("dotdir-")
            .suffix(".mjs")
            .tempfile()?;
        script.write_all(HOST.as_bytes())?;
        let script = script.into_temp_path();
        let mut child = extension_node(node)
            .env_remove("DOTDIR_VSCODE_LANGUAGE")
            .env("NODE_COMPILE_CACHE", cache)
            .arg(&*script)
            .current_dir(cache)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("Starting the VS Code host with {}", node.display()))?;
        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        logs.capture(
            "VS Code commands".into(),
            child.stderr.take().expect("piped stderr"),
        );
        let (input, requests) = mpsc::channel();
        let fs_input = input.clone();
        let filesystem = Endpoint::new(move |message| {
            let _ = fs_input.send(Request::Filesystem { message });
        });
        let scope = filesystem.git_scope.clone();
        let notify_write = notify.clone();
        std::thread::spawn(move || {
            let mut writer = BufWriter::new(stdin);
            for request in requests {
                match &request {
                    Request::Initialize { trusted, .. } => scope.lock().unwrap().1 = *trusted,
                    Request::Workspace { directory, .. } => {
                        scope.lock().unwrap().0 = directory.clone()
                    }
                    _ => {}
                }
                let mut send = || -> Result<()> {
                    serde_json::to_writer(&mut writer, &request)?;
                    writer.write_all(b"\n")?;
                    writer.flush()?;
                    Ok(())
                };
                if let Err(error) = send() {
                    notify_write(Event {
                        process: id,
                        reply: Err(error.context("Sending to the VS Code host")),
                    });
                    break;
                }
            }
        });
        let prompt_input = input.clone();
        let prompts = crate::prompts::Host::new(move |event| {
            let _ = prompt_input.send(Request::PromptEvent { event });
        });
        let fs_replies = Arc::downgrade(&filesystem);
        let notify = notify.clone();
        std::thread::spawn(move || {
            let _script = script;
            let mut reader = BufReader::new(stdout);
            let mut line = Vec::new();
            loop {
                let mut reply = read_reply(&mut reader, &mut line);
                if let Ok(Reply::Filesystem { message }) = &mut reply
                    && fs_replies
                        .upgrade()
                        .is_some_and(|fs| fs.receive_result(message))
                {
                    continue;
                }
                let ended = reply.is_err();
                notify(Event { process: id, reply });
                if ended {
                    break;
                }
            }
        });
        Ok(Self {
            id,
            child,
            context: Map::new(),
            window: {
                let tx = input.clone();
                crate::extension_window::endpoint(move |event| {
                    let _ = tx.send(Request::Window { event });
                })
            },
            input,
            filesystem,
            prompts,
            messages: Default::default(),
            progress: Default::default(),
        })
    }
}

pub(crate) static HOST_IDENTITY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
fn extension_node(node: &Path) -> Command {
    let mut command = node_command(node);
    if let Some(identity) = HOST_IDENTITY.get() {
        command.env("DOTDIR_HOST_IDENTITY", identity);
    }
    command
}
pub(crate) fn node_command(node: &Path) -> Command {
    let mut command = background_command(node);
    command.env_remove("NODE_OPTIONS");
    if let Ok(exe) = std::env::current_exe() {
        #[cfg(test)]
        command.env("DOTDIR_TEST_HIDE_WEBVIEWS", "1");
        #[cfg(test)]
        let exe = std::env::var_os("DOTDIR_TEST_WEBVIEW_EXE")
            .map(PathBuf::from)
            .unwrap_or(exe);
        command.env("DOTDIR_WEBVIEW_EXE", exe);
    }
    command
}

pub(crate) fn background_command(path: &Path) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

pub(crate) fn host_command(node: &Path, cache: &Path, script: &str) -> Command {
    let mut command = node_command(node);
    command
        .args(["--input-type=module", "--eval", script])
        .env_remove("DOTDIR_VSCODE_LANGUAGE")
        .env("NODE_COMPILE_CACHE", cache);
    command
}

impl Drop for Process {
    fn drop(&mut self) {
        self.filesystem.disconnect();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn read_reply(reader: &mut impl BufRead, line: &mut Vec<u8>) -> Result<Reply> {
    line.clear();
    let bytes = reader.take(MAX_REPLY_BYTES + 1).read_until(b'\n', line)?;
    ensure!(
        bytes > 0,
        "VS Code extension host exited. Check that Node.js 22.15 or newer is installed"
    );
    ensure!(
        bytes as u64 <= MAX_REPLY_BYTES && line.last() == Some(&b'\n'),
        "Invalid or oversized VS Code extension host message"
    );
    serde_json::from_slice(line).context("Reading the VS Code extension host reply")
}

pub(crate) fn node_path(configured: Option<&Path>) -> Option<PathBuf> {
    crate::node_runtime::resolve(configured, &[]).ok()
}

#[cfg(test)]
mod tests {
    use super::{
        Edit, EditBatch, Host, Reply, Settings, Snapshot, discover, offset_at, position_at,
    };
    use crate::extension_logs::ExtensionLogs;
    use gpui_kit::component::input::Rope;
    use lsp_types::Position;
    use std::{path::PathBuf, sync::mpsc, time::Duration};

    #[test]
    fn approval_precedes_version_selection_and_catalog_registration() {
        let dir = tempfile::tempdir().unwrap();
        for major in [1, 2] {
            let root = dir.path().join(format!("fixture-{major}/extension"));
            std::fs::create_dir_all(&root).unwrap();
            let key = format!("fixture.setting{major}");
            let manifest = serde_json::json!({"name":"example","publisher":"Fixture","version":format!("{major}.0.0"),"main":"main.js",
                "contributes":{"commands":[{"command":"fixture.run","title":"Run"}],"configuration":{"properties":{(key):{"type":"boolean","default":false}}}}});
            std::fs::write(root.join("package.json"), manifest.to_string()).unwrap();
            std::fs::write(root.join("main.js"), "exports.activate=()=>{}").unwrap();
        }
        let mut policy = crate::policy::Snapshot {
            policy: serde_json::from_str(r#"{"AllowedExtensions":{"fixture.example":["1.0.0"]}}"#)
                .unwrap(),
            error: None,
        };
        let (extensions, catalog) =
            super::discover_permitted(dir.path(), &Settings::default(), None, &policy);
        assert_eq!(extensions.len(), 1);
        assert!(catalog.properties.contains_key("fixture.setting1"));
        assert!(!catalog.properties.contains_key("fixture.setting2"));
        policy.policy = serde_json::from_str(r#"{"AllowedExtensions":{}}"#).unwrap();
        let (extensions, catalog) =
            super::discover_permitted(dir.path(), &Settings::default(), None, &policy);
        assert!(extensions.is_empty());
        assert!(!catalog.properties.contains_key("fixture.setting1"));
    }

    #[test]
    fn optional_api_requires_enabled_trusted_compatible_packages() {
        let dir = tempfile::tempdir().unwrap();
        for (name, deps) in [("api", vec!["fixture.helper"]), ("helper", vec![])] {
            let root = dir.path().join(name);
            std::fs::create_dir(&root).unwrap();
            std::fs::write(root.join("main.js"), "").unwrap();
            std::fs::write(
                root.join("package.json"),
                serde_json::json!({
                    "name":name,"publisher":"fixture","version":"1.0.0","main":"main.js",
                    "engines":{"node":">=24"},"extensionDependencies":deps,
                    "capabilities":{"untrustedWorkspaces":{"supported":false}}
                })
                .to_string(),
            )
            .unwrap();
        }
        let mut settings = Settings {
            enabled: vec!["fixture.api".into(), "fixture.helper".into()],
            ..Default::default()
        };
        let extensions = super::discover(dir.path(), &settings);
        let load = |settings: &Settings, trusted, node: &str| {
            super::optional_packages(&extensions, settings, "fixture.api", trusted, node)
        };
        assert_eq!(
            load(&settings, true, "24.0.0")
                .unwrap()
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert!(load(&settings, false, "24.0.0").is_err());
        assert!(load(&settings, true, "22.16.0").is_err());
        settings.enabled.pop();
        assert!(load(&settings, true, "24.0.0").is_err());
    }

    #[test]
    fn denied_dependencies_propagate_before_contributions_but_packs_are_independent() {
        let dir = tempfile::tempdir().unwrap();
        for (name, deps) in [
            ("a", vec!["Fixture.B"]),
            ("b", vec!["fixture.c"]),
            ("c", vec![]),
            ("pack", vec![]),
        ] {
            let root = dir.path().join(name);
            std::fs::create_dir(&root).unwrap();
            let key = format!("fixture.{name}");
            let manifest = serde_json::json!({"name":name,"publisher":"fixture","version":"1.0.0","extensionDependencies":deps,"extensionPack":["fixture.c"],"contributes":{"configuration":{"properties":{(key):{"type":"boolean"}}}}});
            std::fs::write(root.join("package.json"), manifest.to_string()).unwrap();
        }
        let policy = crate::policy::Snapshot {
            policy: serde_json::from_str(r#"{"AllowedExtensions":{"*":true,"fixture.c":false}}"#)
                .unwrap(),
            error: None,
        };
        let (_, catalog) =
            super::discover_permitted(dir.path(), &Settings::default(), None, &policy);
        assert!(catalog.policy_blocks["fixture.a"].contains("fixture.b requires fixture.c"));
        assert!(!catalog.properties.contains_key("fixture.a"));
        assert!(catalog.properties.contains_key("fixture.pack"));
        let (_, catalog) =
            super::discover_permitted(dir.path(), &Settings::default(), None, &Default::default());
        assert!(catalog.properties.contains_key("fixture.a"));
    }

    fn next_command_event(rx: &mpsc::Receiver<super::Event>) -> anyhow::Result<super::Event> {
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        loop {
            let event =
                rx.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))?;
            if !matches!(
                &event.reply,
                Ok(Reply::Window {
                    event: crate::extension_window::Event::Catalog { .. }
                })
            ) {
                return Ok(event);
            }
        }
    }

    #[test]
    #[ignore = "requires two installed compatible Node versions"]
    fn separate_node_versions_route_commands_and_language_launches() -> anyhow::Result<()> {
        use serde_json::json;
        use std::fs;
        let root = tempfile::tempdir()?;
        let all = crate::node_runtime::inventory(None);
        let mut versions = all
            .iter()
            .filter(|r| crate::node_runtime::matches(&r.version, &[]).unwrap())
            .map(|r| r.version.to_string())
            .collect::<Vec<_>>();
        versions.dedup();
        assert!(versions.len() >= 2);
        let mut settings = Settings::default();
        for (name, engine, dependency, language) in [
            ("first", versions[0].as_str(), None, false),
            ("second", versions[1].as_str(), None, false),
            ("client", "*", Some("fixture.second"), false),
            ("language", versions[1].as_str(), None, true),
            ("broken", "^20", None, false),
        ] {
            let dir = root.path().join(name);
            fs::create_dir(&dir)?;
            let id = format!("fixture.{name}");
            settings.enabled.push(id.clone());
            fs::write(dir.join("package.json"),json!({"publisher":"fixture","name":name,"version":"1.0.0","main":"main.js","engines":{"node":engine},"activationEvents":if language{vec!["onLanguage:test"]}else{vec![]},"extensionDependencies":dependency.into_iter().collect::<Vec<_>>(),"contributes":{"commands":[{"command":id,"title":name}]}}).to_string())?;
            let expected = if name == "first" {
                &versions[0]
            } else {
                &versions[1]
            };
            fs::write(
                dir.join("main.js"),
                format!(
                    r#"exports.activate=()=>{{
                const api=require('vscode');
                api.commands.registerCommand('{id}',()=>{{
                    require('node:assert').equal(process.versions.node,'{expected}');
                    if ('{name}'==='client') require('node:assert').equal(api.extensions.getExtension('fixture.second').exports,process.pid);
                }});
                return process.pid;
            }}"#
                ),
            )?;
        }
        let extensions = discover(root.path(), &settings);
        let (tx, rx) = mpsc::channel();
        let mut host = Host::new(
            root.path().join("cache"),
            root.path().join("state.sqlite3"),
            ExtensionLogs::default(),
            move |e| {
                let _ = tx.send(e);
            },
        );
        host.set_workspace(Some(root.path().into()), true, &settings)?;
        host.start(&settings, &extensions)?;
        assert_eq!(host.processes.len(), 2);
        assert!(host.select_extension("fixture.broken").is_err());
        for (i, name) in ["first", "second", "client", "first"].iter().enumerate() {
            let e = extensions
                .iter()
                .find(|e| e.id == format!("fixture.{name}"))
                .unwrap();
            if i == 2 {
                let survivor = host.routes["fixture.second"];
                let failed = host.routes["fixture.first"];
                host.disconnect(failed);
                assert!(!host.is_current(failed));
                assert_eq!(host.routes["fixture.second"], survivor);
            }
            host.run(
                &settings,
                &extensions,
                e.invocation(&e.commands[0], i as u64, None),
                None,
                Rope::from(""),
            )?;
            loop {
                let event = rx.recv_timeout(Duration::from_secs(6))?;
                if !host.select_process(event.process) {
                    continue;
                }
                if let Reply::Done { id, error } = event.reply? {
                    assert_eq!(id, i as u64);
                    if let Some(err) = error {
                        return Err(err.into());
                    }
                    host.pending.take();
                    break;
                }
            }
        }
        let lang = extensions
            .iter()
            .find(|e| e.id == "fixture.language")
            .unwrap();
        let launch = lang.language_launch(&settings, root.path(), true);
        let output = (launch.command)()?.arg("--version").output()?;
        assert_eq!(
            String::from_utf8(output.stdout)?.trim(),
            format!("v{}", versions[1])
        );
        Ok(())
    }

    #[test]
    fn inlay_preference_persists_without_restarting_the_extension_host() {
        let default = Settings::default();
        let mut settings = default.clone();
        settings.set_show_inlay_hints(false);
        let restored: Settings =
            serde_json::from_value(serde_json::to_value(&settings).unwrap()).unwrap();
        assert!(!restored.show_inlay_hints());
        assert!(!default.requires_host_reload(&restored));
        settings.set_show_inlay_hints(true);
        assert!(settings.show_inlay_hints());
        assert!(!restored.requires_host_reload(&settings));
        settings.enabled.push("example.language".into());
        assert!(restored.requires_host_reload(&settings));
    }

    #[test]
    fn localizes_extension_names_and_commands_with_locale_fallbacks() {
        let temp = tempfile::tempdir().unwrap();
        let package = temp.path().join("example/extension");
        std::fs::create_dir_all(package.join("l10n")).unwrap();
        for (file, contents) in [
            (
                "package.json",
                r#"{
                "name":"example", "publisher":"Fixture", "version":"1.0.0",
                "displayName":"%name%", "main":"main.js", "l10n":"./l10n",
                "contributes":{"commands":[
                    {"command":"example.open", "title":"%open%", "category":"%category%"},
                    {"command":"example.copy", "title":"%copy%"},
                    {"command":"example.help", "title":"100% help"}
                ]}
            }"#,
            ),
            (
                "package.nls.json",
                r#"{"name":"Example","category":{"message":"Files","comment":["category"]},"open":"Open","copy":"Copy"}"#,
            ),
            (
                "package.nls.fr.json",
                r#"{"name":"Exemple","category":"Fichiers","open":"Ouvrir"}"#,
            ),
            (
                "package.nls.fr-ca.json",
                r#"{"open":"Ouvrir ici","copy":42}"#,
            ),
            (
                "l10n/bundle.l10n.fr.json",
                r#"{"Hello, {name}":"Bonjour, {name}"}"#,
            ),
        ] {
            std::fs::write(package.join(file), contents).unwrap();
        }
        let settings = Settings {
            locale: Some("fr_CA.UTF-8".into()),
            ..Default::default()
        };
        let extensions = discover(temp.path(), &settings);
        let extension = &extensions[0];
        assert_eq!(extension.title, "Exemple");
        assert_eq!(
            extension.commands[0].id,
            "vscode:fixture.example:example.open"
        );
        assert_eq!(extension.commands[0].title, "Fichiers: Ouvrir ici");
        assert_eq!(
            extension.commands[0].original_title.as_deref(),
            Some("Files: Open")
        );
        assert_eq!(extension.commands[1].title, "Copy");
        assert_eq!(extension.commands[2].title, "100% help");
        let localization = serde_json::to_value(&extension.localization).unwrap();
        assert_eq!(localization["locale"], "fr-ca");
        assert_eq!(localization["packageJson"]["displayName"], "Exemple");
        assert_eq!(
            localization["bundle"]["messages"]["Hello, {name}"],
            "Bonjour, {name}"
        );

        let base = discover(
            temp.path(),
            &Settings {
                locale: Some("ja".into()),
                ..Default::default()
            },
        );
        assert_eq!(base[0].commands[0].title, "Files: Open");
        assert!(base[0].commands[0].original_title.is_none());
    }

    #[test]
    fn file_association_and_dedicated_language_client_win_over_incidental_activation() {
        let dir = tempfile::tempdir().unwrap();
        for (name, languages) in [
            (
                "components",
                serde_json::json!([{"id":"component","extensions":[".component"]}]),
            ),
            ("typescript", serde_json::json!([])),
        ] {
            let path = dir.path().join(name);
            std::fs::create_dir(&path).unwrap();
            let manifest = serde_json::json!({"name":name,"publisher":"test","version":"1","main":"main.js",
                "activationEvents":["onLanguage:typescript"],"contributes":{"languages":languages}});
            std::fs::write(path.join("package.json"), manifest.to_string()).unwrap();
        }
        let settings = Settings {
            enabled: vec!["test.components".into(), "test.typescript".into()],
            ..Default::default()
        };
        let packages = discover(dir.path(), &settings);
        let companion_only = Settings {
            enabled: vec!["test.components".into()],
            ..Default::default()
        };
        let ts = std::path::Path::new("host.ts");
        assert!(super::language_extension(&packages, &companion_only, ts).is_none());
        assert_eq!(
            packages
                .iter()
                .find(|e| e.id == "test.components")
                .unwrap()
                .companion_language(ts),
            Some("typescript")
        );
        let mut fresh = discover(dir.path(), &settings);
        let broad = fresh
            .iter_mut()
            .find(|e| e.id == "test.typescript")
            .unwrap();
        broad.activation_events.push("onLanguage:python".into());
        assert_eq!(broad.companion_language(ts), Some("typescript"));
        for (file, expected) in [
            ("file.ts", "test.typescript"),
            ("file.component", "test.components"),
        ] {
            let (extension, _) =
                super::language_extension(&packages, &settings, std::path::Path::new(file))
                    .unwrap();
            assert_eq!(extension.id, expected);
        }
    }

    #[test]
    fn menu_visibility_is_independent_of_bindings_and_enablement() {
        let dir = tempfile::tempdir().unwrap();
        let package = dir.path().join("example");
        std::fs::create_dir(&package).unwrap();
        std::fs::write(package.join("package.json"),r#"{
            "name":"example","publisher":"fixture","version":"1","main":"main.js",
            "contributes":{
                "commands":[{"command":"example.run","title":"Run","enablement":"ready"}],
                "menus":{"commandPalette":[{"command":"example.run","when":"showIt"}]},
                "keybindings":[
                    {"command":"example.run","key":"ctrl+k ctrl+l","mac":"cmd+k cmd+l","when":"editorTextFocus","args":{"line":1}},
                    {"command":"example.private","key":"alt+f12"}
                ]
            }
        }"#).unwrap();
        let ext = discover(dir.path(), &Settings::default()).pop().unwrap();
        let cmd = &ext.commands[0];
        let mut values = serde_json::Map::new();
        values.insert("showIt".into(), true.into());
        assert!(!cmd.in_palette(&values));
        values.insert("ready".into(), true.into());
        assert!(cmd.in_palette(&values));
        values.remove("showIt");
        assert!(cmd.enabled.test(&values));
        assert!(!cmd.in_palette(&values));
        let shortcut = &cmd.shortcuts[0];
        assert_eq!(
            shortcut.key,
            if cfg!(target_os = "macos") {
                "cmd-k cmd-l"
            } else {
                "ctrl-k ctrl-l"
            }
        );
        assert_eq!(shortcut.args, Some(serde_json::json!({"line":1})));
        assert!(!shortcut.when.test(&values));
        values.insert("editorTextFocus".into(), true.into());
        assert!(shortcut.when.test(&values));
        assert!(!ext.commands[1].in_palette(&values));
        assert_eq!(ext.commands[1].shortcuts[0].key, "alt-f12");
    }

    #[test]
    fn edit_batch_validates_utf16_and_preserves_text_between_replacements() {
        let source = Rope::from("z😀\r\nkeep\r\nβ");
        let edit = |start, end, text: &str| Edit {
            start,
            end,
            text: text.into(),
        };
        let batch = EditBatch::prepare(
            &source,
            vec![
                edit(Position::new(2, 0), Position::new(2, 1), "b"),
                edit(Position::new(0, 1), Position::new(0, 3), "a"),
            ],
        )
        .unwrap();
        assert_eq!(batch.range, 1..source.len());
        assert_eq!(batch.text, "a\r\nkeep\r\nb");
        assert_eq!(batch.translate(source.len()), 1 + batch.text.len());
        assert_eq!(position_at(&source, 6), Position::new(0, 3)); // Inside CRLF.
        assert_eq!(offset_at(&source, Position::new(0, 4)), None);
        assert_eq!(offset_at(&source, Position::new(0, 2)), None); // Inside surrogate pair.
        assert!(
            EditBatch::prepare(
                &source,
                vec![
                    edit(Position::new(0, 0), Position::new(1, 0), ""),
                    edit(Position::new(0, 1), Position::new(0, 3), "a"),
                ],
            )
            .is_none()
        );
    }

    fn custom_fixture(
        source: &str,
    ) -> anyhow::Result<(
        tempfile::TempDir,
        std::path::PathBuf,
        Host,
        mpsc::Receiver<super::Event>,
    )> {
        use serde_json::json;
        use std::fs;
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let path = root.join("document.fixture");
        fs::write(&path, "before")?;
        let package = root.join("extension");
        fs::create_dir(&package)?;
        fs::write(package.join("package.json"),json!({"name":"custom","publisher":"fixture","version":"1.0.0","main":"main.cjs","contributes":{"customEditors":[{"viewType":"fixture.edit","displayName":"Fixture","selector":[{"filenamePattern":"*.fixture"}]}]}}).to_string())?;
        fs::write(package.join("main.cjs"), source)?;
        let settings = Settings {
            enabled: vec!["fixture.custom".into()],
            ..Default::default()
        };
        let packages = discover(&root, &settings);
        let (send, recv) = mpsc::channel();
        let mut host = Host::new(
            root.join("cache"),
            root.join("state.sqlite3"),
            ExtensionLogs::default(),
            move |e| {
                let _ = send.send(e);
            },
        );
        host.set_workspace(Some(root.clone()), true, &settings)?;
        host.run(
            &settings,
            &packages,
            super::Invocation {
                id: 1,
                extension: "fixture.custom".into(),
                command: packages[0].commands[0].command.clone(),
                args: Some(json!({"path":path,"column":1})),
                editor: None,
            },
            None,
            Default::default(),
        )?;
        Ok((temp, path, host, recv))
    }
    #[test]
    #[ignore = "requires Node and DOTDIR_TEST_WEBVIEW_EXE built with --features standalone-webview"]
    fn custom_editor_text_changes() -> anyhow::Result<()> {
        use crate::{app::extension_documents::Request, extension_window::Event};
        use serde_json::json;
        let (_temp, _, host, recv) = custom_fixture(
            r#"
          const v=require('vscode');
          exports.activate=()=>v.window.registerCustomEditorProvider('fixture.edit',{
            async resolveCustomTextEditor(doc,panel){
              v.workspace.onDidChangeTextDocument(e=>{if(e.document===doc)console.log(doc.getText())});
              const edit=new v.WorkspaceEdit();
              edit.replace(doc.uri,new v.Range(0,0,0,6),'after');
              if(!await v.workspace.applyEdit(edit))throw Error('edit rejected');
            }
          });
        "#,
        )?;
        let endpoint = host.window_peer().unwrap().upgrade().unwrap();
        let mut snapshot = json!({"column":1,"anchor":{"line":0,"character":0},"active":{"line":0,"character":0},"fileName":"document.fixture","languageId":"plaintext","text":"before","version":1,"revision":"1:0","isDirty":false});
        let mut observed = false;
        loop {
            match next_command_event(&recv)?.reply? {
                Reply::Window {
                    event: Event::Document { id, request },
                } => {
                    match request {
                        Request::Open { uri, .. } => snapshot["uri"] = json!(uri),
                        Request::Show { preview: false, .. } => {}
                        Request::Edit {
                            revision, edits, ..
                        } => {
                            assert_eq!(revision, "1:0");
                            assert_eq!(edits[0].text, "after");
                            snapshot["text"] = json!("after");
                            snapshot["revision"] = json!("1:1");
                            snapshot["version"] = json!(2);
                            snapshot["isDirty"] = json!(true);
                        }
                        _ => panic!("unexpected document request"),
                    }
                    (endpoint.0)(json!({"kind":"documentResponse","id":id,"value":snapshot}));
                }
                Reply::Log { message, .. } => observed |= message.trim() == "after",
                Reply::Window {
                    event: Event::Custom { action, data, .. },
                } if action == "update" => {
                    assert!(observed);
                    assert_eq!(data["dirty"], true);
                    break;
                }
                Reply::Done { error: Some(e), .. } => return Err(e.into()),
                Reply::ShowMessage { request } => anyhow::bail!("{}", request.message),
                _ => {}
            }
        }
        Ok(())
    }
    #[test]
    #[ignore = "requires Node and DOTDIR_TEST_WEBVIEW_EXE built with --features standalone-webview"]
    fn custom_editor_two_native_views() -> anyhow::Result<()> {
        use crate::extension_window::Event;
        use serde_json::json;
        use std::fs;
        let (_temp, path, host, recv) = custom_fixture(
            r#"
        const v=require('vscode'),fs=require('node:fs');
        exports.activate=()=>{
          const changes=new v.EventEmitter(), panels=new Set();
          v.window.registerCustomEditorProvider('fixture.edit',{
            onDidChangeCustomDocument:changes.event,
            openCustomDocument(uri){return {uri,value:'before',dispose(){console.log('disposed')}}},
            resolveCustomEditor(d,p){
              panels.add(p);p.onDidDispose(()=>panels.delete(p));
              p.webview.options={enableScripts:true};
              const set=value=>{d.value=value;for(const panel of panels)panel.webview.postMessage(value)};
              p.webview.onDidReceiveMessage(msg=>{
                if(msg==='edit'){set('after');changes.fire({document:d,undo:()=>set('before'),redo:()=>set('after')})}
                else console.log('seen '+p.viewColumn+' '+msg)
              });
              p.webview.html='<script>const api=acquireVsCodeApi();window.addEventListener("message",e=>api.postMessage(e.data));'+(p.viewColumn===2?'api.postMessage("edit")':'')+'</script>';
            },
            backupCustomDocument(d,{destination}){fs.writeFileSync(destination.fsPath,d.value);console.log('backup');return {id:destination.fsPath,delete(){fs.unlinkSync(destination.fsPath)}}},
            saveCustomDocument(d){fs.writeFileSync(d.uri.fsPath,d.value)}
          },{supportsMultipleEditorsPerDocument:true});
        }"#,
        )?;
        let endpoint = host.window_peer().unwrap().upgrade().unwrap();
        let send = |handle: u64, action: &str| {
            (endpoint.0)(json!({"kind":"custom","handle":handle,"action":action}))
        };
        let mut seen = std::collections::HashSet::new();
        let mut wait = |wanted: &[&str]| -> anyhow::Result<()> {
            while !wanted.iter().all(|s| seen.contains(*s)) {
                match next_command_event(&recv)
                    .map_err(|e| anyhow::anyhow!("{e}, waiting for {wanted:?}, saw {seen:?}"))?
                    .reply?
                {
                    // This headless host has no GPUI parent. Exercise the standalone
                    // transport used on platforms without child webview support.
                    Reply::Window {
                        event: Event::Webview { host, action, .. },
                    } if action == "open" => {
                        (endpoint.0)(
                            json!({"kind":"webview","host":host,"data":{"event":"fallback"}}),
                        );
                    }
                    Reply::Window {
                        event:
                            Event::Custom {
                                handle,
                                action,
                                data,
                            },
                    } => {
                        seen.insert(format!("{action} {handle} {}", data["dirty"]));
                    }
                    Reply::Log { message, .. } => {
                        seen.insert(message.trim().to_owned());
                    }
                    Reply::Done { error: Some(e), .. } => return Err(e.into()),
                    Reply::ShowMessage { request } => anyhow::bail!("{}", request.message),
                    _ => {}
                }
            }
            for s in wanted {
                seen.remove(*s);
            }
            Ok(())
        };
        wait(&["open 1 false"])?;
        send(1, "another");
        wait(&[
            "seen 1 after",
            "seen 2 after",
            "backup",
            "update 1 true",
            "update 2 true",
        ])?;
        send(1, "save");
        wait(&["update 1 false", "update 2 false"])?;
        assert_eq!(fs::read_to_string(path)?, "after");
        send(1, "close");
        wait(&["closed 1 null"])?;
        send(2, "undo");
        wait(&["seen 2 before", "update 2 true", "backup"])?;
        send(2, "redo");
        wait(&["seen 2 after", "update 2 false"])?;
        send(2, "close");
        wait(&["closed 2 null", "disposed"])?;
        Ok(())
    }

    #[test]
    #[ignore = "requires Node.js 22.15 or newer"]
    fn cancelled_untitled_save_keeps_the_document_open() -> anyhow::Result<()> {
        use crate::app::extension_documents::Request;
        use crate::extension_window::Event;
        use serde_json::json;
        use std::fs;

        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let package = root.join("extension");
        fs::create_dir(&package)?;
        fs::write(
            package.join("package.json"),
            json!({
                "name":"documents","publisher":"fixture","version":"1.0.0","main":"main.cjs",
                "activationEvents":["onStartupFinished"]
            })
            .to_string(),
        )?;
        fs::write(
            package.join("main.cjs"),
            r#"
            const v = require('vscode');
            const assert = require('node:assert/strict');
            exports.activate = async () => {
                const doc = await v.workspace.openTextDocument({language:'typescript',content:'draft'});
                assert(v.workspace.textDocuments.includes(doc));
                assert.equal(await doc.save(), false);
                assert(doc.isUntitled && doc.isDirty && !doc.isClosed);
                assert.equal(doc.getText(), 'draft');
                console.log('cancelled');
            };
        "#,
        )?;
        let settings = Settings {
            enabled: vec!["fixture.documents".into()],
            ..Default::default()
        };
        let packages = discover(&root, &settings);
        let (send, recv) = mpsc::channel();
        let mut host = Host::new(
            root.join("cache"),
            root.join("state.sqlite3"),
            ExtensionLogs::default(),
            move |event| {
                let _ = send.send(event);
            },
        );
        host.set_workspace(Some(root.clone()), true, &settings)?;
        host.activate(&settings, &packages, "fixture.documents")?;
        let endpoint = host.window_peer().unwrap().upgrade().unwrap();
        let Reply::Window {
            event:
                Event::Document {
                    id,
                    request:
                        Request::Open {
                            uri,
                            content,
                            language,
                            encoding: None,
                        },
                },
        } = next_command_event(&recv)?.reply?
        else {
            panic!("expected open")
        };
        assert!(uri.starts_with("untitled:"));
        (endpoint.0)(json!({"kind":"documentResponse","id":id,"value":{
            "uri":uri,"fileName":"Untitled","text":content,"languageId":language,"version":1,"revision":"1:0","isDirty":true
        }}));
        let Reply::Window {
            event:
                Event::Document {
                    id,
                    request:
                        Request::Save {
                            uri: target,
                            save_as: false,
                        },
                },
        } = next_command_event(&recv)?.reply?
        else {
            panic!("expected save")
        };
        assert_eq!(uri, target);
        (endpoint.0)(json!({"kind":"documentResponse","id":id,"value":null}));
        assert!(
            matches!(next_command_event(&recv)?.reply?,Reply::Log{message,..} if message.trim()=="cancelled")
        );
        Ok(())
    }

    #[test]
    #[ignore = "requires Node.js 22.15 or newer"]
    fn startup_extension_activates_once_without_an_editor() -> anyhow::Result<()> {
        use serde_json::json;
        use std::fs;
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let package = root.join("extension");
        fs::create_dir(&package)?;
        fs::write(
            package.join("package.json"),
            json!({
                "name":"startup","publisher":"fixture","version":"1.0.0","main":"main.cjs",
                "activationEvents":["*"]
            })
            .to_string(),
        )?;
        fs::write(
            package.join("main.cjs"),
            r#"
            const v = require('vscode');
            const fs = require('node:fs');
            exports.activate = () => {
                if (v.window.activeTextEditor) throw Error('Unexpected editor');
                const folder = v.workspace.workspaceFolders[0];
                fs.appendFileSync(require('node:path').join(folder.uri.fsPath, 'activations'), '1');
                console.log('activated');
            };
        "#,
        )?;
        let settings = Settings {
            enabled: vec!["fixture.startup".into()],
            ..Default::default()
        };
        let packages = discover(&root, &settings);
        assert!(packages[0].on_startup());
        let (send, recv) = mpsc::channel();
        let mut host = Host::new(
            root.join("cache"),
            root.join("state.sqlite3"),
            ExtensionLogs::default(),
            move |e| {
                let _ = send.send(e);
            },
        );
        host.set_workspace(Some(root.clone()), true, &settings)?;
        for _ in 0..2 {
            host.activate(&settings, &packages, "fixture.startup")?;
        }
        let event = next_command_event(&recv)?.reply?;
        assert!(
            matches!(event, Reply::Log { extension, message } if extension == "fixture.startup" && message.trim() == "activated")
        );
        assert_eq!(fs::read_to_string(root.join("activations"))?, "1");
        Ok(())
    }

    #[test]
    #[ignore = "requires Node.js 22.15 or newer"]
    fn save_listeners_await_delayed_edits_in_registration_order() -> anyhow::Result<()> {
        use serde_json::json;
        use std::{fs, time::Instant};

        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        let package = root.join("fixture");
        fs::create_dir(&package)?;
        fs::write(
            package.join("package.json"),
            json!({
                "name":"save","publisher":"fixture","version":"1.0.0","main":"main.cjs",
                "activationEvents":["onStartupFinished"]
            })
            .to_string(),
        )?;
        fs::write(
            package.join("main.cjs"),
            r#"
            const v = require('vscode');
            const insert = (line, text) => v.TextEdit.insert(new v.Position(line, 0), text);
            exports.activate = () => {
                v.workspace.onWillSaveTextDocument(event => {
                    event.waitUntil(new Promise(resolve => setTimeout(() => {
                        let lateRejected = false;
                        try { event.waitUntil(Promise.resolve()); }
                        catch { lateRejected = true; }
                        resolve(lateRejected && event.reason === v.TextDocumentSaveReason.Manual
                            ? [insert(0, 'header\r\n')] : []);
                    }, 30)));
                });
                v.workspace.onWillSaveTextDocument(event => {
                    if (event.document.lineAt(0).text === 'header' && event.document.isDirty)
                        event.waitUntil(Promise.resolve([insert(1, 'body: ')]));
                });
                v.workspace.onWillSaveTextDocument(() => { throw Error('disposed listener'); }).dispose();
                console.log('ready');
            };"#,
        )?;
        let settings = Settings {
            enabled: vec!["fixture.save".into()],
            ..Default::default()
        };
        let packages = discover(&root, &settings);
        let (send, events) = mpsc::channel();
        let mut host = Host::new(
            root.join("cache"),
            root.join("state.sqlite3"),
            ExtensionLogs::default(),
            move |event| {
                let _ = send.send(event);
            },
        );
        host.set_workspace(Some(root.clone()), true, &settings)?;
        host.activate(&settings, &packages, "fixture.save")?;
        let deadline = Instant::now() + Duration::from_secs(8);
        let receive = || events.recv_timeout(deadline.saturating_duration_since(Instant::now()));
        loop {
            match receive()?.reply? {
                Reply::SaveListeners { active } => host.save_listener(active),
                Reply::Log { message, .. } if message.trim() == "ready" => break,
                _ => {}
            }
        }
        assert!(!host.listeners.is_empty());
        let mut text = Rope::from("β");
        let snapshot = Snapshot::new(&root.join("file.txt"), 7, &text, 0..0, false);
        let result = host.will_save(snapshot, true)?;
        loop {
            if let Reply::SaveEdits { id, batches } = receive()?.reply? {
                host.receive_save_edits(id, batches);
                break;
            }
        }
        let groups = result.recv_blocking()?;
        assert_eq!(groups.len(), 2);
        for group in groups {
            let edit =
                EditBatch::prepare(&text, group.into_iter().map(Into::into).collect()).unwrap();
            text.remove(edit.range.clone());
            text.insert(edit.range.start, &edit.text);
        }
        assert_eq!(text.to_string(), "header\r\nbody: β");
        Ok(())
    }

    #[test]
    #[ignore = "requires Node.js 22.15 or newer"]
    fn restricted_command_host_respects_grant_and_revocation() -> anyhow::Result<()> {
        use serde_json::{Value, json};
        use std::{fs, time::Instant};
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        for (name, support, deps) in [
            ("limited", json!("limited"), vec![]),
            ("full", json!(true), vec![]),
            ("blocked", json!(false), vec![]),
            ("dependent", json!(true), vec!["fixture.blocked"]),
        ] {
            let dir = root.join(name);
            fs::create_dir(&dir)?;
            fs::write(
                dir.join("package.json"),
                json!({
                    "name": name, "publisher": "fixture", "version": "1.0.0", "main": "main.cjs",
                    "extensionDependencies": deps, "activationEvents": ["onStartupFinished"],
                    "capabilities": {"untrustedWorkspaces": {"supported": support,
                        "restrictedConfigurations": ["tool.path", "tool.options.runtime"]}}
                })
                .to_string(),
            )?;
            fs::write(
                dir.join("main.cjs"),
                r#"
                const v = require('vscode');
                exports.activate = () => {
                    const config = v.workspace.getConfiguration('tool', { languageId: 'go' });
                    console.log(JSON.stringify([
                        v.workspace.isTrusted, config.get('path'), config.options.runtime,
                        config.get('options.keep'), config.inspect('path').workspaceLanguageValue,
                        !!v.extensions.getExtension('fixture.blocked'),
                        !!v.extensions.getExtension('fixture.dependent'),
                        !!v.extensions.getExtension('fixture.full')
                    ]));
                };"#,
            )?;
        }
        let settings = Settings {
            enabled: ["limited", "full", "blocked", "dependent"]
                .map(|id| format!("fixture.{id}"))
                .into(),
            configuration: json!({"tool.path": "user", "tool.options": {"runtime": "user"}})
                .as_object()
                .unwrap()
                .clone(),
            ..Default::default()
        };
        fs::create_dir(root.join(".vscode"))?;
        fs::write(
            crate::project_settings::path(&root),
            json!({
                "tool.path": "workspace", "tool.options": {"runtime": "workspace", "keep": true},
                "[go][rust]": {"tool.path": "language"}, "[go]": {"tool.path": "single"}
            })
            .to_string(),
        )?;
        let packages = discover(&root, &settings);
        let (send, events) = mpsc::channel();
        let mut host = Host::new(
            root.join("cache"),
            root.join("state.sqlite3"),
            ExtensionLogs::default(),
            move |e| {
                let _ = send.send(e);
            },
        );
        for trusted in [false, true, false] {
            host.set_workspace(Some(root.clone()), trusted, &settings)?;
            host.activate(&settings, &packages, "fixture.limited")?;
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                let event =
                    events.recv_timeout(deadline.saturating_duration_since(Instant::now()))?;
                if !host.is_current(event.process) {
                    continue;
                }
                if let Reply::Log { message, .. } = event.reply? {
                    let observed: Value = serde_json::from_str(message.trim())?;
                    assert_eq!(
                        observed,
                        if trusted {
                            json!([
                                true,
                                "single",
                                "workspace",
                                true,
                                "single",
                                true,
                                true,
                                true
                            ])
                        } else {
                            json!([false, "user", "user", true, null, false, false, true])
                        }
                    );
                    break;
                }
            }
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires Node.js 22.15 or newer"]
    fn command_extensions_activate_dependencies_and_share_exports() {
        use serde_json::json;
        let root = tempfile::tempdir().unwrap();
        for (name, commands, dependencies, js) in [
            (
                "api",
                vec![],
                vec![],
                r#"
                const vscode = require('vscode');
                exports.activate = context => {
                    if (context.extension.isActive) throw Error('premature activation');
                    return { localize: () => vscode.l10n.t('origin'), echo: x => x };
                };
            "#,
            ),
            (
                "lazy",
                vec!["fixture.echo"],
                vec![],
                r#"
                const vscode = require('vscode');
                let previous;
                exports.activate = ctx => {
                    const content = vscode.workspace.registerTextDocumentContentProvider('fixture', {
                        provideTextDocumentContent: () => 'restored'
                    });
                    const serializer = vscode.window.registerWebviewPanelSerializer('fixture', {
                        deserializeWebviewPanel: async () => {}
                    });
                    if (!previous) {
                        previous = content;
                        throw Error('interrupted activation');
                    }
                    previous.dispose();
                    ctx.subscriptions.push(content, serializer);
                    return vscode.commands.registerCommand('fixture.echo', x => x);
                };
            "#,
            ),
            (
                "middle",
                vec![],
                vec!["fixture.api"],
                "exports.activate = () => ({})",
            ),
            (
                "client",
                vec!["fixture.run"],
                vec!["fixture.middle"],
                r#"
                const v = require('vscode');
                const assert = require('node:assert/strict');
                exports.activate = ctx => {
                    const api = v.extensions.getExtension('Fixture.API');
                    assert.ok(api.isActive);
                    assert.equal(api.exports.localize(), 'api');
                    assert.equal(v.l10n.t('origin'), 'client');
                    assert.ok(v.extensions.all.includes(ctx.extension));
                    assert.equal(v.extensions.getExtension('fixture.disabled'), undefined);
                    return v.commands.registerCommand('fixture.run', async () => {
                        const lazy = v.extensions.getExtension('fixture.lazy');
                        assert.equal(lazy.isActive, false);
                        assert.ok((await v.commands.getCommands()).includes('fixture.echo'));
                        const value = {};
                        await assert.rejects(lazy.activate(), /interrupted activation/);
                        assert.equal(await v.commands.executeCommand('fixture.echo', value), value);
                        const doc = await v.workspace.openTextDocument(v.Uri.parse('fixture:/test'));
                        assert.equal(doc.getText(), 'restored');
                        assert.equal(lazy.isActive, true);
                        assert.equal(await api.activate(), api.exports);
                        assert.equal(api.exports.echo(value),value);
                    });
                };
            "#,
            ),
            (
                "disabled",
                vec![],
                vec![],
                "throw Error('disabled extension loaded')",
            ),
        ] {
            let dir = root.path().join(name);
            std::fs::create_dir_all(dir.join("l10n")).unwrap();
            let commands = commands
                .into_iter()
                .map(|id| json!({"command":id,"title":id}))
                .collect::<Vec<_>>();
            std::fs::write(dir.join("package.json"), json!({
                "publisher":"fixture", "name":name, "version":"1.0.0", "main":"main.js", "l10n":"./l10n",
                "extensionDependencies": dependencies, "contributes":{"commands":commands,
                    "languages": if name == "api" || name == "middle" { vec![json!({"id":name})] } else { vec![] }}
            }).to_string()).unwrap();
            std::fs::write(dir.join("main.js"), js).unwrap();
            std::fs::write(
                dir.join("l10n/bundle.l10n.fr.json"),
                json!({"origin":name}).to_string(),
            )
            .unwrap();
        }
        let settings = Settings {
            locale: Some("fr".into()),
            enabled: ["api", "middle", "client", "lazy"]
                .map(|n| format!("fixture.{n}"))
                .to_vec(),
            ..Default::default()
        };
        let packages = discover(root.path(), &settings);
        let client = packages.iter().find(|e| e.id == "fixture.client").unwrap();
        let (send, recv) = mpsc::channel();
        let mut host = Host::new(
            root.path().join("cache"),
            root.path().join("state.sqlite3"),
            ExtensionLogs::default(),
            move |e| {
                let _ = send.send(e);
            },
        );
        host.set_workspace(Some(root.path().to_owned()), true, &settings)
            .unwrap();
        let text = Rope::from("abc");
        let editor = Snapshot::new(&root.path().join("test.txt"), 1, &text, 0..0, false);
        host.run(
            &settings,
            &packages,
            client.invocation(&client.commands[0], 1, editor),
            1,
            text,
        )
        .unwrap();
        match next_command_event(&recv).unwrap().reply.unwrap() {
            Reply::Done { error: None, .. } => {}
            Reply::Done {
                error: Some(error), ..
            } => panic!("{:#}", anyhow::Error::from(error)),
            _ => panic!("expected command result"),
        }
    }

    #[test]
    #[ignore = "requires Node.js 22.15 or newer and Git"]
    fn native_git_dependency_and_commands() -> anyhow::Result<()> {
        use serde_json::json;
        use std::fs;
        let tmp = tempfile::tempdir()?;
        let root = tmp.path().canonicalize()?;
        let repo = root.join("repo");
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q", "-b", "main"])
                .arg(&repo)
                .status()?
                .success()
        );
        fs::write(repo.join("sample"), "hello")?;
        let dir = root.join("fixture");
        fs::create_dir(&dir)?;
        fs::write(dir.join("package.json"),json!({"publisher":"fixture","name":"client","version":"1.0.0","main":"main.js","extensionDependencies":["vscode.git","vscode.git-base"],"contributes":{"commands":[{"command":"fixture.run","title":"Run"}]}}).to_string())?;
        fs::write(
            dir.join("main.js"),
            include_str!("../tests/fixtures/native-git.cjs"),
        )?;
        let settings = Settings {
            enabled: vec!["fixture.client".into()],
            ..Default::default()
        };
        let packages = discover(&root, &settings);
        let client = &packages[0];
        let (send, recv) = mpsc::channel();
        let mut host = Host::new(
            root.join("cache"),
            root.join("state.sqlite3"),
            ExtensionLogs::default(),
            move |e| {
                let _ = send.send(e);
            },
        );
        host.set_workspace(Some(repo.clone()), true, &settings)?;
        let text = Rope::from("hello");
        let editor = Snapshot::new(&repo.join("sample"), 1, &text, 0..0, false);
        host.run(
            &settings,
            &packages,
            client.invocation(&client.commands[0], 1, editor),
            1,
            text,
        )?;
        match next_command_event(&recv)?.reply? {
            Reply::Done { error: None, .. } => Ok(()),
            Reply::Done {
                error: Some(error), ..
            } => Err(anyhow::Error::from(error)),
            _ => panic!("expected command result"),
        }
    }

    #[test]
    #[ignore = "requires Node.js and the published Sort Lines VSIX unpacked in DOTDIR_SORT_LINES_EXTENSIONS"]
    fn real_sort_lines_runs_in_node_and_waits_for_the_editor() {
        let root = PathBuf::from(std::env::var_os("DOTDIR_SORT_LINES_EXTENSIONS").unwrap());
        let extensions = discover(&root, &Settings::default());
        let extension = extensions
            .iter()
            .find(|extension| extension.id == "tyriar.sort-lines")
            .unwrap();
        let command = extension
            .commands
            .iter()
            .find(|entry| entry.command == "sortLines.sortLines")
            .unwrap();
        let cache = tempfile::tempdir().unwrap();
        let (send, receive) = mpsc::channel();
        let mut host = Host::new(
            cache.path().into(),
            cache.path().join("state.sqlite3"),
            ExtensionLogs::default(),
            move |event| {
                let _ = send.send(event);
            },
        );
        let settings = Settings {
            enabled: vec![extension.id.clone()],
            ..Default::default()
        };
        host.set_workspace(Some(root.clone()), true, &settings)
            .unwrap();
        let path = root.join("fixture.txt");
        let text = Rope::from("header\r\nzebra\r\nbanana\r\napple\r\nfooter");
        let selection = 8..28;
        let snapshot = Snapshot::new(&path, 1, &text, selection, false);
        host.run(
            &settings,
            &extensions,
            extension.invocation(command, 1, snapshot),
            42,
            text.clone(),
        )
        .unwrap();
        let event = next_command_event(&receive).unwrap();
        assert!(host.is_current(event.process));
        let Reply::Edit {
            id,
            serial,
            version,
            edits,
        } = event.reply.unwrap()
        else {
            panic!("Sort Lines did not ask the editor to apply an edit");
        };
        assert_eq!((id, version), (1, 1));
        let batch = EditBatch::prepare(&text, edits).unwrap();
        assert_eq!(batch.range, 8..28);
        assert_eq!(batch.text, "apple\r\nbanana\r\nzebra");
        assert!(receive.try_recv().is_err());
        let after = Rope::from("header\r\napple\r\nbanana\r\nzebra\r\nfooter");
        host.acknowledge(
            id,
            serial,
            Some(Snapshot::new(&path, 2, &after, 8..28, false)),
        )
        .unwrap();
        let event = next_command_event(&receive).unwrap();
        assert!(matches!(
            event.reply.unwrap(),
            Reply::Done { id: 1, error: None }
        ));
    }
}

#[test]
#[ignore = "requires Node.js"]
fn editor_events_in_both_hosts() {
    let dir = tempfile::tempdir().unwrap();
    for (language, host) in [("0", HOST), ("1", LANGUAGE_HOST)] {
        let (setup, _) = host
            .split_once("\nif (languageSession) {\n  languageSession.registeredCommands")
            .unwrap();
        let script = dir.path().join("editor-events.mjs");
        std::fs::write(
            &script,
            format!(
                "{setup}\n{}",
                include_str!("../tests/fixtures/editor-events.mjs")
            ),
        )
        .unwrap();
        let output = std::process::Command::new(node_path(None).unwrap())
            .env("DOTDIR_VSCODE_LANGUAGE", language)
            .arg(script)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
#[ignore = "requires Node 24 or newer"]
fn audit_extension_hosts() {
    let dir = tempfile::tempdir().unwrap();
    for (name, language, host) in [("command", "0", HOST), ("language", "1", LANGUAGE_HOST)] {
        let (setup, _) = host
            .split_once("\nif (languageSession) {\n  languageSession.registeredCommands")
            .unwrap();
        let script = dir.path().join("audit.mjs");
        std::fs::write(
            &script,
            format!(
                "{setup}\n{}",
                include_str!("../tests/fixtures/api-audit.mjs")
            ),
        )
        .unwrap();
        let status = std::process::Command::new("node")
            .env("DOTDIR_VSCODE_LANGUAGE", language)
            .env("AUDIT_HOST", name)
            .env("EXPECTED_VERSION", API_VERSION)
            .arg(script)
            .status()
            .unwrap();
        assert!(status.success(), "{name} host audit failed");
    }
}
