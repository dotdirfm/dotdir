use super::*;

#[derive(Clone)]
pub(crate) enum ThemeChoice {
    Builtin(&'static str, &'static str),
    Font(Option<String>),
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

impl ThemeChoice {
    fn label(&self) -> String {
        match self {
            Self::Builtin(_, name) => (*name).into(),
            Self::Font(None) => "System Default".into(),
            Self::Font(Some(name)) if name == crate::hex_view::MONO_FONT => {
                format!("Monospace ({name})")
            }
            Self::Font(Some(name)) => name.clone(),
            Self::DefaultIcons => "Built-in file icons".into(),
            Self::Color(source) => source.label.clone().unwrap_or_else(|| {
                source
                    .path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            }),
            Self::Icons { label, .. } => label.clone(),
            Self::LoadColor => "Load color theme from path…".into(),
            Self::LoadIcons => "Load file icon theme from path…".into(),
        }
    }
}

impl DotDir {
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
            ThemeChoice::Font(None),
            ThemeChoice::Font(Some(mono.into())),
        ];
        choices.extend(names.into_iter().map(|name| ThemeChoice::Font(Some(name))));
        self.show_theme_choices("Interface Font", choices, window, cx);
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
                .map(|(id, label)| ThemeChoice::Icons {
                    root: path.clone(),
                    id,
                    label,
                })
                .collect();
            self.show_theme_choices("File Icon Theme", choices, window, cx);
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
                    choices.extend(entries.into_iter().map(|(id, label)| ThemeChoice::Icons {
                        root: root.clone(),
                        id,
                        label,
                    }));
                }
            }
            choices.sort_by_cached_key(|c| c.label().to_lowercase());
            choices.insert(0, ThemeChoice::DefaultIcons);
            choices.push(ThemeChoice::LoadIcons);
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
            choices.extend(sources.into_iter().map(ThemeChoice::Color));
            choices.sort_by_cached_key(|c| c.label().to_lowercase());
            choices.splice(
                0..0,
                crate::theme::BUILTIN_THEMES
                    .into_iter()
                    .map(|(id, label)| ThemeChoice::Builtin(id, label)),
            );
            choices.push(ThemeChoice::LoadColor);
        }
        self.show_theme_choices(
            if icons {
                "File Icon Theme"
            } else {
                "Color Theme"
            },
            choices,
            window,
            cx,
        );
    }

    pub(super) fn show_theme_choices(
        &mut self,
        title: &str,
        choices: Vec<ThemeChoice>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let items: Vec<_> = choices
            .iter()
            .map(|choice| {
                let active = match choice {
                    ThemeChoice::Builtin(id, _) => {
                        self.color_theme_name.is_none() && self.settings.theme == *id
                    }
                    ThemeChoice::Color(source) => self
                        .settings
                        .color_theme
                        .as_ref()
                        .is_some_and(|s| s.path == source.path),
                    ThemeChoice::Icons { root, id, .. } => self
                        .icon_theme
                        .as_ref()
                        .is_some_and(|t| t.root == *root && t.id == *id),
                    ThemeChoice::Font(name) => name == &self.settings.ui_font_family,
                    ThemeChoice::DefaultIcons => self.icon_theme.is_none(),
                    _ => false,
                };
                vscode::QuickPickItem {
                    label: choice.label(),
                    description: active.then(|| "Current".into()),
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
                request: vscode::QuickPick {
                    title: Some(title.into()),
                    place_holder: None,
                    items,
                    match_on_description: false,
                    match_on_detail: false,
                },
                action: QuickPickAction::Appearance(choices),
            },
            window,
            cx,
        );
        self.palette_cursor = current;
    }

    pub(super) fn preview_highlighted_theme(&mut self, cx: &mut Context<Self>) {
        let Some(Modal::QuickPick {
            request,
            action: action @ QuickPickAction::Appearance(choices),
        }) = &self.modal
        else {
            return;
        };
        let choice = action
            .matches(request, &self.dialog_input.read(cx).value())
            .get(self.palette_cursor)
            .map(|&index| choices[index].clone());
        self.theme_preview_task = None;
        let Some(choice) =
            choice.filter(|c| !matches!(c, ThemeChoice::LoadColor | ThemeChoice::LoadIcons))
        else {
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
                        ThemeChoice::Builtin(id, _) => ThemePreview::Builtin(Palette::named(id)),
                        ThemeChoice::Font(name) => ThemePreview::Font(name),
                        ThemeChoice::DefaultIcons => ThemePreview::Icons(None),
                        ThemeChoice::Color(source) => {
                            ThemePreview::Color(Box::new(ImportedTheme::load(source)?))
                        }
                        ThemeChoice::Icons { root, id, .. } => {
                            ThemePreview::Icons(Some(Arc::new(IconTheme::load(&root, Some(&id))?)))
                        }
                        ThemeChoice::LoadColor | ThemeChoice::LoadIcons => unreachable!(),
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if !matches!(
                    this.modal,
                    Some(Modal::QuickPick {
                        action: QuickPickAction::Appearance(_),
                        ..
                    })
                ) {
                    return;
                }
                match preview {
                    Ok(preview) => this.workspace.preview_theme(this.window_id, preview, cx),
                    Err(error) => {
                        this.workspace.end_theme_preview(this.window_id, cx);
                        this.status = format!("Cannot preview theme: {error:#}");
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

    pub(super) fn apply_theme_choice(
        &mut self,
        choice: ThemeChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match choice {
            ThemeChoice::Builtin(id, _) => self.use_builtin_theme(id, cx),
            ThemeChoice::Font(name) => {
                if let Err(error) = self.update_shared_settings(|s| s.ui_font_family = name, cx) {
                    self.error(error, cx);
                }
            }
            ThemeChoice::DefaultIcons => self.clear_icon_theme(cx),
            ThemeChoice::Color(source) => self.load_color_theme(source, cx),
            ThemeChoice::Icons { root, id, .. } => self.load_icon_choice(root, Some(id), cx),
            ThemeChoice::LoadColor => self.prompt_color_theme(window, cx),
            ThemeChoice::LoadIcons => self.prompt_icon_theme(window, cx),
        }
    }
}
