use super::*;

impl DotDir {
    pub(super) fn native_language_command(
        &mut self,
        command: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.active_document() else {
            return;
        };
        let registry = &self.config_catalog.native_languages;
        let Some((buffer, service)) =
            self.documents[&id]
                .services
                .buffers
                .iter()
                .find_map(|buffer| {
                    registry
                        .get(buffer.extension_id())
                        .map(|service| (buffer.clone(), service.clone()))
                })
        else {
            return;
        };
        let session = buffer.session();
        let ids: Vec<_> = self
            .documents
            .iter()
            .filter_map(|(&id, d)| d.services.session(session).map(|_| id))
            .collect();
        if command == "nativeLanguage.restart" {
            self.dismiss_hover(cx);
            self.language_servers.restart_session(session);
            for id in ids {
                self.documents
                    .get_mut(&id)
                    .unwrap()
                    .clear_language_server(None, cx);
                self.enable_language_server(id, cx);
            }
            self.status = crate::tr!(
                "project-settings-native-language-command-restart-requested",
                name = service.title.to_string()
            );
            cx.notify();
            return;
        }
        let title = service.title.clone();
        let workspace = buffer.workspace_root().display().to_string();
        let project_info = service.project_info.clone();
        let status = move |this: &mut Self, config: &str| {
            this.status = crate::tr!(
                "project-settings-native-language-command-open",
                name = title.to_string(),
                pid = session.to_string(),
                status = config.to_string(),
                count = ids.len(),
                detail = workspace.to_string()
            );
        };
        let Some(project_info) = project_info else {
            status(
                self,
                tr_static!("project-settings-native-language-command-native-project"),
            );
            cx.notify();
            return;
        };
        let request = buffer.query(
            self.documents[&id].input.read(cx).text(),
            &project_info,
            json!({"textDocument":{"uri":buffer.uri()}}),
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |this, cx| {
                if this.active_document() != Some(id)
                    || this.documents[&id].services.session(session).is_none()
                {
                    return;
                }
                match result {
                    Ok(value) => {
                        let config = value["configFilePath"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .unwrap_or(tr_static!(
                                "project-settings-native-language-command-inferred-project"
                            ));
                        status(this, config);
                    }
                    Err(error) => this.report_error(
                        tr_static!(
                            "project-settings-native-language-command-native-language-project"
                        ),
                        &error,
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // A read-only remote protocol has no separate editable buffer that could
    // be shadowed by opening the same file in the viewer.
    pub(super) fn language_document(&self, d: &Document) -> bool {
        !d.readonly
            || matches!(&d.path,Location::Provider(p) if self.filesystems.connected_mount(p)&&!self.filesystems.can_edit_remote(p))
    }
    pub(super) fn virtual_workspace(&self, path: &Location) -> bool {
        path.archive_member().is_some()
            || matches!(path,Location::Provider(p) if self.filesystems.connected_mount(p))
    }
    pub(super) fn reconnect_remote_editors(&mut self, cx: &mut Context<Self>) {
        self.language_servers.disconnect_remote();
        let ids = self
            .documents
            .values()
            .filter(|d| matches!(&d.path,Location::Provider(p) if self.filesystems.is_remote(p)))
            .map(|d| d.id)
            .collect::<Vec<_>>();
        for id in &ids {
            let d = self.documents.get_mut(id).unwrap();
            d.clear_language_server(None, cx);
            if d.readonly
                || !matches!(&d.path,Location::Provider(p) if self.filesystems.connected_mount(p))
            {
                continue;
            }
            self.language_servers
                .virtual_text(&d.path, Some(d.input.read(cx).text().clone()));
        }
        for id in ids {
            self.enable_language_server(id, cx);
        }
    }
    pub(super) fn virtual_native<'a>(
        path: &Location,
        catalog: &'a crate::configuration::Catalog,
        settings: &extension_adapter::Settings,
    ) -> Option<(&'a crate::native_language::Service, &'a str)> {
        let (service, language) = catalog.native_languages.language(path.name_path())?;
        if !service.read_only_workspace {
            return None;
        }
        if let Some(setting) = &service.provider_setting {
            let mode = catalog.runtime_value(setting, settings, None, None, false);
            if matches!(
                mode.as_ref().and_then(|value| value.as_str()),
                Some("disabled" | "external")
            ) {
                return None;
            }
        }
        Some((service, language))
    }

    pub(super) fn refresh_native_modes(&mut self, cx: &mut Context<Self>) {
        let changed: Vec<_> = self
            .documents
            .values()
            .filter_map(|doc| {
                if self.language_document(doc) && self.virtual_workspace(&doc.path) {
                    let wanted = Self::virtual_native(
                        &doc.path,
                        &self.config_catalog,
                        &self.settings.vscode,
                    )
                    .map(|(service, _)| service.key.as_str());
                    return (wanted != doc.services.primary().map(|b| b.extension_id()))
                        .then_some(doc.id);
                }
                let selection = doc.native_language.as_ref()?;
                (selection.configured(&self.config_catalog, &self.settings.vscode)
                    != selection.mode)
                    .then_some(doc.id)
            })
            .collect();
        if changed.is_empty() {
            return;
        }
        self.dismiss_hover(cx);
        for id in changed {
            let doc = self.documents.get_mut(&id).unwrap();
            let previous = doc
                .services
                .buffers
                .iter()
                .map(|b| b.session())
                .collect::<Vec<_>>();
            doc.clear_language_server(None, cx);
            self.enable_language_server(id, cx);
            for session in previous {
                self.language_servers.retire_unused(session);
            }
        }
        cx.notify();
    }

    pub(super) fn apply_project_settings(
        &mut self,
        root: &Path,
        project: &crate::configuration::Values,
        cx: &mut Context<Self>,
    ) {
        let prefs = &mut self.settings.vscode;
        if prefs.project_layers.get(root) == Some(project) {
            return;
        }
        self.icon_styles.get_mut().invalidate();
        let sorting_changed = file_rules::KEYS
            .iter()
            .any(|k| prefs.project_layers.get(root).and_then(|v| v.get(*k)) != project.get(*k));
        let associations_changed = prefs
            .project_layers
            .get(root)
            .and_then(|v| v.get("files.associations"))
            != project.get("files.associations");
        prefs
            .project_layers
            .insert(root.to_owned(), project.clone());
        let values = crate::project_settings::layer(prefs.workspaces.get(root), project);
        if sorting_changed {
            self.refresh_directories(|_| true)
        }
        if associations_changed {
            for id in self.documents.keys().copied().collect::<Vec<_>>() {
                if self.refresh_detected_language(id, cx) {
                    self.documents
                        .get_mut(&id)
                        .unwrap()
                        .clear_language_server(None, cx);
                    self.enable_language_server(id, cx);
                }
            }
        }
        self.language_servers.configuration_changed(root, &values);
        self.invalidate_semantic_highlights(cx);
        self.language_servers.configure_native_languages(
            &self.config_catalog,
            &self.settings.vscode,
            &self.config_catalog.native_languages,
        );
        self.refresh_native_modes(cx);
        if self.vscode_host.workspace() == Some(root) {
            let _ = self.vscode_host.refresh_configuration(values.clone());
        }
    }

    pub(super) fn poll_project_settings(&mut self, cx: &mut Context<Self>) {
        if self
            .next_project_poll
            .is_none_or(|due| Instant::now() < due)
        {
            return;
        }
        let mut roots: std::collections::BTreeSet<_> = self
            .language_servers
            .configuration_roots()
            .cloned()
            .collect();
        roots.extend(
            self.documents
                .values()
                .filter_map(|doc| doc.native_language.as_ref().map(|s| s.root.clone())),
        );
        roots.extend(self.vscode_host.workspace().map(Path::to_owned));
        if let Some(TabContent::Settings(page)) = &self.floating.page {
            roots.extend(page.root.clone());
        }
        for pane in &self.panes {
            for tab in &pane.tabs {
                if let TabContent::Directory(b) = &tab.content {
                    roots.extend(b.columns.iter().filter_map(|d| d.settings_root.clone()));
                }
                if let TabContent::Settings(page) = &tab.content {
                    roots.extend(page.root.clone());
                }
            }
        }
        roots.extend(
            self.native_git
                .remote_roots()
                .filter(|p| self.settings.trust_source(p).is_some())
                .cloned(),
        );
        self.settings
            .vscode
            .project_layers
            .retain(|p, _| roots.contains(p));
        self.project_revisions.retain(|p, _| roots.contains(p));
        let paths: Vec<_> = roots
            .into_iter()
            .map(|p| {
                let revision = self.project_revisions.get(&p).copied();
                (p, revision)
            })
            .collect();
        self.next_project_poll = None;
        let icons = self.icon_theme.clone();
        let tx = self.tx.clone();
        cx.background_executor()
            .spawn(async move {
                let changes = paths
                    .into_iter()
                    .filter_map(|(p, prev)| crate::project_settings::poll(p, prev))
                    .collect();
                if let Some(old) = icons
                    && let Some(new) = old.reload_if_changed()
                {
                    let _ = tx.send(Message::IconThemeChanged(old, Arc::new(new)));
                }
                let _ = tx.send(Message::ProjectSettings(changes));
            })
            .detach();
    }
}
