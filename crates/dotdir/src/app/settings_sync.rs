use super::*;

impl DotDir {
    pub(crate) fn update_shared_settings(
        &mut self,
        update: impl FnOnce(&mut Settings),
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        self.workspace.update_settings(update)?;
        self.sync_workspace(cx);
        Ok(())
    }

    pub(crate) fn reload_shared_extensions(&mut self, cx: &mut Context<Self>) {
        self.workspace.extensions_changed();
        self.sync_workspace(cx);
        cx.notify();
    }

    pub(super) fn sync_workspace(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(mut shared) = self.workspace.changes_since(self.shared_revision) else {
            return false;
        };
        if let Some(trial) = &self.bisect {
            if shared.settings.vscode.enabled == trial.original
                && self.extensions_revision == shared.extensions_revision
            {
                trial.filter(&mut shared.settings.vscode.enabled);
            } else {
                self.bisect = None;
                self.status = crate::tr!("bisect-paused");
            }
        }
        self.shared_revision = shared.revision;
        let profiles_changed =
            self.settings.remote_connections != shared.settings.remote_connections;
        let vscode_changed = self
            .settings
            .vscode
            .requires_host_reload(&shared.settings.vscode);
        let cache_changed = self.settings.archive_password_cache_minutes
            != shared.settings.archive_password_cache_minutes;
        let remote_cache_changed =
            self.settings.remote_archive_cache_mb != shared.settings.remote_archive_cache_mb;
        let revoked = self
            .settings
            .trusted_folders
            .iter()
            .any(|root| !shared.settings.trusted_folders.contains(root));
        // Recency changes reorder grants without changing permissions.
        let trust_changed =
            revoked || self.settings.trusted_folders.len() != shared.settings.trusted_folders.len();
        if trust_changed {
            self.trust_transition(&shared.settings, revoked);
        }
        self.settings.ui_font_family = shared.settings.ui_font_family;
        self.settings.toolbar = shared.settings.toolbar;
        self.settings.panel_wheel_sensitivity = shared.settings.panel_wheel_sensitivity;
        self.settings.viewer_presentations = shared.settings.viewer_presentations;
        self.settings.theme = shared.settings.theme;
        let keymap_changed = self.settings.keymap != shared.settings.keymap;
        self.settings.keymap = shared.settings.keymap;
        self.settings.local_history = shared.settings.local_history;
        self.settings.local_history_exclude = shared.settings.local_history_exclude.clone();
        if self.settings.vim_mode != shared.settings.vim_mode {
            self.settings.vim_mode = shared.settings.vim_mode;
            for doc in self.documents.values_mut() {
                doc.vim = Default::default();
            }
        }
        self.settings.color_theme = shared.settings.color_theme;
        self.settings.icon_theme = shared.settings.icon_theme;
        self.settings.icon_theme_id = shared.settings.icon_theme_id;
        self.settings.archive_password_cache_minutes =
            shared.settings.archive_password_cache_minutes;
        self.settings.remote_archive_cache_mb = shared.settings.remote_archive_cache_mb;
        self.settings.full_width_editor = shared.settings.full_width_editor;
        self.settings.confirm_run_programs = shared.settings.confirm_run_programs;
        self.settings.trusted_folders = shared.settings.trusted_folders;
        self.settings.trust_usage = shared.settings.trust_usage;
        if self.settings.path_aliases != shared.settings.path_aliases {
            self.line_state.invalidate();
        }
        self.settings.path_aliases = shared.settings.path_aliases;
        self.settings.remote_connections = shared.settings.remote_connections;
        let rediscover = self.settings.vscode.locale != shared.settings.vscode.locale
            || self.settings.vscode.enabled != shared.settings.vscode.enabled
            || self.settings.vscode.node != shared.settings.vscode.node;
        let user_settings_changed =
            self.settings.vscode.configuration != shared.settings.vscode.configuration;
        let layers = std::mem::take(&mut self.settings.vscode.project_layers);
        if user_settings_changed
            || trust_changed
            || self.settings.vscode.workspaces != shared.settings.vscode.workspaces
        {
            self.invalidate_semantic_highlights(cx);
        }
        if self.settings.vscode.workspaces != shared.settings.vscode.workspaces {
            self.project_revisions.clear();
        }
        if self.settings.vscode.configuration.get("files.hotExit")
            != shared.settings.vscode.configuration.get("files.hotExit")
        {
            self.checkpoints.policy_changed(Instant::now());
        }
        let resort = self.settings.vscode.workspaces != shared.settings.vscode.workspaces
            || file_rules::KEYS.iter().any(|k| {
                self.settings.vscode.configuration.get(*k)
                    != shared.settings.vscode.configuration.get(*k)
            });
        let native_languages = std::mem::take(&mut self.settings.vscode.native_languages);
        self.settings.vscode = shared.settings.vscode;
        self.settings.vscode.project_layers = layers;
        self.settings.vscode.native_languages = native_languages;
        if resort {
            self.refresh_directories(|_| true)
        }
        self.icon_theme = shared.icon_theme;
        self.icon_styles.get_mut().invalidate();
        if self.appearance_revision != shared.appearance_revision {
            self.appearance_revision = shared.appearance_revision;
            self.palette = shared.palette;
            self.color_theme_name = shared.color_theme_name;
            self.refresh_diagnostic_decorations(cx);
            self.refresh_grammar_highlighters(cx);
            self.dismiss_hover(cx);
        }
        if cache_changed {
            self.filesystems
                .archive_passwords
                .set_minutes(self.settings.archive_password_cache_minutes);
        }
        if remote_cache_changed {
            self.filesystems
                .configure_remote_archive_cache(self.settings.remote_archive_cache_mb);
        }
        if self.extensions_revision != shared.extensions_revision || rediscover {
            self.extensions_revision = shared.extensions_revision;
            self.language_servers.native_pool = Some((
                self.workspace.resources().native_pool(),
                shared.extensions_revision,
            ));
            self.extension_errors.clear();
            self.load_extensions(cx);
            self.refresh_market_installed();
        } else {
            if profiles_changed {
                self.refresh_remote_connections();
                self.reconnect_remote_editors(cx);
            }
            if vscode_changed || trust_changed {
                if user_settings_changed {
                    for id in self.documents.keys().copied().collect::<Vec<_>>() {
                        self.refresh_detected_language(id, cx);
                    }
                }
                if trust_changed {
                    self.reset_vscode_host();
                } else if let Some(root) = self.vscode_host.workspace() {
                    let values = self.settings.vscode.initial_layer(root);
                    let _ = self.vscode_host.refresh_configuration(values);
                }
                self.refresh_vscode_language_servers(cx);
            }
            if keymap_changed {
                self.bind_extension_shortcuts(cx);
            }
        }
        if user_settings_changed {
            self.language_servers
                .user_configuration_changed(&self.settings.vscode.configuration);
            self.language_servers.configure_native_languages(
                &self.config_catalog,
                &self.settings.vscode,
                &self.config_catalog.native_languages,
            );
            self.refresh_native_modes(cx);
        }
        if user_settings_changed
            && let Err(error) = self
                .vscode_host
                .refresh_user_configuration(&self.settings.vscode)
        {
            self.report_extension_error(format!("{error:#}"));
        }
        if trust_changed {
            self.activation_scan = None;
            self.check_extension_workspace(cx);
        }
        if revoked {
            self.trust_schedule.cancel_pending();
        }
        true
    }

    pub(super) fn refresh_diagnostic_decorations(&mut self, cx: &mut App) {
        for doc in self.documents.values_mut() {
            doc.refresh_diagnostic_decorations(cx);
        }
    }
}
