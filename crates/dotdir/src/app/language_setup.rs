use super::*;

impl DotDir {
    pub(super) fn schema_language(&self, path: &Path) -> Option<&'static str> {
        schema_language(&self.config_catalog.json, path)
    }

    pub(super) fn enable_language_server(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(doc) = self
            .documents
            .get(&id)
            .filter(|doc| self.language_document(doc) && doc.services.primary().is_none())
        else {
            return;
        };
        let path = doc.path.clone();
        let text = doc.input.read(cx).text().clone();
        let snapshot = text.clone();
        let requested = doc.requested_language().map(str::to_owned);
        let buffer = if let Some((local, language)) = path
            .local()
            .filter(|_| self.config_catalog.json.provider.is_some())
            .and_then(|p| match requested.as_deref() {
                Some("json") => Some((p, "json")),
                Some("jsonc") => Some((p, "jsonc")),
                Some(_) => None,
                None => self.schema_language(p).map(|language| (p, language)),
            }) {
            let Some(parent) = local.parent() else { return };
            let root = doc
                .settings_draft_root
                .as_deref()
                .or_else(|| {
                    local
                        .ends_with(".vscode/settings.json")
                        .then(|| parent.parent())
                        .flatten()
                })
                .or_else(|| crate::activation::settings_workspace(parent))
                .unwrap_or(parent);
            let trusted = self.settings.trusts(root)
                && (local
                    .canonicalize()
                    .is_ok_and(|target| self.settings.trusts(&target))
                    || doc.settings_draft_root.is_some());
            let buffer = self.language_servers.attach_json(
                id,
                local,
                text,
                language,
                root,
                trusted,
                &self.config_catalog,
            );
            self.documents.get_mut(&id).unwrap().restricted_folder =
                (!trusted).then(|| root.to_owned());
            buffer
        } else if let Some(local) = path.local() {
            let Ok(target) = local.canonicalize() else {
                return;
            };
            let restricted_folder_for = |settings: &Settings, root: &Path| {
                if !settings.trusts(root) {
                    Some(root.to_owned())
                } else if settings.trust_source(&target).is_none() {
                    target.parent().map(Path::to_owned)
                } else {
                    None
                }
            };
            use crate::native_language::{Mode, Selection};
            let registry = &self.config_catalog.native_languages;
            let native = if self.language_servers.projected(local) {
                let language = requested
                    .as_deref()
                    .filter(|id| local.extension().and_then(|ext| ext.to_str()) == Some(*id))
                    .or_else(|| local.extension().and_then(|ext| ext.to_str()));
                language
                    .zip(registry.projected())
                    .and_then(|(language, service)| {
                        Some((
                            service,
                            language,
                            self.language_servers.native_project(local, language)?,
                        ))
                    })
            } else {
                let selected = match requested.as_deref() {
                    Some(id) => registry.by_id(id),
                    None => registry.language(local),
                };
                selected.and_then(|(service, language)| {
                    Some((
                        service,
                        language,
                        self.language_servers.native_project(local, language)?,
                    ))
                })
            };
            let doc = self.documents.get_mut(&id).unwrap();
            doc.native_language = native.as_ref().map(|(service, language, project)| {
                doc.restricted_folder = restricted_folder_for(&self.settings, &project.root);
                Selection::load(
                    &project.root,
                    language,
                    doc.restricted_folder.is_none(),
                    &self.config_catalog,
                    &mut self.settings.vscode,
                    service,
                )
            });
            let mode = doc.native_language.as_ref().map_or(Mode::Auto, |s| s.mode);
            let native_languages = registry.languages();
            let candidate = |restricted_only: bool| {
                let (extension, language) = if let Some(id) = requested.as_deref() {
                    self.vscode_extensions
                        .iter()
                        .rev()
                        .filter(|e| {
                            self.settings.vscode.enabled(&e.id)
                                && (!restricted_only || e.available(false))
                        })
                        .filter_map(|e| {
                            e.match_id(id, &native_languages)
                                .map(|(score, _)| (score, e))
                        })
                        .filter(|(score, _)| *score >= 2 || native.is_none())
                        .max_by_key(|(score, _)| *score)
                        .map(|(_, e)| (e, id))
                } else {
                    extension_adapter::matching_language_extension(
                        &self.vscode_extensions,
                        &self.settings.vscode,
                        local,
                        |ext| !restricted_only || ext.available(false),
                    )
                }?;
                let mut project = self
                    .language_servers
                    .project_for(local, extension, language)?;
                let restricted_folder = restricted_folder_for(&self.settings, &project.root);
                project.trusted = restricted_folder.is_none();
                Some((extension, language, project, restricted_folder))
            };
            let preferred = match mode
                .for_document(self.language_servers.projected(local))
                .external(|| candidate(false))
            {
                Ok(value) => value,
                Err(status) => {
                    self.documents.get_mut(&id).unwrap().lsp_status = Some(status.into());
                    return;
                }
            };
            if let Some(preferred) = preferred {
                let (extension, language, project, untrusted) =
                    if preferred.0.available(preferred.2.trusted) {
                        preferred
                    } else {
                        candidate(true).unwrap_or(preferred)
                    };
                self.documents.get_mut(&id).unwrap().restricted_folder = untrusted.clone();
                if let Some(root) = untrusted {
                    let doc = self.documents.get_mut(&id).unwrap();
                    doc.lsp_status = None;
                    if extension.restricted_support() != extension_adapter::RestrictedSupport::Full
                    {
                        self.trust_schedule.request(&root);
                    }
                    if !extension.available(false) {
                        doc.lsp_status = Some(crate::tr!(
                            "language-setup-enable-language-server-unavailable-in-restricted-mode",
                            name = extension.title.to_string()
                        ));
                        return;
                    }
                }
                self.language_servers.attach_project(
                    project,
                    id,
                    local,
                    text,
                    language,
                    extension,
                    &self.settings.vscode,
                )
            } else {
                let Some((service, language, mut project)) = native else {
                    return;
                };
                let mut service = service.clone();
                if let Some(setting) = &service.executable_setting
                    && let Some(path) = self
                        .config_catalog
                        .runtime_value(
                            setting,
                            &self.settings.vscode,
                            service
                                .component_digest
                                .is_none()
                                .then_some(project.root.as_path()),
                            Some(language),
                            true,
                        )
                        .and_then(|value| value.as_str().map(PathBuf::from))
                        .filter(|path| !path.as_os_str().is_empty())
                {
                    service.external_executable = Some(path);
                }
                let restricted = restricted_folder_for(&self.settings, &project.root);
                self.documents.get_mut(&id).unwrap().restricted_folder = restricted.clone();
                if let Some(root) = restricted {
                    self.documents.get_mut(&id).unwrap().lsp_status = Some(crate::tr!(
                        "language-setup-enable-language-server-requires-workspace-trust",
                        name = service.title.to_string()
                    ));
                    self.trust_schedule.request(&root);
                    return;
                }
                project.trusted = true;
                if service.component_digest.is_some() {
                    // The executable path is a desktop-only grant. Never forward it
                    // to the guest, even under a declared settings prefix.
                    if let Some(key) = &service.executable_setting {
                        service.excluded_settings.push(key.clone());
                    }
                    service.component_workspace = Some(project.root.clone());
                    service.server_approval = self
                        .settings
                        .vscode
                        .component_servers
                        .get(&service.id)
                        .cloned();
                    service.component_settings = service.preferences(
                        &self.config_catalog,
                        &self.settings.vscode,
                        &project.root,
                    );
                }
                // The connection worker verifies the binary at launch and reports
                // failures via Notice::Failed. Reused sessions need no disk I/O.
                let buffer = self
                    .language_servers
                    .attach_native(project, id, local, text, language, &service);
                self.language_servers.configure_native_languages(
                    &self.config_catalog,
                    &self.settings.vscode,
                    &self.config_catalog.native_languages,
                );
                buffer
            }
        } else if self.virtual_workspace(&path) {
            if !doc.readonly {
                self.language_servers
                    .virtual_text(&path, Some(text.clone()));
            }
            let Some((service, language)) =
                Self::virtual_native(&path, &self.config_catalog, &self.settings.vscode)
            else {
                return;
            };
            match self.language_servers.attach_virtual(
                id,
                &path,
                text,
                service,
                language,
                self.filesystems.clone(),
            ) {
                Ok(buffer) => Some(buffer),
                Err(error) => {
                    self.documents.get_mut(&id).unwrap().lsp_status = Some(format!("{error:#}"));
                    None
                }
            }
        } else {
            None
        };
        let Some(buffer) = buffer else {
            return;
        };
        let doc = self.documents.get_mut(&id).unwrap();
        doc.services.buffers.push(buffer);
        let native_primary = doc.services.primary().is_some_and(|buffer| {
            self.config_catalog
                .native_languages
                .get(buffer.extension_id())
                .is_some()
                || self
                    .config_catalog
                    .json
                    .provider
                    .as_ref()
                    .is_some_and(|provider| provider.service.id == buffer.extension_id())
        });
        if native_primary
            && let Some(local) = path.local()
            && let Ok(target) = local.canonicalize()
        {
            self.language_servers.attach_native_companions(
                &mut doc.services,
                id,
                local,
                &snapshot,
                &self.config_catalog.native_languages,
                |root| self.settings.trusts(root) && self.settings.trust_source(&target).is_some(),
            );
            self.language_servers.configure_native_languages(
                &self.config_catalog,
                &self.settings.vscode,
                &self.config_catalog.native_languages,
            );
        }
        if let Some(local) = path.local()
            && let Ok(target) = local.canonicalize()
        {
            self.language_servers.attach_companions(
                &mut doc.services,
                id,
                local,
                &snapshot,
                requested.as_deref(),
                &self.vscode_extensions,
                &self.settings.vscode,
                |root| self.settings.trusts(root) && self.settings.trust_source(&target).is_some(),
            );
        }
        self.bind_language_services(id, cx);
    }

    pub(super) fn bind_language_services(&mut self, id: u64, cx: &mut Context<Self>) {
        let weak = cx.weak_entity();
        let doc = self.documents.get_mut(&id).unwrap();
        let path = doc.path.clone();
        doc.lsp_status = Some(doc.services.status());
        doc.input.update(cx, |state, cx| {
            state.dismiss_lsp_overlays(cx);
            let lsp = state.lsp_mut();
            lsp.completion_provider = None;
            lsp.definition_provider = None;
            lsp.show_definition = None;
            lsp.code_action_providers.clear();
        });
        let Some(buffer) = doc.services.primary().cloned() else {
            return;
        };
        let provider = Rc::new(lsp::EditorProvider(buffer, doc.services.buffers.clone()));
        let buffer = Rc::downgrade(&provider.0);
        let code_actions = doc.path.local().is_some();
        doc.input.update(cx, |state, _| {
            state.set_snippet_path(path.name_path());
            state.use_custom_completion_menu();
            let lsp = state.lsp_mut();
            lsp.completion_provider = Some(provider.clone());
            lsp.set_completion_highlighter(Rc::new(gpui_kit::base::input::highlight_characters));
            if code_actions {
                for buffer in &provider.1 {
                    lsp.code_action_providers
                        .push(Rc::new(lsp::ActionProvider(buffer.clone())));
                }
            }
            lsp.definition_provider = Some(provider);
            lsp.show_definition = Some(Rc::new(move |params, modifiers, window, cx| {
                if let Some(url) = crate::markdown_view::external_url(params.uri.as_str()) {
                    cx.open_url(&url);
                    return true;
                }
                let Some(destination) = buffer
                    .upgrade()
                    .and_then(|buffer| buffer.source_location(&params.uri))
                else {
                    return false;
                };
                let target = params.selection.map(|range| range.start);
                let weak = weak.clone();
                window.defer(cx, move |window, cx| {
                    let _ = weak.update(cx, |this, cx| {
                        let pane = this.active;
                        if this.active_document() != Some(id) {
                            return;
                        }
                        if modifiers.shift {
                            let source = &mut this.panes[pane];
                            source.tabs[source.active].make_permanent();
                        }
                        let target_pane = if modifiers.alt { 1 - pane } else { pane };
                        this.follow_definition_trust(id, &destination, cx);
                        this.open_definition_preview(target_pane, destination, target, window, cx);
                    });
                });
                true
            }));
        });
    }
}
