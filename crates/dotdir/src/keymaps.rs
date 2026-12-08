use crate::commands::{COMMANDS, RunCommand};
use anyhow::{Result, ensure};
use gpui_kit::{App, KeyBinding, KeyBindingContextPredicate, KeyBindingMetaIndex};
use serde::Deserialize;
use std::rc::Rc;

pub(crate) const KEYMAP_BINDING: KeyBindingMetaIndex = KeyBindingMetaIndex(1);

#[derive(Default)]
pub(crate) struct Keymaps(Vec<Profile>);

#[derive(Deserialize)]
struct Profile {
    id: String,
    label: String,
    bindings: Vec<Binding>,
}

#[derive(Deserialize)]
struct Binding {
    key: String,
    mac: Option<String>,
    command: String,
    context: Option<String>,
}

impl Keymaps {
    pub fn bundled() -> Self {
        let mut keymaps = Self::default();
        let manifest = include_str!("../../../extensions/embedded/ide-keymaps/extension.yaml");
        keymaps
            .register(
                dotdir_extension_api::manifest_str(manifest).expect("bundled keymap manifest"),
            )
            .expect("valid bundled keymaps");
        keymaps
    }

    pub fn register(&mut self, manifest: serde_json::Value) -> Result<()> {
        #[derive(Deserialize)]
        struct Manifest {
            id: String,
            api_version: u32,
            keymaps: Vec<Profile>,
        }
        let manifest: Manifest = serde_json::from_value(crate::bundled::service_data(manifest)?)?;
        ensure!(
            manifest.api_version == dotdir_extension_host::API_VERSION,
            "Unsupported extension API version"
        );
        ensure!(
            !manifest.id.is_empty() && !manifest.id.contains('/'),
            "Invalid extension ID"
        );
        let mut profiles = manifest.keymaps;
        let mut ids = std::collections::HashSet::new();
        for profile in &mut profiles {
            ensure!(
                !profile.id.is_empty()
                    && !profile.id.contains('/')
                    && !profile.label.trim().is_empty(),
                "Invalid keymap ID or label"
            );
            profile.id = format!("{}/{}", manifest.id, profile.id);
            ensure!(
                ids.insert(profile.id.clone())
                    && !self.0.iter().any(|current| current.id == profile.id),
                "Duplicate keymap {}",
                profile.id
            );
            ensure!(!profile.bindings.is_empty(), "Empty keymap {}", profile.id);
            for binding in &profile.bindings {
                ensure!(
                    COMMANDS.iter().any(|command| command.id == binding.command),
                    "Unknown DotDir command {}",
                    binding.command
                );
                if let Some(context) = &binding.context {
                    KeyBindingContextPredicate::parse(context)?;
                }
            }
        }
        self.0.extend(profiles);
        Ok(())
    }

    pub fn choices(&self) -> impl Iterator<Item = (String, String)> + '_ {
        self.0.iter().map(|p| (p.id.clone(), p.label.clone()))
    }

    pub fn bindings(&self, selected: Option<&str>, cx: &App) -> Vec<KeyBinding> {
        self.0
            .iter()
            .find(|profile| Some(profile.id.as_str()) == selected)
            .into_iter()
            .flat_map(|profile| &profile.bindings)
            .filter_map(|binding| {
                let command = COMMANDS
                    .iter()
                    .find(|command| command.id == binding.command)?;
                let key = if cfg!(target_os = "macos") {
                    binding.mac.as_deref().unwrap_or(&binding.key)
                } else {
                    &binding.key
                };
                let context = binding.context.as_deref().unwrap_or(command.context);
                let context = Rc::new(KeyBindingContextPredicate::parse(context).ok()?);
                let result = KeyBinding::load(
                    key,
                    Box::new(RunCommand {
                        id: command.id.into(),
                    }),
                    Some(context),
                    false,
                    None,
                    cx,
                );
                match result {
                    Ok(binding) => Some(binding.with_meta(KEYMAP_BINDING)),
                    Err(error) => {
                        eprintln!("Cannot bind IDE keymap shortcut {key}: {error}");
                        None
                    }
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{Keystroke, OperatingSystem};

    #[test]
    fn bundled_profiles_contribute_valid_shortcuts() {
        let keymaps = Keymaps::bundled();
        assert_eq!(keymaps.choices().count(), 5);
        for profile in keymaps.0 {
            for binding in profile.bindings {
                for shortcut in std::iter::once(binding.key).chain(binding.mac) {
                    for stroke in shortcut.split_whitespace() {
                        assert!(
                            Keystroke::parse_with_os(stroke, OperatingSystem::Windows).is_ok(),
                            "{shortcut}"
                        );
                    }
                }
            }
        }
    }
}
