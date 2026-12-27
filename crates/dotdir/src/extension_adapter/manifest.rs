use super::*;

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
            let (score, language) = extension.language_match(path, &settings.native_languages)?;
            // Incidental activation is useful alongside a language server, but
            // must never displace an installed native implementation.
            if score < 2 && settings.native_languages.contains(language_id(path)) {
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
    pub(super) activation_events: Vec<String>,
    #[serde(default)]
    contributes: Contributions,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Contributions {
    #[serde(flatten)]
    actions: ActionManifest,
    pub(super) languages: Vec<ManifestLanguage>,
}

#[derive(Debug, Deserialize)]
pub(super) struct ManifestLanguage {
    id: String,
    #[serde(default)]
    extensions: Vec<String>,
    #[serde(default)]
    filenames: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum RestrictedSupport {
    Full,
    Limited,
    Disabled,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct TrustDeclaration {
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
    pub(super) trust: TrustDeclaration,
    pub(super) blocked_dependency: Option<String>,
    pub id: String,
    pub title: String,
    pub version: String,
    pub commands: Vec<ExtensionCommand>,
    pub engine: Option<String>,
    pub dependencies: Vec<String>,
    pub ranges: Vec<String>,
    pub(super) dependency_packages: Vec<(CommandPackage, bool)>,
    pub menus: crate::app::resource_menus::Menus,
    pub configuration_context_keys: std::collections::BTreeSet<String>,
    pub(super) root: PathBuf,
    pub(super) main: PathBuf,
    pub(crate) catalog: Arc<crate::configuration::Catalog>,
    pub markers: crate::activation::Markers,
    pub(super) activation_events: Vec<String>,
    pub(super) languages: Vec<ManifestLanguage>,
    pub(super) localization: ExtensionLocalization,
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
pub(crate) use crate::extension_inventory::version_key;
use crate::extension_inventory::{Packages, approved_packages, candidate_matches};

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
            if let Some(linked) = crate::bundled::find(&dep) {
                linked.require(&constraint)?;
                continue;
            }
            let (_,_,m)=packages.get(&dep).ok_or_else(||anyhow::anyhow!("{id} requires {name} {range}. Install an approved copy from Extensions or VSIX."))?;
            let version = m["version"].as_str().unwrap_or_default();
            anyhow::ensure!(
                node_semver::Version::parse(version)?.satisfies(&constraint),
                "{id} requires {name} {range}. Installed version is {version}. Choose a compatible version in Extensions."
            );
            let enabled = if dep == crate::native_package::component::RUNTIME {
                settings.enabled(&dep)
                    && m["contributes"]["componentRuntime"]["protocol"] == 1
                    && m["dotdirNative"].is_object()
            } else if crate::native_package::projected_service(m) {
                !crate::native_package::disabled(directory, &dep)
            } else {
                (!m["main"].is_string()
                    && !m["dotdirQuickJs"].is_string()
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
    anyhow::ensure!(
        candidate_matches(id, manifest),
        "Update package identity mismatch"
    );
    let policy = crate::policy::current();
    let (before, _) = approved_packages(directory, None, &policy);
    let previous = dependency_errors(directory, &before, settings);
    let (after, _) = approved_packages(directory, Some((id, root, manifest.clone())), &policy);
    // A denied candidate can leave an older installation in the inventory.
    // Only validate dependencies against the actual staged package.
    anyhow::ensure!(
        after
            .get(id)
            .is_some_and(|(_, path, value)| path == root && value == manifest),
        "Update paused. The candidate for {id} was not approved."
    );
    for (key, error) in dependency_errors(directory, &after, settings) {
        anyhow::ensure!(
            key != id && previous.contains_key(&key),
            "Update paused. {error}"
        );
    }
    Ok(())
}

#[test]
fn rejected_native_candidate_cannot_pass_dependency_validation() {
    let dir = tempfile::tempdir().unwrap();
    let unsigned =
        serde_json::json!({"publisher":"dotdirfm","name":"typescript","version":"2.0.0"});
    let error = validate_dependency_update(
        dir.path(),
        crate::native_package::ID,
        dir.path(),
        &unsigned,
        &Settings::default(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("not approved"));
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
    let mut service = package(serde_json::json!({}));
    service.2["dotdirNative"] = serde_json::json!({"capabilities":["projectedDocuments"]});
    packages.insert(provider.into(), service);
    assert!(dependency_errors(dir, &packages, &settings).is_empty());
    crate::native_package::set_disabled(dir, provider, true)?;
    assert_eq!(dependency_errors(dir, &packages, &settings).len(), 2);
    crate::native_package::set_disabled(dir, provider, false)?;
    packages.insert(provider.into(), package(serde_json::json!({"a":"^1"})));
    assert!(dependency_errors(dir, &packages, &settings)["a"].contains("Circular"));
    packages.insert(provider.into(), package(serde_json::json!({"a":"^2"})));
    assert!(dependency_errors(dir, &packages, &settings)["a"].contains("compatible"));
    Ok(())
}

#[test]
fn components_require_enabled_runtime() {
    let dir = Path::new(".");
    let runtime = crate::native_package::component::RUNTIME;
    let mut settings = Settings::default();
    let mut packages = Packages::new();
    packages.insert(
        "guest".into(),
        (
            None,
            dir.into(),
            serde_json::json!({"dotdirDependencies":{(runtime):"^1"}}),
        ),
    );
    packages.insert(runtime.into(),(None,dir.into(),serde_json::json!({"version":"1.0.0","dotdirNative":{},"contributes":{"componentRuntime":{"protocol":1}}})));
    assert!(dependency_errors(dir, &packages, &settings).contains_key("guest"));
    settings.enabled.push(runtime.into());
    assert!(dependency_errors(dir, &packages, &settings).is_empty());
}

pub(crate) fn discover_permitted(
    directory: &Path,
    settings: &Settings,
    candidate: Option<(&str, &Path, Value)>,
    policy: &crate::policy::Snapshot,
) -> (Vec<Extension>, Arc<crate::configuration::Catalog>) {
    let (extensions, catalog, _, _) = discover_inventory(
        directory,
        settings,
        approved_packages(directory, candidate, policy),
        policy,
    );
    (extensions, catalog)
}
pub(crate) fn discover_inventory(
    directory: &Path,
    settings: &Settings,
    (mut packages, denied): crate::extension_inventory::Approved,
    policy: &crate::policy::Snapshot,
) -> (
    Vec<Extension>,
    Arc<crate::configuration::Catalog>,
    crate::native_package::Services,
    Vec<String>,
) {
    let locale = Locale::detect(settings.locale.as_deref());
    let mut catalog = crate::configuration::Catalog::builtin();
    catalog.policy_blocks = denied;
    for (id, (_, _, manifest)) in &packages {
        if manifest["dotdirQuickJs"].is_string() {
            catalog.packaged_script_ids.insert(id.clone());
        }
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
    use crate::native_package::{Capability, Services};
    let mut diagnostics = Vec::new();
    let services = Services::from_packages(directory, &packages, &settings.enabled, |error| {
        diagnostics.push(error)
    });
    catalog.native_languages = crate::native_language::Registry::collect(&services);
    if settings.enabled(adapter::ID) {
        catalog.vscode_adapter = packages.get(adapter::ID).map(|(_, root, _)| root.clone());
    }
    for (service, manifest) in services.matching(Capability::Language) {
        catalog.json.offer(&service.id, &service.root, manifest);
    }
    let mut declarations = crate::contributions::loose(directory, policy);
    for (id, (_, root, manifest)) in &packages {
        if manifest["dotdirQuickJs"].is_string()
            && settings.enabled(id)
            && !policy.restricts_packages()
        {
            let groups = &manifest["contributes"];
            let actions = if groups.is_null() {
                ActionManifest::default()
            } else {
                match ActionManifest::deserialize(groups) {
                    Ok(actions) => actions,
                    Err(error) => {
                        catalog.policy_blocks.insert(
                            id.clone(),
                            crate::tr!(
                                "manifest-discover-inventory-invalid-command-declarations",
                                error = error.to_string()
                            ),
                        );
                        continue;
                    }
                }
            };
            catalog.script_actions.insert(
                id.clone(),
                actions.translate("quickjs", id, &locale.manifest(root), groups),
            );
            catalog.portable_scripts.insert(id.clone(), root.clone());
        }
        let contributions = &manifest["contributes"];
        if manifest["dotdirManifestSha256"].is_string()
            && ["locationAliases", "keymaps", "workspaceRootMarkers"]
                .iter()
                .any(|key| contributions.get(*key).is_some())
        {
            catalog
                .declarations
                .push(crate::bundled::service_groups(id, contributions));
        }
        if services.provides(id, Capability::Viewer)
            && let Some(v) = contributions.get("dotdirViewer")
            && let (Some(label), Some(exts)) = (v["label"].as_str(), v["extensions"].as_array())
        {
            for ext in exts.iter().filter_map(|x| x.as_str()) {
                if let Some((old, _, _)) = catalog.viewers.insert(
                    ext.trim_start_matches('.').to_ascii_lowercase(),
                    (id.clone(), root.clone(), label.into()),
                ) {
                    diagnostics.push(crate::tr!(
                        "manifest-discover-inventory-viewer-for-overridden-by",
                        old = old.to_string(),
                        ext = ext.to_string(),
                        id = id.to_string()
                    ));
                }
            }
        }
        if (!manifest["dotdirNative"].is_object() || services.provides(id, Capability::Projection))
            && let Some(rules) = contributions.get("dotdirVirtualDocuments")
        {
            catalog
                .projections
                .insert(id.clone(), (root.clone(), rules.clone()));
        }
        let messages = locale.manifest(root);
        if let Some(entries) = contributions.get("dotdirShellPrompts")
            && (!manifest["main"].is_string() || settings.enabled(id))
        {
            let mut entries = entries.clone();
            messages.localize(&mut entries);
            catalog.prompts.register(id, &entries);
        }
        let mut source = crate::contributions::Source::package(id, root, manifest);
        if contributions.get("dotdirViewer").is_some() && !services.provides(id, Capability::Viewer)
        {
            if let Some(groups) = source.groups.to_mut().as_object_mut() {
                groups.remove("dotdirViewer");
            }
        }
        source.restricted = TrustDeclaration::from_manifest(manifest).restricted_configurations;
        declarations.insert(id.clone(), source);
    }
    crate::contributions::register(&mut catalog, &locale, &declarations);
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
            .map(|e| e.path().join("extension.yaml"))
            .collect::<Vec<_>>();
        paths.sort();
        for path in paths {
            let Some(m) = fs::read(path)
                .ok()
                .and_then(|b| dotdir_extension_api::manifest_bytes(&b).ok())
            else {
                continue;
            };
            if m["runtime"] == "declarative"
                && dotdir_extension_api::ExtensionManifest::dotdir(m.clone()).is_ok()
                && let Some(id) = m["id"].as_str()
            {
                catalog
                    .prompts
                    .register(id, &m["contributes"]["shellPrompts"]);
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
    (extensions, catalog, services, diagnostics)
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
            manifest.contributes.actions.commands.push(ManifestCommand {
                command: format!("dotdir.view.{id}"),
                title: name.into(),
                category: Some(tr_static!("manifest-read-extension-view").into()),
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
            manifest.contributes.actions.commands.push(ManifestCommand {
                command: format!("dotdir.chat.{id}"),
                title: crate::tr!(
                    "manifest-read-extension-chat-with",
                    label = label.to_string()
                ),
                category: Some(tr_static!("manifest-read-extension-chat").into()),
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
            manifest.contributes.actions.commands.push(ManifestCommand {
                command: format!("dotdir.mcp.{id}"),
                title: crate::tr!(
                    "manifest-read-extension-inspect-definitions",
                    label = label.to_string()
                ),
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
            manifest.contributes.actions.commands.push(ManifestCommand {
                command: format!("dotdir.task.{kind}"),
                title: crate::tr!("manifest-read-extension-run-task", kind = kind.to_string()),
                category: Some(tr_static!("manifest-read-extension-tasks").into()),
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
            manifest.contributes.actions.commands.push(ManifestCommand {
                command: format!("dotdir.custom.{kind}"),
                title: name.into(),
                category: Some(tr_static!("manifest-read-extension-open-with").into()),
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
    let actions = manifest.contributes.actions.translate(
        "vscode",
        &id,
        &messages,
        &package_json["contributes"],
    );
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
        menus: actions.menus,
        trust: TrustDeclaration::from_manifest(&package_json),
        blocked_dependency,
        id,
        title: messages
            .translate(manifest.display_name.as_deref().unwrap_or(&manifest.name))
            .into(),
        version: manifest.version,
        commands: actions.commands,
        configuration_context_keys: actions.configuration_context_keys,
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

impl Extension {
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

    #[cfg(test)]
    pub fn language_for<'a>(
        &'a self,
        path: &Path,
        native_languages: &std::collections::BTreeSet<String>,
    ) -> Option<&'a str> {
        self.language_match(path, native_languages)
            .map(|(_, language)| language)
    }

    pub(crate) fn companion_language(
        &self,
        path: &Path,
        native_languages: &std::collections::BTreeSet<String>,
    ) -> Option<&str> {
        let (score, language) = self.language_match(path, native_languages)?;
        // A dedicated native implementation is selected by the provider setting.
        (score < 2 || !native_languages.contains(language_id(path))).then_some(language)
    }

    pub(crate) fn language_match(
        &self,
        path: &Path,
        native_languages: &std::collections::BTreeSet<String>,
    ) -> Option<(u8, &str)> {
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
        self.match_id(language_id(path), native_languages)
    }
    pub(crate) fn match_id<'a>(
        &self,
        language: &'a str,
        native_languages: &std::collections::BTreeSet<String>,
    ) -> Option<(u8, &'a str)> {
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
            let broad_activation = native_languages.contains(language)
                && self.activation_events.iter().any(|event| {
                    event == "onLanguage"
                        || event
                            .strip_prefix("onLanguage:")
                            .is_some_and(|id| !native_languages.contains(id))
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
            .map(|id| {
                crate::tr!(
                    "manifest-restricted-description-requires-which-is-disabled-in",
                    id = id.to_string()
                )
            })
            .or_else(|| self.trust.description.clone())
    }

    pub fn restricted_settings(&self) -> &[String] {
        &self.trust.restricted_configurations
    }

    pub(super) fn package(&self) -> CommandPackage {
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
        let adapter_root = self.catalog.vscode_adapter.clone();
        let ranges = self.ranges.clone();
        crate::lsp::Launch {
            protocol: crate::lsp::Protocol::ExtensionHost,
            name: self.title.clone(),
            script: Some(Box::new(move || adapter::program(adapter_root.as_deref()))),
            command: Box::new(move |_| {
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

                "storage": config.join("vscode-storage"),
            }),
            uri_aliases: Default::default(),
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
            crate::syntax::textmate_hint(path).map_or("plaintext", |(id, _)| id)
        }
        _ => language,
    }
}
