//! VS Code configuration declarations and contributed defaults, including packages
//! that have no executable entry point. User values live in the existing profile.
use crate::vscode::Settings;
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
    pub fn builtin() -> Self {
        let mut catalog = Self::default();
        catalog.declare("files","Files",&json!({"properties":{
            "files.hotExit":{
                "title":"Hot Exit","scope":"application","type":"string",
                "enum":["off","onExit","onExitAndWindowClose"],"default":"onExit",
                "enumDescriptions":["Prompt before discarding edits. Do not keep recovery drafts.","Restore drafts after quitting, updating or closing the last window.","Also restore drafts from individually closed windows at the next launch."],
                "description":"Keep unsaved local text and untitled tabs in the profile database. Drafts contain the full text and are not encrypted by DotDir."
            },
            "files.associations":{"type":"object","scope":"resource","default":{},"additionalProperties":{"type":"string"},"description":"Map filename or path patterns to language IDs. For example, map *.configdata to json."},
            "files.encoding":{"type":"string","default":"utf8","scope":"language-overridable","description":"Default text encoding for local files. A byte order mark takes precedence."}}}));
        catalog.declare("extensions","Extensions",&json!({"properties":{
            "extensions.allowed":{"title":"Allowed Extensions","scope":"application","type":"object","default":{"*":true},"description":"Allow extensions by ID, publisher or wildcard. A machine policy takes precedence. Use true, false, stable or an array of exact versions."}
        }}));
        catalog.declare("dotdir.terminal","Terminal",&json!({"properties":{
          "terminal.integrated.cursorStyle":{"title":"Cursor Style","type":"string","scope":"application","default":"block","enum":["block","line","underline"],"enumItemLabels":["Block","Line","Underline"],"description":"Choose the cursor shape for the command line and terminal."},
          "terminal.integrated.cursorBlinking":{"title":"Cursor Blinking","type":"boolean","scope":"application","default":false,"description":"Blink the cursor in the command line and terminal."},
          "dotdir.restoreTerminals":{"title":"Restore Terminals","type":"boolean","scope":"application","default":true,"description":"Reopen shell tabs after a normal exit. Scrollback, command history and drafts are saved locally and may contain sensitive text. Running processes cannot be resumed."},
          "dotdir.integratedPrompt":{"title":"Integrated Shell Prompt","type":"boolean","scope":"application","default":true,"description":"Use the command line as the prompt in new supported interactive shells."},
          "dotdir.shellIntegration":{"title":"Shell Integration","type":"boolean","scope":"application","default":true,"description":"Load shell integration hooks in new terminals."},
          "dotdir.shellPrompts":{"title":"Shell Prompt Templates","type":"object","scope":"application","default":{},
            "markdownDescription":"Customize the command line and terminal transcript. Leave blank for the shell extension default. `*` applies to all shells unless overridden. Try `{time:%H:%M}`, `{date}`, `{vcs}`, `{if:error}exit {exit}{end}` or `{duration}`. Use `{user}`, `{host}`, `{shell}`, `{path}`, `{shortPath}` (home as ~), or `{folder}`. Set colors with `{fg:cyan}`, `{bg:#234567}` and `{reset}`. A space follows automatically. Example: `{fg:green}{user}@{host}{reset} {fg:cyan}{folder}>`",
            "properties":{"*":{"type":"string"},"bash":{"type":"string"},"zsh":{"type":"string"},"fish":{"type":"string"},"powershell":{"type":"string"}},
            "additionalProperties":{"type":"string"}},
          "dotdir.shell":{"title":"Default Shell","type":"string","scope":"application","default":"","description":"Executable for new terminals. Use Terminal: Select Default Shell in F1 to choose an installed shell, or leave empty for the system default."},
        }}));
        catalog.declare("dotdir.environment","Environment",&json!({"properties":{
          "dotdir.extensionLogLevel":{"title":"Extension Log Level","scope":"application","type":"string","enum":["off","trace","debug","info","warning","error"],"default":"info","description":"Minimum severity for extension log channels."}
        }}));
        catalog.declare("dotdir.updates","Application Updates",&json!({"properties":{
 "update.mode":{"title":"Update Mode","scope":"application","type":"string","enum":["default","start","manual","none"],"default":"default","description":"Official releases download stable updates periodically, at startup only, manually, or never. Restart to install."},
 "dotdir.updateIntervalHours":{"title":"Check Interval (hours)","scope":"application","type":"integer","minimum":1,"maximum":720,"default":6},
 "dotdir.updateNotifications":{"title":"Show Update Notifications","scope":"application","type":"boolean","default":true}
 }}));
        catalog.declare("dotdir.git", "Git", &json!({"properties":{
            "git.autofetch":{"title":"Auto Fetch","scope":"resource","enum":[false,true,"all"],"enumItemLabels":["Off","Default remote","All remotes"],"enumDescriptions":["Off","Fetch the default remote","Fetch all remotes"],"default":false,"restricted":true,"disallowConfigurationDefault":true,"description":"Automatically refresh incoming and outgoing commit counts by fetching remote changes in trusted repositories while DotDir is focused. Pauses on metered connections."},
            "git.autofetchPeriod":{"title":"Auto Fetch Period","type":"number","scope":"resource","minimum":1,"default":180,"description":"Seconds between automatic Git fetches."},
            "dotdir.git.enabled":{"title":"Bundled Git Status","type":"boolean","scope":"application","default":true,"description":"Show local Git changes on files and folders, including in Restricted Mode. Show the branch and change count when no extension supplies repository controls."}
        }}));
        catalog.declare("scm", "Source Control", &json!({"properties":{
            "scm.diffDecorations":{"title":"Change Indicators","type":"string","scope":"resource","default":"all",
                "enum":["all","gutter","overview","none"],
                "enumItemLabels":["Gutter and scrollbar","Gutter only","Scrollbar only","Off"],
                "description":"Show source control changes in the left gutter, on the right scrollbar, or both in the text editor and viewer."}
        }}));
        catalog.declare("editor", "Text Editor", &json!({"properties":{
            SEMANTIC:{"type":"object","default":{},"description":"Customize semantic highlighting colors and styles."},
            "editor.semanticHighlighting.enabled":{"enum":[true,false,"configuredByTheme"],"default":"configuredByTheme","description":"Enable semantic highlighting or follow the current theme."},
            (crate::typescript::SETTING):{
                "title":"TypeScript Provider","type":"string","scope":"language-overridable","restricted":true,
                "disallowConfigurationDefault":true,"default":"auto",
                "enum":["auto","native","external","disabled","bundled"],
                "enumDescriptions":["Prefer an enabled matching extension, otherwise use the installed native TypeScript provider.","Use the native TypeScript extension from the DotDir Marketplace in trusted folders.","Require an enabled matching VS Code extension.","Turn off language services for local JavaScript and TypeScript editors.","Compatibility alias for Native."],
                "description":"Choose the language server for local JavaScript and TypeScript files, including JSX and TSX. Changes apply to open editors. Workspace overrides require trust."
            },
            "editor.defaultFormatter":{"type":["string","null"],"default":null,"scope":"language-overridable","description":"Extension ID to use for formatting, or dotdir.typescript for native TypeScript. Leave unset to use the first available formatter."},
            "workbench.editorAssociations":{"type":"object","default":{},"additionalProperties":{"type":"string"},"description":"Map file patterns to custom editor view types. Use default for the built-in editor."},
            "editor.tabSize":{"type":"integer","minimum":1,"maximum":32,"scope":"language-overridable","default":2,"description":"Number of spaces displayed for a tab."},
            "editor.insertSpaces":{"type":"boolean","scope":"language-overridable","default":true,"description":"Insert spaces when indenting."},
            "editor.lineNumbers":{"type":"string","enum":["off","on"],"scope":"language-overridable","default":"off","description":"Show line numbers in the editor."},
            "editor.formatOnSave":{"type":"boolean","scope":"language-overridable","disallowConfigurationDefault":true,"default":false,"description":"Format the document using its active formatter when saving."},
            "dotdir.files.numericSort":{"type":"boolean","default":true,"description":"Compare numbers in file names by value (file2 before file11)."},
            "dotdir.files.sortGroups":{"type":"array","default":[],"description":"Ordered file groups and selection presets. First matching top or bottom group wins. Use preset for selection only. Example: [{\"name\":\"Sources\",\"masks\":\"*.rs;*.ts\",\"position\":\"top\"}]","items":(crate::sorting::schema())},
            "editor.codeLens":{"type":"boolean","default":true,"description":"Show CodeLens actions beside lines of code."},
            "editor.inlayHints.enabled":{"enum":["on","off"],"default":"on","description":"Show inline hints from the language server."},
            "js/ts.inlayHints.variableTypes.enabled":{"type":"boolean","default":false,"description":"Show inferred variable types."},
            "js/ts.inlayHints.parameterTypes.enabled":{"type":"boolean","default":false,"description":"Show inferred parameter types."},
            "js/ts.inlayHints.functionLikeReturnTypes.enabled":{"type":"boolean","default":false,"description":"Show inferred return types."},
            "js/ts.inlayHints.propertyDeclarationTypes.enabled":{"type":"boolean","default":false,"description":"Show inferred property types."},
            "js/ts.inlayHints.enumMemberValues.enabled":{"type":"boolean","default":false,"description":"Show inferred enum member values."},
            "js/ts.inlayHints.variableTypes.suppressWhenTypeMatchesName":{"type":"boolean","default":true,"description":"Hide redundant variable type hints."},
            "js/ts.inlayHints.parameterNames.suppressWhenArgumentMatchesName":{"type":"boolean","default":true,"description":"Hide redundant parameter names."},
            "js/ts.inlayHints.parameterNames.enabled":{"enum":["none","literals","all"],"default":"literals","description":"Show parameter name hints for JavaScript and TypeScript."}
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
