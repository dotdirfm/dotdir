//! VS Code configuration declarations and contributed defaults, including packages
//! that have no executable entry point. User values live in the existing profile.
use crate::extension_adapter::Settings;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub(crate) type Values = Map<String, Value>;
pub(crate) const SEMANTIC: &str = "editor.semanticTokenColorCustomizations";

#[derive(Clone)]
pub(crate) struct Property {
    pub category: String,
    pub extension: Option<String>,
    pub label: String,
    pub schema: Value,
}

/// VS Code uses the extension name (or a non-default configuration group's ID)
/// to trim the namespace from setting labels. The original key remains the API ID.
pub(crate) fn setting_label(key: &str, schema: &Value, namespace: &str) -> String {
    if let Some(title) = schema["title"].as_str().filter(|s| !s.trim().is_empty()) {
        return title.to_owned();
    }
    let key = key
        .get(..namespace.len())
        .filter(|prefix| prefix.eq_ignore_ascii_case(namespace))
        .and_then(|_| key[namespace.len()..].strip_prefix('.'))
        .unwrap_or(key);
    key.split('.')
        .map(setting_words)
        .collect::<Vec<_>>()
        .join(": ")
}

fn setting_words(part: &str) -> String {
    let mut output = String::new();
    let mut chars = part.chars().peekable();
    let mut previous: Option<char> = None;
    while let Some(ch) = chars.next() {
        if ch == '_' || ch == '-' || ch.is_whitespace() {
            previous = None;
            continue;
        }
        let starts_word = previous.is_none()
            || ch.is_uppercase()
                && (previous.is_some_and(|c| c.is_lowercase() || c.is_numeric())
                    || chars.peek().is_some_and(|c| c.is_lowercase())
                        && previous.is_some_and(char::is_uppercase));
        if starts_word {
            if !output.is_empty() {
                output.push(' ');
            }
            output.extend(ch.to_uppercase());
        } else {
            output.push(ch);
        }
        previous = Some(ch);
    }
    output
}

pub(crate) fn setting_namespace<'a>(
    name: &'a str,
    display_name: &str,
    config: &Value,
    group: &'a Value,
) -> &'a str {
    if config.as_array().is_some_and(|groups| groups.len() > 1)
        && group["title"].as_str() != Some(display_name)
    {
        group["id"].as_str().unwrap_or(name)
    } else {
        name
    }
}

#[derive(Default)]
pub(crate) struct Catalog {
    pub declarations: Vec<Value>,
    pub packaged_script_ids: std::collections::BTreeSet<String>,
    pub script_actions: BTreeMap<String, crate::extension_actions::Actions>,
    pub vscode_adapter: Option<PathBuf>,
    pub portable_scripts: BTreeMap<String, PathBuf>,
    pub prompts: crate::terminal::presets::Presets,
    pub associations: crate::detection::Associations,
    pub viewers: BTreeMap<String, crate::detection::Viewer>,
    pub projections: BTreeMap<String, (PathBuf, Value)>,
    pub native_requirements: BTreeMap<String, Vec<(String, String)>>,
    pub policy_blocks: BTreeMap<String, String>,
    pub registry: Vec<(bool, Value)>,
    pub languages: crate::app::comments::Registry,
    pub native_languages: crate::native_language::Registry,
    pub json: crate::json_language::Associations,
    pub restricted: std::collections::BTreeSet<String>,
    pub properties: BTreeMap<String, Property>,
    pub defaults: Values,
    pub sources: BTreeMap<String, String>,
    language_selectors: std::collections::BTreeSet<String>,
}

// Object-valued settings inherit individual properties. Arrays are atomic.
pub(crate) fn merge(base: &mut Value, next: &Value) {
    if let (Some(a), Some(b)) = (base.as_object_mut(), next.as_object()) {
        for (k, v) in b {
            merge(a.entry(k).or_insert(Value::Null), v);
        }
    } else {
        *base = next.clone();
    }
}

impl Catalog {
    #[cfg(test)]
    pub(crate) fn with_test_git() -> Self {
        let mut catalog = Self::builtin();
        let git = dotdir_extension_api::manifest_str(include_str!(
            "../../../extensions/marketplace/git/extension.yaml"
        ))
        .unwrap();
        catalog.declare("git", "Git", &git["contributes"]["configuration"]);
        catalog
    }
    pub fn builtin() -> Self {
        let mut catalog = Self::default();
        catalog.declare("files","Files",&json!({"properties":{
            "files.hotExit":{
                "title":tr_static!("configuration-builtin-hot-exit"),"scope":"application","type":"string",
                "enum":["off","onExit","onExitAndWindowClose"],"default":"onExit",
                "enumDescriptions":["Prompt before discarding edits. Do not keep recovery drafts.","Restore drafts after quitting, updating or closing the last window.","Also restore drafts from individually closed windows at the next launch."],
                "description":tr_static!("configuration-builtin-keep-unsaved-local-text-and-untitled")
            },
            "files.associations":{"title":tr_static!("setting-file-associations"),"type":"object","scope":"resource","default":{},"additionalProperties":{"type":"string"},"description":tr_static!("configuration-builtin-map-filename-or-path-patterns-to")},
            "files.encoding":{"title":tr_static!("setting-encoding"),"type":"string","default":"utf8","scope":"language-overridable","description":tr_static!("configuration-builtin-default-text-encoding-for-local-files")}}}));
        catalog.declare("extensions","Extensions",&json!({"properties":{
            "extensions.allowed":{"title":tr_static!("configuration-builtin-allowed-extensions"),"scope":"application","type":"object","default":{"*":true},"description":tr_static!("configuration-builtin-allow-extensions-by-id-publisher-or")}
        }}));
        catalog.declare("dotdir.terminal","Terminal",&json!({"properties":{
          "terminal.integrated.cursorStyle":{"title":tr_static!("configuration-builtin-cursor-style"),"type":"string","scope":"application","default":"block","enum":["block","line","underline"],"enumItemLabels":["Block","Line","Underline"],"description":tr_static!("configuration-builtin-choose-the-cursor-shape-for-the")},
          "terminal.integrated.cursorBlinking":{"title":tr_static!("configuration-builtin-cursor-blinking"),"type":"boolean","scope":"application","default":false,"description":tr_static!("configuration-builtin-blink-the-cursor-in-the-command")},
          "dotdir.restoreTerminals":{"title":tr_static!("configuration-builtin-restore-terminals"),"type":"boolean","scope":"application","default":true,"description":tr_static!("configuration-builtin-reopen-shell-tabs-after-a-normal")},
          "dotdir.integratedPrompt":{"title":tr_static!("configuration-builtin-integrated-shell-prompt"),"type":"boolean","scope":"application","default":true,"description":tr_static!("configuration-builtin-use-the-command-line-as-the")},
          "dotdir.shellIntegration":{"title":tr_static!("configuration-builtin-shell-integration"),"type":"boolean","scope":"application","default":true,"description":tr_static!("configuration-builtin-load-shell-integration-hooks-in-new")},
          "dotdir.shellPrompts":{"title":tr_static!("configuration-builtin-shell-prompt-templates"),"type":"object","scope":"application","default":{},
            "markdownDescription":"Customize the command line and terminal transcript. Leave blank for the shell extension default. `*` applies to all shells unless overridden. Try `{time:%H:%M}`, `{date}`, `{vcs}`, `{if:error}exit {exit}{end}` or `{duration}`. Use `{user}`, `{host}`, `{shell}`, `{path}`, `{shortPath}` (home as ~), or `{folder}`. Set colors with `{fg:cyan}`, `{bg:#234567}` and `{reset}`. A space follows automatically. Example: `{fg:green}{user}@{host}{reset} {fg:cyan}{folder}>`",
            "properties":{"*":{"type":"string"},"bash":{"type":"string"},"zsh":{"type":"string"},"fish":{"type":"string"},"powershell":{"type":"string"}},
            "additionalProperties":{"type":"string"}},
          "dotdir.shell":{"title":tr_static!("configuration-builtin-default-shell"),"type":"string","scope":"application","default":"","description":tr_static!("configuration-builtin-executable-for-new-terminals-use-terminal")},
        }}));
        catalog.declare("dotdir.environment","Environment",&json!({"properties":{
          "dotdir.extensionLogLevel":{"title":tr_static!("configuration-builtin-extension-log-level"),"scope":"application","type":"string","enum":["off","trace","debug","info","warning","error"],"default":"info","description":"Minimum severity for extension log channels."}
        }}));
        catalog.declare("dotdir.updates","Application Updates",&json!({"properties":{
 "update.mode":{"title":tr_static!("configuration-builtin-update-mode"),"scope":"application","type":"string","enum":["default","start","manual","none"],"default":"default","description":tr_static!("configuration-builtin-official-releases-download-stable-updates-periodic")},
 "dotdir.updateIntervalHours":{"title":tr_static!("configuration-builtin-check-interval-hours"),"scope":"application","type":"integer","minimum":1,"maximum":720,"default":6},
 "dotdir.updateNotifications":{"title":tr_static!("configuration-builtin-show-update-notifications"),"scope":"application","type":"boolean","default":true}
 }}));
        catalog.declare("scm", "Source Control", &json!({"properties":{
            "scm.diffDecorations":{"title":tr_static!("configuration-builtin-change-indicators"),"type":"string","scope":"resource","default":"all",
                "enum":["all","gutter","overview","none"],
                "enumItemLabels":["Gutter and scrollbar","Gutter only","Scrollbar only","Off"],
                "description":tr_static!("configuration-builtin-show-source-control-changes-in-the")}
        }}));
        catalog.declare("editor", "Text Editor", &json!({"properties":{
            SEMANTIC:{"title":tr_static!("setting-semantic-token-colors"),"type":"object","default":{},"description":tr_static!("configuration-builtin-customize-semantic-highlighting-colors-and-styles")},
            "editor.semanticHighlighting.enabled":{"title":tr_static!("setting-semantic-highlighting"),"enum":[true,false,"configuredByTheme"],"default":"configuredByTheme","description":tr_static!("configuration-builtin-enable-semantic-highlighting-or-follow-the")},
            "editor.defaultFormatter":{"title":tr_static!("setting-default-formatter"),"type":["string","null"],"default":null,"scope":"language-overridable","description":tr_static!("configuration-builtin-extension-id-to-use-for-formatting")},
            "workbench.editorAssociations":{"title":tr_static!("setting-editor-associations"),"type":"object","default":{},"additionalProperties":{"type":"string"},"description":tr_static!("configuration-builtin-map-file-patterns-to-custom-editor")},
            "editor.tabSize":{"title":tr_static!("setting-tab-size"),"type":"integer","minimum":1,"maximum":32,"scope":"language-overridable","default":2,"description":tr_static!("configuration-builtin-number-of-spaces-displayed-for-a")},
            "editor.insertSpaces":{"title":tr_static!("setting-insert-spaces"),"type":"boolean","scope":"language-overridable","default":true,"description":tr_static!("configuration-builtin-insert-spaces-when-indenting")},
            "editor.lineNumbers":{"title":tr_static!("setting-line-numbers"),"type":"string","enum":["off","on"],"scope":"language-overridable","default":"off","description":tr_static!("configuration-builtin-show-line-numbers-in-the-editor")},
            "editor.formatOnSave":{"title":tr_static!("setting-format-on-save"),"type":"boolean","scope":"language-overridable","disallowConfigurationDefault":true,"default":false,"description":tr_static!("configuration-builtin-format-the-document-using-its-active")},
            "dotdir.files.numericSort":{"title":tr_static!("setting-numeric-sort"),"type":"boolean","default":true,"description":tr_static!("configuration-builtin-compare-numbers-in-file-names-by")},
            "dotdir.files.sortGroups":{"title":tr_static!("setting-sort-groups"),"type":"array","default":[],"description":"Ordered file groups and selection presets. First matching top or bottom group wins. Use preset for selection only. Example: [{\"name\":\"Sources\",\"masks\":\"*.rs;*.ts\",\"position\":\"top\"}]","items":(crate::sorting::schema())},
            "editor.codeLens":{"title":tr_static!("setting-codelens"),"type":"boolean","default":true,"description":tr_static!("configuration-builtin-show-codelens-actions-beside-lines-of")},
            "editor.inlayHints.enabled":{"title":tr_static!("setting-inlay-hints"),"enum":["on","off"],"default":"on","description":tr_static!("configuration-builtin-show-inline-hints-from-the-language")},
            "js/ts.inlayHints.variableTypes.enabled":{"title":tr_static!("setting-variable-types"),"type":"boolean","default":false,"description":tr_static!("configuration-builtin-show-inferred-variable-types")},
            "js/ts.inlayHints.parameterTypes.enabled":{"title":tr_static!("setting-parameter-types"),"type":"boolean","default":false,"description":tr_static!("configuration-builtin-show-inferred-parameter-types")},
            "js/ts.inlayHints.functionLikeReturnTypes.enabled":{"title":tr_static!("setting-return-types"),"type":"boolean","default":false,"description":tr_static!("configuration-builtin-show-inferred-return-types")},
            "js/ts.inlayHints.propertyDeclarationTypes.enabled":{"title":tr_static!("setting-property-types"),"type":"boolean","default":false,"description":tr_static!("configuration-builtin-show-inferred-property-types")},
            "js/ts.inlayHints.enumMemberValues.enabled":{"title":tr_static!("setting-enum-values"),"type":"boolean","default":false,"description":tr_static!("configuration-builtin-show-inferred-enum-member-values")},
            "js/ts.inlayHints.variableTypes.suppressWhenTypeMatchesName":{"title":tr_static!("setting-hide-redundant-variable-types"),"type":"boolean","default":true,"description":tr_static!("configuration-builtin-hide-redundant-variable-type-hints")},
            "js/ts.inlayHints.parameterNames.suppressWhenArgumentMatchesName":{"title":tr_static!("setting-hide-redundant-parameter-names"),"type":"boolean","default":true,"description":tr_static!("configuration-builtin-hide-redundant-parameter-names")},
            "js/ts.inlayHints.parameterNames.enabled":{"title":tr_static!("setting-parameter-names"),"enum":["none","literals","all"],"default":"literals","description":tr_static!("configuration-builtin-show-parameter-name-hints-for-javascript")}
        }}));
        catalog.prompts = crate::terminal::presets::Presets::bundled();
        catalog.refresh_prompt_choices();
        for prop in catalog.properties.values_mut() {
            prop.extension = None;
        }
        catalog
    }

    pub fn declare(&mut self, name: &str, title: &str, config: &Value) {
        for group in config
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(std::slice::from_ref(config))
        {
            let category = match group["title"].as_str() {
                Some(group_title) if !group_title.is_empty() && group_title != title => {
                    format!("{title} › {group_title}")
                }
                _ => title.to_owned(),
            };
            let namespace = setting_namespace(name, title, config, group);
            for (key, schema) in group["properties"].as_object().into_iter().flatten() {
                if schema["restricted"] == true {
                    self.restricted.insert(key.clone());
                }
                if let Some(default) = schema
                    .get("default")
                    .cloned()
                    .or_else(|| implicit_default(&schema["type"]))
                {
                    self.defaults.insert(key.clone(), default);
                    self.sources.insert(key.clone(), title.into());
                }
                self.properties.insert(
                    key.clone(),
                    Property {
                        category: category.clone(),
                        extension: Some(title.to_owned()),
                        label: setting_label(key, schema, namespace),
                        schema: schema.clone(),
                    },
                );
            }
        }
    }

    pub fn contribute(&mut self, title: &str, config: &Value) {
        let accepts_default = |properties: &BTreeMap<String, Property>, key: &str| {
            properties.get(key).is_none_or(|p| {
                p.schema["disallowConfigurationDefault"] != true
                    && !matches!(p.schema["scope"].as_str(), Some("machine" | "application"))
            })
        };
        for (key, value) in config.as_object().into_iter().flatten() {
            if !accepts_default(&self.properties, key) {
                continue;
            }
            let language = key.starts_with('[') && key.ends_with(']');
            let filtered;
            let v = if language {
                let Some(values) = value.as_object() else {
                    continue;
                };
                let allowed: Values = values
                    .iter()
                    .filter(|(k, _)| accepts_default(&self.properties, k))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                if allowed.is_empty() {
                    continue;
                }
                filtered = Value::Object(allowed);
                &filtered
            } else {
                value
            };
            merge(self.defaults.entry(key).or_insert(Value::Null), v);
            self.sources.insert(key.clone(), title.into());
            if language {
                self.language_selectors.insert(key.clone());
            }
            self.properties
                .entry(key.clone())
                .or_insert_with(|| Property {
                    category: title.into(),
                    extension: Some(title.to_owned()),
                    schema: json!({"type":value_type(v)}),
                    label: setting_label(key, &Value::Null, ""),
                });
        }
    }

    pub fn excluded_workspace_keys(&self, trusted: bool) -> Vec<String> {
        self.properties
            .iter()
            .filter(|(_, p)| matches!(p.schema["scope"].as_str(), Some("machine" | "application")))
            .map(|(key, _)| key.clone())
            .chain(self.restricted.iter().filter(|_| !trusted).cloned())
            .collect()
    }
    pub fn effective(
        &self,
        key: &str,
        settings: &Settings,
        workspace: Option<&Path>,
        lang: Option<&str>,
    ) -> Option<Value> {
        self.runtime_value(key, settings, workspace, lang, true)
    }

    pub fn runtime_value(
        &self,
        key: &str,
        settings: &Settings,
        workspace: Option<&Path>,
        lang: Option<&str>,
        trusted: bool,
    ) -> Option<Value> {
        let workspace = workspace
            .filter(|_| {
                !self.properties.get(key).is_some_and(|p| {
                    matches!(p.schema["scope"].as_str(), Some("machine" | "application"))
                })
            })
            .and_then(|p| settings.workspace_layer(p));
        let mut result = None;
        let mut apply = |layer: &Values, workspace_layer: bool| {
            if let Some(value) = layer.get(key) {
                let filtered;
                let value = if !trusted && workspace_layer && !self.restricted.is_empty() {
                    let Some(v) = self.allowed_workspace_value(key, value) else {
                        return;
                    };
                    filtered = v;
                    &filtered
                } else {
                    value
                };
                merge(result.get_or_insert(Value::Null), value);
            }
        };
        let layers = [
            (Some(&self.defaults), false),
            (Some(&settings.configuration), false),
            (workspace.as_deref(), true),
        ];
        for (layer, scoped) in layers {
            if let Some(layer) = layer {
                apply(layer, scoped);
            }
        }
        if let Some(lang) = lang {
            let single = format!("[{lang}]");
            let mut apply_language =
                |layer: &Values, scoped, selectors: &mut dyn Iterator<Item = &String>| {
                    for selector in selectors {
                        if selector != &single
                            && selector.starts_with('[')
                            && selector.ends_with(']')
                            && selector[1..selector.len() - 1]
                                .split("][")
                                .any(|s| s == lang)
                            && let Some(values) = layer.get(selector).and_then(Value::as_object)
                        {
                            apply(values, scoped);
                        }
                    }
                    if let Some(values) = layer.get(&single).and_then(Value::as_object) {
                        apply(values, scoped);
                    }
                };
            apply_language(&self.defaults, false, &mut self.language_selectors.iter());
            apply_language(
                &settings.configuration,
                false,
                &mut settings.configuration.keys(),
            );
            if let Some(layer) = workspace.as_deref() {
                apply_language(layer, true, &mut layer.keys());
            }
        }
        result
    }
    fn allowed_workspace_value(&self, key: &str, value: &Value) -> Option<Value> {
        if self
            .restricted
            .iter()
            .any(|id| key == id || key.strip_prefix(id).is_some_and(|s| s.starts_with('.')))
        {
            return None;
        }
        if self
            .restricted
            .iter()
            .any(|id| id.strip_prefix(key).is_some_and(|s| s.starts_with('.')))
        {
            return Some(Value::Object(
                value
                    .as_object()?
                    .iter()
                    .filter_map(|(name, child)| {
                        self.allowed_workspace_value(&format!("{key}.{name}"), child)
                            .map(|v| (name.clone(), v))
                    })
                    .collect(),
            ));
        }
        Some(value.clone())
    }
}

fn value_type(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}
fn implicit_default(ty: &Value) -> Option<Value> {
    Some(match ty.as_str()? {
        "boolean" => json!(false),
        "number" | "integer" => json!(0),
        "string" => json!(""),
        "array" => json!([]),
        "object" => json!({}),
        "null" => Value::Null,
        _ => return None,
    })
}

pub fn parse_input(schema: &Value, text: &str) -> anyhow::Result<Value> {
    let v = if schema["type"] == "string" {
        Value::String(text.into())
    } else {
        serde_json::from_str(text)?
    };
    let matches = |ty: &str| value_type(&v) == ty || ty == "integer" && (v.is_i64() || v.is_u64());
    let ok = match &schema["type"] {
        Value::String(t) => matches(t),
        Value::Array(ts) => ts.iter().filter_map(Value::as_str).any(matches),
        _ => true,
    };
    anyhow::ensure!(ok, "Expected {}", schema["type"]);
    if let Some(n) = v.as_f64() {
        anyhow::ensure!(
            schema["minimum"].as_f64().is_none_or(|min| n >= min)
                && schema["maximum"].as_f64().is_none_or(|max| n <= max),
            "Value is outside the allowed range"
        );
    }
    Ok(v)
}

#[derive(Clone)]
pub(crate) struct Target {
    pub key: String,
    pub workspace: Option<PathBuf>,
    pub language: Option<String>,
}

impl Target {
    pub fn explicit<'a>(&self, settings: &'a Settings) -> Option<&'a Value> {
        let layer = match &self.workspace {
            Some(root) => settings.project_layers.get(root)?,
            None => &settings.configuration,
        };
        match &self.language {
            Some(language) => layer.get(&format!("[{language}]"))?.get(&self.key),
            None => layer.get(&self.key),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restricted_workspace_values_preserve_user_values_and_unrestricted_siblings() {
        let catalog = Catalog {
            restricted: ["tool.options.binary".to_owned(), "tool.path".to_owned()].into(),
            ..Default::default()
        };
        let root = Path::new("workspace");
        let prefs = Settings {
            configuration: json!({"tool.options": {"binary":"user"}, "tool.path":"user"})
                .as_object()
                .unwrap()
                .clone(),
            workspaces: [(
                root.to_owned(),
                json!({
                    "tool.options": {"binary":"workspace", "enabled":true},
                    "[go][rust]": {"tool.path":"override"}
                })
                .as_object()
                .unwrap()
                .clone(),
            )]
            .into(),
            ..Default::default()
        };
        let read =
            |key, trusted| catalog.runtime_value(key, &prefs, Some(root), Some("go"), trusted);
        assert_eq!(read("tool.path", false), Some(json!("user")));
        assert_eq!(read("tool.path", true), Some(json!("override")));
        assert_eq!(
            read("tool.options", false),
            Some(json!({"binary":"user", "enabled":true}))
        );
    }

    #[test]
    fn settings_use_contributed_names_and_readable_ids() {
        let mut catalog = Catalog::default();
        catalog.declare(
            "go",
            "Go",
            &json!([
                {"title":"Go","properties":{"go.inlayHints.constantValues":{"type":"boolean"}}},
                {"id":"tools","title":"Outils","properties":{
                    "tools.HTTPServerURL":{"type":"string"},
                    "tools.port":{"type":"number","title":"Port du serveur"}
                }}
            ]),
        );
        assert_eq!(
            catalog.properties["go.inlayHints.constantValues"].label,
            "Inlay Hints: Constant Values"
        );
        assert_eq!(
            catalog.properties["tools.HTTPServerURL"].label,
            "HTTP Server URL"
        );
        assert_eq!(catalog.properties["tools.port"].label, "Port du serveur");
        assert_eq!(catalog.properties["tools.port"].category, "Go › Outils");
        assert_eq!(
            setting_label("gopher.path", &Value::Null, "go"),
            "Gopher: Path"
        );
    }

    #[test]
    fn workspace_formatter_is_language_specific_and_reloadable() {
        let root = tempfile::tempdir().unwrap();
        let path = crate::project_settings::path(root.path());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let catalog = Catalog::builtin();
        let mut settings = Settings::default();
        let key = "editor.defaultFormatter";
        settings
            .configuration
            .insert(key.into(), json!("user.default"));
        for id in ["demo.first", "demo.second"] {
            std::fs::write(
                &path,
                format!(r#"{{"[typescript]":{{"editor.defaultFormatter":"{id}"}}}}"#),
            )
            .unwrap();
            settings.project_layers.insert(
                root.path().into(),
                crate::project_settings::read(root.path()).unwrap(),
            );
            assert_eq!(
                catalog.runtime_value(key, &settings, Some(root.path()), Some("typescript"), true),
                Some(json!(id))
            );
            assert_eq!(
                catalog.runtime_value(key, &settings, Some(root.path()), Some("javascript"), true),
                Some(json!("user.default"))
            );
        }
    }

    #[test]
    fn formatting_on_save_requires_opt_in_even_with_a_language_default() {
        let mut catalog = Catalog::builtin();
        catalog.contribute(
            "Go",
            &json!({
                "editor.formatOnSave": true,
                "[go]": {"editor.formatOnSave": true, "editor.insertSpaces": false}
            }),
        );
        let mut settings = Settings::default();
        assert_eq!(
            catalog.effective("editor.formatOnSave", &settings, None, Some("go")),
            Some(json!(false))
        );
        assert_eq!(catalog.defaults["[go]"]["editor.insertSpaces"], false);
        settings
            .configuration
            .insert("[go]".into(), json!({"editor.formatOnSave": true}));
        assert_eq!(
            catalog.effective("editor.formatOnSave", &settings, None, Some("go")),
            Some(json!(true))
        );
        assert_eq!(
            catalog.effective("editor.formatOnSave", &settings, None, Some("rust")),
            Some(json!(false))
        );
    }

    #[test]
    fn defaults_layer_by_property_and_reset_reveals_inherited_values() {
        let key = "fixture.options";
        let mut catalog = Catalog::builtin();
        catalog.declare(
            "fixture",
            "Provider",
            &json!({"properties": {
                key: {"type":"object","default":{"nested":{"a":1},"list":[1,2]}},
                "fixture.machine": {"type":"string","scope":"machine","default":"local"}
            }}),
        );
        catalog.contribute(
            "Defaults pack",
            &json!({
                key: {"nested":{"b":2},"list":[3]},
                "fixture.machine":"ignored",
                "[python][rust]": {key:{"lang":"both"}},
                "[python]": {key:{"lang":"python"}}
            }),
        );
        let mut profile = Settings::default();
        let root = Path::new("/workspace");
        profile.configuration.insert(key.into(), json!({"list":[]}));
        profile
            .workspaces
            .entry(root.into())
            .or_default()
            .insert(key.into(), json!({"nested":{"a":4}}));
        assert_eq!(
            catalog.effective(key, &profile, Some(root), Some("python")),
            Some(json!({
                "nested":{"a":4,"b":2},"list":[],"lang":"python"
            }))
        );
        profile.workspaces.clear();
        assert_eq!(
            catalog.effective(key, &profile, Some(root), Some("rust")),
            Some(json!({
                "nested":{"a":1,"b":2},"list":[],"lang":"both"
            }))
        );
        profile.configuration.clear();
        assert_eq!(
            catalog.effective(key, &profile, None, None),
            Some(json!({"nested":{"a":1,"b":2},"list":[3]}))
        );
        assert_eq!(catalog.defaults["fixture.machine"], "local");
        assert_eq!(catalog.sources[key], "Defaults pack");
        assert!(catalog.properties.contains_key(SEMANTIC));
        assert!(parse_input(&json!({"type":"integer","minimum":1}), "0").is_err());
        assert!(parse_input(&json!({"type":"object"}), "[]").is_err());
        assert_eq!(
            parse_input(&json!({"type":"string"}), "false").unwrap(),
            "false"
        );
    }
}
