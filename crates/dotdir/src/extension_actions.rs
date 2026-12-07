//! Shared command metadata. Runtime dispatch stays with the owning extension.
use crate::{app::resource_menus::Menus, vscode_nls::ManifestMessages, vscode_when::Rule};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct ActionManifest {
    pub commands: Vec<ManifestCommand>,
    menus: ManifestMenus,
    #[serde(deserialize_with = "manifest_bindings")]
    keybindings: Vec<ManifestBinding>,
}
pub(crate) struct Actions {
    pub commands: Vec<ExtensionCommand>,
    pub menus: Menus,
    pub configuration_context_keys: BTreeSet<String>,
}

impl ActionManifest {
    pub fn translate(
        self,
        runtime: &str,
        id: &str,
        messages: &ManifestMessages,
        groups: &Value,
    ) -> Actions {
        let namespace = id.bytes().map(|b| format!("{b:02x}")).collect::<String>();
        let mut shortcuts: BTreeMap<String, Vec<Shortcut>> = BTreeMap::new();
        for (index, binding) in self.keybindings.iter().enumerate() {
            if let Some(shortcut) = binding.shortcut(&namespace, index) {
                shortcuts
                    .entry(binding.command.clone())
                    .or_default()
                    .push(shortcut);
            }
        }
        let mut commands: Vec<_> = self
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
                    id: format!("{runtime}:{id}:{}", command.command),
                    enabled: Rule::parse(command.enablement.as_deref()),
                    palette_rules: self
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
                    id: format!("{runtime}:{id}:{command}"),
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

        let mut menu_data = serde_json::json!({"contributes":{"menus":groups["menus"],"submenus":groups["submenus"]}});
        messages.localize(&mut menu_data);
        let menus = Menus::read(&menu_data, &mut configuration_context_keys);
        Actions {
            commands,
            menus,
            configuration_context_keys,
        }
    }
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
pub(crate) struct ManifestCommand {
    pub command: String,
    pub title: String,
    pub category: Option<String>,
    pub enablement: Option<String>,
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

fn command_title(category: Option<&str>, title: &str) -> String {
    match category {
        Some(category) => format!("{category}: {title}"),
        None => title.into(),
    }
}
