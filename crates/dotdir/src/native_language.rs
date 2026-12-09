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

#[derive(Clone, Debug)]
pub(crate) struct Service {
    pub id: String,
    pub title: String,
    pub version: String,
    pub root: PathBuf,
    pub languages: Vec<Language>,
    pub provider_setting: Option<String>,
    pub executable_setting: Option<String>,
    pub settings_prefixes: Vec<String>,
    pub editor_settings: Vec<String>,
    pub excluded_settings: Vec<String>,
    pub uri_aliases: BTreeMap<String, String>,
    pub libraries: Option<Libraries>,
    pub projected: bool,
    pub read_only_workspace: bool,
    pub serve: String,
    pub project_info: Option<String>,
    pub binary_override: Option<PathBuf>,
    pub external_executable: Option<PathBuf>,
}

impl Service {
    pub fn from_manifest(id: &str, root: &Path, manifest: &Value) -> Option<Self> {
        let contribution = &manifest["contributes"]["languageService"];
        if contribution["protocol"] != "lspV1" {
            return None;
        }
        let languages = languages(manifest);
        if languages.is_empty() {
            return None;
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
            title: manifest["displayName"]
                .as_str()
                .filter(|title| !title.trim().is_empty())
                .unwrap_or(id)
                .to_owned(),
            version: manifest["version"].as_str().unwrap_or_default().to_owned(),
            root: root.to_owned(),
            languages,
            provider_setting: contribution["providerSetting"]
                .as_str()
                .filter(|setting| !setting.is_empty())
                .map(str::to_owned),
            executable_setting: contribution["executableSetting"]
                .as_str()
                .filter(|setting| !setting.is_empty())
                .map(str::to_owned),
            settings_prefixes: strings(&contribution["settings"]["prefixes"]),
            editor_settings: strings(&contribution["settings"]["editor"]),
            excluded_settings: strings(&contribution["settings"]["exclude"]),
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
                })
                || contribution["projectedDocuments"] == true,
            read_only_workspace: manifest["dotdirNative"]["capabilities"]
                .as_array()
                .is_some_and(|capabilities| {
                    capabilities.iter().any(|cap| cap == "readOnlyWorkspace")
                })
                || contribution["readOnlyWorkspace"] == true,
            serve: contribution["serve"].as_str().unwrap_or("serve").to_owned(),
            project_info: contribution["projectInfo"]
                .as_str()
                .filter(|command| !command.is_empty())
                .map(str::to_owned),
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
        Launch {
            protocol: crate::lsp::Protocol::Standard,
            name: self.title.clone(),
            script: None,
            command: Box::new(move || {
                let binary = service.binary()?;
                let mut command = crate::extension_adapter::background_command(&binary);
                command.args([dotdir_language_protocol::PROTOCOL, &service.serve]);
                if let Some(root) = &root {
                    command.arg(root);
                }
                if let Some(executable) = &service.external_executable {
                    command.env(dotdir_language_protocol::EXECUTABLE_ENV, executable);
                }
                Ok(command)
            }),
            options: json!({}),
            uri_aliases,
        }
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
        result
    }

    fn run(&self, arguments: &[&str]) -> Result<Vec<u8>> {
        let binary = self.binary()?;
        let output = crate::extension_adapter::background_command(&binary)
            .args([dotdir_language_protocol::PROTOCOL])
            .args(arguments)
            .output()
            .with_context(|| format!("Cannot run {}", self.title))?;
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

pub(crate) fn validate(value: &Value) -> Result<()> {
    ensure!(
        value["protocol"] == "lspV1" && value.is_object(),
        "Invalid native language service protocol"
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

    pub fn collect(
        directory: &Path,
        packages: &crate::extension_inventory::Packages,
        settings: &Settings,
    ) -> Self {
        let mut services = vec![];
        for (id, (_, root, manifest)) in packages {
            let Some(service) = Service::from_manifest(id, root, manifest) else {
                continue;
            };
            let enabled = if service.projected {
                !crate::native_package::disabled(directory, id)
            } else {
                settings.enabled(id)
            };
            let native = &manifest["dotdirNative"];
            let supported = native["protocol"] == 1
                && (service.projected
                    || native["capabilities"]
                        .as_array()
                        .is_some_and(|capabilities| {
                            capabilities.iter().any(|cap| cap == "language")
                        }));
            if enabled && supported {
                services.push(service);
            }
        }
        Self { services }
    }

    pub fn language(&self, path: &Path) -> Option<(&Service, &str)> {
        let name = path.file_name()?.to_str()?;
        let lower = name.to_ascii_lowercase();
        let mut best: Option<(&Service, &str, (bool, usize))> = None;
        for service in &self.services {
            let Some((language, score)) = service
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
                .max_by_key(|(_, score)| *score)
            else {
                continue;
            };
            if best.is_none_or(|(_, _, current)| score > current) {
                best = Some((service, language.id.as_str(), score));
            }
        }
        best.map(|(service, language, _)| (service, language))
    }

    pub fn by_id<'a>(&'a self, language: &'a str) -> Option<(&'a Service, &'a str)> {
        self.services
            .iter()
            .find(|service| service.supports(language))
            .map(|service| (service, language))
    }

    pub fn get(&self, id: &str) -> Option<&Service> {
        self.services.iter().find(|service| service.id == id)
    }

    pub fn projected(&self) -> Option<&Service> {
        self.services.iter().find(|service| service.projected)
    }

    pub fn languages(&self) -> BTreeSet<String> {
        self.services
            .iter()
            .flat_map(|service| service.languages.iter().map(|language| language.id.clone()))
            .collect()
    }

    pub fn library_services(&self) -> impl Iterator<Item = &Service> {
        self.services
            .iter()
            .filter(|service| service.libraries.is_some())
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
            Self::Disabled => Err("Language services disabled"),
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
            provider_setting: Some("editor.typescriptProvider".into()),
            executable_setting: None,
            settings_prefixes: ["js/ts.", "typescript.", "javascript."]
                .into_iter()
                .map(str::to_owned)
                .collect(),
            editor_settings: ["tabSize", "insertSpaces"]
                .into_iter()
                .map(str::to_owned)
                .collect(),
            excluded_settings: Vec::new(),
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
            "displayName": "Fixture Language",
            "version": "1.0.0",
            "dotdirNative": {"protocol": 1, "capabilities": ["projectedDocuments"]},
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
        let root = directory.path().join("rust");
        std::fs::create_dir(&root).unwrap();
        let mut manifest = dotdir_extension_api::manifest_str(include_str!(
            "../../../extensions/marketplace/rust/extension.yaml"
        ))
        .unwrap();
        manifest["publisher"] = json!("dotdirfm");
        manifest["name"] = json!("rust");
        manifest["dotdirNative"] = manifest["native"].clone();
        std::fs::write(root.join("package.json"), manifest.to_string()).unwrap();
        let settings = Settings {
            enabled: vec!["dotdirfm.rust".into()],
            ..Default::default()
        };
        let (extensions, catalog) =
            crate::extension_adapter::discover_with_catalog(directory.path(), &settings);
        assert!(extensions.is_empty());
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
        let registry = Registry::collect(temp.path(), &packages, &settings);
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
        let registry = Registry::collect(temp.path(), &packages, &Settings::default());
        assert_eq!(
            registry.language(Path::new("file.fx")).map(|(_, id)| id),
            Some("fixture")
        );
        assert!(registry.by_id("fixture").is_some());
        assert_eq!(registry.library_services().count(), 1);
        crate::native_package::set_disabled(temp.path(), "example.fixture", true).unwrap();
        assert!(
            Registry::collect(temp.path(), &packages, &Settings::default())
                .by_id("fixture")
                .is_none()
        );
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
    }

    #[test]
    fn launch_forwards_a_configured_executable() {
        let temp = tempfile::tempdir().unwrap();
        let wrapper = temp.path().join("wrapper");
        std::fs::write(&wrapper, b"fixture").unwrap();
        let mut service = Service::test(wrapper);
        service.external_executable = Some(PathBuf::from("/opt/fixture"));
        let command = (service.launch(None).command)().unwrap();
        assert!(command.get_envs().any(|(key, value)| {
            key == dotdir_language_protocol::EXECUTABLE_ENV
                && value == Some(std::ffi::OsStr::new("/opt/fixture"))
        }));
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
}
