//! Static extension contributions. A supported declaration can still invoke a runtime API
//! that its extension host does not implement.
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Support {
    Declared,
    Available,
    Blocked,
    Supported,
    Partial,
    Unsupported,
}

pub(crate) struct Feature {
    pub section: String,
    pub label: String,
    pub detail: String,
    pub support: Support,
    pub setting_id: Option<String>,
    pub markdown: bool,
}

use dotdir_extension_api::{access::Permission, providers::Capability};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GuestService {
    Native(Capability),
    Access(Permission),
    QuickJs,
    VsCode,
    Adapter,
    Browser,
    Unknown,
}
pub(crate) fn services(manifest: &Value) -> Vec<(String, GuestService)> {
    use GuestService::*;
    let mut list = Vec::new();
    if let Some(native) = manifest.get("dotdirNative") {
        if let Ok(roles) =
            dotdir_extension_api::providers::Providers::parse(native, &manifest["contributes"])
        {
            for role in roles.iter() {
                list.push((format!("{role:?} · {:?}", role.execution()), Native(role)))
            }
        } else {
            list.push((
                tr_static!("open-vsx-features-services-invalid-native-declaration").into(),
                Unknown,
            ))
        }
    }
    for (field, label, service) in [
        ("dotdirQuickJs", "QuickJS", QuickJs),
        (
            "dotdirAdapter",
            tr_static!("open-vsx-features-services-extension-adapter"),
            Adapter,
        ),
        ("main", "VS Code · Node", VsCode),
    ] {
        if manifest.get(field).is_some_and(|v| !v.is_null()) {
            list.push((label.into(), service))
        }
    }
    if manifest["browser"].is_string() && !manifest["main"].is_string() {
        list.push((
            tr_static!("open-vsx-features-services-vs-code-browser").into(),
            Browser,
        ))
    }
    for p in manifest["dotdirPermissions"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if let Some(name) = p.as_str() {
            list.push((
                words(name),
                serde_json::from_value(p.clone())
                    .map(Access)
                    .unwrap_or(Unknown),
            ));
        }
    }
    list
}

pub(crate) type Features = BTreeMap<String, Vec<Feature>>;

fn words(key: &str) -> String {
    if key == "treeSitterGrammars" {
        return tr_static!("open-vsx-features-words-tree-sitter-grammars").into();
    }
    let mut result = String::new();
    for c in key.chars() {
        if result.is_empty() {
            result.extend(c.to_uppercase());
        } else {
            if c.is_uppercase() {
                result.push(' ');
            }
            result.push(c);
        }
    }
    result
}

fn field<'a>(item: &'a Value, key: &str) -> Option<&'a str> {
    let v = &item[key];
    v.as_str()
        .or_else(|| v["value"].as_str())
        .filter(|s| !s.is_empty() && !(s.starts_with('%') && s.ends_with('%')))
}

fn items(value: &Value) -> &[Value] {
    value
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(std::slice::from_ref(value))
}

fn support(key: &str, section: &str) -> Support {
    use Support::*;
    match key {
        "guestCommands"
        | "virtualPanel"
        | "remoteProtocols"
        | "languageServices"
        | "dotdirShellPrompts"
        | "adapterApis"
        | "dotdirSourceControl"
        | "archiveFormat"
        | "dotdirViewer"
        | "dotdirVirtualDocuments"
        | "configurationDefaults"
        | "semanticTokenTypes"
        | "semanticTokenModifiers"
        | "semanticTokenScopes"
        | "themes"
        | "iconThemes"
        | "editorSnippets"
        | "marketplaceCollection"
        | "languageService"
        | "fileRecommendations"
        | "jsonValidation"
        | "wasmGrammars"
        | "treeSitterGrammars"
        | "grammars"
        | "commands"
        | "extensionDependencies" => Supported,
        "menus"
            if matches!(
                section,
                "commandPalette" | "editor/context" | "explorer/context"
            ) =>
        {
            Partial
        }
        "customEditors" | "taskDefinitions" | "views" | "viewsContainers" | "walkthroughs"
        | "submenus" => Partial,
        "configuration" | "languages" | "keybindings" | "main" => Partial,
        "activationEvents" => match section.split(':').next() {
            Some(
                "*" | "onCommand" | "onFileSystem" | "onLanguage" | "onStartupFinished"
                | "workspaceContains",
            ) => Supported,
            _ => Unsupported,
        },
        _ => Unsupported,
    }
}

fn describe(item: &Value) -> (String, String) {
    if let Some(value) = item.as_str() {
        return (value.to_owned(), String::new());
    }
    let label = [
        "label",
        "title",
        "name",
        "id",
        "command",
        "scopeName",
        "language",
        "type",
        "path",
        "view",
        "key",
    ]
    .into_iter()
    .find_map(|key| field(item, key))
    .or_else(|| item.get("aliases")?.as_array()?.first()?.as_str());
    let detail = ["command", "id", "scopeName", "path", "description"]
        .into_iter()
        .filter_map(|key| field(item, key))
        .find(|value| Some(*value) != label);
    (
        label.map(str::to_owned).unwrap_or_else(|| item.to_string()),
        detail.unwrap_or_default().to_owned(),
    )
}

pub(crate) fn bundled(m: &crate::bundled::Linked) -> Features {
    let mut groups = Features::new();
    for (key, value) in &m.contributions {
        if key == "configuration" {
            groups.extend(features(&serde_json::json!({"name":m.id(),"displayName":m.name(),"contributes":{"configuration":value}})));
            continue;
        }
        let mut add = |label: String, detail: String| {
            groups.entry(words(key)).or_default().push(Feature {
                section: String::new(),
                label,
                detail,
                support: Support::Supported,
                setting_id: None,
                markdown: false,
            })
        };
        let list = |key: &str| {
            value[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        };
        match key.as_str() {
            "archiveFormat" => add(
                if value["writable"] == true {
                    tr_static!("open-vsx-features-bundled-read-and-write")
                } else if value["creation"].is_object() {
                    tr_static!("open-vsx-features-bundled-read-and-create")
                } else {
                    tr_static!("open-vsx-features-bundled-read-only")
                }
                .into(),
                list("suffixes"),
            ),
            "remoteProtocols" => {
                for (scheme, protocol) in value.as_object().into_iter().flatten() {
                    add(
                        protocol["label"].as_str().unwrap_or(scheme).into(),
                        scheme.clone(),
                    )
                }
            }
            "mediaViewer" => {
                add("Images".into(), list("images"));
                add(
                    tr_static!("open-vsx-features-bundled-videos").into(),
                    list("videos"),
                );
                if cfg!(any(windows, target_os = "linux")) {
                    add(
                        tr_static!("open-vsx-features-bundled-additional-mpv-formats").into(),
                        list("mpvVideos"),
                    );
                }
            }
            "virtualPanel" => add(
                value["title"].as_str().unwrap_or_default().into(),
                tr_static!("open-vsx-features-bundled-virtual-panel").into(),
            ),
            "languageService" => {
                for (suffix, lang) in value["extensions"].as_object().into_iter().flatten() {
                    add(
                        format!("*.{suffix}"),
                        lang.as_str().unwrap_or_default().into(),
                    )
                }
            }
            _ => {}
        }
    }
    groups
}

pub(crate) fn features(manifest: &Value) -> Features {
    let mut groups = Features::new();
    let mut collect = |key: &str, value: &Value| {
        let (group, default_section) = match key {
            "virtualPanel" => (
                tr_static!("open-vsx-features-features-virtual-panels").into(),
                String::new(),
            ),
            "guestCommands" | "remoteProtocols" | "languageServices" | "dotdirShellPrompts" => (
                tr_static!("open-vsx-features-features-shell-prompts").into(),
                String::new(),
            ),
            "themes" => (
                tr_static!("open-vsx-features-features-themes").into(),
                tr_static!("open-vsx-features-features-color-themes").into(),
            ),
            "iconThemes" => (
                tr_static!("open-vsx-features-features-themes").into(),
                tr_static!("open-vsx-features-features-file-icon-themes").into(),
            ),
            "productIconThemes" => (
                tr_static!("open-vsx-features-features-themes").into(),
                tr_static!("open-vsx-features-features-product-icon-themes").into(),
            ),
            "configuration" => (
                tr_static!("open-vsx-features-features-settings").into(),
                String::new(),
            ),
            "main" | "browser" => (
                tr_static!("open-vsx-features-features-extension-host").into(),
                words(key),
            ),
            _ => (words(key), String::new()),
        };
        if key == "configuration" {
            for section in items(value) {
                let title = field(section, "title").unwrap_or_default();
                let namespace = crate::configuration::setting_namespace(
                    field(manifest, "name").unwrap_or_default(),
                    field(manifest, "displayName").unwrap_or_default(),
                    value,
                    section,
                );
                for (id, schema) in section["properties"].as_object().into_iter().flatten() {
                    let markdown = field(schema, "markdownDescription");
                    groups.entry(group.clone()).or_default().push(Feature {
                        section: title.into(),
                        setting_id: Some(id.clone()),
                        label: crate::configuration::setting_label(id, schema, namespace),
                        detail: markdown
                            .or_else(|| field(schema, "description"))
                            .unwrap_or_default()
                            .into(),
                        markdown: markdown.is_some(),
                        support: support(key, ""),
                    });
                }
            }
            return;
        }
        let mut add = |section: &str, label: String, detail: String, status: Support| {
            groups.entry(group.clone()).or_default().push(Feature {
                section: section.into(),
                label,
                detail,
                support: status,
                setting_id: None,
                markdown: false,
            });
        };
        for item in items(value) {
            if key == "fileRecommendations" {
                for field_name in ["extensions", "filenames", "mimetypes"] {
                    for pattern in items(&item[field_name])
                        .into_iter()
                        .filter_map(Value::as_str)
                    {
                        add(
                            &words(field_name),
                            pattern.into(),
                            field(item, "kind").unwrap_or_default().into(),
                            support(key, ""),
                        );
                    }
                }
            } else if key == "semanticTokenScopes"
                && let Some(scopes) = item["scopes"].as_object()
            {
                for (selector, values) in scopes {
                    let scopes = items(values)
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ");
                    add(
                        field(item, "language").unwrap_or_default(),
                        selector.clone(),
                        scopes,
                        Support::Supported,
                    );
                }
            } else if key == "configurationDefaults"
                && let Some(defaults) = item.as_object()
            {
                for (name, value) in defaults {
                    add("", name.to_owned(), value.to_string(), support(key, ""));
                }
            } else if let Some(map) = item.as_object().filter(|_| {
                matches!(
                    key,
                    "menus"
                        | "taskDefinitions"
                        | "views"
                        | "viewsContainers"
                        | "configurationDefaults"
                ) || !value.is_array() && !matches!(key, "keybindings" | "configuration")
            }) {
                for (section, entries) in map {
                    for entry in items(entries) {
                        let (label, detail) = describe(entry);
                        let status = if key == "menus"
                            && items(&manifest["contributes"]["submenus"])
                                .iter()
                                .any(|m| field(m, "id") == Some(section.as_str()))
                        {
                            Support::Partial
                        } else {
                            support(key, section)
                        };
                        add(section, label, detail, status);
                    }
                }
            } else {
                let (mut label, mut detail) = describe(item);
                if key == "dotdirSourceControl" {
                    label = field(item, "label")
                        .unwrap_or(tr_static!("open-vsx-features-features-source-control"))
                        .to_owned();
                    detail = field(item, "marker").unwrap_or_default().to_owned();
                }
                if key == "archiveFormat" {
                    label = if item["writable"] == true {
                        tr_static!("open-vsx-features-features-read-and-write")
                    } else if item["creation"].is_object() {
                        tr_static!("open-vsx-features-features-read-and-create")
                    } else {
                        tr_static!("open-vsx-features-features-read-only-archive")
                    }
                    .into();
                    detail = items(&item["suffixes"])
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ");
                }
                if key == "jsonValidation" {
                    label = items(&item["fileMatch"])
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ");
                    detail = item["url"].as_str().unwrap_or_default().into();
                }
                if key == "commands"
                    && let Some(category) = field(item, "category")
                {
                    label = format!("{category}: {label}");
                }
                if key == "keybindings" {
                    detail = ["key", "mac", "win", "linux", "when"]
                        .into_iter()
                        .filter_map(|k| field(item, k).map(|v| format!("{k}: {v}")))
                        .collect::<Vec<_>>()
                        .join(" · ");
                }
                let status = if key == "languages"
                    && field(item, "id").is_some()
                    && item.as_object().is_some_and(|fields| {
                        fields.keys().all(|k| {
                            matches!(
                                k.as_str(),
                                "id" | "extensions"
                                    | "aliases"
                                    | "filenames"
                                    | "filenamePatterns"
                                    | "firstLine"
                                    | "mimetypes"
                            )
                        })
                    }) {
                    Support::Supported
                } else {
                    support(key, &label)
                };
                add(&default_section, label, detail, status);
            }
        }
    };
    if let Some(contributions) = manifest["contributes"].as_object() {
        for (key, value) in contributions {
            collect(key, value);
        }
    }
    for key in [
        "activationEvents",
        "extensionPack",
        "extensionDependencies",
        "main",
        "browser",
    ] {
        if let Some(value) = manifest.get(key) {
            collect(key, value);
        }
    }
    if let Some(required) = manifest["engines"]["vscode"].as_str() {
        let target = crate::extension_adapter::API_VERSION;
        let version = node_semver::Version::parse(target).expect("valid bundled API version");
        let (support, detail) = match node_semver::Range::parse(required) {
            Ok(range) if version.satisfies(&range) => (
                Support::Supported,
                crate::tr!(
                    "open-vsx-features-features-dotdir-advertises-within-the-requested",
                    target = target.to_string()
                ),
            ),
            Ok(_) => (
                Support::Partial,
                crate::tr!(
                    "open-vsx-features-features-version-mismatch-dotdir-advertises-this",
                    target = target.to_string()
                ),
            ),
            Err(_) => (
                Support::Partial,
                crate::tr!(
                    "open-vsx-features-features-could-not-interpret-this-requirement-dotdir",
                    target = target.to_string()
                ),
            ),
        };
        groups
            .entry(tr_static!("open-vsx-features-features-extension-host").into())
            .or_default()
            .push(Feature {
                section: tr_static!("open-vsx-features-features-compatibility").into(),
                label: format!("engines.vscode {required}"),
                detail,
                support,
                setting_id: None,
                markdown: false,
            });
    }
    // Keep headings together even when the publisher contributed multiple settings sections.
    for rows in groups.values_mut() {
        rows.sort_by(|a, b| a.section.cmp(&b.section));
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grammar_badges_follow_declared_language_features() {
        let manifest = dotdir_extension_api::manifest_str(include_str!(
            "../../../extensions/marketplace/tree-sitter/extension.yaml"
        ))
        .unwrap();
        let catalog = features(&manifest);
        for section in [
            "Languages",
            tr_static!("open-vsx-features-words-tree-sitter-grammars"),
        ] {
            assert_eq!(catalog[section].len(), 14);
            assert!(
                catalog[section]
                    .iter()
                    .all(|row| row.support == Support::Supported)
            );
        }
        let unknown = features(
            &serde_json::json!({"contributes":{"languages":[{"id":"demo","unknown":true}]}}),
        );
        assert_eq!(unknown["Languages"][0].support, Support::Partial);
    }

    #[test]
    fn engine_requirements_warn_without_blocking() {
        for (range, status) in [
            ("^1.80.0", Support::Supported),
            ("^1.148.0", Support::Supported),
            ("^1.149.0", Support::Supported),
            ("^1.150.0", Support::Supported),
            ("^1.151.0", Support::Partial),
            ("<1.149.0", Support::Partial),
            ("invalid", Support::Partial),
        ] {
            let groups = features(&serde_json::json!({"engines":{"vscode":range}}));
            assert_eq!(
                groups[tr_static!("open-vsx-features-features-extension-host")][0].support,
                status
            );
        }
    }
    #[test]
    fn lists_declarations_and_marks_individual_menu_locations() {
        let catalog = features(&serde_json::json!({"contributes":{
            "themes":[{"label":"Ayu Light","path":"./light.json"}],"iconThemes":[{"label":"Ayu","id":"ayu"}],
            "menus":{"commandPalette":[{"command":"a"}],"editor/context":[{"command":"b"}]},
            "configuration":[{"properties":{"a.b":{"default":3,"markdownDescription":"Try `3`.","description":"Plain"}}}],"futurePoint":[{"name":"Example"}]
        },"activationEvents":["onLanguage:svelte","onDebug"],"browser":"./web.js"}));
        assert_eq!(
            catalog[tr_static!("open-vsx-features-features-themes")].len(),
            2
        );
        assert!(
            catalog[tr_static!("open-vsx-features-features-themes")]
                .iter()
                .any(|row| row.section == tr_static!("open-vsx-features-features-color-themes"))
        );
        assert_eq!(
            catalog[tr_static!("extension-documents-publish-editors-settings")][0]
                .setting_id
                .as_deref(),
            Some("a.b")
        );
        assert_eq!(
            catalog[tr_static!("extension-documents-publish-editors-settings")][0].label,
            "A: B"
        );
        assert!(catalog[tr_static!("extension-documents-publish-editors-settings")][0].markdown);
        assert_eq!(
            catalog[tr_static!("extension-documents-publish-editors-settings")][0].detail,
            "Try `3`."
        );
        assert_eq!(catalog["Future Point"][0].support, Support::Unsupported);
        assert_eq!(catalog["Menus"][0].support, Support::Partial);
        assert_eq!(catalog["Menus"][1].support, Support::Partial);
        assert_eq!(
            catalog["Activation Events"][1].support,
            Support::Unsupported
        );
    }
}
