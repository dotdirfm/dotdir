use super::*;

impl DotDir {
    pub(crate) fn native_settings(&self, query: &str, cx: &Context<Self>) -> Option<Div> {
        let mut found = false;
        let mut matches = |label: &str| {
            let yes = query.split_whitespace().all(|term| label.contains(term));
            found |= yes;
            yes
        };
        let mut content = div().flex().flex_col().gap(px(10.));
        if matches("extensions automatic updates check interval open vsx") {
            content = content.child(self.update_settings_controls(cx));
        }
        if matches("node node.js runtime vscode.node vscode.node_mirror mirror extensions download")
        {
            content = content
                .child(
                    text(tr_static!("settings-native-settings-node-js-runtimes"))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(crate::tr!(
                    "settings-native-settings-distribution-source",
                    source = (self
                        .settings
                        .vscode
                        .node_mirror
                        .as_deref()
                        .unwrap_or(crate::node_runtime::OFFICIAL))
                    .to_string()
                ))
                .child(self.button(
                    "settings-node",
                    tr_static!("settings-native-settings-manage-runtimes-and-mirror"),
                    |s, w, cx| s.manage_node(w, cx),
                    cx,
                ));
        }
        if matches("icons file icon theme appearance") {
            content = content.child(self.icon_theme_controls("settings-icons", cx));
        }
        let appearance = crate::tr!("settings-appearance");
        let language = matches(&format!(
            "appearance display language locale vscode.locale @id:vscode.locale english русский 简体中文 {} {}",
            appearance.to_lowercase(),
            crate::tr!("language-title").to_lowercase()
        ));
        let colors = matches("appearance color theme");
        if language || colors {
            content = content.child(text(appearance).font_weight(FontWeight::SEMIBOLD));
        }
        if language {
            content = content.child(self.display_language_control(cx));
        }
        if colors {
            let mut themes = div().flex().flex_wrap().gap(px(8.));
            for t in crate::theme::BUILTINS {
                let selected = if self.color_theme_name.is_none() && self.settings.theme == t.id {
                    "✓ "
                } else {
                    ""
                };
                themes = themes.child(self.button(
                    t.id,
                    format!("{selected}{}", t.label),
                    move |this, _, cx| this.use_builtin_theme(t, cx),
                    cx,
                ));
            }
            content = content.child(themes);
            if let Some(name) = &self.color_theme_name {
                content = content.child(text(name.clone()));
            }
            content = content.child(self.button(
                "load-vscode-color-theme",
                tr_static!("settings-native-settings-load-vs-code-color-theme"),
                |this, window, cx| this.prompt_color_theme(window, cx),
                cx,
            ));
        }
        if matches("files show hidden files") {
            content = content.child(self.dialog_checkbox(
                "hidden",
                tr_static!("settings-native-settings-show-hidden-files"),
                self.settings.show_hidden,
                |this, checked, _, cx| {
                    this.settings.show_hidden = checked;
                    this.refresh_all();
                    this.persist(cx);
                    cx.notify();
                },
                cx,
            ));
        }
        if matches("security ask before running programs and scripts") {
            content = content.child(self.dialog_checkbox(
                "confirm-run-programs",
                tr_static!("settings-native-settings-ask-before-running-programs-and-scripts"),
                self.settings.confirm_run_programs,
                |this, checked, _, cx| {
                    if let Err(error) =
                        this.update_shared_settings(|s| s.confirm_run_programs = checked, cx)
                    {
                        this.error(error, cx);
                    }
                    cx.notify();
                },
                cx,
            ));
        }
        let full_width_label = tr_static!("settings-full-width-editor");
        if matches(&format!(
            "files viewer editor f3 f4 open view edit full width full_width_editor panel {}",
            full_width_label.to_lowercase()
        )) {
            content = content.child(self.dialog_checkbox(
                "full-width-editor",
                full_width_label,
                self.settings.full_width_editor,
                |this, checked, _, cx| {
                    if let Err(error) =
                        this.update_shared_settings(|s| s.full_width_editor = checked, cx)
                    {
                        this.error(error, cx);
                    }
                    cx.notify();
                },
                cx,
            ));
        }
        if matches("files active pane presentation") {
            content = content
                .child(text(tr_static!(
                    "settings-native-settings-active-pane-presentation"
                )))
                .child(self.panel_view_selector(self.active, cx));
        }
        if matches("appearance interface font family typeface monospace") {
            let name = self
                .settings
                .ui_font_family
                .as_deref()
                .unwrap_or(tr_static!("settings-native-settings-system-default"));
            content = content.child(self.button(
                "interface-font",
                crate::tr!("settings-font", name = name.to_string()),
                |this, window, cx| this.choose_interface_font(window, cx),
                cx,
            ));
        }
        if matches("appearance font size") {
            content = content.child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        text(crate::tr!(
                            "settings-font-size",
                            size = self.settings.font_size
                        ))
                        .flex_1(),
                    )
                    .child(self.button(
                        "font-minus",
                        "−",
                        |this, _, cx| {
                            this.settings.font_size = (this.settings.font_size - 1.).max(10.);
                            this.persist(cx);
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(self.button(
                        "font-plus",
                        "+",
                        |this, _, cx| {
                            this.settings.font_size = (this.settings.font_size + 1.).min(24.);
                            this.persist(cx);
                            cx.notify();
                        },
                        cx,
                    )),
            );
        }
        if matches("archive password cache") {
            let minutes = self.settings.archive_password_cache_minutes;
            let label = if minutes == 0 {
                tr_static!("settings-native-settings-archive-password-cache-off").into()
            } else {
                crate::tr!("settings-archive", minutes = minutes)
            };
            content = content.child(self.button(
                "archive-cache",
                label,
                |this, window, cx| {
                    this.prompt(
                        PromptKind::ArchiveCache,
                        tr_static!("settings-native-settings-archive-password-cache"),
                        tr_static!("settings-native-settings-enter-how-many-minutes-to-remember")
                            .into(),
                        this.settings.archive_password_cache_minutes.to_string(),
                        window,
                        cx,
                    );
                },
                cx,
            ));
        }
        if matches("remote archive cache") {
            let megabytes = self.settings.remote_archive_cache_mb;
            let label = if megabytes == 0 {
                tr_static!("settings-native-settings-remote-archive-cache-off").into()
            } else {
                crate::tr!("settings-remote", size = megabytes)
            };
            content = content.child(self.button(
                "remote-archive-cache",
                label,
                |this, window, cx| {
                    this.prompt(
                        PromptKind::RemoteArchiveCache,
                        tr_static!("settings-native-settings-remote-archive-cache"),
                        tr_static!("settings-native-settings-enter-the-largest-remote-archive-to")
                            .into(),
                        this.settings.remote_archive_cache_mb.to_string(),
                        window,
                        cx,
                    );
                },
                cx,
            ));
        }
        if matches("files file panel wheel scroll mouse sensitivity") {
            let percent = self.settings.panel_wheel_sensitivity();
            content = content.child(self.button(
                "panel-wheel-sensitivity",
                crate::tr!("settings-wheel", percent = percent),
                |this, window, cx| this.choose_wheel_sensitivity(window, cx),
                cx,
            ));
        }
        if matches("keyboard shortcut profile keymap ide") {
            content = content.child(self.button(
                "keyboard-profile",
                tr_static!("settings-native-settings-keyboard-shortcut-profile"),
                |this, window, cx| this.choose_keymap(window, cx),
                cx,
            ));
        }
        if matches("keyboard editor vim mode") {
            content = content.child(self.dialog_checkbox(
                "vim-mode",
                tr_static!("settings-native-settings-vim-mode-in-text-editors"),
                self.settings.vim_mode,
                |this, _, window, cx| this.run("toggle-vim-mode", window, cx),
                cx,
            ));
        }
        if matches("keyboard edit keybindings.json") {
            content = content.child(self.button(
                "keybindings", tr_static!("settings-native-settings-edit-keybindings-json"),
                |this, window, cx| {
                    let path = this.settings_path.with_file_name("keybindings.json");
                    if !path.exists() {
                        let example = "[\n  {\"key\": \"secondary-shift-c\", \"command\": \"copy-path\", \"context\": \"DotDir\"}\n]\n";
                        if let Err(error) = std::fs::write(&path, example) {
                            this.error(error, cx);
                            return;
                        }
                    }
                    this.open_document(this.active, path, false, window, cx);
                }, cx,
            ));
        }
        found.then_some(content)
    }
    pub(super) fn icon_theme_controls(&self, prefix: &'static str, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(text(crate::tr!(
                "settings-icon-theme-controls-file-icons",
                name = (self
                    .icon_theme
                    .as_ref()
                    .map(|theme| format!("{} {}", theme.name, theme.version))
                    .unwrap_or_else(|| tr_static!("settings-icon-theme-controls-built-in").into()))
                .to_string()
            )))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(self.button(
                        (prefix, 0usize),
                        tr_static!("settings-icon-theme-controls-load-icon-theme"),
                        |this, window, cx| this.prompt_icon_theme(window, cx),
                        cx,
                    ))
                    .child(self.button(
                        (prefix, 1usize),
                        tr_static!("settings-icon-theme-controls-use-built-in-icons"),
                        |this, _, cx| this.clear_icon_theme(cx),
                        cx,
                    )),
            )
    }
}
