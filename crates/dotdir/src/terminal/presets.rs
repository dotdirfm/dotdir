//! Declarative prompt contributions share one registry with the F9 picker.
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(serde::Deserialize)]
struct Preset {
    id: String,
    label: String,
    #[serde(default)]
    description: String,
    template: String,
}

#[derive(Default)]
pub(crate) struct Presets(BTreeMap<String, Preset>);

impl Presets {
    pub fn bundled() -> Self {
        let manifest = crate::bundled::declaration(include_str!(
            "../../../../extensions/embedded/shell-prompts/extension.yaml"
        ));
        let mut presets = Self::default();
        presets.register(
            &manifest.identity.id(),
            &manifest.contributions["dotdirShellPrompts"],
        );
        presets
    }

    pub fn register(&mut self, owner: &str, entries: &Value) {
        for entry in entries.as_array().into_iter().flatten() {
            let Ok(mut p) = serde_json::from_value::<Preset>(entry.clone()) else {
                continue;
            };
            if owner == "dotdir.shell-prompts" {
                for (field, label) in [("label", &mut p.label), ("description", &mut p.description)]
                {
                    *label = match (p.id.as_str(), field) {
                        ("minimal", "label") => tr_static!("prompt-minimal-label"),
                        ("minimal", "description") => tr_static!("prompt-minimal-description"),
                        ("classic", "label") => tr_static!("prompt-classic-label"),
                        ("classic", "description") => tr_static!("prompt-classic-description"),
                        ("robby", "description") => tr_static!("prompt-robby-description"),
                        ("worktree", "label") => tr_static!("prompt-worktree-label"),
                        ("worktree", "description") => tr_static!("prompt-worktree-description"),
                        ("clock", "label") => tr_static!("prompt-clock-label"),
                        ("clock", "description") => tr_static!("prompt-clock-description"),
                        ("blocks", "label") => tr_static!("prompt-blocks-label"),
                        ("blocks", "description") => tr_static!("prompt-blocks-description"),
                        _ => continue,
                    }
                    .to_owned();
                }
            }
            if p.id.is_empty()
                || !p
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
                || p.label.trim().is_empty()
                || p.template.trim().is_empty()
                || p.template.len() > 4096
                || p.template.chars().any(char::is_control)
            {
                continue;
            }
            self.0.entry(format!("{owner}/{}", p.id)).or_insert(p);
        }
    }

    pub fn get(&self, id: &str) -> Option<&str> {
        Some(&self.0.get(id)?.template)
    }

    pub fn schema(&self) -> Value {
        let mut values = vec!["", "default", "custom"];
        let mut labels = vec![
            tr_static!("presets-schema-automatic"),
            tr_static!("presets-schema-shell-default"),
            tr_static!("presets-schema-custom-template"),
        ];
        let mut descriptions = vec![
            tr_static!("presets-schema-inherit-the-shared-preset-or-use"),
            tr_static!("presets-schema-use-the-integration-s-own-prompt-even"),
            tr_static!("presets-schema-use-the-matching-shell-prompt-templates"),
        ];
        for (id, p) in &self.0 {
            values.push(id);
            labels.push(&p.label);
            descriptions.push(&p.description);
        }
        let choice = json!({"type":"string","default":"","enum":values,"enumItemLabels":labels,"enumDescriptions":descriptions});
        let mut schema = json!({"title":tr_static!("presets-schema-shell-prompt-presets"),"scope":"application","type":"object","default":{},
            "description":tr_static!("presets-schema-choose-a-prompt-for-all-shells"),
            "properties":{"*":choice,"bash":choice,"fish":choice,"powershell":choice,"zsh":choice},
            "additionalProperties":choice});
        for (key, label) in [
            ("*", tr_static!("presets-schema-all-shells")),
            ("bash", "Bash"),
            ("fish", "Fish"),
            ("powershell", "PowerShell"),
            ("zsh", "Zsh"),
        ] {
            schema["properties"][key]["title"] = label.into();
        }
        schema
    }
}

impl crate::configuration::Catalog {
    pub fn refresh_prompt_choices(&mut self) {
        self.declare(
            "dotdir.terminal",
            "Terminal",
            &json!({"properties":{"dotdir.shellPromptPreset":self.prompts.schema()}}),
        );
        self.properties
            .get_mut("dotdir.shellPromptPreset")
            .unwrap()
            .extension = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::template::Template;

    #[test]
    fn shared_choice_shell_override_and_missing_preset_fallback() {
        let p = Presets::bundled();
        assert_eq!(p.0.len(), 6);
        let t = Template::discover("zsh", None, true);
        let mut settings = json!({"dotdir.shellPromptPreset":{"*":"dotdir.shell-prompts/minimal"},"dotdir.shellPrompts":{"zsh":"custom"}});
        let render = |s: &Value| {
            t.configured(
                "/work/site",
                s.as_object().unwrap(),
                &p,
                None,
                Default::default(),
            )
            .text
        };
        assert_eq!(render(&settings), "site ❯ ");
        for (choice, expected) in [
            ("custom", "custom "),
            ("default", "/work/site> "),
            ("missing/theme", "/work/site> "),
            ("dotdir.shell-prompts/robby", "➜ site "),
            ("", "site ❯ "),
        ] {
            settings["dotdir.shellPromptPreset"]["zsh"] = choice.into();
            assert_eq!(render(&settings), expected);
        }
    }

    #[test]
    fn minimal_arrow_tracks_last_exit_and_resets_command_color() {
        let presets = Presets::bundled();
        let settings = json!({"dotdir.shellPromptPreset":{"*":"dotdir.shell-prompts/minimal"}});
        for (code, index) in [(0, 2), (7, 1)] {
            let last = crate::terminal::variables::LastCommand {
                code: Some(code),
                duration: None,
            };
            let prompt = Template::default().configured(
                "/tmp/site",
                settings.as_object().unwrap(),
                &presets,
                None,
                last,
            );
            assert_eq!(prompt.text, "site ❯ ");
            let (_, style) = prompt
                .spans
                .iter()
                .find(|(r, _)| &prompt.text[r.clone()] == "❯")
                .unwrap();
            assert_eq!(style.fg, Some(super::super::Color::Indexed(index)));
            assert!(prompt.spans.last().unwrap().1.fg.is_none());
        }
    }

    #[test]
    fn installed_contributions_reach_settings_and_disappear_on_removal() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("demo.prompts");
        std::fs::create_dir(&root).unwrap();
        let manifest = json!({"name":"prompts","publisher":"demo","version":"1.0.0","engines":{"vscode":"^1.90.0"},"contributes":{"dotdirShellPrompts":[
            {"id":"small","label":"Small","template":"{folder}$"},
            {"id":"unsafe","label":"Bad","template":"\u{1b}[2J"}
        ]}});
        std::fs::write(root.join("package.json"), manifest.to_string()).unwrap();
        let discover =
            || crate::extension_adapter::discover_with_catalog(tmp.path(), &Default::default()).1;
        let catalog = discover();
        assert_eq!(catalog.prompts.get("demo.prompts/small"), Some("{folder}$"));
        assert_eq!(catalog.prompts.get("demo.prompts/unsafe"), None);
        let choices =
            &catalog.properties["dotdir.shellPromptPreset"].schema["properties"]["*"]["enum"];
        assert!(
            choices
                .as_array()
                .unwrap()
                .contains(&json!("demo.prompts/small"))
        );
        std::fs::remove_file(root.join("package.json")).unwrap();
        assert_eq!(discover().prompts.get("demo.prompts/small"), None);
    }
}
