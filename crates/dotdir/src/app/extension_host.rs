use super::*;

impl DotDir {
    pub(crate) fn offer_ssh_update(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(requirement) = self.native_services.ssh_requirement() else {
            return false;
        };
        let answer = confirm_ssh_marketplace(&requirement, window, cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await {
                let _ = this.update_in(cx, |app, w, cx| {
                    if matches!(
                        &app.modal,
                        Some(Modal::RemoteConnections { busy: false, .. })
                    ) {
                        app.close_modal(w, cx);
                    }
                    app.open_market_query(crate::native_package::REMOTE_ID, None, w, cx);
                });
            }
        })
        .detach();
        true
    }

    pub(super) fn trusted_peer_root(&self, peer: &crate::extension_window::Peer) -> Option<&Path> {
        self.command_router
            .editor_peers()
            .find(|(p, _)| p.ptr_eq(peer))
            .and_then(|(_, c)| c.trusted_root())
            .filter(|root| self.settings.trust_source(root).is_some())
    }

    pub fn load_extensions(&mut self, cx: &mut Context<Self>) {
        let initial = self.extension_generation == 0;
        self.native_panels.clear();
        if let Some(Modal::QuickPick {
            action: QuickPickAction::Arguments(picker),
            request,
        }) = &mut self.modal
        {
            picker.retire();
            request.items.clear();
        }
        self.native_commands = Default::default();
        self.guest_lifetime = Arc::new(());
        self.test_explorer.clear_guests();
        self.guest_progress.clear();
        self.extension_generation += 1;
        self.line_state.invalidate();
        self.declared_aliases.clear();
        self.extensions.clear();
        self.pending_extensions.clear();
        self.extension_host = None;
        self.guest_endpoints.clear();
        self.extension_documents.watches.clear();
        let discovery = self
            .workspace
            .discover_extensions(self.extensions_directory());
        if initial {
            // Restored documents and provider locations need their registrations immediately.
            self.apply_inventory(discovery.get(), cx);
            return;
        }
        self.reset_vscode_host();
        self.vscode_extensions = Default::default();
        self.native_services = Default::default();
        self.remote_protocols.clear();
        self.filesystems.configure_remote(
            &self.settings.remote_connections,
            &self.settings_path,
            Default::default(),
        );
        let generation = self.extension_generation;
        if self.bisect.is_some() {
            // Recompute activation and registry declarations for this window
            // only. Never publish a trial inventory to profile-wide services.
            let settings = self.settings.vscode.clone();
            let dir = self.extensions_directory();
            let scan = cx
                .background_executor()
                .spawn(async move { crate::extension_inventory::Snapshot::scan(&dir, &settings) });
            cx.spawn(async move |this, cx| {
                let snapshot = scan.await;
                let _ = this.update(cx, |app, cx| {
                    if app.extension_generation != generation || app.bisect.is_none() {
                        return;
                    }
                    if !Arc::ptr_eq(&snapshot.policy, &crate::policy::current()) {
                        app.restore_trial(cx);
                        app.error(tr_static!("bisect-changed"), cx);
                        return;
                    }
                    app.install_inventory(&snapshot, cx);
                    if !app.trial_matches() {
                        app.restore_trial(cx);
                        app.error(tr_static!("bisect-changed"), cx);
                        return;
                    }
                    app.reconnect_remote_editors(cx);
                    app.refresh_provider_directories();
                    app.refresh_vscode_language_servers(cx);
                    app.status = crate::tr!("bisect-test");
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Message::Inventory(generation, discovery.get()));
        });
    }

    pub(super) fn apply_inventory(
        &mut self,
        snapshot: Arc<crate::extension_inventory::Snapshot>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(publish) = self.workspace.accept_inventory(&snapshot) else {
            return false;
        };
        if publish {
            crate::git_client::configure(&snapshot.services);
            if let Err(error) = crate::archive_registry::publish(&snapshot.services) {
                self.report_extension_error(crate::tr!(
                    "extension-host-apply-inventory-cannot-load-archive-providers",
                    error = format!("{error:#}")
                ));
            }
            if let Err(error) = crate::syntax::publish(&snapshot.services) {
                self.report_extension_error(crate::tr!(
                    "extension-host-apply-inventory-cannot-load-syntax-parsers",
                    error = format!("{error:#}")
                ));
            }
        }
        self.install_inventory(&snapshot, cx);
        true
    }

    fn install_inventory(
        &mut self,
        snapshot: &crate::extension_inventory::Snapshot,
        cx: &mut Context<Self>,
    ) {
        let directory = self.extensions_directory();
        for error in snapshot.diagnostics.iter().cloned() {
            self.report_extension_error(error);
        }
        self.native_panels.clear();
        self.native_services = snapshot.services.clone();
        self.editor_snippets =
            crate::editor_snippets::collect(&snapshot.packages, &self.settings.vscode);
        self.remote_protocols = self.native_services.remote_protocols();

        for pane in &mut self.panes {
            for tab in &mut pane.tabs {
                if let TabContent::SourceControl(page) = &mut tab.content {
                    page.features = crate::git_client::features(&page.root);
                }
            }
        }
        self.native_git.invalidate();
        self.apply_catalog(
            &directory,
            &snapshot.packages,
            snapshot.extensions.clone(),
            snapshot.catalog.clone(),
            cx,
        );
        let mut filesystems = self
            .filesystems
            .rebuild_providers(self.extension_logs.clone());
        filesystems.configure_library_mounts(self.config_catalog.native_languages.library_mounts());
        filesystems.configure_remote(
            &self.settings.remote_connections,
            &self.settings_path,
            self.native_services.remote_packages(),
        );
        self.keymaps = crate::keymaps::Keymaps::bundled();
        self.language_servers.workspace_markers = crate::lsp::WorkspaceMarkers::bundled();
        let generation = self.extension_generation;
        // Managed profiles disallow local scripts and QuickJS.
        if crate::policy::current().restricts_packages() {
            self.filesystems = filesystems;
            self.reset_vscode_host();
            return;
        }
        let tx = self.tx.clone();
        let handler: ServiceHandler = Arc::new(move |call: ServiceCall| {
            let _ = tx.send(Message::GuestService {
                generation,
                extension: call.extension,
                id: call.id,
                request: call.request,
            });
        });
        match self
            .native_commands
            .register(&self.native_services, handler.clone())
        {
            Ok(loaded) => self.extensions.extend(loaded),
            Err(error) => self.report_extension_error(error.to_string()),
        }
        for declaration in self.config_catalog.declarations.clone() {
            if let Err(error) = self.register_declarations(declaration) {
                self.report_extension_error(error.to_string());
            }
        }
        let mut paths = std::fs::read_dir(directory)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect::<Vec<_>>();
        paths.sort_unstable();
        let mut scripts = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for path in paths {
            let manifest_path = path.join("extension.yaml");
            if !manifest_path.is_file() || !seen.insert(path.canonicalize().unwrap_or(path.clone()))
            {
                continue;
            }
            if let Some(manifest) = std::fs::read(manifest_path)
                .ok()
                .and_then(|bytes| dotdir_extension_api::manifest_bytes(&bytes).ok())
            {
                if let Err(error) =
                    dotdir_extension_api::ExtensionManifest::dotdir(manifest.clone())
                {
                    self.report_extension_error(format!("{}: {error:#}", path.display()));
                    continue;
                }
                if let Some(id) = manifest["id"].as_str()
                    && let Err(error) = crate::bundled::check_external(id)
                {
                    self.report_extension_error(error.to_string());
                    continue;
                }
                if let Some(id) = manifest["id"].as_str()
                    && self.native_commands.get(id).is_some()
                {
                    continue;
                }
                if let Some(id) = manifest["id"].as_str()
                    && self
                        .config_catalog
                        .packaged_script_ids
                        .contains(&id.to_ascii_lowercase())
                {
                    continue;
                }
                let result = match manifest["runtime"].as_str() {
                    Some("declarative") => Some(self.register_declarations(manifest)),
                    Some("node") => Some(
                        serde_json::from_value(serde_json::json!({"id":manifest["id"],"main":manifest["main"],"api_version":manifest["api_version"],"filesystems":manifest["contributes"]["filesystems"]}))
                            .map_err(Into::into)
                            .and_then(|package| {
                                filesystems.register(
                                    package,
                                    &path,
                                    self.settings.vscode.node.clone(),
                                    self.extension_logs.clone(),
                                )
                            }),
                    ),
                    Some("quickjs") => None,
                    _ => continue,
                };
                if let Some(result) = result {
                    if let Err(error) = result {
                        self.report_extension_error(format!("{}: {error:#}", path.display()));
                    }
                    continue;
                }
                scripts.push((path, None));
            } else {
                self.report_extension_error(crate::tr!(
                    "extension-host-install-inventory-invalid-extension-manifest-in",
                    path = path.display().to_string()
                ));
            }
        }
        scripts.extend(
            self.config_catalog
                .portable_scripts
                .iter()
                .map(|(id, path)| (path.clone(), Some(id.clone()))),
        );
        for (path, expected) in scripts {
            let rx = self
                .extension_host
                .get_or_insert_with(|| {
                    let lease = Arc::downgrade(&self.guest_lifetime);
                    ExtensionHost::with_services(
                        crate::profile::cache().join("quickjs"),
                        Some(Arc::new(move |owner, workspace, request| {
                            anyhow::ensure!(
                                lease.strong_count() > 0
                                    && !crate::policy::current().restricts_packages(),
                                "Extension storage access revoked"
                            );
                            crate::extension_storage::native(owner, workspace, request)
                        })),
                        Some(handler.clone()),
                    )
                })
                .load_for(path, expected);
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                if let Ok(result) = rx.recv() {
                    let _ = tx.send(Message::Extension(generation, result));
                }
            });
        }
        self.filesystems = filesystems;
        self.bind_extension_shortcuts(cx);
        self.reset_vscode_host();
    }

    pub(super) fn register_declarations(
        &mut self,
        manifest: serde_json::Value,
    ) -> anyhow::Result<()> {
        let manifest = crate::bundled::service_data(manifest)?;
        if !manifest["locationAliases"].is_null() {
            let hooks: dotdir_extension_host::CommandLineContributions =
                serde_json::from_value(manifest.clone())?;
            hooks.validate()?;
            self.declared_aliases.extend(hooks.location_aliases);
        }
        if !manifest["keymaps"].is_null() {
            self.keymaps.register(manifest.clone())?;
        }
        if !manifest["workspaceRootMarkers"].is_null() {
            self.language_servers.workspace_markers.register(manifest)?;
        }
        Ok(())
    }

    pub(super) fn bind_extension_shortcuts(&self, cx: &mut App) {
        let profile = self.keymaps.bindings(self.settings.keymap.as_deref(), cx);
        let commands = self
            .vscode_extensions
            .iter()
            .map(|e| e.commands.as_slice())
            .chain(
                self.config_catalog
                    .script_actions
                    .values()
                    .map(|a| a.commands.as_slice()),
            );
        crate::commands::bind_extensions(commands, profile, cx);
    }

    pub(super) fn report_extension_error(&mut self, error: String) {
        self.extension_logs
            .source(
                "dotdir",
                tr_static!("extension-host-report-extension-error-dotdir-extensions"),
            )
            .error(&error);
        self.extension_errors.push(error);
    }

    fn apply_catalog(
        &mut self,
        directory: &Path,
        packages: &crate::extension_inventory::Packages,
        extensions: Arc<[extension_adapter::Extension]>,
        catalog: Arc<crate::configuration::Catalog>,
        cx: &mut Context<Self>,
    ) {
        self.grammars = crate::textmate::Grammars::from_packages(directory, packages, |error| {
            self.report_extension_error(error)
        });
        self.vscode_extensions = extensions;
        self.config_catalog = catalog;
        self.settings.vscode.native_languages = self.config_catalog.native_languages.languages();

        for id in self.documents.keys().copied().collect::<Vec<_>>() {
            self.refresh_detected_language(id, cx);
            if let Some(doc) = self.documents.get_mut(&id) {
                doc.refresh_editing(cx);
            }
        }
        self.refresh_grammar_highlighters(cx);
        for error in self
            .language_servers
            .load_projections(&self.config_catalog, &self.settings.vscode)
        {
            self.report_extension_error(error);
        }
        self.retiring_registry();
        if !self.vscode_extensions.is_empty() || crate::node_runtime::has_downloads() {
            self.scan_runtimes(cx);
        }
        for extension in self.vscode_extensions.iter() {
            self.extension_logs.register(&extension.id);
        }
    }

    pub(super) fn refresh_grammar_highlighters(&self, cx: &mut App) {
        for id in self.documents.keys() {
            self.configure_document(*id, cx);
        }
    }
    pub(super) fn configure_document(&self, id: u64, cx: &mut App) {
        let doc = &self.documents[&id];
        for editor in std::iter::once(&doc.input).chain(doc.inactive_editor()) {
            editor.update(cx, |state, cx| {
                self.grammars.configure_as(
                    doc.path.name_path(),
                    doc.requested_language(),
                    state,
                    cx,
                )
            });
        }
    }

    pub fn browse_extension_logs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_to_workspace(window, cx);
        self.navigate(
            self.active,
            Location::Provider(ProviderPath::root(LOG_SCHEME)),
            window,
            cx,
        );
    }

    pub(super) fn script_commands(
        &self,
    ) -> impl Iterator<Item = (&str, &crate::extension_actions::ExtensionCommand)> {
        self.extensions.iter().flat_map(|guest| {
            let owner = guest.manifest.id.as_str();
            self.config_catalog
                .script_actions
                .get(owner)
                .into_iter()
                .flat_map(|a| a.commands.iter())
                .filter(move |cmd| {
                    guest
                        .contributions
                        .iter()
                        .any(|c| c.viewer.is_none() && c.id == cmd.command)
                })
                .map(move |cmd| (owner, cmd))
        })
    }

    pub(super) fn declared_script_command(&self, owner: &str, command: &str) -> bool {
        self.config_catalog
            .script_actions
            .get(owner)
            .is_some_and(|a| a.commands.iter().any(|c| c.command == command))
    }

    pub(super) fn run_script_action(
        &mut self,
        id: &str,
        args: Option<serde_json::Value>,
        values: &serde_json::Map<String, serde_json::Value>,
        cx: &mut Context<Self>,
    ) {
        let Some((owner, command, title)) = self
            .script_commands()
            .find(|(_, cmd)| cmd.id == id && cmd.enabled.test(values))
            .map(|(owner, cmd)| (owner.to_owned(), cmd.command.clone(), cmd.title.clone()))
        else {
            return;
        };
        let event = args
            .map(|args| json!({"type":"command","arguments":args}))
            .unwrap_or_default();
        self.invoke_extension(owner, command, title, event, cx);
    }

    pub(super) fn vscode_commands(
        &self,
    ) -> impl Iterator<
        Item = (
            &extension_adapter::Extension,
            &crate::extension_actions::ExtensionCommand,
        ),
    > {
        self.commands_for_document(self.vscode_document())
    }

    pub(super) fn commands_for_document<'a>(
        &'a self,
        document: Option<&'a Document>,
    ) -> impl Iterator<
        Item = (
            &'a extension_adapter::Extension,
            &'a crate::extension_actions::ExtensionCommand,
        ),
    > {
        let idle = self.vscode_host.pending.is_none() && self.vscode_language_command.is_none();
        self.vscode_extensions
            .iter()
            .filter(move |extension| {
                idle && self.settings.vscode.enabled(&extension.id)
                    && (extension.provides_language()
                        || extension.available(self.vscode_host.trusted))
            })
            .flat_map(move |extension| {
                let language_session =
                    document.and_then(|document| document.services.extension(&extension.id));
                extension
                    .commands
                    .iter()
                    .filter(move |command| {
                        !extension.provides_language()
                            || language_session
                                .is_some_and(|buffer| buffer.command_available(&command.command))
                    })
                    .map(move |command| (extension, command))
            })
    }

    pub(super) fn vscode_context(
        &self,
        window: &Window,
        cx: &App,
    ) -> serde_json::Map<String, serde_json::Value> {
        let doc = self
            .active_document()
            .and_then(|id| self.documents.get(&id));
        self.document_context(doc, None, window, cx)
    }

    pub(super) fn document_context(
        &self,
        doc: Option<&Document>,
        resource: Option<&Path>,
        window: &Window,
        cx: &App,
    ) -> serde_json::Map<String, serde_json::Value> {
        let mut values = self.vscode_host.context();
        if let Some(doc) = doc {
            for buffer in doc.services.buffers.iter().rev() {
                buffer.extend_context(&mut values);
            }
            values.insert(
                "supportedCodeAction".into(),
                json!(
                    doc.services
                        .buffers
                        .iter()
                        .map(|b| b.providers.borrow().supported_code_action.clone())
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
            );
        }
        let focused = if matches!(self.modal, Some(Modal::Palette)) {
            self.palette_editor_focus
        } else {
            self.panels_visible
                && !self.has_dialog()
                && doc.is_some_and(|d| d.input.read(cx).focus_handle(cx).is_focused(window))
        };
        for (key, value) in [
            ("isMac", cfg!(target_os = "macos")),
            ("isLinux", cfg!(target_os = "linux")),
            ("isWindows", cfg!(target_os = "windows")),
            ("isWeb", false),
            ("shellExecutionSupported", true),
            ("processExecutionSupported", true),
            ("editorTextFocus", focused),
            ("editorFocus", focused),
            ("textInputFocus", focused),
            (
                "editorHasSelection",
                doc.is_some_and(|d| !d.input.read(cx).selected_range().is_empty()),
            ),
            ("editorReadonly", doc.is_some_and(|d| d.readonly)),
        ] {
            values.insert(key.into(), value.into());
        }
        if let Some(path) = resource.or_else(|| doc.and_then(|d| d.path.local())) {
            let language = doc
                .and_then(|d| d.requested_language())
                .or_else(|| {
                    doc.and_then(|doc| doc.services.primary())
                        .map(|b| b.language.as_str())
                })
                .or_else(|| {
                    extension_adapter::language_extension(
                        &self.vscode_extensions,
                        &self.settings.vscode,
                        path,
                    )
                    .map(|(_, lang)| lang)
                })
                .unwrap_or_else(|| extension_adapter::language_id(path));
            if doc.is_some() {
                values.insert("editorLangId".into(), json!(language));
            }
            resource_menus::path_context(&mut values, path, language);
        }
        let directory = resource.and_then(|path| {
            if path.is_dir() {
                Some(path)
            } else {
                path.parent()
            }
        });
        let root = doc
            .and_then(|doc| doc.services.primary())
            .map(|buffer| buffer.workspace_root())
            .or_else(|| {
                directory.map(|dir| crate::activation::settings_workspace(dir).unwrap_or(dir))
            })
            .or_else(|| self.vscode_host.workspace());
        let trusted = doc.is_none_or(|doc| doc.restricted_folder.is_none())
            && resource.map_or(self.vscode_host.trusted, |p| self.settings.trusts(p));
        values.insert("isWorkspaceTrusted".into(), trusted.into());
        let environment = dotdir_extension_api::services::context::ENVIRONMENT;
        values.insert("isAgentManaged".into(), environment.is_agent_managed.into());
        values.insert(
            "isTelemetryEnabled".into(),
            environment.is_telemetry_enabled.into(),
        );
        let language = values
            .get("resourceLangId")
            .and_then(|v| v.as_str())
            .map(str::to_owned);
        for keys in self
            .vscode_extensions
            .iter()
            .map(|e| &e.configuration_context_keys)
            .chain(
                self.config_catalog
                    .script_actions
                    .values()
                    .map(|a| &a.configuration_context_keys),
            )
        {
            for key in keys {
                if let Some(value) = self.config_catalog.runtime_value(
                    key,
                    &self.settings.vscode,
                    root,
                    language.as_deref(),
                    trusted,
                ) {
                    values.insert(format!("config.{key}"), value);
                }
            }
        }
        values
    }

    pub(crate) fn extension_key_context(&self, window: &Window, cx: &App) -> KeyContext {
        let mut context = KeyContext::default();
        context.add("DotDir");
        if !self.has_dialog() {
            let values = self.vscode_context(window, cx);
            for cmd in self
                .vscode_commands()
                .map(|(_, c)| c)
                .chain(self.script_commands().map(|(_, c)| c))
                .filter(|cmd| !cmd.shortcuts.is_empty() && cmd.enabled.test(&values))
            {
                for shortcut in cmd.shortcuts.iter().filter(|s| s.when.test(&values)) {
                    context.add(shortcut.marker.clone());
                }
            }
        }
        context
    }

    pub(crate) fn on_extension_shortcut(
        &mut self,
        action: &crate::commands::ExtensionShortcut,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.has_dialog() {
            let values = self.vscode_context(window, cx);
            let binding = self
                .vscode_commands()
                .map(|(_, c)| c)
                .chain(self.script_commands().map(|(_, c)| c))
                .find(|cmd| cmd.id == action.command && cmd.enabled.test(&values))
                .and_then(|cmd| {
                    cmd.shortcuts
                        .iter()
                        .find(|s| s.marker == action.marker && s.when.test(&values))
                })
                .map(|s| s.args.clone());
            if let Some(args) = binding {
                if action.command.starts_with("quickjs:") {
                    self.run_script_action(&action.command, args, &values, cx);
                } else {
                    self.invoke_vscode(&action.command, args, window, cx);
                }
                return;
            }
        }
        cx.propagate();
    }

    pub(super) fn refresh_vscode_language_servers(&mut self, cx: &mut Context<Self>) {
        self.language_servers.forget_extension_sessions();
        // Re-evaluate eligibility even for editors with no current server (disabled,
        // restricted, or waiting for an extension). Keep routing in one place.
        let documents = self
            .documents
            .values()
            .filter(|doc| self.language_document(doc))
            .map(|doc| doc.id)
            .collect::<Vec<_>>();
        if !documents.is_empty() {
            self.dismiss_hover(cx);
        }
        for &id in &documents {
            self.documents
                .get_mut(&id)
                .unwrap()
                .clear_language_server(None, cx);
        }
        for id in documents {
            self.enable_language_server(id, cx);
        }
    }

    pub(super) fn vscode_document(&self) -> Option<&Document> {
        if !self.panels_visible {
            return None;
        }
        self.documents
            .get(&self.active_document()?)
            .filter(|document| !document.readonly && document.path.local().is_some())
    }

    pub(super) fn guest_workspace_trusted(&self) -> bool {
        self.vscode_host.trusted
            && self
                .vscode_host
                .workspace()
                .is_some_and(|path| self.settings.trust_source(path).is_some())
    }
    pub(crate) fn extension_workspace_trusted(&self) -> bool {
        self.vscode_host.trusted
    }

    pub fn toggle_vscode_extension(&mut self, id: &str, cx: &mut Context<Self>) {
        let result = self.update_shared_settings(
            |settings| {
                if settings.vscode.enabled(id) {
                    settings
                        .vscode
                        .enabled
                        .retain(|entry| !entry.eq_ignore_ascii_case(id));
                } else {
                    settings.vscode.enabled.push(id.into());
                }
            },
            cx,
        );
        if let Err(error) = result {
            self.report_error(tr_static!("extension-settings-update-failed"), &error, cx);
        }
        if self.settings.vscode.enabled(id) && self.vscode_extensions.iter().any(|e| e.id == id) {
            self.node_ui.pending = Some(id.to_owned());
        }
        cx.notify();
    }

    pub(crate) fn check_extension_workspace(&mut self, cx: &mut Context<Self>) {
        self.guard_trial(cx);
        let location = self.pane_location(self.active);
        let directory = location.local().filter(|p| p.is_absolute());
        let document = self.active_document().map(|id| {
            (
                id,
                self.documents
                    .get(&id)
                    .is_some_and(|doc| doc.restricted_folder.is_some()),
            )
        });
        if self
            .activation_scan
            .as_ref()
            .is_some_and(|scan| scan.directory.as_deref() == directory && scan.document == document)
        {
            return;
        }
        let directory = directory.map(Path::to_owned);
        let trusted_location = directory
            .as_deref()
            .is_some_and(|dir| self.settings.trusts(dir))
            && document
                .and_then(|(id, _)| self.documents.get(&id))
                .is_none_or(|doc| {
                    doc.restricted_folder.is_none()
                        && doc
                            .path
                            .local()
                            .is_some_and(|path| self.settings.trusts(path))
                });
        if let Some(scan) = self.activation_scan.as_mut()
            && scan.directory == directory
            && scan.trusted_location == trusted_location
        {
            scan.document = document;
            return;
        }
        self.language_servers.leave_workspace();
        let root = self
            .active_document()
            .and_then(|id| self.documents.get(&id))
            .and_then(|doc| doc.path.local().and(doc.services.primary()))
            .map(|buffer| buffer.workspace_root().to_owned())
            .or_else(|| {
                directory
                    .as_deref()
                    .and_then(crate::activation::settings_workspace)
                    .map(Path::to_owned)
            })
            .or_else(|| directory.clone());
        self.set_command_workspace(root, trusted_location);
        let rules: Vec<_> = self
            .vscode_extensions
            .iter()
            .filter(|ext| {
                self.settings.vscode.enabled(&ext.id)
                    && (ext.on_startup() || (directory.is_some() && !ext.markers.is_empty()))
            })
            .map(|ext| crate::activation::Rule {
                id: ext.id.clone(),
                markers: ext.markers.clone(),
                startup: ext.on_startup(),
            })
            .collect();
        let generation = self.id();
        let scan = ActivationScan {
            document,
            trusted_location,
            directory: directory.clone(),
            cancel: CancelToken::new(),
            generation,
        };
        let cancel = scan.cancel.clone();
        self.activation_scan = Some(scan);
        if rules.is_empty() {
            return;
        }
        let tx = self.tx.clone();
        let timer = cx.background_executor().timer(Duration::from_millis(100));
        cx.background_executor()
            .spawn(async move {
                // Wait for the first frame and coalesce rapid folder navigation.
                timer.await;
                if cancel.is_cancelled() {
                    return;
                }
                crate::activation::discover(directory.as_deref(), rules, &cancel, |event| {
                    let _ = tx.send(Message::ExtensionActivation(generation, event));
                });
            })
            .detach();
    }

    pub(crate) fn reset_vscode_host(&mut self) {
        self.activation_scan = None;
        self.vscode_language_command = None;
        self.vscode_host.reset();
        if self.status == vscode_running() {
            self.status.clear();
        }
    }

    pub(super) fn set_command_workspace(&mut self, root: Option<PathBuf>, trusted_location: bool) {
        let root = root.and_then(|path| path.canonicalize().ok());
        let trusted = trusted_location
            && root
                .as_ref()
                .is_some_and(|dir| self.settings.trust_source(dir).is_some());
        let changed = self.vscode_host.trusted != trusted;
        if let Err(error) = self
            .vscode_host
            .set_workspace(root, trusted, &self.settings.vscode)
        {
            self.report_extension_error(format!("{error:#}"));
        }
        if changed || self.activation_scan.is_none() {
            self.mount_workspace_filesystems();
        }
    }

    pub(super) fn mount_workspace_filesystems(&mut self) {
        let schemes: Vec<_> = self
            .vscode_extensions
            .iter()
            .filter(|e| {
                self.settings.vscode.enabled(&e.id)
                    && e.available(self.vscode_host.trusted)
                    && !e.provides_language()
            })
            .flat_map(|e| {
                e.filesystem_schemes()
                    .map(move |s| (e.id.clone(), s.to_owned()))
            })
            .collect();
        if !schemes.is_empty() {
            let mounted = self
                .vscode_host
                .start(&self.settings.vscode, &self.vscode_extensions)
                .and_then(|_| {
                    for (id, scheme) in schemes {
                        if let Err(e) = self.vscode_host.select_extension(&id) {
                            self.report_extension_error(format!("{e:#}"));
                            continue;
                        }
                        let endpoint = self
                            .vscode_host
                            .filesystem()
                            .context("Filesystem host exited")?;
                        self.filesystems
                            .mount_extension(&scheme, &endpoint, false)?;
                    }
                    Ok(())
                });
            if let Err(error) = mounted {
                self.report_extension_error(format!("{error:#}"));
            }
        }
        if self.status == vscode_running() {
            self.status.clear();
        }
    }

    pub(super) fn invoke_vscode(
        &mut self,
        command_id: &str,
        args: Option<serde_json::Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.check_extension_workspace(cx);
        let args = if args.is_none() && command_id.contains(":dotdir.custom.") {
            let Some(path) = self
                .directory(self.active)
                .and_then(Directory::focused)
                .filter(|e| !e.directory)
                .and_then(|e| e.path.local())
                .or_else(|| self.active_file_path().and_then(Location::local))
            else {
                self.error(
                    tr_static!("extension-host-invoke-vscode-select-a-local-file-first"),
                    cx,
                );
                return;
            };
            Some(json!({"path":path,"column":self.active+1,"preview":true}))
        } else {
            args
        };
        let doc = self.vscode_document().map(|d| d.id);
        let values = self.vscode_context(window, cx);
        self.invoke_targeted(command_id, args, doc, values, window, cx);
    }

    pub(super) fn invoke_targeted(
        &mut self,
        command_id: &str,
        args: Option<serde_json::Value>,
        doc: Option<u64>,
        values: serde_json::Map<String, serde_json::Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.id();
        let document = doc.and_then(|id| self.documents.get(&id));
        let Some((extension, command)) = self
            .commands_for_document(document)
            .find(|(_, command)| command.id == command_id && command.enabled.test(&values))
        else {
            return;
        };
        let trusted_file = document.is_none_or(|doc| {
            doc.restricted_folder.is_none()
                && doc
                    .path
                    .local()
                    .is_some_and(|path| self.settings.trusts(path))
        });
        if !extension
            .available(trusted_file && (extension.provides_language() || self.vscode_host.trusted))
        {
            let folder = self.active_trust_folder();
            self.open_workspace_trust(folder, window, cx);
            return;
        }
        let command_name = command.command.clone();
        if extension.provides_language() {
            let Some(document) = document else { return };
            let editor = document.input.read(cx);
            let text = editor.text().clone();
            let selection = editor.selected_range();
            let reversed = editor.is_selection_reversed();
            let Some(buffer) = document.services.extension(&extension.id) else {
                return;
            };
            let (anchor, active) = if reversed {
                (selection.end, selection.start)
            } else {
                (selection.start, selection.end)
            };
            let result =
                buffer.execute_command_with_args(&command.command, &text, anchor, active, args);
            self.finish_language_command(
                id,
                document.id,
                buffer.session(),
                command_name,
                result,
                window,
                cx,
            );
            return;
        }
        let snapshot = document.map(|doc| {
            let editor = doc.input.read(cx);
            extension_adapter::editor_snapshot(
                doc.path.local().expect("local editor"),
                doc.version,
                editor.text(),
                editor.selected_range(),
                editor.is_selection_reversed(),
            )
        });
        let document_id = document.map(|doc| doc.id);
        let text = document
            .map(|doc| doc.input.read(cx).text().clone())
            .unwrap_or_default();
        let extension_id = extension.id.clone();
        let mut invocation = extension.invocation(command, id, snapshot);
        invocation.args = args;
        match self.vscode_host.run(
            &self.settings.vscode,
            &self.vscode_extensions,
            invocation,
            document_id,
            text,
        ) {
            Ok(()) => self.status = vscode_running().into(),
            Err(error) => self.report_vscode_error(&extension_id, &command_name, error, cx),
        }
        cx.notify();
    }

    pub(super) fn finish_language_command(
        &mut self,
        id: u64,
        origin: u64,
        session: u64,
        command_name: String,
        result: anyhow::Result<async_channel::Receiver<anyhow::Result<serde_json::Value>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.active;
        let doc = &self.documents[&origin];
        let buffer = doc
            .services
            .session(session)
            .expect("active language command");
        let revision = i64::from(buffer.revision());
        let extension_id = buffer.extension_id().to_owned();
        let invocation = (id, session);
        match result {
            Ok(reply) => {
                self.vscode_language_command = Some(invocation);
                self.status = vscode_running().into();
                cx.spawn_in(window, async move |this, cx| {
                    let result = reply
                        .recv()
                        .await
                        .map_err(|_| anyhow::anyhow!("Language server disconnected"))
                        .and_then(|result| result)
                        .and_then(|value| {
                            let revision = value["documentVersion"].as_i64().unwrap_or(revision);
                            let action = serde_json::from_value::<
                                Option<extension_adapter::LanguageCommandResult>,
                            >(value)?;
                            Ok((action, revision))
                        });
                    let _ = this.update_in(cx, |this, window, cx| {
                        if this.vscode_language_command != Some(invocation) {
                            return;
                        }
                        this.vscode_language_command = None;
                        if let Some(buffer) = this
                            .documents
                            .get(&origin)
                            .and_then(|doc| doc.services.session(session))
                        {
                            buffer.invalidate_code_actions();
                        }
                        if this.status == vscode_running() {
                            this.status.clear();
                        }
                        match result {
                            Err(error) => {
                                this.report_vscode_error(&extension_id, &command_name, error, cx)
                            }
                            Ok((Some(action), revision))
                                if !this.has_dialog()
                                    && this.active == pane
                                    && this.active_document() == Some(origin)
                                    && this.documents[&origin]
                                        .services
                                        .session(session)
                                        .is_some_and(|b| {
                                            b.session() == session
                                                && i64::from(b.revision()) == revision
                                        }) =>
                            {
                                match action {
                                    extension_adapter::LanguageCommandResult::GoToLocation {
                                        location,
                                    } => {
                                        if let Some(path) = this.documents[&origin]
                                            .services
                                            .session(session)
                                            .and_then(|buffer| {
                                                buffer.source_location(&location.uri)
                                            })
                                        {
                                            this.open_source_at(
                                                pane,
                                                path,
                                                Some(location.range.start),
                                                window,
                                                cx,
                                            );
                                        } else {
                                            this.report_vscode_error(
                                                &extension_id,
                                                &command_name,
                                                anyhow::anyhow!(
                                                    "Cannot open source location {}",
                                                    location.uri.as_str()
                                                ),
                                                cx,
                                            );
                                        }
                                    }
                                    extension_adapter::LanguageCommandResult::Status {
                                        message,
                                    } => this.status = message,
                                }
                            }
                            Ok(_) => {}
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Err(error) => self.report_vscode_error(&extension_id, &command_name, error, cx),
        }
        cx.notify();
    }

    pub(super) fn report_vscode_error(
        &mut self,
        extension: &str,
        command: &str,
        error: anyhow::Error,
        cx: &mut Context<Self>,
    ) {
        self.extension_logs
            .source(
                extension,
                tr_static!("extension-host-report-vscode-error-vs-code-commands"),
            )
            .error(&format!("{command}: {error:#}"));
        self.queue_error(
            ErrorMessage::new(
                tr_static!("extension-host-report-vscode-error-vs-code-extension"),
                error.to_string(),
            ),
            cx,
        );
    }

    pub(super) fn handle_extension_window(
        &mut self,
        peer: crate::extension_window::Peer,
        event: crate::extension_window::Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(endpoint) = peer.upgrade() else {
            return;
        };
        if !endpoint.is_adapter() {
            return;
        }
        match event {
            crate::extension_window::Event::Marketplace {
                id,
                action,
                query,
                owner,
            } => {
                self.extension_marketplace(
                    crate::extension_window::Reply { peer, id },
                    action,
                    query,
                    owner,
                    window,
                    cx,
                );
            }
            crate::extension_window::Event::OptionalPackage {
                id,
                extension,
                node,
            } => {
                let trust = self
                    .command_router
                    .editor_peers()
                    .find(|(p, _)| p.ptr_eq(&peer))
                    .and_then(|(_, c)| c.language_trust());
                let reply = crate::extension_window::Reply { peer, id };
                let Some(trusted) = trust else {
                    return reply.error(tr_static!(
                        "extension-host-handle-extension-window-no-active-language-host"
                    ));
                };
                match extension_adapter::optional_packages(
                    &self.vscode_extensions,
                    &self.settings.vscode,
                    &extension,
                    trusted,
                    &node,
                ) {
                    Ok(packages) => {
                        // The host approved the complete dependency closure above.
                        for package in packages.as_array().into_iter().flatten() {
                            if let Some(id) = package["extension"].as_str() {
                                endpoint.allow_dependency(id)
                            }
                        }
                        reply.send(packages)
                    }
                    Err(error) => reply.error(error),
                }
            }
            crate::extension_window::Event::EditorRegistrations { docs } => {
                self.register_editor_providers(peer, docs)
            }
            crate::extension_window::Event::FileEdits { id, files } => {
                if let Some(endpoint) = peer.upgrade() {
                    endpoint.3.finish(&id, files)
                }
            }
            crate::extension_window::Event::EditorResult { id, result, error } => {
                for doc in self.documents.values() {
                    if doc
                        .services
                        .buffers
                        .iter()
                        .any(|b| b.command_reply(&peer, &id, &result, error.as_deref()))
                    {
                        break;
                    }
                }
            }
            crate::extension_window::Event::TransferProviders { docs } => {
                self.transfer_register(peer, docs)
            }
            crate::extension_window::Event::TransferOffers { id, offers } => {
                self.transfer_offers(peer, id, offers, window, cx)
            }
            crate::extension_window::Event::TransferResult { id, files, error } => {
                self.transfer_result(peer, id, files, error, window, cx)
            }
            crate::extension_window::Event::Review { handle, value } => {
                self.review_update(peer, handle, value, window, cx)
            }
            crate::extension_window::Event::ReviewSent { handle, text } => {
                self.review_sent(peer, handle, text, window, cx)
            }
            crate::extension_window::Event::Timeline { page } => {
                if let Some(Modal::Timeline(view)) = &mut self.modal {
                    view.update(peer, page);
                    cx.notify()
                }
            }
            crate::extension_window::Event::FileDecorations {
                handle,
                generation,
                action,
                roots,
                items,
            } => {
                self.file_decorations
                    .event(peer, handle, generation, &action, roots, items);
                cx.notify();
            }
            crate::extension_window::Event::Webview { host, action, data } => {
                self.webview_event(peer, host, action, data, window, cx)
            }
            crate::extension_window::Event::Custom {
                handle,
                action,
                data,
            } => self.custom_event(peer, handle, &action, data, window, cx),
            crate::extension_window::Event::Storage { .. } => {
                unreachable!("handled on transport thread")
            }
            crate::extension_window::Event::Secret {
                id,
                extension,
                key,
                action,
                value,
            } => {
                let allowed = self.settings.vscode.enabled(&extension)
                    && self
                        .command_router
                        .editor_peers()
                        .any(|(p, c)| p.ptr_eq(&peer) && c.extensions.contains(&extension));
                crate::extension_secrets::request(peer, id, extension, key, action, value, allowed);
            }
            crate::extension_window::Event::Terminal { action, data } => {
                self.terminal_event(peer, action, data, window, cx)
            }
            crate::extension_window::Event::Diagnostics { uri, items } => {
                self.command_router.diagnostics(peer, uri, items)
            }
            crate::extension_window::Event::Folds {
                uri,
                revision,
                ranges,
            } => self.update_folds(peer, &uri, revision, ranges, cx),
            crate::extension_window::Event::Decorations { key, uri, data } => {
                self.set_extension_decorations(peer, key, uri, data, cx)
            }
            crate::extension_window::Event::Document { id, owner, request } => {
                // Finalizers release peer-scoped leases outside an extension callback.
                if !matches!(request, extension_documents::Request::Release { .. })
                    && !owner
                        .as_deref()
                        .is_some_and(|id| endpoint.owns(id) && self.settings.vscode.enabled(id))
                {
                    return crate::extension_window::Reply { peer, id }
                        .error(tr_static!("extension-document-no-owner"));
                }
                self.extension_document_request(peer, id, request, window, cx)
            }
            crate::extension_window::Event::Catalog { catalog } => {
                if catalog.authorized_by(&endpoint) {
                    self.command_router.publish(peer, catalog)
                }
            }
            crate::extension_window::Event::Route {
                id,
                command,
                args,
                uri,
                path,
            } => self
                .command_router
                .route(peer, id, command, args, uri, path),
            crate::extension_window::Event::Result { id, value, error } => {
                self.command_router.result(&peer, id, value, error)
            }
            crate::extension_window::Event::Output { handle, action } => {
                self.handle_output(peer, handle, action, window, cx)
            }
            crate::extension_window::Event::Status { handle, value } => {
                self.extension_status.status(peer, handle, value)
            }
        }
        cx.notify();
    }

    pub fn hide_output(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, _, editor)) = self.output_view.take()
            && editor
                .read(cx)
                .focus_handle(cx)
                .contains_focused(window, cx)
        {
            self.focus_active_content(window, cx);
        }
        cx.notify();
    }

    pub fn handle_output(
        &mut self,
        peer: crate::extension_window::Peer,
        handle: u64,
        action: crate::extension_window::OutputAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::extension_window::{Channel, OutputAction::*};
        if let Create { name, owner } = action {
            self.output_channels.update(
                peer,
                handle,
                Some(Channel {
                    name,
                    owner,
                    dirty: false,
                    text: String::new(),
                }),
            );
            return;
        }
        let Some(channel) = self.output_channels.get_mut(&peer, handle) else {
            return;
        };
        let visible = self
            .output_view
            .as_ref()
            .filter(|(p, h, _)| p.ptr_eq(&peer) && *h == handle)
            .map(|(_, _, e)| e.clone());

        let replace = matches!(action, Replace { .. });
        match action {
            Show { preserve_focus } => {
                let editor = if let Some(editor) = visible {
                    editor
                } else {
                    let text = channel.text.clone();
                    self.virtual_editor("output.log", text.into(), window, cx)
                };
                if !preserve_focus {
                    editor.update(cx, |e, cx| e.focus(window, cx));
                }
                self.output_view = Some((peer, handle, editor));
            }
            Append { text } | Replace { text } => {
                if replace {
                    channel.text.clear();
                }
                channel.append(&text);
                channel.dirty = true;
            }
            Hide | Dispose => {
                if matches!(action, Dispose) {
                    self.output_channels.update(peer, handle, None);
                }
                if visible.is_some() {
                    self.hide_output(window, cx);
                }
            }
            Create { .. } => unreachable!(),
        }
    }

    pub(super) fn handle_extension_fs(
        &mut self,
        endpoint: Arc<crate::filesystems::extension_fs::Endpoint>,
        message: serde_json::Value,
    ) {
        match self.filesystems.handle_extension_fs(endpoint, message) {
            Ok(Some(scheme)) => self.refresh_directories(
                |location| matches!(location, Location::Provider(p) if p.scheme() == scheme),
            ),
            Ok(None) => {}
            Err(error) => self.report_extension_error(format!("{error:#}")),
        }
    }

    pub(super) fn update_user_configuration(
        &mut self,
        update: crate::project_settings::Update,
        trusted: bool,
        cx: &mut Context<Self>,
    ) -> serde_json::Value {
        let key = update.key;
        if key.is_empty()
            || key.starts_with('[')
            || update
                .language
                .as_ref()
                .is_some_and(|s| s.is_empty() || s.contains(['[', ']']))
        {
            return json!({"error":"Invalid setting key or language"});
        }
        if !trusted
            && self.config_catalog.restricted.iter().any(|id| {
                key == *id
                    || key.starts_with(&format!("{id}."))
                    || id.starts_with(&format!("{key}."))
            })
        {
            return json!({"error":"This setting requires a trusted workspace"});
        }
        let target = crate::configuration::Target {
            key,
            language: update.language,
            workspace: None,
        };
        match self.save_setting(target, (!update.remove).then_some(update.value), cx) {
            Ok(()) => json!({"values":self.settings.vscode.configuration}),
            Err(error) => json!({"error":format!("{error:#}")}),
        }
    }

    pub(super) fn handle_vscode(
        &mut self,
        event: extension_adapter::Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.vscode_host.select_process(event.process) {
            return;
        }
        let reply = match event.reply {
            Ok(reply) => reply,
            Err(error) => {
                let pending = self.vscode_host.disconnect(event.process);
                if let Some(pending) = pending {
                    self.report_vscode_error(&pending.extension, &pending.command, error, cx);
                } else {
                    self.extension_logs
                        .source(
                            "dotdir",
                            tr_static!("extension-host-handle-vscode-vs-code-commands"),
                        )
                        .error(&format!("{error:#}"));
                }
                return;
            }
        };
        match reply {
            extension_adapter::Reply::SaveListeners { active } => {
                self.vscode_host.save_listener(active)
            }
            extension_adapter::Reply::SaveEdits { id, batches } => {
                self.vscode_host.receive_save_edits(id, batches)
            }
            extension_adapter::Reply::UpdateUserConfiguration { id, update } => {
                let result = self.update_user_configuration(update, self.vscode_host.trusted, cx);
                if let Err(error) = self.vscode_host.configuration_result(id, result) {
                    self.report_error(
                        tr_static!("extension-host-handle-vscode-user-settings"),
                        &error,
                        cx,
                    );
                }
            }
            extension_adapter::Reply::UpdateConfiguration {
                id,
                directory,
                update,
            } => {
                if let Err(e) = self.vscode_host.update_configuration(
                    id,
                    &directory,
                    update,
                    &self.settings.vscode,
                ) {
                    self.report_error(
                        tr_static!("extension-host-handle-vscode-workspace-settings"),
                        &e,
                        cx,
                    );
                }
            }
            extension_adapter::Reply::Prompt { request } => {
                if let Some(update) = self.vscode_host.prompt(request) {
                    self.extension_prompt(update, window, cx);
                }
            }
            extension_adapter::Reply::Window { event } => {
                if let Some(peer) = self.vscode_host.window_peer() {
                    self.handle_extension_window(peer, event, window, cx);
                }
            }
            extension_adapter::Reply::Progress { request } => {
                if let Some(task) = self.vscode_host.progress(request) {
                    self.extension_progress
                        .open(task, &self.notifications, window, cx);
                }
            }
            extension_adapter::Reply::ShowMessage { request } => {
                if let Some(toast) = self.vscode_host.notification(request) {
                    toast.present(&self.notifications, window, cx);
                }
            }
            extension_adapter::Reply::Filesystem { message } => {
                if let Some(endpoint) = self.vscode_host.filesystem() {
                    self.handle_extension_fs(endpoint, message);
                }
            }
            extension_adapter::Reply::Context { key, value } => {
                self.vscode_host.set_context(key, value);
            }
            extension_adapter::Reply::ActivationMetric {
                extension,
                reason,
                elapsed,
                failed,
            } => {
                self.vscode_host.activation_metric(
                    event.process,
                    &extension,
                    reason,
                    elapsed,
                    failed,
                );
            }
            extension_adapter::Reply::Log { extension, message } => {
                self.extension_logs
                    .source(
                        &extension,
                        tr_static!("extension-host-handle-vscode-vs-code-commands"),
                    )
                    .append(&message);
            }
            extension_adapter::Reply::Edit {
                id,
                serial,
                version,
                edits,
            } => {
                let updated = self.apply_vscode_edit(id, version, edits, window, cx);
                if updated.is_none() && self.status == vscode_running() {
                    self.status = tr_static!(
                        "extension-host-handle-vscode-vs-code-extension-edit-rejected-because"
                    )
                    .into();
                }
                if let Err(error) = self.vscode_host.acknowledge(id, serial, updated) {
                    self.error(error, cx);
                }
            }
            extension_adapter::Reply::WorkspaceEdit {
                id,
                serial,
                version,
                files,
            } => {
                let result = (|| -> anyhow::Result<_> {
                    let pending = self
                        .vscode_host
                        .pending
                        .as_ref()
                        .filter(|p| p.id == id && p.version == version)
                        .context("The originating command changed")?;
                    let document = pending
                        .document
                        .context("This operation requires an editor")?;
                    let doc = self.documents.get(&document).context("Editor closed")?;
                    anyhow::ensure!(
                        !doc.readonly
                            && !doc.saving()
                            && doc.input.read(cx).text() == &pending.text,
                        "The source document changed"
                    );
                    Ok(document)
                })();
                let document = match result {
                    Ok(id) => id,
                    Err(e) => {
                        self.report_error(
                            tr_static!("extension-host-handle-vscode-workspace-edit"),
                            &e,
                            cx,
                        );
                        if let Err(error) =
                            self.vscode_host.acknowledge_workspace(id, serial, Err(e))
                        {
                            self.error(error, cx)
                        }
                        return;
                    }
                };
                self.review_workspace(files, false, window, cx, move |view, applied, cx| {
                    let result = (|| -> anyhow::Result<_> {
                        applied?;
                        let doc = view.documents.get(&document).context("Editor closed")?;
                        let editor = doc.input.read(cx);
                        let pending = view
                            .vscode_host
                            .pending
                            .as_mut()
                            .filter(|p| p.id == id && p.version == version)
                            .context("Command changed")?;
                        if editor.text() != &pending.text {
                            pending.version += 1;
                            pending.text = editor.text().clone();
                        }
                        Ok(extension_adapter::editor_snapshot(
                            doc.path.local().context("Expected local file")?,
                            pending.version,
                            editor.text(),
                            editor.selected_range(),
                            editor.is_selection_reversed(),
                        ))
                    })();
                    if let Err(error) = &result {
                        view.status = crate::tr!(
                            "extension-host-handle-vscode-workspace-edit-rejected",
                            error = format!("{error:#}")
                        );
                        view.extension_logs
                            .source(
                                "dotdir",
                                tr_static!("extension-host-handle-vscode-vs-code-commands"),
                            )
                            .error(&view.status);
                    }
                    if view
                        .vscode_host
                        .pending
                        .as_ref()
                        .is_some_and(|p| p.id == id)
                        && let Err(e) = view.vscode_host.acknowledge_workspace(id, serial, result)
                    {
                        view.error(e, cx);
                    }
                });
            }
            extension_adapter::Reply::Done { id, error } => {
                if let Some(pending) = self.vscode_host.pending.take_if(|pending| pending.id == id)
                {
                    self.vscode_host.finished_command(&pending, error.is_some());
                    if let Some(error) = error {
                        self.report_vscode_error(
                            &pending.extension,
                            &pending.command,
                            error.into(),
                            cx,
                        );
                    } else if self.status == vscode_running() {
                        self.status.clear();
                    }
                }
            }
        }
    }
}

fn confirm_ssh_marketplace(
    requirement: &crate::native_package::SshRequirement,
    window: &mut Window,
    cx: &mut App,
) -> impl std::future::Future<Output = bool> + use<> {
    let answer = window.prompt(
        PromptLevel::Info,
        tr_static!("ssh-connect"),
        Some(&requirement.message()),
        &[
            PromptButton::cancel(tr_static!("dialogs-render-modal-cancel")),
            PromptButton::new(tr_static!("ssh-manage-remote")),
        ],
        cx,
    );

    async move { matches!(answer.await, Ok(1)) }
}

#[cfg(test)]
mod ssh_tests {
    #[gpui_kit::test]
    fn ssh_update_requires_explicit_marketplace_choice(cx: &mut gpui_kit::TestAppContext) {
        let reason =
            crate::native_package::SshRequirement::Update(node_semver::Version::new(1, 2, 0));
        for (button, expected) in [
            (crate::tr!("dialogs-render-modal-cancel"), false),
            (crate::tr!("ssh-manage-remote"), true),
        ] {
            let pending = cx
                .add_empty_window()
                .update(|w, cx| super::confirm_ssh_marketplace(&reason, w, cx));
            let (_, message) = cx.pending_prompt().expect("SSH upgrade prompt");
            assert!(message.contains("1.2.0") && message.contains("1.2.1"));
            cx.simulate_prompt_answer(&button);
            assert_eq!(futures_lite::future::block_on(pending), expected);
        }
    }
}
