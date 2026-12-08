//! Data-only services consume contributions without constructing an executable
//! extension. Rebuilding the map drops removed owners and their overrides.
use crate::{configuration::Catalog, policy::Snapshot, vscode_nls::Locale};
use dotdir_extension_api::ExtensionManifest;
use serde_json::Value;
use std::{
    borrow::Cow,
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub(crate) struct Source<'a> {
    pub root: PathBuf,
    pub groups: Cow<'a, Value>,
    name: String,
    title: String,
    pub restricted: Vec<String>,
}

impl<'a> Source<'a> {
    pub fn package(id: &str, root: &Path, manifest: &'a Value) -> Self {
        Self {
            root: root.into(),
            groups: Cow::Borrowed(&manifest["contributes"]),
            name: manifest["name"].as_str().unwrap_or(id).into(),
            title: manifest["displayName"].as_str().unwrap_or(id).into(),
            restricted: vec![],
        }
    }
}

// Loose packages have no registry receipt. Only expose passive contributions.
// Never manufacture a Node entry point or an executable provider from these.
pub(crate) fn loose<'a>(directory: &Path, policy: &Snapshot) -> BTreeMap<String, Source<'a>> {
    let mut result = BTreeMap::new();
    if policy.restricts_packages() {
        return result;
    }
    let mut paths = fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .collect::<Vec<_>>();
    paths.sort();
    let mut versions = BTreeMap::new();
    for path in paths {
        if path.join("package.json").exists() {
            continue;
        }
        let Ok(root) = path.canonicalize() else {
            continue;
        };
        let Ok(raw) = dotdir_extension_host::discovery::read(
            &root,
            dotdir_extension_host::discovery::importer("extension.yaml").unwrap(),
        ) else {
            continue;
        };
        if raw["format"] != 1 {
            continue;
        }
        let Ok(m) = ExtensionManifest::dotdir(raw) else {
            continue;
        };
        let id = m.identity.id();
        if !m.runtimes.is_empty()
            || !m.dependencies.is_empty()
            || crate::bundled::check_external(&id).is_err()
        {
            continue;
        }
        let Some(version) = m
            .identity
            .version()
            .and_then(|v| node_semver::Version::parse(v).ok())
        else {
            continue;
        };
        if versions.get(&id).is_some_and(|old| old > &version) {
            continue;
        }
        versions.insert(id.clone(), version);
        let mut groups = m.contributions;
        groups.retain(|name, _| {
            matches!(
                name.as_str(),
                "configuration"
                    | "configurationDefaults"
                    | "languages"
                    | "grammars"
                    | "textMateCatalog"
                    | "semanticTokenScopes"
                    | "semanticTokenTypes"
                    | "semanticTokenModifiers"
                    | "jsonValidation"
                    | "themes"
                    | "iconThemes"
            )
        });
        result.insert(
            id.clone(),
            Source {
                root,
                groups: Cow::Owned(Value::Object(groups)),
                name: id.split_once('.').unwrap().1.into(),
                title: m.display_name.unwrap_or(id),
                restricted: vec![],
            },
        );
    }
    result
}

pub(crate) fn register(
    catalog: &mut Catalog,
    locale: &Locale,
    sources: &BTreeMap<String, Source<'_>>,
) {
    let mut defaults = Vec::new();
    for (id, source) in sources {
        let groups = &source.groups;
        catalog.associations.register(id, &source.root, groups);
        catalog
            .languages
            .register(&source.root, &groups["languages"]);
        catalog.json.register(&source.root, groups);
        let messages = locale.manifest(&source.root);
        let title = messages.translate(&source.title);
        let mut schema = groups["configuration"].clone();
        messages.localize(&mut schema);
        catalog.restricted.extend(source.restricted.iter().cloned());
        catalog.declare(&source.name, title, &schema);
        defaults.push((title.to_owned(), &groups["configurationDefaults"]));
    }
    for (title, values) in defaults {
        catalog.contribute(&title, values);
    }
}

// Standalone theme import also accepts old, incomplete theme-only manifests.
// Keep their JSON reader and only use the strict reader for portable manifests.
pub(crate) fn portable_theme(root: &Path) -> anyhow::Result<Value> {
    let raw = dotdir_extension_host::discovery::read(
        root,
        dotdir_extension_host::discovery::importer("extension.yaml")?,
    )?;
    let manifest = ExtensionManifest::dotdir(raw)?;
    crate::bundled::check_external(&manifest.identity.id())?;
    Ok(
        serde_json::json!({"displayName":manifest.display_name,"version":manifest.identity.version(),"contributes":manifest.contributions}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn portable_and_adapted_data_have_matching_localized_services_without_node()
    -> anyhow::Result<()> {
        for portable in [false, true] {
            let tmp = tempfile::tempdir()?;
            let root = tmp.path().join("tools");
            fs::create_dir(&root)?;
            let groups = json!({
                "configuration":{"properties":{"fixture.flag":{"type":"boolean","default":false,"description":"%hint%","restricted":true}}},
                "configurationDefaults":{"[fixture]":{"fixture.flag":true}},
                "languages":[{"id":"fixture","extensions":[".fixture"]}],
                "grammars":[{"language":"fixture","scopeName":"source.fixture","path":"grammar.json"}],
                "themes":[{"label":"%hint%","path":"colors.json","uiTheme":"vs-dark"}],
                "iconThemes":[{"id":"icons","label":"%hint%","path":"icons.json"}]
            });
            let (file, manifest) = if portable {
                (
                    "extension.yaml",
                    json!({"format":1,"api_version":1,"id":"sample.tools","version":"1.0.0","name":"Tools","runtime":"declarative","contributes":groups}),
                )
            } else {
                (
                    "package.json",
                    json!({"publisher":"sample","name":"tools","version":"1.0.0","displayName":"Tools","contributes":groups}),
                )
            };
            fs::write(root.join(file), manifest.to_string())?;
            fs::write(root.join("package.nls.fr.json"), r#"{"hint":"Exemple"}"#)?;
            fs::write(
                root.join("grammar.json"),
                r#"{"scopeName":"source.fixture","patterns":[]}"#,
            )?;
            let settings = crate::vscode::Settings {
                locale: Some("fr".into()),
                ..Default::default()
            };
            let discover = || crate::vscode::discover_with_catalog(tmp.path(), &settings);
            let (hosts, catalog) = discover();
            assert!(hosts.is_empty());
            assert_eq!(
                catalog.properties["fixture.flag"].schema["description"],
                "Exemple"
            );
            assert!(catalog.restricted.contains("fixture.flag"));
            assert_eq!(catalog.defaults["[fixture]"]["fixture.flag"], true);
            let grammars = || crate::textmate::Grammars::discover(tmp.path(), |e| panic!("{e}"));
            assert!(grammars().has_language("fixture"));
            assert_eq!(
                crate::vscode_theme::ThemeSource::discover(&root, Some("fr"))?[0]
                    .label
                    .as_deref(),
                Some("Exemple")
            );
            assert_eq!(
                crate::icon_theme::IconTheme::choices(&root, Some("fr"))?[0].1,
                "Exemple"
            );
            fs::remove_dir_all(&root)?;
            assert!(!discover().1.properties.contains_key("fixture.flag"));
            assert!(!grammars().has_language("fixture"));
        }
        Ok(())
    }
}
