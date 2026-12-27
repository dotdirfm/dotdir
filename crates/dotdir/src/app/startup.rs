use super::*;

impl DotDir {
    pub fn new(
        workspace: Workspace,
        session: WindowSession,
        extra: Option<TabContent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        crate::filesystems::extension_fs::install_git_handler(Arc::new(
            |folder, trusted, params| {
                crate::extension_adapter::adapter::git_request(folder, trusted, params)
            },
        ));
        let shared = workspace.snapshot();
        let mut settings = shared.settings;
        session.apply_layout(&mut settings);
        let placement = WindowPlacement::capture(window, cx);
        let (tx, rx) = inbox::channel();
        let password_tx = tx.clone();
        let passwords =
            ArchivePasswords::new(settings.archive_password_cache_minutes, move |request| {
                let _ = password_tx.send(Message::ArchivePassword(request));
            });
        let lsp_tx = tx.clone();
        let settings_path = workspace.settings_path();
        let extension_logs = workspace.logs();
        let mut language_servers = LanguageServers::new(
            settings_path
                .parent()
                .unwrap_or(Path::new("."))
                .to_path_buf(),
            extension_logs.clone(),
            move |notice| {
                let _ = lsp_tx.send(Message::Lsp(notice));
            },
        );
        language_servers.native_pool = Some((
            workspace.resources().native_pool(),
            shared.extensions_revision,
        ));
        let watch_tx = tx.clone();
        let watcher = workspace.resources().watch_window(
            session.id,
            Arc::new(move |id, _, _| {
                if let Ok(id) = id.parse() {
                    let _ = watch_tx.send(Message::Watch(id));
                }
            }),
        );
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let command_line = cx.new(|cx| {
            TextareaState::new(window, cx)
                .soft_wrap(false)
                .submit_on_enter(true)
        });
        let market_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr_static!("startup-new-search-extensions"))
        });
        let dialog_input = cx.new(|cx| InputState::new(window, cx));
        let copy_filter = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr_static!("startup-new-e-g-rs-or-src-rs"))
        });
        let jump_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr_static!("startup-new-type-filename"))
        });
        let search_content = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr_static!("startup-new-search-text"))
        });
        let subscriptions = vec![
            Self::observe_presentation_keystrokes(window, cx),
            cx.subscribe_in(&market_input, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Change) && this.market_open() {
                    this.schedule_market_search(cx);
                    cx.notify();
                }
            }),
            Self::observe_prompt_keys(window,cx),
            Self::observe_vim_keys(window, cx),
            cx.subscribe_in(&command_line, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::Change | InputEvent::Blur) {
                    if let Some(t) = this.terminals.active_mut() {
                        t.prompt.edited();
                    }
                    cx.notify();
                }
                if matches!(event, InputEvent::PressEnter { shift: false, .. }) {
                    this.execute_shell(window, cx);
                }
            }),
            cx.subscribe_in(
                &dialog_input,
                window,
                |this, _, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => {}
                    InputEvent::Blur => {
                        if let Some(input) = &mut this.path_input { input.close(); cx.notify(); }
                    }
                    InputEvent::Change => {
                        let suggest = match &this.modal {
                            Some(Modal::Search) => this.dialog_input.read(cx).focus_handle(cx).is_focused(window),
                            Some(Modal::Prompt { kind: PromptKind::Transfer { .. } | PromptKind::Location
                                | PromptKind::Mkdir(_) | PromptKind::NewFile(_), .. }) => true,
                            _ => false,
                        };
                        if suggest && this.path_input.is_some() {
                            this.refresh_path_suggestions(false, false, window, cx);
                        }
                        this.palette_cursor = 0;
                        if matches!(this.modal, Some(Modal::Palette)) {
                            this.command_scroll = UniformListScrollHandle::new();
                        }
                        this.preview_highlighted_theme(cx);
                        this.update_symbol_search(window, cx);
                        this.update_arguments(false,window,cx);
                        cx.notify();
                        window.refresh();
                    }
                    _ => {}
                },
            ),
            cx.subscribe_in(&jump_input, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.select_jump_match(JumpStep::First, window, cx);
                }
            }),
            cx.subscribe_in(
                &search_content,
                window,
                |_, _, _: &InputEvent, window, cx| {
                    cx.notify();
                    window.refresh();
                },
            ),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    if matches!(&this.modal,Some(Modal::ExtensionPrompt(form)) if !form.state.ignore_focus_out) {this.close_modal(window,cx);}
                    this.end_shift_selection();
                    this.keystrokes.clear();
                }
                cx.notify();
            }),
            cx.observe_window_bounds(window, Self::remember_placement),
            cx.observe_window_display(window, Self::remember_placement),
            cx.on_release(|this, cx| {
                #[cfg(target_os = "macos")]
                crate::taskbar::dock::update(this.window_id, None);
                this.workspace.end_theme_preview(this.window_id, cx);
            }),
        ];
        let mut next_id = 1;
        let panes = session
            .panes
            .map(|pane| Pane::restore_tabs(pane, &mut next_id, Some(&workspace)));
        let cache = crate::profile::cache();
        let vscode_tx = tx.clone();
        let vscode_host = extension_adapter::Host::new(
            cache.join("node"),
            settings_path.with_file_name(crate::state_db::FILENAME),
            extension_logs.clone(),
            move |event| {
                let _ = vscode_tx.send(Message::VsCode(event));
            },
        );
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |this, cx| {
                if this.shutting_down {
                    return true;
                }
                this.request_close_window(window, cx);
                false
            })
            .unwrap_or(true)
        });
        inbox::start(
            #[cfg(debug_assertions)]
            &tx,
            rx,
            window,
            cx,
        );
        Self::monitor_text_files(window, cx);
        let mut this = Self {
            mnemonics: Default::default(),
            focus,
            terminal_focus: cx.focus_handle(),
            modal_focus: cx.focus_handle(),
            overlay_focus: cx.focus_handle(),
            panes,
            tab_strip_scrolls: Default::default(),
            breadcrumb_scrolls: Default::default(),
            file_press: None,
            file_tab_hover: None,
            panel_scrolls: HashMap::new(),
            redraw_deadline: None,
            checkpoints: Default::default(),
            window_id: session.id,
            window_handle: window.window_handle(),
            find: references::text_search::Form::new(&workspace, settings.show_hidden, window, cx),
            workspace,
            placement,
            shared_revision: shared.revision,
            appearance_revision: shared.appearance_revision,
            extension_policy: crate::policy::current(),
            extensions_revision: shared.extensions_revision,
            active: settings.active_pane,
            documents: Default::default(),
            palette: shared.palette,
            last_window_activity: std::rc::Rc::new(std::cell::Cell::new(Instant::now())),
            color_theme_name: shared.color_theme_name,
            icon_theme: shared.icon_theme,
            icon_styles: Default::default(),
            command_owner: None,
            command_line,
            dialog_input,
            jump_input,
            search_content,
            modal: None,
            floating: Default::default(),
            market_input,
            error_messages: VecDeque::new(),
            output_channels: Default::default(),
            output_view: None,
            transfers: Default::default(),
            reviews: vec![],
            extension_documents: Default::default(),
            command_router: Default::default(),
            interactions: Default::default(),
            decorations: vec![],
            native_git: Default::default(),
            file_decorations: Default::default(),
            extension_status: Default::default(),
            extension_progress: Default::default(),
            notifications: cx
                .new(|cx| gpui_kit::component::notification::NotificationList::new(window, cx)),
            palette_cursor: 0,
            command_scroll: UniformListScrollHandle::new(),
            theme_preview_task: None,
            mounted_roots: vec![],
            panel_menu_scroll: ScrollHandle::new(),
            operation: Default::default(),
            saving_file: None,
            copy_options: CopyOptions::default(),
            update_imports: true,
            move_options: CopyOptions {
                copy_xattrs: true,
                ..Default::default()
            },
            copy_multiple: false,
            mkdir_multiple: false,
            skip_run_confirmation: false,
            trust_schedule: Default::default(),
            copy_use_filter: false,
            copy_filter,
            modal_dropdown_open: None,
            path_input: None,
            terminals: Default::default(),
            terminal_bridge: Default::default(),
            #[cfg(any(windows, target_os = "macos"))]
            taskbar: Default::default(),
            terminal_scroll: Default::default(),
            terminal_visible: session.terminal_visible,
            panels_visible: session.panels_visible,
            edit_layout: None,
            extensions: vec![],
            declared_aliases: Default::default(),
            terminal_cursor_hidden: false,
            terminal_cursor_since: Instant::now(),
            line_state: Default::default(),
            bisect: None,
            extension_generation: 0,
            notebooks: Default::default(),
            debug_sessions: Default::default(),
            test_explorer: Default::default(),
            guest_progress: Default::default(),
            native_commands: Default::default(),
            guest_lifetime: Default::default(),
            extension_host: None,
            guest_endpoints: HashMap::new(),
            grammars: Default::default(),
            viewer_hints: Default::default(),
            config_catalog: Default::default(),
            native_services: Default::default(),
            remote_protocols: Default::default(),
            node_ui: Default::default(),
            vscode_extensions: Default::default(),
            keymaps: Default::default(),
            palette_editor_focus: false,
            palette_bindings: HashMap::new(),
            shortcut_editor_state: (false, false),
            activation_scan: None,
            vscode_host,
            vscode_language_command: None,
            language_servers,
            hover: HoverHints::default(),
            keystrokes: PresentationKeystrokes::default(),
            signature: Default::default(),
            semantic_views: HashMap::new(),
            lens_views: HashMap::new(),
            inlay_views: HashMap::new(),
            quick_actions: QuickActions::default(),
            project_revisions: HashMap::new(),
            project_writes: HashMap::new(),
            next_project_poll: Some(Instant::now()),
            extension_errors: vec![],
            filesystems: {
                let mut filesystems = Filesystems::new(extension_logs.clone());
                let ssh_tx = tx.clone();
                filesystems.ssh_prompt = Some(Arc::new(move |prompt| {
                    let _ = ssh_tx.send(Message::SshPrompt(prompt));
                }));
                filesystems.archive_passwords = Arc::new(passwords);
                filesystems.configure_remote_archive_cache(settings.remote_archive_cache_mb);
                filesystems.configure_remote_archive_cache_dir(
                    crate::profile::cache().join("remote-archives"),
                );
                filesystems.configure_node(
                    Arc::new(|configured| crate::node_runtime::resolve(configured, &[]).ok()),
                    crate::profile::cache().join("node"),
                );
                filesystems
                    .configure_archive_generation(Arc::new(crate::archive_registry::generation));
                filesystems
            },
            ssh_forward: None,
            ssh_requests: VecDeque::new(),
            password_requests: VecDeque::new(),
            folder_sizes: FolderSizes::default(),
            extension_logs,
            extension_log_scroll: ScrollHandle::new(),
            extension_log_revision: 0,
            market: open_vsx::Market::default(),
            editor_snippets: Default::default(),
            market_search_task: None,

            status: String::new(),
            tx,
            watcher,
            pending_watch: HashMap::new(),
            next_id,
            pending_extensions: Default::default(),
            native_panels: Default::default(),
            last_typeahead: Instant::now(),
            typeahead: String::new(),
            shift_selection: None,
            settings_path,
            settings,
            _subscriptions: subscriptions,
            shutting_down: false,
            quit_pending: false,
            exit_focus: None,
        };
        this.restore_drafts(window, cx);
        this.load_extensions(cx);
        for id in this.documents.keys().copied().collect::<Vec<_>>() {
            this.join_text(id, window, cx);
            this.enable_language_server(id, cx);
        }
        let ids = this
            .panes
            .iter()
            .flat_map(|p| &p.tabs)
            .filter_map(|tab| match &tab.content {
                TabContent::Directory(b) => Some(&b.columns),
                _ => None,
            })
            .flatten()
            .map(|d| d.id)
            .collect::<Vec<_>>();
        let active_directory = this.directory(this.active).map(|dir| dir.id);
        for id in ids {
            this.reload_directory(id, Some(id) == active_directory);
        }
        let files: Vec<_> = this
            .panes
            .iter()
            .enumerate()
            .flat_map(|(pane, panel)| {
                panel.tabs.iter().filter_map(move |tab| {
                    let TabContent::Pending {
                        path: Some(path), ..
                    } = &tab.content
                    else {
                        return None;
                    };
                    let (readonly, byte_mode) = tab.pending_view?;
                    Some((pane, tab.id(), path.clone(), readonly, byte_mode))
                })
            })
            .collect();
        for (pane, id, path, readonly, byte_mode) in files {
            this.open_file_into(
                pane,
                path,
                readonly,
                FileTab::Existing(id),
                byte_mode,
                window,
                cx,
            );
        }
        if let Some(content) = extra {
            let id = this.id();
            this.panes[this.active].insert_after_active(Tab::with_id(id, content));
        }
        this.restore_shells(window, cx);
        if this.terminal_visible && !this.ensure_terminal(cx) {
            this.terminal_visible = false;
            this.panels_visible = true;
        }
        this.focus_pane(this.active, window, cx);
        #[cfg(feature = "workflow-bench")]
        if crate::workflow_bench() {
            Probe::Listing.schedule(window, cx);
        }
        this
    }
}

// Included only in dedicated workflow benchmark builds. Success markers are
// emitted on the frame after the expected state becomes visible to render.
#[cfg(feature = "workflow-bench")]
enum Probe {
    Listing,
    Key(Instant),
    Editor(Instant),
    Switch(Instant),
}

#[cfg(feature = "workflow-bench")]
impl Probe {
    fn schedule(self, w: &mut Window, cx: &mut Context<DotDir>) {
        let view = cx.weak_entity();
        w.on_next_frame(move |w, cx| {
            let _ = view.update(cx, |app, cx| {
                let next = match self {
                    Self::Listing
                        if (0..2).all(|p| {
                            app.directory(p)
                                .is_some_and(|d| !d.loading && d.error.is_none())
                        }) =>
                    {
                        eprintln!("workflow listed");
                        // Dispatch outside the entity update to allow key handlers to borrow it.
                        w.defer(cx, |w, cx| {
                            w.dispatch_keystroke(Keystroke::parse("end").unwrap(), cx);
                        });
                        Self::Key(Instant::now())
                    }
                    Self::Key(t)
                        if app
                            .directory(0)
                            .is_some_and(|d| d.cursor > 0 && d.cursor + 1 == d.entries.len()) =>
                    {
                        eprintln!("workflow key {}", t.elapsed().as_micros());
                        let started = Instant::now();
                        app.open_document(
                            0,
                            crate::profile::config().join("probe.txt"),
                            false,
                            w,
                            cx,
                        );
                        Self::Editor(started)
                    }
                    Self::Editor(t) if app.active_document().is_some() => {
                        eprintln!("workflow editor {}", t.elapsed().as_micros());
                        let started = Instant::now();
                        app.set_tab(0, 0, w, cx);
                        Self::Switch(started)
                    }
                    Self::Switch(t) if app.directory(0).is_some() => {
                        eprintln!("workflow switch {}", t.elapsed().as_micros());
                        return;
                    }
                    state => state,
                };
                next.schedule(w, cx);
            });
        });
        w.refresh();
    }
}
