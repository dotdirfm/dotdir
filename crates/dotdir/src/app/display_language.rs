use super::appearance::PreferenceChoice;
use super::*;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};

// Keep autonyms recognizable even when the current UI language is unfamiliar.
const LANGUAGES: &[(&str, &str)] = &[("en", "English"), ("ru", "Русский"), ("zh-CN", "简体中文")];

pub(super) fn label(tag: Option<&str>) -> String {
    match tag {
        None => crate::tr!("language-system"),
        Some(code) => LANGUAGES
            .iter()
            .find(|(id, _)| code.eq_ignore_ascii_case(id))
            .map_or(code, |(_, name)| *name)
            .to_owned(),
    }
}

fn choices(current: Option<&str>) -> Vec<Option<String>> {
    let mut tags = vec![None];
    for &(code, _) in LANGUAGES {
        let tag = current
            .filter(|tag| tag.eq_ignore_ascii_case(code))
            .unwrap_or(code);
        tags.push(Some(tag.into()));
    }
    // Preserve custom locale overrides used by third-party extensions.
    if let Some(code) = current
        && !tags.iter().any(|tag| tag.as_deref() == Some(code))
    {
        tags.push(Some(code.to_owned()));
    }
    tags
}

fn needs_restart(tag: Option<&str>, running: &str) -> bool {
    let selected = crate::vscode_nls::Locale::detect(tag);
    !selected.as_str().eq_ignore_ascii_case(running)
}

impl DotDir {
    pub(crate) fn choose_display_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let choices = choices(self.settings.vscode.locale.as_deref())
            .into_iter()
            .map(PreferenceChoice::DisplayLanguage)
            .collect();
        self.show_preference_choices(&crate::tr!("language-command"), choices, window, cx);
    }

    pub(crate) fn display_language_control(&self, cx: &Context<Self>) -> Div {
        let current = self.settings.vscode.locale.clone();
        let owner = cx.weak_entity();
        let title = crate::tr!("language-title");
        let dropdown = self
            .dropdown_button("display-language", cx)
            .label(label(current.as_deref()))
            .accessibility_label(title.clone())
            .dropdown_menu(move |mut menu, _, _| {
                for tag in choices(current.as_deref()) {
                    let owner = owner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label(tag.as_deref()))
                            .checked(tag == current)
                            .on_click(move |_, window, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.set_display_language(tag.clone(), window, cx)
                                });
                            }),
                    );
                }
                menu
            });
        let mut row = div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap_2()
            .child(title)
            .child(dropdown);
        if needs_restart(
            self.settings.vscode.locale.as_deref(),
            dotdir_i18n::locale(),
        ) {
            row = row.child(self.button(
                "restart-for-language",
                crate::tr!("language-restart-now"),
                |this, window, cx| this.exit_application(false, ExitAction::Restart, window, cx),
                cx,
            ));
        }
        div().flex().flex_col().gap_1().child(row).child(
            div()
                .text_color(self.palette.muted)
                .whitespace_normal()
                .child(crate::tr!("language-help")),
        )
    }

    pub(super) fn set_display_language(
        &mut self,
        tag: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.vscode.locale != tag
            && let Err(error) = self.update_shared_settings(|s| s.vscode.locale = tag.clone(), cx)
        {
            self.report_error(crate::tr!("language-save-error"), &error, cx);
            return;
        }
        cx.notify();
        if !needs_restart(tag.as_deref(), dotdir_i18n::locale()) {
            return;
        }
        let detail = crate::tr!("language-restart-detail", language = label(tag.as_deref()));
        let answer = window.prompt(
            PromptLevel::Info,
            &crate::tr!("language-restart-title"),
            Some(&detail),
            &[
                PromptButton::cancel(crate::tr!("language-later")),
                PromptButton::new(crate::tr!("language-restart-now")),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if matches!(answer.await, Ok(1)) {
                let _ = this.update_in(cx, |this, window, cx| {
                    if this.workspace.snapshot().settings.vscode.locale == tag {
                        this.exit_application(false, ExitAction::Restart, window, cx);
                    }
                });
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{Settings, choices, label, needs_restart};
    #[test]
    fn language_options_preserve_custom_locales() {
        assert_eq!(
            choices(None),
            vec![
                None,
                Some("en".into()),
                Some("ru".into()),
                Some("zh-CN".into())
            ]
        );
        assert_eq!(choices(Some("zh-cn")).len(), 4);
        assert_eq!(label(Some("zh-cn")), "简体中文");
        assert_eq!(
            choices(Some("fr-CA")).last().unwrap().as_deref(),
            Some("fr-CA")
        );
        assert!(!needs_restart(Some("zh_CN"), "zh-CN"));
        assert!(needs_restart(Some("ru"), "en"));
    }

    #[test]
    fn language_preference_round_trips_and_system_default_removes_override() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("settings.json");
        let mut settings = Settings::default();
        settings.vscode.enabled.push("dotdirfm.git".into());
        for choice in choices(None).into_iter().skip(1).chain([None]) {
            settings.vscode.locale = choice.clone();
            settings.save(&path)?;
            settings = Settings::load(&path)?;
            assert_eq!(settings.vscode.locale, choice);
            assert!(
                settings
                    .vscode
                    .enabled
                    .iter()
                    .any(|id| id == "dotdirfm.git")
            );
            if choice.is_none() {
                let json: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
                assert!(json["vscode"].get("locale").is_none());
            }
        }
        Ok(())
    }
}
