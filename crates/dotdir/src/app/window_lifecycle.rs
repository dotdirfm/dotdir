use super::*;

impl DotDir {
    pub fn request_close_tab(
        &mut self,
        pane: usize,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(self.panes[pane].tabs.as_slice(), [tab] if matches!(tab.content,TabContent::Welcome{..}))
        {
            return;
        }
        if let Some(TabContent::Custom(v)) = self.panes[pane]
            .tabs
            .iter()
            .find(|t| t.id() == id)
            .map(|t| &t.content)
        {
            v.send("close");
            return;
        }
        let document = self.panes[pane]
            .tabs
            .iter()
            .find(|tab| tab.id() == id)
            .and_then(|tab| {
                if let TabContent::Hex { view, .. } = &tab.content {
                    let view = view.read(cx);
                    if view.readonly || self.has_other_hex_editor(id, &view.buffer, cx) {
                        return None;
                    }
                }
                self.file_changes(&tab.content, cx)
            });
        if let Some((path, saving, dirty)) = document {
            if saving {
                self.error(
                    tr_static!("window-lifecycle-request-close-tab-wait-for-the-save-to-finish"),
                    cx,
                );
                return;
            }
            if dirty {
                self.prompt(
                    PromptKind::CloseTab { pane, id },
                    tr_static!("window-lifecycle-request-close-tab-unsaved-changes"),
                    crate::tr!(
                        "window-lifecycle-request-close-tab-discard-changes-to",
                        name = path.display().to_string()
                    ),
                    String::new(),
                    window,
                    cx,
                );
                return;
            }
        }
        self.close_tab(pane, id, window, cx);
    }
    pub(crate) fn request_close_other_tabs(
        &mut self,
        pane: usize,
        keep: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let panel = &self.panes[pane];
        if !panel.tabs.iter().any(|tab| tab.id() == keep) {
            return;
        }
        let others: Vec<_> = panel.tabs.iter().filter(|tab| tab.id() != keep).collect();
        let ids = others.iter().map(|tab| tab.id()).collect::<Vec<_>>();
        let closed = |id| ids.contains(&id);
        let survives = |content: &TabContent| {
            self.panes
                .iter()
                .flat_map(|pane| &pane.tabs)
                .filter(|tab| !closed(tab.id()))
                .any(|tab| match (content, &tab.content) {
                    (TabContent::Document(document), TabContent::Document(other)) => {
                        document == other
                    }
                    (TabContent::Hex { view, .. }, TabContent::Hex { view: other, .. }) => {
                        !other.read(cx).readonly && view.read(cx).buffer == other.read(cx).buffer
                    }
                    _ => false,
                })
        };
        let mut dirty = false;
        for tab in others {
            if let Some((_, saving, modified)) = self.file_changes(&tab.content, cx) {
                if saving && !survives(&tab.content) {
                    self.error(tr_static!("window-lifecycle-request-close-other-tabs-wait-for-pending-saves-before-closing"), cx);
                    return;
                }
                dirty |= modified && !survives(&tab.content);
            }
        }
        if dirty {
            self.prompt(
                PromptKind::CloseOtherTabs { pane, keep, ids },
                tr_static!("window-lifecycle-request-close-other-tabs-unsaved-changes"),
                tr_static!(
                    "window-lifecycle-request-close-other-tabs-discard-unsaved-changes-in-the-other"
                )
                .into(),
                String::new(),
                window,
                cx,
            );
        } else if !ids.is_empty() {
            self.close_tabs(pane, &ids, Some(keep), window, cx);
        }
    }

    pub fn close_tab(&mut self, pane: usize, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tabs(pane, &[id], None, window, cx);
    }

    pub(super) fn close_tabs(
        &mut self,
        pane: usize,
        ids: &[u64],
        keep: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.panes[pane].begin_open();
        if keep.is_none() && self.close_editor_results(pane, ids, window, cx) {
            return;
        }
        let fallback = self.pane_location(pane);
        let origin = self.panes[pane].close_origin(ids, keep);
        for &id in ids {
            let panel = &mut self.panes[pane];
            let Some(index) = panel.tabs.iter().position(|tab| tab.id() == id) else {
                continue;
            };
            if let TabContent::Directory(browser) = &panel.tabs[index].content {
                if let Some(watcher) = &self.watcher {
                    for directory in &browser.columns {
                        watcher.remove(&directory.id.to_string());
                    }
                }
                self.panel_scrolls.remove(&browser.id);
            }
            let closed = panel.remove_tab(index);
            if matches!(closed.content, TabContent::Marketplace(_)) {
                self.close_market_media(cx);
            }
            if let TabContent::Hex { view, .. } = closed.content {
                let view = view.read(cx);
                if !view.readonly
                    && view.buffer.read(cx).dirty()
                    && !self.has_other_hex_editor(id, &view.buffer, cx)
                {
                    let buffer = view.buffer.clone();
                    buffer.update(cx, |buffer, cx| buffer.discard(cx));
                }
            }
            if let Some(watcher) = &self.watcher {
                watcher.remove(&id.to_string());
            }
        }
        self.release_unused_documents(cx);
        self.ensure_welcome_tab(pane, fallback);
        if let Some(index) =
            keep.and_then(|id| self.panes[pane].tabs.iter().position(|tab| tab.id() == id))
        {
            self.panes[pane].active = index;
        }
        if let Some((source, index)) = origin.and_then(|id| self.tab_position(id)) {
            self.set_tab(source, index, window, cx);
        } else {
            self.focus_pane(pane, window, cx);
            self.persist(cx);
        }
    }
    pub(super) fn ensure_welcome_tab(&mut self, pane: usize, fallback: Location) {
        if self.panes[pane].tabs.is_empty() {
            let id = self.id();
            self.panes[pane].tabs.push(Tab::new(TabContent::Welcome {
                id,
                folder: fallback,
            }));
        }
    }
    pub fn request_close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.error_messages.is_empty() {
            return;
        }
        #[cfg(windows)]
        if matches!(self.modal, Some(Modal::DeleteLocked { .. })) {
            self.error(
                tr_static!(
                    "window-lifecycle-request-close-window-respond-to-or-cancel-the-pending"
                ),
                cx,
            );
            return;
        }
        if matches!(
            self.modal,
            Some(
                Modal::Conflict { .. }
                    | Modal::SshPrompt { .. }
                    | Modal::ArchivePassword { .. }
                    | Modal::RemoteConnections { busy: true, .. }
            )
        ) {
            self.error(
                tr_static!(
                    "window-lifecycle-request-close-window-respond-to-or-cancel-the-pending"
                ),
                cx,
            );
            return;
        }
        if self.market.operations.busy() {
            self.error(
                tr_static!(
                    "window-lifecycle-request-close-window-wait-for-the-extension-installation-to"
                ),
                cx,
            );
            return;
        }
        let mut documents = self
            .panes
            .iter()
            .flat_map(|pane| &pane.tabs)
            .filter_map(|tab| self.file_changes(&tab.content, cx));
        if documents.any(|(_, saving, _)| saving) {
            self.error(
                tr_static!(
                    "window-lifecycle-request-close-window-wait-for-pending-saves-before-closing"
                ),
                cx,
            );
            return;
        }
        let keep = self.keep_on_window_close();
        let dirty = self.has_unprotected_changes(keep, cx) || self.operation.active().is_some();
        let running = self.busy_shell_count();
        if dirty || running > 0 {
            let mut message = String::new();
            if dirty {
                message.push_str(if keep {
                    tr_static!("window-lifecycle-request-close-window-local-text-drafts-will-be-restored")
                } else {
                    tr_static!("window-lifecycle-request-close-window-discard-unsaved-buffers-and-cancel-any")
                });
            }
            append_terminal_warning(&mut message, running);
            self.prompt(
                PromptKind::Quit,
                tr_static!("window-lifecycle-request-close-window-close-window"),
                message,
                String::new(),
                window,
                cx,
            );
        } else {
            self.finish_close_window(window, cx);
        }
    }

    pub(super) fn finish_close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(error) = self.persist_exit(cx).and_then(|_| {
            self.workspace
                .close_window(self.window_id, self.keep_on_window_close())
        }) {
            self.report_error(
                tr_static!(
                    "window-lifecycle-finish-close-window-could-not-preserve-window-session"
                ),
                &error,
                cx,
            );
            return;
        }
        self.shutting_down = true;
        window.remove_window();
    }

    pub(super) fn busy_shell_count(&self) -> usize {
        if self.terminals.is_empty() {
            return 0;
        }
        let parents = crate::process_client::process_parents();
        self.terminals
            .iter()
            .filter(|t| t.pending_on_exit() || t.pid().is_some_and(|pid| parents.contains(&pid)))
            .count()
    }
    pub(super) fn persist_exit(&self, cx: &App) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.workspace.resources().cancel_edit(self.window_id),
            "Workspace edit still finishing. Try closing again when it completes."
        );
        anyhow::ensure!(
            self.project_writes.is_empty(),
            "Workspace settings are still being saved."
        );
        self.checkpoint(cx, Some(&self.shell_snapshot(cx)))
    }

    pub(super) fn request_quit_application(
        &mut self,
        confirmed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.exit_application(confirmed, ExitAction::Quit, window, cx)
    }
    pub(super) fn exit_application(
        &mut self,
        confirmed: bool,
        action: ExitAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let windows = self.workspace.other_windows(self.window_id);
        let mut busy = false;
        let mut dirty = false;
        let mut running = 0;
        let mut check = |this: &Self, cx: &App| {
            running += this.busy_shell_count();
            busy |= this.operation.active().is_some()
                || this.saving_file.is_some()
                || this.market.operations.busy()
                || matches!(
                    this.modal,
                    Some(
                        Modal::RemoteConnections { busy: true, .. }
                            | Modal::SshPrompt { .. }
                            | Modal::ArchivePassword { .. }
                    )
                );
            dirty |= this.has_unprotected_changes(this.hot_exit() != "off", cx);
        };
        check(self, cx);
        for window in &windows {
            if let Some(entity) = window.upgrade() {
                check(entity.read(cx), cx);
            }
        }
        if busy {
            self.error(
                tr_static!(
                    "window-lifecycle-exit-application-finish-or-cancel-pending-operations-before"
                ),
                cx,
            );
        } else if dirty && action == ExitAction::Restart {
            self.error(crate::tr!("language-restart-unsaved"), cx);
        } else if dirty && action == ExitAction::InstallUpdate {
            self.error(
                tr_static!("window-lifecycle-exit-application-save-or-close-changes-that-cannot"),
                cx,
            );
        } else if (dirty || running > 0) && !confirmed {
            let mut message = if dirty {
                tr_static!(
                    "window-lifecycle-exit-application-discard-unsaved-changes-that-cannot-be"
                )
                .to_owned()
            } else {
                String::new()
            };
            append_terminal_warning(&mut message, running);
            self.prompt(
                PromptKind::QuitApplication { action },
                &match action {
                    ExitAction::Restart => crate::tr!("language-restart-title"),
                    ExitAction::InstallUpdate => {
                        tr_static!("window-lifecycle-exit-application-restart-to-update").to_owned()
                    }
                    ExitAction::Quit => {
                        tr_static!("window-lifecycle-exit-application-quit-dotdir").to_owned()
                    }
                },
                message,
                String::new(),
                window,
                cx,
            );
        } else {
            let result = (|| -> anyhow::Result<()> {
                self.persist_exit(cx)?;
                for window in windows {
                    if let Some(entity) = window.upgrade() {
                        entity.read(cx).persist_exit(cx)?;
                    }
                }
                Ok(())
            })();
            if let Err(e) = result {
                self.report_error(
                    tr_static!(
                        "window-lifecycle-exit-application-could-not-preserve-window-sessions"
                    ),
                    &e,
                    cx,
                );
                return;
            }
            if action == ExitAction::InstallUpdate
                && let Err(e) = desktop_update_ui::install()
            {
                self.report_error(
                    tr_static!("window-lifecycle-exit-application-could-not-install-dotdir-update"),
                    &e,
                    cx,
                );
                return;
            }
            self.shutting_down = true;
            if action == ExitAction::Restart {
                cx.restart();
            } else {
                cx.quit();
            }
        }
    }

    pub(super) fn saved_tab(&self, tab: &Tab, cx: &App) -> Option<SavedTab> {
        if let TabContent::Listing { snapshot, .. } = &tab.content
            && let Some(owner) = &snapshot.native_owner
        {
            return Some(SavedTab::VirtualPanel {
                owner: owner.clone(),
                title: snapshot.title.clone(),
            });
        }
        if let TabContent::Listing { snapshot, .. } = &tab.content
            && snapshot.accepts_references()
        {
            return Some(snapshot.saved_collection());
        }
        if let TabContent::Webview(view) = &tab.content {
            return view.panel.saved((&view.location).into());
        }
        let path = SavedLocation::from(tab.content.location(&self.documents)?);
        let (readonly, byte_mode) = match &tab.content {
            TabContent::Directory(browser) => {
                return Some(SavedTab::from_browser(
                    browser,
                    self.panel_scrolls
                        .get(&browser.id)
                        .map_or(browser.restored_scroll, ColumnScroll::saved_offset),
                ));
            }

            TabContent::Document(id) => {
                let doc = self.documents.get(id)?;
                if doc.untitled.is_some() {
                    return None;
                }
                (doc.readonly, None)
            }
            TabContent::Hex { view, .. } => {
                let view = view.read(cx);
                (view.readonly, Some(view.mode()))
            }
            TabContent::Pending { .. } => tab.pending_view.unwrap_or((true, None)),
            _ => (true, None),
        };
        Some(SavedTab::File {
            path,
            readonly,
            byte_mode,
        })
    }

    pub(super) fn remember_placement(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.placement = WindowPlacement::capture(window, cx);
        self.checkpoints.placement_changed(Instant::now());
    }

    pub(super) fn window_session(&self, cx: &App) -> WindowSession {
        let panes = std::array::from_fn(|index| {
            let pane = &self.panes[index];
            let mut active = 0;
            let mut tabs = Vec::new();
            for (index, tab) in pane.tabs.iter().enumerate() {
                if let Some(saved) = self
                    .draft_tab(tab, cx)
                    .or_else(|| (!tab.preview).then(|| self.saved_tab(tab, cx)).flatten())
                {
                    if index <= pane.active {
                        active = tabs.len();
                    }
                    tabs.push(saved);
                }
            }
            if tabs.is_empty() {
                tabs.push(SavedTab::directory(SavedLocation::from(
                    &self.pane_location(index),
                )));
            }
            SavedPane { tabs, active }
        });
        WindowSession {
            id: self.window_id,
            panes,
            active: self.active,
            presentations: [self.settings.presentation(0), self.settings.presentation(1)],
            split: self.settings.panel_split,
            show_hidden: self.settings.show_hidden,
            font_size: self.settings.font_size,
            terminal_height: self.settings.terminal_height,
            terminal_visible: self.terminal_visible,
            panels_visible: self.panels_visible,
            placement: Some(self.placement),
        }
    }

    pub(crate) fn open_new_window(
        &mut self,
        tab: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut session = self.window_session(cx);
        session.id = self.workspace.new_id();
        session.placement = Some(WindowPlacement::capture(window, cx).cascaded());
        session.panels_visible = true;
        session.terminal_visible = false;
        session.panes = std::array::from_fn(|pane| SavedPane {
            tabs: vec![SavedTab::directory(SavedLocation::from(
                &self.pane_location(pane),
            ))],
            active: 0,
        });
        let mut extra = None;
        if let Some(id) = tab {
            let Some((pane, index)) = self.tab_position(id) else {
                return;
            };
            let selected = &self.panes[pane].tabs[index];
            session.active = pane;
            if let Some(tab) = self.saved_tab(selected, cx) {
                session.panes[pane].tabs = vec![tab];
            } else {
                extra = match &selected.content {
                    TabContent::Panel {
                        title,
                        extension,
                        command,
                        node,
                        ..
                    } => Some(TabContent::Panel {
                        id: 0,
                        title: title.clone(),
                        extension: extension.clone(),
                        command: command.clone(),
                        node: node.clone(),
                    }),
                    TabContent::Listing { snapshot, .. } => Some(TabContent::Listing {
                        id: 0,
                        snapshot: snapshot.duplicate(),
                    }),
                    _ => None,
                };
            }
        }
        let workspace = self.workspace.clone();
        let view = cx.weak_entity();
        window.defer(cx, move |_, cx| {
            match workspace::open_window(workspace, session, extra, cx) {
                Ok(handle) => {
                    let _ = handle.update(cx, |_, window, _| window.activate_window());
                }
                Err(error) => {
                    let _ = view.update(cx, |this, cx| {
                        this.error(
                            crate::tr!(
                                "window-lifecycle-open-new-window-could-not-open-a-window",
                                error = error.to_string()
                            ),
                            cx,
                        )
                    });
                }
            }
        });
    }

    pub fn persist(&self, cx: &App) {
        if let Err(error) = self.persist_checked(cx) {
            eprintln!("Cannot save window session: {error:#}");
        }
    }
    pub(super) fn persist_checked(&self, cx: &App) -> anyhow::Result<()> {
        self.checkpoint(cx, None)
    }
    fn checkpoint(
        &self,
        cx: &App,
        terminals: Option<&crate::terminal::session::Sessions>,
    ) -> anyhow::Result<()> {
        let active = self.active_document();
        let cursors = self
            .documents
            .values()
            .filter(|doc| Some(doc.id) != active)
            .chain(active.and_then(|id| self.documents.get(&id)))
            .map(|doc| {
                (
                    SavedLocation::from(&doc.path),
                    CursorPosition::capture(doc.input.read(cx)),
                )
            });
        let session = self.window_session(cx);
        anyhow::ensure!(
            !session.has_drafts() || self.workspace.durable(),
            "The profile database is unavailable. Save your changes before closing."
        );
        self.workspace.save_window(session, cursors, terminals)
    }
}
