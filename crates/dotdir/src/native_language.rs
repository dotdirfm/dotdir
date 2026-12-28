//! Manifest-driven native language services.
//!
//! A signed native package may contribute an LSP server, its language
//! associations, the settings it consumes, URI aliases and standard-library
//! files. The desktop owns project discovery, trust and the LSP transport; it
//! does not know any provider's language or package identity.

use crate::{configuration::Catalog, extension_adapter::Settings, lsp::Launch};
use anyhow::{Context as _, Result, ensure};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone, Debug)]
pub(crate) struct Language {
    pub id: String,
    pub extensions: Vec<String>,
    pub filenames: Vec<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct Libraries {
    pub scheme: String,
    pub directory: String,
    pub list: String,
    pub read: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Primary,
    Companion,
}

#[derive(Clone, Debug)]
pub(crate) struct Service {
    pub id: String,
    pub key: String,
    pub role: Role,
    pub title: String,
    pub version: String,
    pub root: PathBuf,
    pub languages: Vec<Language>,
    companion_languages: BTreeMap<String, String>,
    file_patterns: Option<globset::GlobSet>,
    project_markers: Vec<String>,
    project_npm_dependencies: Vec<String>,
    pub provider_setting: Option<String>,
    pub executable_setting: Option<String>,
    pub settings_prefixes: Vec<String>,
    pub settings_strip: Option<String>,
    pub editor_settings: Vec<String>,
    pub excluded_settings: Vec<String>,
    pub options: Value,
    pub uri_aliases: BTreeMap<String, String>,
    pub libraries: Option<Libraries>,
    pub projected: bool,
    pub read_only_workspace: bool,
    pub serve: String,
    pub project_info: Option<String>,
    pub component_digest: Option<Value>,
    pub guest_configuration: bool,
    pub settings_from: BTreeSet<String>,
    settings_for: Vec<String>,
    pub peers: Vec<Service>,
    pub server_tool: Option<(String, String)>,
    pub server_approval: Option<crate::native_package::component::tools::Approval>,
    pub component_workspace: Option<PathBuf>,
    pub component_settings: Value,
    pub labels: Vec<dotdir_provider_api::component::LabelTarget>,
    pub binary_override: Option<PathBuf>,
    pub external_executable: Option<PathBuf>,
}

impl Service {
    #[cfg(test)]
    pub fn from_manifest(id: &str, root: &Path, manifest: &Value) -> Option<Self> {
        Self::from_manifest_all(id, root, manifest)
            .into_iter()
            .next()
    }

    pub fn from_manifest_all(id: &str, root: &Path, manifest: &Value) -> Vec<Self> {
        let contributions = contributions(manifest);
        let multiple = contributions.len() > 1;
        contributions
            .into_iter()
            .filter_map(|contribution| {
                let serve = contribution["serve"].as_str().unwrap_or("serve");
                let key = if multiple {
                    format!("{id}#{serve}")
                } else {
                    id.to_owned()
                };
                Self::from_contribution(id, key, root, manifest, contribution)
            })
            .collect()
    }

    fn from_contribution(
        id: &str,
        key: String,
        root: &Path,
        manifest: &Value,
        contribution: &Value,
    ) -> Option<Self> {
        if contribution["protocol"] != "lspV1" {
            return None;
        }
        let mut languages = languages(manifest);
        let selected: BTreeSet<&str> = contribution["languages"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if !selected.is_empty() {
            languages.retain(|language| selected.contains(language.id.as_str()));
        }
        // Companions consume the primary's source language. They need no file
        // associations and must not register as owners of framework documents.
        let companion = contribution["role"] == "companion";
        if languages.is_empty() && !companion {
            return None;
        }
        let mut companion_languages = BTreeMap::new();
        if companion {
            for id in selected {
                let wire = contribution["languageIds"][id].as_str().unwrap_or(id);
                companion_languages.insert(id.to_owned(), wire.to_owned());
            }
        }
        let strings = |value: &Value| -> Vec<String> {
            value
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        };
        let libraries = contribution.get("standardLibraries").and_then(|value| {
            Some(Libraries {
                scheme: value["scheme"].as_str()?.to_owned(),
                directory: value["directory"].as_str().unwrap_or("libs").to_owned(),
                list: value["list"]
                    .as_str()
                    .unwrap_or("list-libraries")
                    .to_owned(),
                read: value["read"].as_str().unwrap_or("read-library").to_owned(),
            })
        });
        Some(Self {
            id: id.to_owned(),
            key,
            role: if companion {
                Role::Companion
            } else {
                Role::Primary
            },
            title: manifest["displayName"]
                .as_str()
                .filter(|title| !title.trim().is_empty())
                .unwrap_or(id)
                .to_owned(),
            version: manifest["version"].as_str().unwrap_or_default().to_owned(),
            root: root.to_owned(),
            languages,
            companion_languages,
            file_patterns: file_patterns(contribution).ok()?,
            project_markers: strings(&contribution["projectMarkers"]),
            project_npm_dependencies: strings(&contribution["projectNpmDependencies"]),
            provider_setting: contribution["providerSetting"]
                .as_str()
                .filter(|setting| !setting.is_empty())
                .map(str::to_owned),
            executable_setting: contribution["executableSetting"]
                .as_str()
                .filter(|setting| !setting.is_empty())
                .map(str::to_owned),
            settings_prefixes: strings(&contribution["settings"]["prefixes"]),
            settings_strip: contribution["settings"]["stripPrefix"]
                .as_str()
                .filter(|prefix| !prefix.is_empty())
                .map(str::to_owned),
            editor_settings: strings(&contribution["settings"]["editor"]),
            excluded_settings: strings(&contribution["settings"]["exclude"]),
            options: contribution
                .get("options")
                .cloned()
                .unwrap_or_else(|| json!({})),
            uri_aliases: contribution["uriAliases"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(language, suffix)| {
                    Some((language.clone(), suffix.as_str()?.to_owned()))
                })
                .collect(),
            libraries,
            projected: manifest["dotdirNative"]["capabilities"]
                .as_array()
                .is_some_and(|capabilities| {
                    capabilities.iter().any(|cap| cap == "projectedDocuments")
                }),
            read_only_workspace: manifest["dotdirNative"]["capabilities"]
                .as_array()
                .is_some_and(|capabilities| {
                    capabilities.iter().any(|cap| cap == "readOnlyWorkspace")
                }),
            serve: contribution["serve"].as_str().unwrap_or("serve").to_owned(),
            project_info: contribution["projectInfo"]
                .as_str()
                .filter(|command| !command.is_empty())
                .map(str::to_owned),
            labels: serde_json::from_value(
                manifest["dotdirNative"]["component"]["server"]["labels"].clone(),
            )
            .unwrap_or_default(),
            settings_from: manifest["dotdirNative"]["component"]["server"]["settingsFrom"]
                .as_object()
                .into_iter()
                .flat_map(|m| m.keys().cloned())
                .collect(),
            settings_for: strings(&manifest["dotdirNative"]["component"]["server"]["settingsFor"]),
            peers: vec![],
            guest_configuration: manifest["dotdirNative"]["component"]["server"]["workspaceConfiguration"]
                == true,
            server_tool: {
                let server = &manifest["dotdirNative"]["component"]["server"];
                let tool = &server["tool"];
                tool["node"].as_str().map(|range| {
                    let name = match (
                        tool["npm"]["name"].as_str(),
                        tool["npm"]["version"].as_str(),
                    ) {
                        (Some(name), Some(version)) => format!("{name}@{version}"),
                        _ => server["binary"].as_str().unwrap_or_default().into(),
                    };
                    (name, range.to_owned())
                })
            },
            component_digest: manifest["dotdirNative"]
                .get("component")
                .map(|_| manifest["dotdirManifestSha256"].clone()),
            component_workspace: None,
            server_approval: None,
            component_settings: Value::Null,
            binary_override: None,
            external_executable: None,
        })
    }

    #[cfg(test)]
    pub fn language(&self, path: &Path) -> Option<&str> {
        let name = path.file_name()?.to_str()?;
        let lower = name.to_ascii_lowercase();
        self.languages
            .iter()
            .filter(|language| {
                language.filenames.iter().any(|file| file == name)
                    || language
                        .extensions
                        .iter()
                        .any(|suffix| lower.ends_with(&suffix.to_ascii_lowercase()))
            })
            .max_by_key(|language| {
                (
                    language.filenames.iter().any(|file| file == name),
                    language
                        .extensions
                        .iter()
                        .filter(|suffix| lower.ends_with(&suffix.to_ascii_lowercase()))
                        .map(String::len)
                        .max()
                        .unwrap_or(0),
                )
            })
            .map(|language| language.id.as_str())
    }

    pub fn supports(&self, language: &str) -> bool {
        self.languages.iter().any(|entry| entry.id == language)
    }

    pub fn binary(&self) -> Result<PathBuf> {
        if let Some(binary) = &self.binary_override {
            ensure!(
                binary.is_file(),
                "Language server missing at {}",
                binary.display()
            );
            return Ok(binary.clone());
        }
        if self.projected {
            crate::native_package::projected_binary(&self.root, &self.id, &self.version)
        } else {
            crate::native_package::language_binary(&self.root, &self.id)
        }
    }

    pub fn launch(&self, root: Option<PathBuf>) -> Launch {
        let service = self.clone();
        let uri_aliases = if root.is_none() {
            self.uri_aliases.clone()
        } else {
            Default::default()
        };
        let mut options = self.options.clone();
        if self.id == "dotdirfm.toml" {
            // Taplo caches catalog and schema downloads on disk when this is
            // set. It shares DotDir's SchemaStore directory with the other
            // language services.
            let cache_path = crate::schema_store::Store::default().root().join("taplo");
            let _ = std::fs::create_dir_all(&cache_path);
            options["cachePath"] = json!(cache_path.to_string_lossy());
        }
        Launch {
            protocol: crate::lsp::Protocol::Standard,
            name: self.title.clone(),
            script: None,
            command: Box::new(move |context| {
                if let Some(digest) = &service.component_digest {
                    return crate::native_package::component::launch(&service, digest, context);
                }
                let binary = service.binary()?;
                let mut command = crate::native_package::worker_command(&binary);
                command.args([dotdir_language_protocol::PROTOCOL, &service.serve]);
                if let Some(root) = &root {
                    command.arg(root);
                }
                if let Some(executable) = &service.external_executable {
                    command.env(dotdir_language_protocol::EXECUTABLE_ENV, executable);
                }
                Ok(command)
            }),
            options,
            uri_aliases,
        }
    }

    pub fn for_project(
        &self,
        catalog: &Catalog,
        settings: &Settings,
        root: &Path,
        language: &str,
    ) -> Self {
        let mut service = self.clone();
        let component = self.component_digest.is_some();
        if let Some(key) = &self.executable_setting {
            service.external_executable = catalog
                .runtime_value(
                    key,
                    settings,
                    (!component).then_some(root),
                    Some(language),
                    true,
                )
                .and_then(|v| v.as_str().map(PathBuf::from))
                .filter(|p| !p.as_os_str().is_empty());
        }
        if component {
            service.configure(catalog, settings, root);
        }
        service
    }

    fn scope(&mut self, catalog: &Catalog, settings: &Settings, root: &Path) {
        self.component_workspace = Some(root.to_owned());
        self.server_approval = settings.component_servers.get(&self.id).cloned();
        self.component_settings = self.preferences(catalog, settings, root);
        self.peers.clear();
    }

    /// Build a single-hop plan for this trusted root. Never recursively activate servers.
    pub fn configure(&mut self, catalog: &Catalog, settings: &Settings, root: &Path) {
        self.scope(catalog, settings, root);
        for id in &self.settings_from {
            let Some(source) = catalog.native_languages.get(id) else {
                continue;
            };
            if id == &self.id
                || source.id != *id
                || !settings.enabled(id)
                || source.component_digest.is_none()
                || !source.settings_for.contains(&self.id)
                || (source.has_project_markers() && !source.matches_root(root))
            {
                continue;
            }
            let mut peer = source.clone();
            peer.scope(catalog, settings, root);
            self.peers.push(peer);
        }
    }

    pub(crate) fn configuration_input(&self) -> Value {
        json!([
            self.component_digest,
            self.component_settings,
            self.peers
                .iter()
                .map(|p| (&p.id, &p.component_digest, &p.component_settings))
                .collect::<Vec<_>>()
        ])
    }

    fn matches_root(&self, root: &Path) -> bool {
        self.project_markers
            .iter()
            .any(|name| root.join(name).is_file())
            || (!self.project_npm_dependencies.is_empty()
                && self.matches_package(&root.join("package.json")))
    }

    pub fn has_project_markers(&self) -> bool {
        !self.project_markers.is_empty() || !self.project_npm_dependencies.is_empty()
    }

    /// Check only ancestors. The server owns discovery inside a trusted project.
    pub fn companion_root(&self, file: &Path, trusted: impl Fn(&Path) -> bool) -> Option<PathBuf> {
        let mut check_package = !self.project_npm_dependencies.is_empty();
        for dir in file.parent()?.ancestors() {
            if self
                .project_markers
                .iter()
                .any(|name| dir.join(name).is_file())
            {
                return trusted(dir).then(|| dir.to_owned());
            }
            // Only the nearest package owns dependency declarations. A sibling
            // workspace must not inherit dependencies from the monorepo root.
            if !check_package {
                continue;
            }
            let package = dir.join("package.json");
            if package.symlink_metadata().is_ok() {
                check_package = false;
                if !trusted(dir) {
                    return None;
                }
                if self.matches_package(&package) {
                    return Some(dir.to_owned());
                }
            }
        }
        None
    }

    fn matches_package(&self, package: &Path) -> bool {
        let Ok(bytes) = crate::native_package::bytes(package, 256 * 1024) else {
            return false;
        };
        let Ok(manifest) = serde_json::from_slice::<Value>(&bytes) else {
            return false;
        };
        [
            "dependencies",
            "devDependencies",
            "peerDependencies",
            "optionalDependencies",
        ]
        .iter()
        .any(|section| {
            self.project_npm_dependencies.iter().any(|name| {
                manifest[*section][name]
                    .as_str()
                    .is_some_and(|version| !version.is_empty())
            })
        })
    }

    pub fn preferences(&self, catalog: &Catalog, settings: &Settings, root: &Path) -> Value {
        let workspace = settings.workspace_layer(root);
        let keys = catalog
            .defaults
            .keys()
            .chain(settings.configuration.keys())
            .chain(workspace.iter().flat_map(|map| map.keys()))
            .collect::<BTreeSet<_>>();
        let editor = self
            .editor_settings
            .iter()
            .map(|setting| format!("editor.{setting}"))
            .collect::<BTreeSet<_>>();
        let mut result = json!({});
        for key in keys {
            if self.component_digest.is_some()
                && self.executable_setting.as_ref().is_some_and(|path| {
                    path == key
                        || path.starts_with(&format!("{key}."))
                        || key.starts_with(&format!("{path}."))
                })
            {
                continue;
            }
            if self
                .excluded_settings
                .iter()
                .any(|excluded| key == excluded)
                || (!self
                    .settings_prefixes
                    .iter()
                    .any(|prefix| key.starts_with(prefix))
                    && !editor.contains(key))
            {
                continue;
            }
            let Some(value) = catalog.runtime_value(key, settings, Some(root), None, true) else {
                continue;
            };
            let mut target = &mut result;
            for part in key.split('.') {
                if !target.is_object() {
                    *target = json!({});
                }
                target = target
                    .as_object_mut()
                    .unwrap()
                    .entry(part)
                    .or_insert(Value::Null);
            }
            *target = value;
        }
        if let Some(prefix) = &self.settings_strip {
            let mut value = result;
            for part in prefix.split('.').filter(|part| !part.is_empty()) {
                value = value.get(part).cloned().unwrap_or_else(|| json!({}));
            }
            result = value;
        }
        result
    }

    fn run(&self, arguments: &[&str]) -> Result<Vec<u8>> {
        let binary = self.binary()?;
        let output = crate::native_package::worker_command(&binary)
            .args([dotdir_language_protocol::PROTOCOL])
            .args(arguments)
            .output()
            .with_context(|| {
                crate::tr!(
                    "native-language-run-cannot-run",
                    name = self.title.to_string()
                )
            })?;
        ensure!(
            output.status.success(),
            "{} failed: {}",
            self.title,
            String::from_utf8_lossy(&output.stderr).trim()
        );
        Ok(output.stdout)
    }

    pub fn library_list(&self) -> Result<Vec<u8>> {
        let libraries = self
            .libraries
            .as_ref()
            .context("Missing standard libraries")?;
        self.run(&[&libraries.list])
    }

    pub fn library_read(&self, name: &str) -> Result<Vec<u8>> {
        let libraries = self
            .libraries
            .as_ref()
            .context("Missing standard libraries")?;
        self.run(&[&libraries.read, name])
    }
}

pub(crate) fn languages(manifest: &Value) -> Vec<Language> {
    manifest["contributes"]["languages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|language| {
            Some(Language {
                id: language["id"].as_str()?.to_owned(),
                extensions: language["extensions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
                filenames: language["filenames"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect(),
            })
        })
        .collect()
}

pub(crate) fn contributions(manifest: &Value) -> Vec<&Value> {
    let contributes = &manifest["contributes"];
    contributes["languageServices"]
        .as_array()
        .filter(|services| !services.is_empty())
        .map(|services| services.iter().collect())
        .or_else(|| {
            contributes
                .get("languageService")
                .filter(|service| service.is_object())
                .map(|service| vec![service])
        })
        .unwrap_or_default()
}

pub(crate) fn validate_all(manifest: &Value) -> Result<()> {
    ensure!(
        manifest["contributes"].get("languageService").is_none()
            || manifest["contributes"].get("languageServices").is_none(),
        "Ambiguous native language services"
    );
    let services = contributions(manifest);
    ensure!(!services.is_empty(), "Missing native language service");
    let mut serves = BTreeSet::new();
    for service in services {
        validate(service)?;
        ensure!(
            serves.insert(service["serve"].as_str().unwrap_or("serve")),
            "Duplicate native language service entrypoint"
        );
    }
    Ok(())
}

fn file_patterns(value: &Value) -> Result<Option<globset::GlobSet>> {
    let Some(patterns) = value.get("filePatterns") else {
        return Ok(None);
    };
    let items = patterns.as_array().context("Expected file patterns")?;
    ensure!(
        value["role"] == "companion" && (1..=32).contains(&items.len()),
        "Expected 1 to 32 companion filename patterns"
    );
    let mut builder = globset::GlobSetBuilder::new();
    for item in items {
        let name = item.as_str().context("Expected filename pattern")?;
        ensure!(
            !name.is_empty() && name.len() <= 256 && !name.contains(['/', '\\', ':', '\0']),
            "Expected a basename pattern"
        );
        builder.add(
            globset::GlobBuilder::new(name)
                .case_insensitive(true)
                .build()?,
        );
    }
    Ok(Some(builder.build()?))
}

pub(crate) fn validate(value: &Value) -> Result<()> {
    file_patterns(value)?;
    ensure!(
        value["protocol"] == "lspV1" && value.is_object(),
        "Invalid native language service protocol"
    );
    if let Some(role) = value.get("role") {
        ensure!(
            matches!(role.as_str(), Some("primary" | "companion")),
            "Invalid native language service role"
        );
    }
    ensure!(
        value.get("options").is_none_or(Value::is_object),
        "Invalid native language service options"
    );
    ensure!(
        value["languages"].as_array().is_some_and(|languages| {
            !languages.is_empty()
                && languages
                    .iter()
                    .all(|language| language.as_str().is_some_and(|id| !id.is_empty()))
        }),
        "Invalid native language list"
    );
    if let Some(ids) = value.get("languageIds") {
        ensure!(
            value["role"] == "companion"
                && ids.as_object().is_some_and(|ids| {
                    ids.iter().all(|(from, to)| {
                        value["languages"]
                            .as_array()
                            .is_some_and(|ls| ls.iter().any(|id| id == from))
                            && to.as_str().is_some_and(|id| {
                                !id.is_empty()
                                    && id.len() <= 128
                                    && !id.contains(char::is_whitespace)
                            })
                    })
                }),
            "Expected companion language ID mappings for declared languages"
        );
    }
    if let Some(markers) = value.get("projectMarkers") {
        ensure!(
            value["role"] == "companion"
                && markers
                    .as_array()
                    .is_some_and(|files| (1..=16).contains(&files.len())
                        && files.iter().all(|f| f
                            .as_str()
                            .is_some_and(|name| Path::new(name).file_name()
                                == Some(name.as_ref())
                                && !name.contains(['/', '\\', ':', '\0'])))),
            "Expected literal companion marker filenames"
        );
    }
    if let Some(packages) = value.get("projectNpmDependencies") {
        ensure!(
            value["role"] == "companion"
                && packages.as_array().is_some_and(|names| {
                    (1..=16).contains(&names.len())
                        && names.iter().all(|entry| {
                            entry.as_str().is_some_and(|name| {
                                !name.is_empty()
                                    && name.len() <= 214
                                    && name
                                        .bytes()
                                        .all(|b| b.is_ascii_alphanumeric() || b"-_.@/".contains(&b))
                            })
                        })
                }),
            "Expected literal companion npm dependency names"
        );
    }
    for key in ["providerSetting", "executableSetting"] {
        if let Some(setting) = value.get(key) {
            ensure!(
                setting.as_str().is_some_and(|setting| !setting.is_empty()),
                "Invalid native language setting"
            );
        }
    }
    for key in ["prefixes", "editor", "exclude"] {
        if let Some(values) = value["settings"].get(key) {
            ensure!(
                values.as_array().is_some_and(|values| {
                    values
                        .iter()
                        .all(|value| value.as_str().is_some_and(|value| !value.is_empty()))
                }),
                "Invalid native language settings"
            );
        }
    }
    if let Some(strip) = value["settings"].get("stripPrefix") {
        ensure!(
            strip.as_str().is_some_and(|strip| !strip.is_empty()),
            "Invalid native language settings"
        );
    }
    if let Some(aliases) = value.get("uriAliases") {
        ensure!(
            aliases.as_object().is_some_and(|aliases| {
                !aliases.is_empty()
                    && aliases.iter().all(|(language, suffix)| {
                        !language.is_empty()
                            && suffix.as_str().is_some_and(|suffix| {
                                !suffix.is_empty() && !suffix.starts_with('.')
                            })
                    })
            }),
            "Invalid native URI aliases"
        );
    }
    if let Some(libraries) = value.get("standardLibraries") {
        ensure!(
            ["scheme", "list", "read"].iter().all(|key| {
                libraries[*key]
                    .as_str()
                    .is_some_and(|value| !value.is_empty())
            }),
            "Invalid standard library commands"
        );
        ensure!(
            libraries
                .get("directory")
                .is_none_or(|directory| directory.as_str().is_some_and(|dir| !dir.is_empty())),
            "Invalid standard library directory"
        );
    }
    Ok(())
}

#[derive(Default, Clone, Debug)]
pub(crate) struct Registry {
    services: Vec<Service>,
}

impl Registry {
    #[cfg(test)]
    pub(crate) fn test(services: Vec<Service>) -> Self {
        Self { services }
    }

    pub fn collect(registry: &crate::native_package::Services) -> Self {
        use crate::native_package::Capability;
        let services = [Capability::Language, Capability::ProjectedDocuments]
            .into_iter()
            .flat_map(|role| registry.matching(role))
            .flat_map(|(service, manifest)| {
                Service::from_manifest_all(&service.id, &service.root, manifest)
            })
            .collect();
        Self { services }
    }

    fn matches<'a>(
        &'a self,
        path: &Path,
        role: Role,
    ) -> Vec<(&'a Service, &'a str, (bool, usize))> {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            return vec![];
        };
        let lower = name.to_ascii_lowercase();
        self.services
            .iter()
            .filter(|service| service.role == role)
            .filter_map(|service| {
                let (language, score) = service
                    .languages
                    .iter()
                    .filter_map(|language| {
                        let filename = language.filenames.iter().any(|file| file == name);
                        let extension = language
                            .extensions
                            .iter()
                            .filter(|suffix| lower.ends_with(&suffix.to_ascii_lowercase()))
                            .map(String::len)
                            .max()
                            .unwrap_or(0);
                        (filename || extension > 0).then_some((language, (filename, extension)))
                    })
                    .max_by_key(|(_, score)| *score)?;
                Some((service, language.id.as_str(), score))
            })
            .collect()
    }

    pub fn language(&self, path: &Path) -> Option<(&Service, &str)> {
        self.matches(path, Role::Primary)
            .into_iter()
            .max_by_key(|(_, _, score)| *score)
            .map(|(service, language, _)| (service, language))
    }

    pub fn companions(&self, source_language: &str, path: &Path) -> Vec<(&Service, &str)> {
        self.services
            .iter()
            .filter_map(|service| {
                let language = service.companion_languages.get(source_language)?;
                if let Some(patterns) = &service.file_patterns
                    && !patterns.is_match(path.file_name()?)
                {
                    return None;
                }
                Some((service, language.as_str()))
            })
            .collect()
    }

    pub fn by_id<'a>(&'a self, language: &'a str) -> Option<(&'a Service, &'a str)> {
        self.services
            .iter()
            .filter(|service| service.role == Role::Primary)
            .find(|service| service.supports(language))
            .map(|service| (service, language))
    }

    pub fn get(&self, id: &str) -> Option<&Service> {
        self.services
            .iter()
            .find(|service| service.key == id || service.id == id)
    }

    pub fn projected(&self) -> Option<&Service> {
        self.services.iter().find(|service| service.projected)
    }

    pub fn languages(&self) -> BTreeSet<String> {
        self.services
            .iter()
            .filter(|service| service.role == Role::Primary)
            .flat_map(|service| service.languages.iter().map(|language| language.id.clone()))
            .collect()
    }

    pub fn library_services(&self) -> impl Iterator<Item = &Service> {
        self.services
            .iter()
            .filter(|service| service.libraries.is_some())
    }

    pub(crate) fn library_mounts(&self) -> Vec<crate::filesystems::LibraryMount> {
        self.library_services()
            .filter_map(|service| {
                let libraries = service.libraries.as_ref()?;
                Some(crate::filesystems::LibraryMount {
                    scheme: libraries.scheme.clone(),
                    directory: libraries.directory.clone(),
                    source: Arc::new(service.clone()),
                })
            })
            .collect()
    }
}

impl crate::filesystems::LibrarySource for Service {
    fn list(&self) -> Result<Vec<u8>> {
        self.library_list()
    }

    fn read(&self, name: &str) -> Result<Vec<u8>> {
        self.library_read(name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Auto,
    Native,
    External,
    Disabled,
}

impl Mode {
    pub fn for_document(self, projected: bool) -> Self {
        if projected && self == Self::Auto {
            Self::Native
        } else {
            self
        }
    }

    pub fn external<T>(self, find: impl FnOnce() -> Option<T>) -> Result<Option<T>, &'static str> {
        match self {
            Self::Auto => Ok(find()),
            Self::Native => Ok(None),
            Self::External => find()
                .map(Some)
                .ok_or("No matching language extension enabled. Install or enable one in F11."),
            Self::Disabled => Err(tr_static!(
                "native-language-external-language-services-disabled"
            )),
        }
    }
}

pub struct Selection {
    pub root: PathBuf,
    pub language: String,
    pub trusted: bool,
    pub mode: Mode,
    setting: Option<String>,
}

impl Selection {
    pub fn load(
        root: &Path,
        language: &str,
        trusted: bool,
        catalog: &Catalog,
        settings: &mut Settings,
        service: &Service,
    ) -> Self {
        if trusted
            && !settings.project_layers.contains_key(root)
            && let Ok(values) = crate::project_settings::read(root)
        {
            settings.project_layers.insert(root.to_owned(), values);
        }
        let mut selection = Self {
            root: root.into(),
            language: language.into(),
            trusted,
            mode: Mode::Auto,
            setting: service.provider_setting.clone(),
        };
        selection.mode = selection.configured(catalog, settings);
        selection
    }

    pub fn configured(&self, catalog: &Catalog, settings: &Settings) -> Mode {
        let Some(setting) = self.setting.as_deref() else {
            return Mode::Auto;
        };
        let value = catalog.runtime_value(
            setting,
            settings,
            Some(&self.root),
            Some(&self.language),
            self.trusted,
        );
        match value.as_ref().and_then(Value::as_str) {
            Some("native" | "bundled") => Mode::Native,
            Some("external") => Mode::External,
            Some("disabled") => Mode::Disabled,
            _ => Mode::Auto,
        }
    }
}

#[cfg(test)]
impl Service {
    pub(crate) fn test(binary: PathBuf) -> Self {
        Self {
            id: "dotdirfm.typescript".into(),
            key: "dotdirfm.typescript".into(),
            role: Role::Primary,
            title: "TypeScript".into(),
            version: "1.0.0".into(),
            root: PathBuf::new(),
            languages: [
                "javascript",
                "javascriptreact",
                "typescript",
                "typescriptreact",
            ]
            .into_iter()
            .map(|id| Language {
                id: id.into(),
                extensions: match id {
                    "javascript" => vec![".js".into(), ".mjs".into(), ".cjs".into()],
                    "javascriptreact" => vec![".jsx".into()],
                    "typescript" => vec![".ts".into(), ".mts".into(), ".cts".into()],
                    _ => vec![".tsx".into()],
                },
                filenames: vec![],
            })
            .collect(),
            companion_languages: BTreeMap::new(),
            file_patterns: None,
            project_markers: vec![],
            project_npm_dependencies: vec![],
            provider_setting: Some("editor.typescriptProvider".into()),
            executable_setting: None,
            settings_prefixes: ["js/ts.", "typescript.", "javascript."]
                .into_iter()
                .map(str::to_owned)
                .collect(),
            settings_strip: None,
            editor_settings: ["tabSize", "insertSpaces"]
                .into_iter()
                .map(str::to_owned)
                .collect(),
            excluded_settings: Vec::new(),
            options: json!({}),
            uri_aliases: [
                ("javascript", "js"),
                ("javascriptreact", "jsx"),
                ("typescript", "ts"),
                ("typescriptreact", "tsx"),
            ]
            .into_iter()
            .map(|(language, suffix)| (language.into(), suffix.into()))
            .collect(),
            libraries: Some(Libraries {
                scheme: "bundled".into(),
                directory: "libs".into(),
                list: "list-libraries".into(),
                read: "read-library".into(),
            }),
            projected: true,
            read_only_workspace: true,
            serve: "serve".into(),
            project_info: Some("custom/projectInfo".into()),
            guest_configuration: false,
            server_tool: None,
            component_digest: None,
            labels: vec![],
            settings_from: Default::default(),
            settings_for: vec![],
            peers: vec![],
            component_workspace: None,
            server_approval: None,
            component_settings: Value::Null,
            binary_override: Some(binary),
            external_executable: None,
        }
    }

    pub(crate) fn test_for_app(app: &Path) -> Self {
        Self::test(app.with_file_name(format!("dotdir-typescript{}", std::env::consts::EXE_SUFFIX)))
    }
}

#[cfg(test)]
pub(crate) fn test_registry() -> Registry {
    Registry {
        services: vec![Service::test(PathBuf::new())],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest() -> Value {
        json!({
            "displayName": "Fixture Language","dotdirManifestSha256":"fixture",
            "version": "1.0.0",
            "dotdirNative": {"protocol": 1, "capabilities": ["projectedDocuments","standardLibraries","readOnlyWorkspace"]},
            "contributes": {
                "languages": [{"id": "fixture", "extensions": [".fx"]}],
                "languageService": {
                    "protocol": "lspV1",
                    "languages": ["fixture"],
                    "providerSetting": "fixture.provider",
                    "executableSetting": "fixture.executable",
                    "settings": {"prefixes": ["fixture."], "editor": ["tabSize"], "exclude": ["fixture.clientOnly"]},
                    "uriAliases": {"fixture": "fx"},
                    "standardLibraries": {"scheme": "fixture-libs", "list": "list-libraries", "read": "read-library"},
                    "serve": "serve"
                }
            }
        })
    }

    #[test]
    fn parses_multiple_language_services_and_companions() {
        let manifest = json!({
            "displayName": "JSON",
            "version": "1.0.0",
            "dotdirNative": {"protocol": 1, "capabilities": ["language"]},
            "contributes": {
                "languages": [
                    {"id": "json", "extensions": [".json"]},
                    {"id": "json5", "extensions": [".json5"]}
                ],
                "languageServices": [
                    {
                        "protocol": "lspV1",
                        "languages": ["json"],
                        "role": "companion",
                        "serve": "serve-json",
                        "settings": {"prefixes": ["json."], "stripPrefix": "json"}
                    },
                    {
                        "protocol": "lspV1",
                        "languages": ["json5"],
                        "serve": "serve-json5"
                    }
                ]
            }
        });
        let services = Service::from_manifest_all("dotdirfm.json", Path::new("/tmp"), &manifest);
        assert_eq!(services.len(), 2);
        assert_eq!(services[0].key, "dotdirfm.json#serve-json");
        assert_eq!(services[0].role, Role::Companion);
        assert_eq!(services[0].languages[0].id, "json");
        assert_eq!(services[0].settings_strip.as_deref(), Some("json"));
        assert_eq!(services[1].key, "dotdirfm.json#serve-json5");
        assert_eq!(services[1].role, Role::Primary);
        assert_eq!(services[1].languages[0].id, "json5");
        validate_all(&manifest).unwrap();
    }

    #[test]
    fn registry_keeps_companions_out_of_primary_selection() {
        let mut manifest = manifest();
        manifest["contributes"]["languageService"]["role"] = json!("primary");
        let primary =
            Service::from_manifest("example.fixture", Path::new("/tmp"), &manifest).unwrap();
        let mut companion_manifest = manifest.clone();
        companion_manifest["contributes"]["languageService"]["role"] = json!("companion");
        let mut companion =
            Service::from_manifest("example.companion", Path::new("/tmp"), &companion_manifest)
                .unwrap();
        companion.languages = vec![Language {
            id: "fixture".into(),
            extensions: vec![".fx".into()],
            filenames: vec!["fixture.fx".into()],
        }];
        let registry = Registry::test(vec![primary, companion]);
        assert_eq!(
            registry
                .language(Path::new("fixture.fx"))
                .map(|(s, _)| s.id.as_str()),
            Some("example.fixture")
        );
        assert_eq!(
            registry
                .companions("fixture", Path::new("source"))
                .iter()
                .map(|(s, _)| s.id.as_str())
                .collect::<Vec<_>>(),
            ["example.companion"]
        );
    }

    #[test]
    fn biome_companion_obeys_project_boundaries_and_user_override() -> Result<()> {
        let manifest = dotdir_extension_api::manifest_str(include_str!(
            "../../../extensions/marketplace/biome/extension.yaml"
        ))?;
        validate_all(&manifest)?;
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let package = root.join("web");
        std::fs::create_dir(&package)?;
        let file = package.join("index.ts");
        let service = Service::from_manifest("dotdirfm.biome", root, &manifest).unwrap();
        let registry = Registry::test(vec![service]);
        assert!(registry.language(&file).is_none());
        assert!(registry.companions("rust", &file).is_empty());
        assert_eq!(registry.companions("vue", &file)[0].1, "vuejs");
        let service = registry.companions("typescript", &file)[0].0;
        std::fs::write(
            root.join("package.json"),
            r#"{"devDependencies":{"@biomejs/biome":"2"}}"#,
        )?;
        std::fs::write(package.join("package.json"), "{}")?;
        assert!(service.companion_root(&file, |_| true).is_none());
        std::fs::write(root.join("biome.jsonc"), "{}")?;
        assert_eq!(
            service.companion_root(&file, |_| true).as_deref(),
            Some(root)
        );
        std::fs::write(package.join("biome.json"), "{}")?;
        assert_eq!(
            service.companion_root(&file, |_| true),
            Some(package.clone())
        );
        assert!(service.companion_root(&file, |_| false).is_none());
        let mut settings = Settings::default();
        settings
            .configuration
            .insert("biome.server.path".into(), json!(root.join("bin/biome")));
        let prepared = service.for_project(&Catalog::builtin(), &settings, &package, "typescript");
        assert_eq!(prepared.external_executable, Some(root.join("bin/biome")));
        assert!(
            Registry::default()
                .companions("typescript", &file)
                .is_empty()
        );
        Ok(())
    }

    #[test]
    fn marketplace_companions_are_scoped_and_removed_with_their_registration() -> Result<()> {
        let mut services = vec![];
        for bytes in [
            include_bytes!("../../../extensions/marketplace/emmet/extension.yaml").as_slice(),
            include_bytes!("../../../extensions/marketplace/docker-compose/extension.yaml")
                .as_slice(),
        ] {
            let manifest = dotdir_extension_api::manifest_bytes(bytes)?;
            validate_all(&manifest)?;
            services.extend(Service::from_manifest_all(
                "demo.companion",
                Path::new("/tmp"),
                &manifest,
            ));
        }
        let registry = Registry::test(services);
        for name in [
            "compose.yaml",
            "app/docker-compose.yml",
            "compose.dev.yaml",
            "docker-compose.override.yml",
        ] {
            let path = Path::new(name);
            assert_eq!(registry.companions("yaml", path).len(), 1);
            assert!(registry.language(path).is_none());
            assert!(Registry::default().companions("yaml", path).is_empty());
        }
        for name in ["config.yaml", "foo-compose.yml", "compose.yaml.bak"] {
            assert!(registry.companions("yaml", Path::new(name)).is_empty());
        }
        for language in ["html", "css", "less", "scss"] {
            assert_eq!(registry.companions(language, Path::new("file")).len(), 1);
        }
        assert!(
            registry
                .companions("rust", Path::new("compose.yaml"))
                .is_empty()
        );
        for patterns in [json!([]), json!(["../*"]), json!(["["]), json!([false])] {
            assert!(file_patterns(&json!({"role":"companion","filePatterns":patterns})).is_err());
        }
        Ok(())
    }

    #[test]
    fn companions_follow_the_original_language_without_claiming_files() -> Result<()> {
        let mut manifest = dotdir_extension_api::manifest_str(include_str!(
            "../../../extensions/marketplace/tailwindcss/extension.yaml"
        ))?;
        validate_all(&manifest)?;
        let service =
            Service::from_manifest("example.companion", Path::new("/tmp"), &manifest).unwrap();
        let registry = Registry::test(vec![service]);
        for id in [
            "javascriptreact",
            "typescriptreact",
            "svelte",
            "vue",
            "astro",
            "html",
            "css",
        ] {
            let matches = registry.companions(id, Path::new("source"));
            assert_eq!(matches.len(), 1);
            assert_eq!(matches[0].1, id);
            assert!(registry.by_id(id).is_none());
        }
        assert!(registry.language(Path::new("Page.tsx")).is_none());
        assert!(
            registry
                .companions("plaintext", Path::new("source"))
                .is_empty()
        );
        manifest["contributes"]["languageService"]["languageIds"] = json!({"astro": "html"});
        validate_all(&manifest)?;
        let mapped =
            Service::from_manifest("example.mapped", Path::new("/tmp"), &manifest).unwrap();
        let registry = Registry::test(vec![mapped]);
        assert_eq!(
            registry.companions("astro", Path::new("source"))[0].1,
            "html"
        );
        manifest["contributes"]["languageService"]["languageIds"] = json!({"rust": "html"});
        assert!(validate_all(&manifest).is_err());
        Ok(())
    }

    #[test]
    fn peer_settings_require_reciprocal_opt_in_and_the_exact_project() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        let mut settings = Settings::default();
        settings.enabled.push("demo.sender".into());
        let make = |id: &str, server: Value| {
            let mut m = manifest();
            m["dotdirNative"]["component"] = json!({"server":server});
            Service::from_manifest(id, root, &m).unwrap()
        };
        let mut target = make(
            "demo.target",
            json!({"settingsFrom":{"demo.sender":{"workspace":["fixture.color"]},"demo.absent":{"workspace":["fixture.color"]}}}),
        );
        let mut catalog = Catalog::builtin();
        let mut sender = make("demo.sender", json!({"settingsFor":["demo.other"]}));
        catalog.native_languages = Registry::test(vec![sender.clone()]);
        target.configure(&catalog, &settings, root);
        assert!(target.peers.is_empty());
        sender.settings_for.push(target.id.clone());
        sender.project_markers.push("fixture.config".into());
        catalog.native_languages = Registry::test(vec![sender]);
        target.configure(&catalog, &settings, root);
        assert!(target.peers.is_empty());
        std::fs::write(root.join("fixture.config"), "").unwrap();
        target.configure(&catalog, &settings, root);
        assert_eq!(target.peers.len(), 1);
        assert!(target.peers[0].peers.is_empty());
        target.configure(&catalog, &settings, &root.join("subproject"));
        assert!(target.peers.is_empty());
    }

    #[test]
    fn settings_can_strip_their_namespace() {
        let temp = tempfile::tempdir().unwrap();
        let catalog = Catalog::builtin();
        let mut settings = Settings::default();
        settings.configuration.insert(
            "fixture.schemas".into(),
            json!({"https://example.com/schema.json": "*.fx"}),
        );
        let mut manifest = manifest();
        manifest["contributes"]["languageService"]["settings"] =
            json!({"prefixes": ["fixture."], "stripPrefix": "fixture"});
        let service = Service::from_manifest("example.fixture", temp.path(), &manifest).unwrap();
        let values = service.preferences(&catalog, &settings, temp.path());
        assert!(values.get("schemas").is_some(), "{values}");
        assert!(values.get("fixture").is_none(), "{values}");
    }

    #[test]
    fn parses_a_native_language_service() {
        let service = Service::from_manifest("example.fixture", Path::new("/tmp"), &manifest())
            .expect("language service");
        assert_eq!(service.language(Path::new("file.fx")), Some("fixture"));
        assert!(service.projected);
        assert_eq!(service.uri_aliases["fixture"], "fx");
        assert_eq!(
            service.executable_setting.as_deref(),
            Some("fixture.executable")
        );
        assert_eq!(service.settings_prefixes, ["fixture."]);
        assert_eq!(service.editor_settings, ["tabSize"]);
        assert_eq!(service.excluded_settings, ["fixture.clientOnly"]);
        assert!(service.libraries.is_some());
        validate(&manifest()["contributes"]["languageService"]).unwrap();
    }

    #[test]
    fn rejects_invalid_contributions() {
        let mut value = manifest()["contributes"]["languageService"].clone();
        value["protocol"] = json!("other");
        assert!(validate(&value).is_err());
        let mut value = manifest()["contributes"]["languageService"].clone();
        value["languages"] = json!([]);
        assert!(validate(&value).is_err());
        let mut value = manifest()["contributes"]["languageService"].clone();
        value["uriAliases"] = json!({"fixture": ".fx"});
        assert!(validate(&value).is_err());
    }

    #[test]
    fn discovery_registers_the_rust_service() {
        let directory = tempfile::tempdir().unwrap();
        use ring::signature::{Ed25519KeyPair, KeyPair};
        let root = directory.path().join("rust/extension");
        std::fs::create_dir_all(&root).unwrap();
        let mut manifest = crate::native_package::inventory_fixture(include_str!(
            "../../../extensions/marketplace/rust/extension.yaml"
        ))
        .unwrap();
        // This fixture isolates language registration from the grammar package.
        manifest
            .as_object_mut()
            .unwrap()
            .remove("dotdirDependencies");
        let target = crate::open_vsx::target_platform().unwrap();
        manifest["dotdirNative"]["platforms"][target] = "0".repeat(64).into();
        let pair = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        crate::native_package::sign_fixture(&root, &manifest, &pair).unwrap();
        crate::native_package::FIXTURE_KEY
            .with(|key| *key.borrow_mut() = Some(pair.public_key().as_ref().to_vec()));
        let settings = Settings {
            enabled: vec!["dotdirfm.rust".into()],
            ..Default::default()
        };
        let (extensions, catalog) =
            crate::extension_adapter::discover_with_catalog(directory.path(), &settings);
        assert!(extensions.is_empty());
        crate::native_package::FIXTURE_KEY.with(|k| *k.borrow_mut() = None);
        let (service, language) = catalog
            .native_languages
            .language(Path::new("src/main.rs"))
            .expect("Rust language service");
        assert_eq!(service.id, "dotdirfm.rust");
        assert_eq!(language, "rust");
        assert!(catalog.properties.contains_key("editor.rustProvider"));
        assert!(catalog.properties.contains_key("rust-analyzer.server.path"));
    }

    #[test]
    fn registry_collects_the_rust_manifest() {
        let temp = tempfile::tempdir().unwrap();
        let mut manifest = dotdir_extension_api::manifest_str(include_str!(
            "../../../extensions/marketplace/rust/extension.yaml"
        ))
        .unwrap();
        manifest["dotdirNative"] = manifest["native"].clone();
        manifest["dotdirManifestSha256"] = "fixture".into();
        let mut packages = crate::extension_inventory::Packages::new();
        packages.insert(
            "dotdirfm.rust".into(),
            (
                crate::extension_inventory::version_key("1.0.0"),
                temp.path().to_owned(),
                manifest,
            ),
        );
        let settings = Settings {
            enabled: vec!["dotdirfm.rust".into()],
            ..Default::default()
        };
        let registry = Registry::collect(&crate::native_package::Services::from_packages(
            temp.path(),
            &packages,
            &settings.enabled,
            |e| panic!("{e}"),
        ));
        let (service, language) = registry.language(Path::new("src/main.rs")).expect("Rust");
        assert_eq!(service.id, "dotdirfm.rust");
        assert_eq!(language, "rust");
        assert_eq!(
            service.executable_setting.as_deref(),
            Some("rust-analyzer.server.path")
        );
        assert!(!service.read_only_workspace);
    }

    #[test]
    fn registry_collects_enabled_packages() {
        let temp = tempfile::tempdir().unwrap();
        let mut packages = crate::extension_inventory::Packages::new();
        packages.insert(
            "example.fixture".into(),
            (
                crate::extension_inventory::version_key("1.0.0"),
                temp.path().to_owned(),
                manifest(),
            ),
        );
        let registry = Registry::collect(&crate::native_package::Services::from_packages(
            temp.path(),
            &packages,
            &[],
            |e| panic!("{e}"),
        ));
        assert_eq!(
            registry.language(Path::new("file.fx")).map(|(_, id)| id),
            Some("fixture")
        );
        assert!(registry.by_id("fixture").is_some());
        assert_eq!(registry.library_services().count(), 1);
        crate::native_package::set_disabled(temp.path(), "example.fixture", true).unwrap();
        assert!(
            Registry::collect(&crate::native_package::Services::from_packages(
                temp.path(),
                &packages,
                &[],
                |e| panic!("{e}")
            ))
            .by_id("fixture")
            .is_none()
        );
    }

    #[test]
    fn component_companion_uses_the_nearest_project_and_filtered_settings() {
        let dir = tempfile::tempdir().unwrap();
        let mut service = Service::test(PathBuf::new());
        service.project_markers = vec!["style.config.js".into()];
        service.editor_settings.clear();
        let root = dir.path().join("app");
        std::fs::create_dir(&root).unwrap();
        let file = root.join("style.css");
        assert!(service.companion_root(&file, |_| true).is_none());
        for project in [dir.path(), root.as_path()] {
            std::fs::write(project.join("style.config.js"), "").unwrap();
            assert_eq!(
                service.companion_root(&file, |_| true).as_deref(),
                Some(project)
            );
        }
        service.component_digest = Some(json!("signed"));
        service.executable_setting = Some("style.path".into());
        service.settings_prefixes = vec!["style.".into()];
        let mut settings = Settings::default();
        settings
            .configuration
            .insert("style.path".into(), json!("/opt/server"));
        settings
            .configuration
            .insert("style.check".into(), json!(true));
        let prepared = service.for_project(&Catalog::builtin(), &settings, &root, "css");
        assert_eq!(prepared.component_workspace, Some(root));
        assert_eq!(
            prepared.external_executable,
            Some(PathBuf::from("/opt/server"))
        );
        assert_eq!(prepared.component_settings, json!({"style":{"check":true}}));
        assert!(service.component_workspace.is_none());
        let mut declaration = json!({"role":"companion","protocol":"lspV1","languages":["css"],"projectMarkers":["style.config.js"]});
        assert!(validate(&declaration).is_ok());
        declaration["projectMarkers"] = json!(["../other"]);
        assert!(validate(&declaration).is_err());
    }

    #[test]
    fn css_first_companion_uses_the_nearest_trusted_package() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let root = directory.path();
        let package = root.join("packages/site");
        let src = package.join("src");
        std::fs::create_dir_all(&src)?;
        let manifest = dotdir_extension_api::manifest_str(include_str!(
            "../../../extensions/marketplace/tailwindcss/extension.yaml"
        ))?;
        let mut declaration = manifest["contributes"]["languageService"].clone();
        validate(&declaration)?;
        let service = Service::from_manifest("fixture", root, &manifest).unwrap();
        assert!(service.has_project_markers());
        let html = src.join("index.html");
        let css = src.join("app.css");
        let discover = |path: &Path| service.companion_root(path, |dir| dir.starts_with(root));
        let manifest = package.join("package.json");
        let dep = r#"{"dependencies":{"tailwindcss":"^4.0.0"}}"#;
        std::fs::write(root.join("package.json"), dep)?;
        assert_eq!(discover(&html).as_deref(), Some(root));
        // A nested package without a dependency must not start a server for its parent.
        for unrelated in [
            "{}",
            "malformed",
            r#"{"scripts":{"tailwindcss":"build"},"dependencies":{"tailwindcss-extra":"4"}}"#,
            r#"{"devDependencies":{"tailwindcss":false}}"#,
        ] {
            std::fs::write(&manifest, unrelated)?;
            assert_eq!(discover(&html), None);
        }
        std::fs::write(&manifest, format!("{dep}{}", " ".repeat(256 * 1024)))?;
        assert_eq!(discover(&html), None);
        #[cfg(unix)]
        {
            std::fs::remove_file(&manifest)?;
            std::os::unix::fs::symlink(root.join("package.json"), &manifest)?;
            assert_eq!(discover(&css), None);
            std::fs::remove_file(&manifest)?;
        }
        std::fs::write(
            &manifest,
            r#"{"devDependencies":{"tailwindcss":"catalog:"}}"#,
        )?;
        for path in [&html, &css] {
            assert_eq!(discover(path), Some(package.clone()));
            assert_eq!(service.companion_root(path, |_| false), None);
        }
        std::fs::write(src.join("tailwind.config.mts"), "")?;
        assert_eq!(discover(&css), Some(src));
        declaration["projectNpmDependencies"] = json!(["*"]);
        assert!(validate(&declaration).is_err());
        declaration["projectNpmDependencies"] = json!(["@scope/package"]);
        declaration["role"] = json!("primary");
        assert!(validate(&declaration).is_err());
        Ok(())
    }

    #[test]
    fn preferences_exclude_client_only_settings() {
        let temp = tempfile::tempdir().unwrap();
        let catalog = Catalog::builtin();
        let mut settings = Settings::default();
        settings
            .configuration
            .insert("fixture.server.path".into(), json!("/tmp/fixture"));
        settings
            .configuration
            .insert("fixture.cargo.allTargets".into(), json!(true));
        let mut service = Service::test(PathBuf::new());
        service.settings_prefixes = vec!["fixture.".into()];
        service.excluded_settings = vec!["fixture.server.path".into()];
        let preferences = service.preferences(&catalog, &settings, temp.path());
        assert!(preferences["fixture"]["server"].is_null());
        assert_eq!(preferences["fixture"]["cargo"]["allTargets"], true);
        service.excluded_settings.clear();
        service.component_digest = Some(json!("signed"));
        service.executable_setting = Some("fixture.server.path".into());
        settings
            .configuration
            .insert("fixture.server".into(), json!({"path":"secret"}));
        assert_eq!(
            preferences,
            service.preferences(&catalog, &settings, temp.path())
        );
    }

    #[test]
    fn launch_forwards_a_configured_executable() {
        let temp = tempfile::tempdir().unwrap();
        let wrapper = temp.path().join("wrapper");
        std::fs::write(&wrapper, b"fixture").unwrap();
        let mut service = Service::test(wrapper);
        service.external_executable = Some(PathBuf::from("/opt/fixture"));
        let command = service.launch(None).test_command().unwrap();
        assert!(command.get_envs().any(|(key, value)| {
            key == "DOTDIR_LOCALE" && value == Some(std::ffi::OsStr::new(dotdir_i18n::locale()))
        }));
        assert!(command.get_envs().any(|(key, value)| {
            key == dotdir_language_protocol::EXECUTABLE_ENV
                && value == Some(std::ffi::OsStr::new("/opt/fixture"))
        }));
    }

    #[test]
    fn toml_launch_shares_the_schema_store_cache() {
        let mut service = Service::test(PathBuf::new());
        service.id = "dotdirfm.toml".into();
        let options = service.launch(None).options;
        let cache = Path::new(options["cachePath"].as_str().expect("cachePath is set"));
        assert_eq!(cache.file_name(), Some(std::ffi::OsStr::new("taplo")));
        assert_eq!(
            cache.parent().and_then(Path::file_name),
            Some(std::ffi::OsStr::new("schema-store"))
        );
    }

    #[test]
    fn provider_modes_keep_the_generic_external_flow() {
        assert_eq!(
            Mode::Auto.for_document(true).external::<u8>(|| panic!()),
            Ok(None)
        );
        assert_eq!(
            Mode::External.for_document(true).external(|| Some(1)),
            Ok(Some(1))
        );
        assert_eq!(
            Mode::Auto.for_document(false).external(|| Some(1)),
            Ok(Some(1))
        );
        assert_eq!(Mode::Native.external::<u8>(|| panic!()), Ok(None));
        assert!(Mode::External.external(|| None::<u8>).is_err());
        assert!(Mode::Disabled.external::<u8>(|| panic!()).is_err());
    }

    #[test]
    fn selection_reads_the_contributed_setting() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let catalog = Catalog::builtin();
        let mut settings = Settings::default();
        settings
            .configuration
            .insert("fixture.provider".into(), json!("native"));
        let service = Service::from_manifest("example.fixture", root, &manifest()).unwrap();
        let selection = Selection::load(root, "fixture", true, &catalog, &mut settings, &service);
        assert_eq!(selection.mode, Mode::Native);
    }

    #[test]
    fn native_executable_is_resolved_by_the_launch_worker() {
        let temp = tempfile::tempdir().unwrap();
        let executable = temp.path().join("server");
        let service = Service::test(executable.clone());
        let launch = service.launch(None);
        std::fs::write(&executable, b"fixture").unwrap();
        assert_eq!(launch.test_command().unwrap().get_program(), executable);
        let launch = service.launch(None);
        std::fs::remove_file(executable).unwrap();
        assert!(launch.test_command().is_err());
    }

    #[test]
    #[ignore = "requires DOTDIR_TEST_BINARY with packaged TypeScript server"]
    fn bundled_typescript_declarations_open_in_the_read_only_text_viewer() {
        let app = PathBuf::from(std::env::var_os("DOTDIR_TEST_BINARY").unwrap());
        let service = Service::test_for_app(&app);
        let mut fs =
            crate::filesystems::Filesystems::new(crate::extension_logs::ExtensionLogs::default());
        fs.configure_node(
            std::sync::Arc::new(|configured| crate::node_runtime::resolve(configured, &[]).ok()),
            crate::profile::cache().join("node"),
        );
        fs.configure_library_mounts(Registry::test(vec![service.clone()]).library_mounts());
        let folder = crate::filesystems::ProviderPath::parse("bundled:///libs")
            .unwrap()
            .unwrap();
        let files = fs.read_directory(&folder).unwrap();
        let entry = files.iter().find(|e| e.name == "lib.es5.d.ts").unwrap();
        let target = crate::archive::Location::Provider(folder.child(entry.name.clone()));
        assert!(!target.editable());
        let crate::hex_file::OpenedFile::Text {
            text, remote_edit, ..
        } = crate::hex_file::open(
            &target,
            true,
            crate::viewer_presentation::Presentation::Text,
            &fs,
        )
        .unwrap()
        else {
            panic!("Expected text")
        };
        assert!(remote_edit.is_none());
        assert_eq!(entry.size, text.len() as u64);
        assert!(text.contains("toFixed("));
        assert!(service.library_read("missing.d.ts").is_err());
    }
}
