use super::*;

pub(super) fn handles(id: &str) -> bool {
    matches!(
        id,
        "toggle-keystrokes"
            | "customize-toolbar"
            | "palette"
            | "select-color-theme"
            | "select-keymap"
            | "toggle-vim-mode"
            | "configure-file-icons"
            | "select-file-icon-theme"
            | "source-control"
            | "manage-workspace-trust"
            | "organization-policies"
            | "about"
            | "desktop-check"
            | "desktop-download"
            | "desktop-restart"
            | "desktop-notes"
            | "check-extension-updates"
            | "update-all-extensions"
            | "manage-node-runtimes"
            | "configure-display-language"
            | "git-auto-fetch"
            | "settings"
            | "extensions"
    )
}

impl DotDir {
    pub(super) fn run_app_command(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match id {
            "toggle-keystrokes" => {
                self.keystrokes.enabled = !self.keystrokes.enabled;
                self.keystrokes.clear();
            }
            "customize-toolbar" => self.customize_toolbar(window, cx),
            "palette" => self.show_modal(Modal::Palette, window, cx),
            "select-color-theme" => self.pick_appearance(false, window, cx),
            "select-keymap" => self.choose_keymap(window, cx),
            "toggle-vim-mode" => {
                let enabled = !self.settings.vim_mode;
                if let Err(error) =
                    self.update_shared_settings(|settings| settings.vim_mode = enabled, cx)
                {
                    self.report_error(
                        tr_static!("app-commands-run-app-command-change-vim-mode"),
                        &error,
                        cx,
                    );
                }
            }
            "configure-file-icons" => self.configure_icons(window, cx),
            "select-file-icon-theme" => self.pick_appearance(true, window, cx),
            "source-control" => self.open_source_control(window, cx),
            "manage-workspace-trust" => {
                let folder = self.active_trust_folder();
                self.open_workspace_trust(folder, window, cx);
            }
            "organization-policies" => {
                let mut details = crate::policy::report();
                let chains = self
                    .config_catalog
                    .policy_blocks
                    .values()
                    .cloned()
                    .collect::<Vec<_>>();
                if !chains.is_empty() {
                    details.push_str("\n\nBlocked dependencies\n");
                    details.push_str(&chains.join("\n"));
                }
                let dismissed = window.prompt(
                    PromptLevel::Info,
                    tr_static!("app-commands-run-app-command-organization-policies"),
                    Some(&details),
                    &[tr_static!("app-commands-run-app-command-ok")],
                    cx,
                );
                cx.spawn(async move |_, _| {
                    let _ = dismissed.await;
                })
                .detach();
            }
            "about" => {
                let build = if cfg!(debug_assertions) {
                    tr_static!("app-commands-run-app-command-debug-build")
                } else {
                    tr_static!("app-commands-run-app-command-release-build")
                };
                let details = format!(
                    "{build} · {} · {}",
                    std::env::consts::OS,
                    std::env::consts::ARCH
                );
                let dismissed = window.prompt(
                    PromptLevel::Info,
                    concat!("DotDir ", env!("CARGO_PKG_VERSION")),
                    Some(&details),
                    &[tr_static!("app-commands-run-app-command-ok")],
                    cx,
                );
                cx.spawn(async move |_, _| {
                    let _ = dismissed.await;
                })
                .detach();
            }
            "desktop-check" | "desktop-download" | "desktop-restart" | "desktop-notes" => {
                self.desktop_action(id, window, cx)
            }
            "check-extension-updates" | "update-all-extensions" => {
                self.open_marketplace(window, cx);
                self.show_updates(window, cx);
                self.check_updates(id == "update-all-extensions", cx);
            }
            "manage-node-runtimes" => self.manage_node(window, cx),
            "configure-display-language" => self.choose_display_language(window, cx),
            "git-auto-fetch" => self.open_auto_fetch_settings(window, cx),
            "settings" => self.open_settings(None, window, cx),
            "extensions" => self.open_marketplace(window, cx),
            _ => {}
        }
    }
}
