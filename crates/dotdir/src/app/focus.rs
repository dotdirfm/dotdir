use super::*;

impl DotDir {
    pub fn focus_pane(&mut self, pane: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.end_shift_selection();
        self.active = pane;
        self.reconcile_editor_layout();
        let panel = &mut self.panes[pane];
        if self.edit_layout.is_none()
            && panel.tabs.len() > 1
            && !matches!(panel.tabs[panel.active].content, TabContent::Welcome { .. })
            && let Some(i) = panel
                .tabs
                .iter()
                .position(|tab| matches!(tab.content, TabContent::Welcome { .. }))
        {
            panel.remove_tab(i);
        }
        if self.has_dialog() {
            self.focus_modal(window, cx);
            cx.notify();
            return;
        }
        self.focus_active_content(window, cx);
        // A newly mounted pane/editor is not in the dispatch tree until the
        // next frame. Restore focus after that tree replaces a closed dialog.
        let view = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = view.update(cx, |this, cx| {
                if this.active != pane
                    || this.has_dialog()
                    || this.reviews.iter().any(|r| r.focused(window, cx))
                {
                    return;
                }
                this.focus_active_content(window, cx);
            });
        });
        cx.notify();
    }

    pub(super) fn focus_active_content(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.floating.page.is_some() {
            self.focus_floating(window, cx);
            return;
        }
        let pane = &mut self.panes[self.active];
        let Some(tab) = pane.tabs.get_mut(pane.active) else {
            self.focus.focus(window, cx);
            return;
        };
        if tab.previous_preview.is_some() {
            self.focus.focus(window, cx);
            return;
        }
        match tab.content {
            TabContent::Terminal { ref focus, .. } => focus.focus(window, cx),
            TabContent::Document(id) => {
                let position = tab.source_position.take();
                if let Some(saved) = self.visit_document(id, cx) {
                    self.documents.get_mut(&id).unwrap().editor_options.reveal = None;
                    self.documents[&id].input.update(cx, |editor, cx| {
                        saved.restore(editor, cx);
                        editor.focus(window, cx);
                    });
                } else if let Some(position) = position {
                    self.reveal_source_position(id, position, window, cx);
                } else if let Some(d) = self.documents.get(&id) {
                    d.input.update(cx, |s, cx| s.focus(window, cx));
                }
            }
            TabContent::Custom(ref v) if v.webview.is_none() => v.send("show"),
            TabContent::SourceControl(ref page) => {
                page.message.update(cx, |s, cx| s.focus(window, cx))
            }
            TabContent::References(ref page) if !page.counting() => {
                page.search.update(cx, |s, cx| s.focus(window, cx))
            }
            TabContent::Marketplace(_) => self.market_input.update(cx, |s, cx| s.focus(window, cx)),
            TabContent::Settings(ref page) => page.search.update(cx, |s, cx| s.focus(window, cx)),
            TabContent::Virtual { ref input, .. } => {
                input.update(cx, |state, cx| state.focus(window, cx))
            }
            TabContent::Media { ref view, .. } => {
                window.focus(&view.read(cx).focus_handle(cx), cx);
            }
            TabContent::Hex { ref view, .. } => {
                let focus = view.read(cx).focus_handle().clone();
                if !focus.contains_focused(window, cx) {
                    focus.focus(window, cx);
                }
            }
            _ => self.focus.focus(window, cx),
        }
    }

    pub fn focus_pane_from_click(
        &mut self,
        pane: usize,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left || self.active == pane || self.has_dialog() {
            return;
        }
        let mirror = self.active_document().and_then(|id| {
            if !matches!(self.panes[pane].tabs[self.panes[pane].active].content,
                TabContent::Document(document) if document == id)
            {
                return None;
            }
            self.documents[&id]
                .inactive_editor()
                .filter(|mirror| mirror.read(cx).input_bounds().contains(&event.position))
                .map(|mirror| (id, mirror.clone()))
        });
        self.focus_pane(pane, window, cx);
        if let Some((id, mirror)) = mirror {
            let app = cx.weak_entity();
            // Let the editor under the pointer place its caret before the
            // editable view takes over this pane.
            window.defer(cx, move |window, cx| {
                let _ = app.update(cx, |this, cx| {
                    if this.active == pane && this.active_document() == Some(id) {
                        let position = mirror.read(cx).cursor_position();
                        this.documents[&id].input.update(cx, |editor, cx| {
                            editor.set_cursor_position(position, window, cx);
                        });
                    }
                });
            });
        }
    }
    pub(crate) fn focus_modal(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay_visible() {
            self.overlay_focus.focus(window, cx);
            return;
        }
        self.modal_focus.focus(window, cx);
        let view = cx.weak_entity();
        window.on_next_frame(move |window, cx| {
            let _ = view.update(cx, |this, cx| {
                if this.overlay_visible() {
                    this.overlay_focus.focus(window, cx);
                    return;
                }
                if matches!(&this.modal, Some(Modal::PanelMenu(menu)) if menu.is_jump()) {
                    this.jump_input.update(cx, |s, cx| s.focus(window, cx));
                    return;
                }
                if let Some(Modal::ExtensionPrompt(form)) = &this.modal {
                    form.input.update(cx, |s, cx| s.focus(window, cx));
                    return;
                }
                if let Some(
                    Modal::SshPrompt {
                        input,
                        request: dotdir_remote::askpass::Prompt { confirm: false, .. },
                        ..
                    }
                    | Modal::ArchivePassword { input, .. },
                ) = &this.modal
                {
                    input.update(cx, |input, cx| input.focus(window, cx));
                    return;
                }
                if let Some(Modal::RemoteConnections {
                    form: Some(form), ..
                }) = &this.modal
                {
                    form.focus(window, cx);
                    return;
                }
                let input = match &this.modal {
                    Some(
                        Modal::Palette
                        | Modal::Toolbar(_)
                        | Modal::FileGroup(_)
                        | Modal::Search
                        | Modal::NodeRuntime
                        | Modal::CreateArchive(_)
                        | Modal::QuickPick { .. },
                    ) => true,
                    Some(Modal::Prompt { kind, .. }) => !matches!(
                        kind,
                        PromptKind::CloseTerminal(_)
                            | PromptKind::ZedPreview(_)
                            | PromptKind::PanelAction(_)
                            | PromptKind::RemoveLocal { .. }
                            | PromptKind::DeleteArchive(_)
                            | PromptKind::DeleteRemote(_)
                            | PromptKind::CloseTab { .. }
                            | PromptKind::CloseOtherTabs { .. }
                            | PromptKind::QuitApplication { .. }
                            | PromptKind::Quit
                            | PromptKind::OpenExternal { .. }
                    ),
                    None => return,
                    _ => false,
                };
                if input {
                    this.dialog_input.update(cx, |s, cx| s.focus(window, cx));
                } else {
                    this.modal_focus.focus(window, cx);
                }
            });
        });
    }
}
