use super::*;

#[derive(Clone)]
pub(crate) enum PreferenceChoice {
    Builtin(crate::theme::Builtin),
    Font(Option<String>),
    Keymap(Option<String>, String),
    WheelSensitivity(u16),
    DisplayLanguage(Option<String>),
    DefaultIcons,
    Color(ThemeSource),
    Icons {
        root: PathBuf,
        id: String,
        label: String,
    },
    LoadColor,
    LoadIcons,
}

impl PreferenceChoice {
    fn label(&self) -> String {
        match self {
            Self::Builtin(t) => format!("{} (Built-in)", t.label),
            Self::Font(None) => tr_static!("appearance-label-system-default").into(),
            Self::Font(Some(name)) if name == crate::hex_view::MONO_FONT => {
                crate::tr!("appearance-label-monospace", name = name.to_string())
            }
            Self::Font(Some(name)) => name.clone(),
            Self::Keymap(_, label) => label.clone(),
            Self::DisplayLanguage(tag) => display_language::label(tag.as_deref()),
            Self::WheelSensitivity(percent) => format!("{percent}%"),
            Self::DefaultIcons => tr_static!("appearance-label-built-in-file-icons").into(),
            Self::Color(source) => source.label.clone().unwrap_or_else(|| {
                source
                    .path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            }),
            Self::Icons { label, .. } => label.clone(),
            Self::LoadColor => tr_static!("appearance-label-load-color-theme-from-path").into(),
            Self::LoadIcons => tr_static!("appearance-label-load-file-icon-theme-from-path").into(),
        }
    }
}

impl DotDir {
    pub(crate) fn choose_keymap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let choices = std::iter::once(PreferenceChoice::Keymap(
            None,
            tr_static!("appearance-choose-keymap-dotdir-default").into(),
        ))
        .chain(
            self.keymaps
                .choices()
                .map(|(id, label)| PreferenceChoice::Keymap(Some(id), label)),
        )
        .collect();
        self.show_preference_choices(
            tr_static!("appearance-choose-keymap-keyboard-shortcut-profile"),
            choices,
            window,
            cx,
        );
    }

    pub(crate) fn choose_wheel_sensitivity(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut presets = vec![10, 25, 50, 75, 100, 125, 150, 200, 300];
        let current = self.settings.panel_wheel_sensitivity();
        if let Err(index) = presets.binary_search(&current) {
            presets.insert(index, current);
        }
        let choices = presets
            .into_iter()
            .map(PreferenceChoice::WheelSensitivity)
            .collect();
        self.show_preference_choices(
            tr_static!("appearance-choose-wheel-sensitivity-file-panel-wheel-sensitivity"),
            choices,
            window,
            cx,
        );
    }

    pub(crate) fn choose_interface_font(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mono = crate::hex_view::MONO_FONT;
        let mut names = cx.text_system().all_font_names();
        names.retain(|name| {
            !name.is_empty()
                && !name.starts_with('.')
                && name != mono
                && !name.eq_ignore_ascii_case("codicon")
        });
        names.sort_by_cached_key(|name| name.to_lowercase());
        names.dedup();
        let mut choices = vec![
            PreferenceChoice::Font(None),
            PreferenceChoice::Font(Some(mono.into())),
        ];
        choices.extend(
            names
                .into_iter()
                .map(|name| PreferenceChoice::Font(Some(name))),
        );
        self.show_preference_choices(
            tr_static!("appearance-choose-interface-font-interface-font"),
            choices,
            window,
            cx,
        );
    }

    pub(crate) fn choose_icon_theme(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let choices = IconTheme::choices(&path, self.settings.vscode.locale.as_deref())?;
        anyhow::ensure!(
            !choices.is_empty(),
            "This extension does not contribute a file icon theme"
        );
        if choices.len() == 1 {
            self.load_icon_choice(path, Some(choices.into_iter().next().unwrap().0), cx);
        } else {
            let choices = choices
                .into_iter()
                .map(|(id, label)| PreferenceChoice::Icons {
                    root: path.clone(),
                    id,
                    label,
                })
                .collect();
            self.show_preference_choices(
                tr_static!("appearance-choose-icon-theme-file-icon-theme"),
                choices,
                window,
                cx,
            );
        }
        Ok(())
    }

    pub(super) fn pick_appearance(
        &mut self,
        icons: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.refresh_market_installed();
        let locale = self.settings.vscode.locale.as_deref();
        let mut choices = Vec::new();
        if icons {
            let mut roots: Vec<_> = self
                .market
                .installed
                .values()
                .filter(|p| p.icon_theme && crate::policy::current().check(&p.entry).is_ok())
                .map(|p| p.root.clone())
                .collect();
            if let Some(path) = &self.settings.icon_theme {
                roots.push(path.clone());
            }
            let mut seen = std::collections::HashSet::new();
            for root in roots {
                let Ok(root) = root.canonicalize() else {
                    continue;
                };
                if seen.insert(root.clone())
                    && let Ok(entries) = IconTheme::choices(&root, locale)
                {
                    choices.extend(entries.into_iter().map(|(id, label)| {
                        PreferenceChoice::Icons {
                            root: root.clone(),
                            id,
                            label,
                        }
                    }));
                }
            }
            choices.sort_by_cached_key(|c| c.label().to_lowercase());
            choices.insert(0, PreferenceChoice::DefaultIcons);
            choices.push(PreferenceChoice::LoadIcons);
        } else {
            let mut sources: Vec<_> = self
                .market
                .installed
                .values()
                .filter(|p| p.color_theme && crate::policy::current().check(&p.entry).is_ok())
                .filter_map(|p| ThemeSource::discover(&p.root, locale).ok())
                .flatten()
                .collect();
            if let Some(current) = &self.settings.color_theme
                && !sources.iter().any(|s| s.path == current.path)
            {
                sources.push(current.clone());
            }
            choices.extend(sources.into_iter().map(PreferenceChoice::Color));
            choices.sort_by_cached_key(|c| c.label().to_lowercase());
            choices.splice(
                0..0,
                crate::theme::BUILTINS
                    .into_iter()
                    .map(PreferenceChoice::Builtin),
            );
            choices.push(PreferenceChoice::LoadColor);
        }
        self.show_preference_choices(
            if icons {
                tr_static!("appearance-pick-appearance-file-icon-theme")
            } else {
                tr_static!("appearance-pick-appearance-color-theme")
            },
            choices,
            window,
            cx,
        );
    }

    pub(super) fn show_preference_choices(
        &mut self,
        title: &str,
        choices: Vec<PreferenceChoice>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items: Vec<_> = choices
            .iter()
            .map(|choice| {
                let active = match choice {
                    PreferenceChoice::Builtin(t) => {
                        self.color_theme_name.is_none() && self.settings.theme == t.id
                    }
                    PreferenceChoice::Color(source) => self
                        .settings
                        .color_theme
                        .as_ref()
                        .is_some_and(|s| s.path == source.path),
                    PreferenceChoice::Icons { root, id, .. } => self
                        .icon_theme
                        .as_ref()
                        .is_some_and(|t| t.root == *root && t.id == *id),
                    PreferenceChoice::DisplayLanguage(tag) => tag == &self.settings.vscode.locale,
                    PreferenceChoice::Font(name) => name == &self.settings.ui_font_family,
                    PreferenceChoice::Keymap(id, _) => id == &self.settings.keymap,
                    PreferenceChoice::WheelSensitivity(percent) => {
                        *percent == self.settings.panel_wheel_sensitivity()
                    }
                    PreferenceChoice::DefaultIcons => self.icon_theme.is_none(),
                    _ => false,
                };
                extension_adapter::QuickPickItem {
                    label: choice.label(),
                    description: active.then(|| crate::tr!("preference-current")),
                    detail: None,
                    separator: false,
                }
            })
            .collect();
        let current = items
            .iter()
            .position(|item| item.description.is_some())
            .unwrap_or(0);
        self.show_modal(
            Modal::QuickPick {
                request: extension_adapter::QuickPick {
                    title: Some(title.into()),
                    place_holder: None,
                    items,
                    match_on_description: false,
                    match_on_detail: false,
                },
                action: QuickPickAction::Preferences(choices),
            },
            window,
            cx,
        );
        self.palette_cursor = current;
    }

    pub(super) fn preview_highlighted_theme(&mut self, cx: &mut Context<Self>) {
        let Some(Modal::QuickPick {
            request,
            action: action @ QuickPickAction::Preferences(choices),
        }) = &self.modal
        else {
            return;
        };
        let choice = action
            .matches(request, &self.dialog_input.read(cx).value())
            .get(self.palette_cursor)
            .map(|&index| choices[index].clone());
        self.theme_preview_task = None;
        let Some(choice) = choice.filter(|c| {
            !matches!(
                c,
                PreferenceChoice::LoadColor
                    | PreferenceChoice::LoadIcons
                    | PreferenceChoice::Keymap(..)
                    | PreferenceChoice::DisplayLanguage(_)
                    | PreferenceChoice::WheelSensitivity(_)
            )
        }) else {
            self.workspace.end_theme_preview(self.window_id, cx);
            self.sync_workspace(cx);
            return;
        };
        self.theme_preview_task = Some(cx.spawn(async move |this, cx| {
            use crate::workspace::ThemePreview;
            let executor = cx.background_executor().clone();
            executor.timer(Duration::from_millis(65)).await;
            let preview = executor
                .spawn(async move {
                    Ok::<_, anyhow::Error>(match choice {
                        PreferenceChoice::Builtin(t) => {
                            ThemePreview::Color(Box::new(ImportedTheme::builtin(t)))
                        }
                        PreferenceChoice::Font(name) => ThemePreview::Font(name),
                        PreferenceChoice::DefaultIcons => ThemePreview::Icons(None),
                        PreferenceChoice::Color(source) => {
                            ThemePreview::Color(Box::new(ImportedTheme::load(source)?))
                        }
                        PreferenceChoice::Icons { root, id, .. } => {
                            ThemePreview::Icons(Some(Arc::new(IconTheme::load(&root, Some(&id))?)))
                        }
                        PreferenceChoice::LoadColor
                        | PreferenceChoice::LoadIcons
                        | PreferenceChoice::Keymap(..)
                        | PreferenceChoice::DisplayLanguage(_)
                        | PreferenceChoice::WheelSensitivity(_) => unreachable!(),
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !matches!(
                    this.modal,
                    Some(Modal::QuickPick {
                        action: QuickPickAction::Preferences(_),
                        ..
                    })
                ) {
                    return;
                }
                match preview {
                    Ok(preview) => this.workspace.preview_theme(this.window_id, preview, cx),
                    Err(error) => {
                        this.workspace.end_theme_preview(this.window_id, cx);
                        this.status = crate::tr!(
                            "appearance-preview-highlighted-theme-cannot-preview-theme",
                            error = format!("{error:#}")
                        );
                    }
                }
                this.sync_workspace(cx);
                cx.notify();
            });
        }));
    }

    pub(super) fn end_picker_preview(&mut self, cx: &mut Context<Self>) {
        if self.theme_preview_task.take().is_some() {
            self.workspace.end_theme_preview(self.window_id, cx);
            self.sync_workspace(cx);
        }
    }

    pub(super) fn apply_preference_choice(
        &mut self,
        choice: PreferenceChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match choice {
            PreferenceChoice::DisplayLanguage(tag) => self.set_display_language(tag, window, cx),
            PreferenceChoice::Builtin(t) => self.use_builtin_theme(t, cx),
            PreferenceChoice::Keymap(id, _) => {
                if let Err(error) = self.update_shared_settings(|settings| settings.keymap = id, cx)
                {
                    self.report_error(
                        tr_static!(
                            "appearance-apply-preference-choice-change-keyboard-shortcut-profile"
                        ),
                        &error,
                        cx,
                    );
                }
            }
            PreferenceChoice::Font(name) => {
                if let Err(error) = self.update_shared_settings(|s| s.ui_font_family = name, cx) {
                    self.error(error, cx);
                }
            }
            PreferenceChoice::WheelSensitivity(percent) => {
                if let Err(error) = self.update_shared_settings(
                    |settings| settings.panel_wheel_sensitivity = percent,
                    cx,
                ) {
                    self.report_error(
                        tr_static!(
                            "appearance-apply-preference-choice-change-file-panel-wheel-sensitivity"
                        ),
                        &error,
                        cx,
                    );
                }
            }
            PreferenceChoice::DefaultIcons => self.clear_icon_theme(cx),
            PreferenceChoice::Color(source) => self.load_color_theme(source, cx),
            PreferenceChoice::Icons { root, id, .. } => self.load_icon_choice(root, Some(id), cx),
            PreferenceChoice::LoadColor => self.prompt_color_theme(window, cx),
            PreferenceChoice::LoadIcons => self.prompt_icon_theme(window, cx),
        }
    }
}

impl DotDir {
    pub(super) fn load_icon_choice(
        &mut self,
        path: PathBuf,
        id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let request = self.workspace.next_icon_request();
        self.status = tr_static!("appearance-load-icon-choice-loading-file-icon-theme").into();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Message::IconTheme(
                request,
                IconTheme::load(&path, id.as_deref()).map(Box::new),
            ));
        });
        cx.notify();
    }
    pub fn prompt_icon_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self
            .settings
            .icon_theme
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.prompt(
            PromptKind::IconTheme,
            tr_static!("appearance-prompt-icon-theme-load-file-icon-theme"),
            tr_static!(
                "appearance-prompt-icon-theme-enter-the-extension-folder-containing-package-json"
            )
            .into(),
            value,
            window,
            cx,
        );
    }
    pub fn clear_icon_theme(&mut self, cx: &mut Context<Self>) {
        self.workspace.next_icon_request();
        if let Err(error) = self.workspace.set_icon_theme(None) {
            self.report_error(
                tr_static!("appearance-clear-icon-theme-could-not-set-file-icons"),
                &error,
                cx,
            );
            return;
        }
        self.sync_workspace(cx);
        self.status = tr_static!("appearance-clear-icon-theme-using-built-in-file-icons").into();
        cx.notify();
    }

    pub fn prompt_color_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self
            .settings
            .color_theme
            .as_ref()
            .map(|source| source.path.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.prompt(
            PromptKind::ColorTheme,
            tr_static!("appearance-prompt-color-theme-load-vs-code-color-theme"),
            tr_static!("appearance-prompt-color-theme-enter-a-theme-file-or-an").into(),
            value,
            window,
            cx,
        );
    }

    pub(crate) fn choose_color_theme(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        let mut sources = match &self.settings.color_theme {
            Some(source) if source.path == path => vec![source.clone()],
            _ => ThemeSource::discover(&path, self.settings.vscode.locale.as_deref())?,
        };
        if sources.len() == 1 {
            self.load_color_theme(sources.pop().unwrap(), cx);
        } else {
            self.show_preference_choices(
                tr_static!("appearance-choose-color-theme-vs-code-color-themes"),
                sources
                    .into_iter()
                    .map(appearance::PreferenceChoice::Color)
                    .collect(),
                window,
                cx,
            );
        }
        Ok(())
    }

    pub(super) fn load_color_theme(&mut self, source: ThemeSource, cx: &mut Context<Self>) {
        let request = self.workspace.next_color_request();
        self.status = tr_static!("appearance-load-color-theme-loading-color-theme").into();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Message::ColorTheme(
                request,
                ImportedTheme::load(source).map(Box::new),
            ));
        });
        cx.notify();
    }

    pub fn use_builtin_theme(&mut self, builtin: crate::theme::Builtin, cx: &mut Context<Self>) {
        self.workspace.next_color_request();
        if let Err(error) = self
            .workspace
            .use_color_theme(ImportedTheme::builtin(builtin), cx)
        {
            self.report_error(
                tr_static!("appearance-use-builtin-theme-could-not-set-color-theme"),
                &error,
                cx,
            );
            return;
        }
        self.sync_workspace(cx);
        cx.notify();
    }
}
