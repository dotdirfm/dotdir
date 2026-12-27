use super::*;

impl DotDir {
    fn breadcrumb_hover(
        &mut self,
        pane: usize,
        hovered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.breadcrumb_scrolls[pane].get_mut();
        state.hovered = hovered;
        let scroll = &mut state.scroll;
        if hovered || state.menu.is_some() {
            scroll.return_timer = None;
        } else if scroll.manually_scrolled && scroll.return_timer.is_none() {
            scroll.return_timer = Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                let _ = this.update_in(cx, |this, w, cx| {
                    let state = this.breadcrumb_scrolls[pane].get_mut();
                    if !state.hovered && state.menu.is_none() {
                        state.scroll.return_to_active();
                        w.refresh();
                        cx.notify();
                    }
                });
            }));
        }
    }

    fn breadcrumb_menu(
        menu: PopupMenu,
        app: &WeakEntity<Self>,
        pane: usize,
        path: &Location,
        file: bool,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let popup = cx.entity();
        let id = popup.entity_id();
        let _ = app.update(cx, |this, _| {
            let state = this.breadcrumb_scrolls[pane].get_mut();
            state.menu = Some(id);
            state.scroll.return_timer = None;
        });
        let owner = app.clone();
        window
            .subscribe(&popup, cx, move |_, _: &DismissEvent, w, cx| {
                let _ = owner.update(cx, |this, cx| {
                    let state = this.breadcrumb_scrolls[pane].get_mut();
                    if state.menu == Some(id) {
                        state.menu = None;
                        let hovered = state.hovered;
                        this.breadcrumb_hover(pane, hovered, w, cx);
                    }
                });
            })
            .detach();
        let folder = if file {
            path.parent()
        } else {
            Some(path.clone())
        };
        let menu = if let Some(folder) = folder {
            let open = |label, target, new_tab| {
                let owner = app.clone();
                let folder = folder.clone();
                PopupMenuItem::new(label).on_click(move |_, w, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        if !this.has_dialog() {
                            this.open_panel_location(target, folder.clone(), new_tab, w, cx);
                        }
                    });
                })
            };
            menu.item(open(
                if file {
                    tr_static!("crumb-parent-tab")
                } else {
                    tr_static!("crumb-open-tab")
                },
                pane,
                true,
            ))
            .item(open(
                if file {
                    tr_static!("crumb-parent-opposite")
                } else {
                    tr_static!("crumb-open-opposite")
                },
                1 - pane,
                false,
            ))
            .separator()
        } else {
            menu
        };
        let copy = |label, value: String| {
            PopupMenuItem::new(label).on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
            })
        };
        menu.item(copy(tr_static!("crumb-copy-path"), path.display()))
            .item(copy(tr_static!("crumb-copy-name"), path.label()))
    }

    pub(crate) fn render_breadcrumbs(
        &self,
        pane: usize,
        location: &Location,
        file: bool,
        window: &mut Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = self.palette;
        let mut row = div().flex().items_center().flex_shrink_0().gap(px(5.));
        let crumbs =
            std::iter::successors(Some(location.clone()), Location::parent).collect::<Vec<_>>();
        let depth = crumbs.len();
        let mut separator = "";
        for (index, path) in crumbs.into_iter().rev().enumerate() {
            let leaf = file && index + 1 == depth;
            let label = path.label();
            if !separator.is_empty() {
                row = row.child(text(separator).flex_shrink_0().text_color(p.muted));
            }
            separator = if path
                .archive_member()
                .is_some_and(|member| member.as_os_str().is_empty())
            {
                "!/"
            } else if path.local().is_some() {
                std::path::MAIN_SEPARATOR_STR
            } else {
                "/"
            };
            if index == 0 && label.ends_with(separator) {
                separator = "";
            }
            let owner = cx.weak_entity();
            let target = path.clone();
            row = row.child(
                div()
                    .id(("crumb", index))
                    .flex_shrink_0()
                    .aria_label(label.clone())
                    .child(text(label).whitespace_nowrap())
                    .when(!leaf, |s| {
                        s.role(Role::Button)
                            .cursor_pointer()
                            .hover(move |s| s.text_color(p.accent))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.navigate(pane, target.clone(), w, cx)
                            }))
                    })
                    .context_menu(move |menu, w, cx| {
                        Self::breadcrumb_menu(menu, &owner, pane, &path, leaf, w, cx)
                    }),
            );
        }
        let width = self.pane_widths(window)[pane];
        let mut state = self.breadcrumb_scrolls[pane].borrow_mut();
        if state.path.as_ref() != Some(location) || (width < state.width && state.menu.is_none()) {
            state.scroll = Default::default();
            state.path = Some(location.clone());
            state.menu = None;
        }
        state.width = width;
        // A zero-width final child anchors the actual end even if a single
        // component is wider than the viewport. GPUI uses this frame's bounds.
        state.scroll.follow(1, 0, cx.reduce_motion(), window);
        let handle = state.scroll.handle.clone();
        div()
            .id(("breadcrumbs", pane))
            .flex()
            .items_center()
            .h(px(34.))
            .min_w_0()
            .flex_shrink_0()
            .px(px(12.))
            .border_b_1()
            .border_color(p.inactive_outline())
            .text_size(px(12.))
            .overflow_hidden()
            .on_hover(cx.listener(move |this, hovered: &bool, w, cx| {
                this.breadcrumb_hover(pane, *hovered, w, cx)
            }))
            .child(
                div()
                    .id("breadcrumb-path")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .overflow_hidden()
                    .overflow_x_scroll()
                    .track_scroll(&handle)
                    .on_scroll(cx.listener(move |this, event: &ScrollEvent, w, _| {
                        let scroll = &mut this.breadcrumb_scrolls[pane].get_mut().scroll;
                        let delta = event.delta.pixel_delta(w.line_height());
                        if scroll.handle.max_offset().x > px(0.)
                            && (delta.x != px(0.) || delta.y != px(0.))
                        {
                            scroll.manual_scroll();
                        }
                    }))
                    .child(row)
                    .child(div().w_0().flex_shrink_0()),
            )
    }

    fn webview_body(
        &self,
        view: &webview_tabs::Panel,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let Some(surface) = view.surface.clone() else {
            return div().p_4().child(view.restore_message()).into_any_element();
        };
        let show = (!self.has_dialog() && self.floating.page.is_none()) || surface.composed();
        if !show && let Some(frame) = surface.backdrop(window, cx) {
            return img(frame)
                .size_full()
                .min_h_0()
                .object_fit(ObjectFit::Fill)
                .rounded(px(crate::webview::CORNER_RADIUS))
                .into_any_element();
        }
        canvas(
            move |bounds, window, _| {
                if show {
                    surface.place(bounds, window);
                }
            },
            |_, _, _, _| {},
        )
        .size_full()
        .min_h_0()
        .into_any_element()
    }

    fn render_welcome(
        &self,
        pane: usize,
        viewer_tab: u64,
        folder: &Location,
        cx: &Context<Self>,
    ) -> AnyElement {
        let previous = folder.clone();
        div()
            .id(("welcome-pane", pane))
            .overflow_y_scroll()
            .size_full()
            .flex()
            .flex_col()
            .p_3()
            .items_center()
            .child(div().flex_1())
            .gap_3()
            .when(self.active == pane, |s| s.track_focus(&self.focus))
            .child(
                text(tr_static!("pane-welcome-title"))
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(self.primary_button(
                ("welcome-open", pane),
                tr_static!("pane-welcome-open"),
                move |s, w, cx| s.pick_welcome_file(pane, viewer_tab, w, cx),
                cx,
            ))
            .child(self.button(
                ("welcome-choose", pane),
                tr_static!("panels-render-pane-choose-location"),
                move |s, w, cx| s.open_panel_menu(pane, w, cx),
                cx,
            ))
            .child(self.button(
                ("welcome-home", pane),
                tr_static!("pane-welcome-home"),
                move |s, w, cx| {
                    if let Some(home) = dirs::home_dir() {
                        s.navigate(pane, home.into(), w, cx)
                    }
                },
                cx,
            ))
            .child(
                self.button(
                    ("welcome-reopen", pane),
                    tr_static!("pane-welcome-reopen"),
                    move |s, w, cx| s.navigate(pane, previous.clone(), w, cx),
                    cx,
                )
                .debug_selector(move || format!("welcome-reopen-{pane}")),
            )
            .child(
                div()
                    .max_w_full()
                    .text_ellipsis()
                    .overflow_hidden()
                    .text_color(self.palette.muted)
                    .child(folder.display().to_string()),
            )
            .child(div().flex_1())
            .into_any_element()
    }

    pub(super) fn render_pane(
        &mut self,
        pane: usize,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let active = self.active == pane;
        let selected_index = self.panes[pane].active;
        let tab_count = self.panes[pane].tabs.len();
        let tab = self.panes[pane].tabs[selected_index].id();
        let outline = p.surface_outline(active && !self.terminal_has_focus(window, cx));
        let scroll = &mut self.tab_strip_scrolls[pane];
        scroll.follow(selected_index, tab, cx.reduce_motion(), window);
        let scroll = scroll.handle.clone();
        let strip = TabStrip {
            palette: p,
            selected: selected_index,
            count: tab_count,
            scroll: &scroll,
            outline,
        };
        let mut tabs = div()
            .id(("pane-tabs", pane))
            .role(Role::TabList)
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .overflow_x_scroll()
            .track_scroll(&scroll)
            .on_drag_move(cx.listener(
                move |this, event: &DragMoveEvent<crate::panels::FileDrag>, w, cx| {
                    this.hover_file_drag_over_tabs(pane, event.event.position, w, cx);
                },
            ))
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<ExternalPaths>, w, cx| {
                    this.hover_file_drag_over_tabs(pane, event.event.position, w, cx);
                }),
            )
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, window, _| {
                let scroll = &mut this.tab_strip_scrolls[pane];
                let delta = event.delta.pixel_delta(window.line_height());
                if scroll.handle.max_offset().x > px(0.) && (delta.x != px(0.) || delta.y != px(0.))
                {
                    scroll.manual_scroll();
                }
            }));
        for (index, tab) in self.panes[pane].tabs.iter().enumerate() {
            let id = tab.id();
            let preview = tab.preview;
            let dirty = self
                .file_changes(&tab.content, cx)
                .is_some_and(|(_, _, dirty)| dirty);
            let (label, mut tab_icon) = match &tab.content {
                TabContent::Welcome { .. } => (
                    tr_static!("pane-welcome-title").into(),
                    TabIcon::Codicon("home".into()),
                ),
                TabContent::Terminal { id, .. } => (
                    self.editor_terminal_title(*id),
                    TabIcon::Codicon("terminal".into()),
                ),
                TabContent::Webview(view) => {
                    (view.panel.title.clone(), TabIcon::Glyph(IconName::Settings))
                }
                TabContent::Custom(v) => (v.path.label(), TabIcon::Glyph(IconName::Settings)),
                TabContent::GitDiff(page) => {
                    (page.title(), TabIcon::Glyph(IconName::LayoutDashboard))
                }
                TabContent::SourceControl(page) => {
                    (page.title(), TabIcon::Glyph(IconName::LayoutDashboard))
                }
                TabContent::References(page) => (page.title(), TabIcon::Glyph(IconName::Search)),
                TabContent::Marketplace(_) => (
                    tr_static!("panels-render-pane-extensions").into(),
                    TabIcon::Codicon("extensions".into()),
                ),
                TabContent::Settings(_) => (
                    tr_static!("panels-render-pane-settings").into(),
                    TabIcon::Glyph(IconName::Settings),
                ),
                TabContent::Directory(browser) => {
                    let path = &browser.current().path;
                    let archive_root = matches!(path, Location::Archive { member, .. } if member.as_os_str().is_empty());
                    let label = path.label();
                    self.file_tab_at(
                        browser.current().settings_root.as_deref(),
                        OsStr::new(&label),
                        if archive_root {
                            IconKind::File
                        } else {
                            IconKind::folder(browser.current().is_workspace_root, true)
                        },
                    )
                }
                TabContent::Document(id) => {
                    let doc = &self.documents[id];
                    let root = doc.path.local().and_then(|path| {
                        self.settings
                            .vscode
                            .project_layers
                            .keys()
                            .chain(self.settings.vscode.workspaces.keys())
                            .filter(|p| path.starts_with(p))
                            .max_by_key(|p| p.as_os_str().len())
                            .map(|p| p.as_path())
                    });
                    let (label, icon) = self.file_tab_at(
                        root,
                        doc.path.file_name().unwrap_or_default(),
                        IconKind::File,
                    );
                    if doc.deleted_on_disk() {
                        (crate::tr!("tab-deleted", name = label), icon)
                    } else {
                        (label, icon)
                    }
                }
                TabContent::Hex { path, .. }
                | TabContent::Image { path, .. }
                | TabContent::Media { path, .. } => {
                    self.file_tab_label(path.file_name().unwrap_or_default(), IconKind::File)
                }
                TabContent::Virtual { name, .. } => {
                    self.file_tab_label(OsStr::new(name), IconKind::File)
                }
                TabContent::Panel { title, .. } => {
                    (title.clone(), TabIcon::Glyph(IconName::LayoutDashboard))
                }
                TabContent::Listing { snapshot, .. } => (
                    snapshot.title.clone().into(),
                    TabIcon::Glyph(IconName::LayoutDashboard),
                ),
                TabContent::Pending { path, .. } => path
                    .as_ref()
                    .and_then(Location::file_name)
                    .map(|name| self.file_tab_label(name, IconKind::File))
                    .unwrap_or_else(|| {
                        (
                            tr_static!("panels-render-pane-preview").into(),
                            TabIcon::Glyph(IconName::Eye),
                        )
                    }),
            };
            if let Some(icon) = tab.content.webview().and_then(|panel| panel.icon.as_ref()) {
                if let Some(name) = &icon.name {
                    tab_icon = TabIcon::Codicon(name.clone());
                } else if let Some(path) = if p.mode.is_dark() {
                    &icon.dark
                } else {
                    &icon.light
                } {
                    tab_icon = TabIcon::WebviewFile(path.clone());
                }
            }
            tabs = tabs.child(
                strip.header(("tab", id as usize), index, label.clone())
                    .aria_description(if dirty {
                        tr_static!("panels-render-pane-unsaved-changes")
                    } else if preview {
                        tr_static!("panels-render-pane-preview-tab-double-click-to-keep")
                    } else {
                        tr_static!("panels-render-pane-permanent-tab")
                    })
                    .when(matches!(tab.content, TabContent::Directory(_))||matches!(&tab.content,TabContent::Listing{snapshot,..} if snapshot.accepts_references()), |header| {
                        header
                            .on_drop(cx.listener(
                                move |this, files: &crate::panels::FileDrag, w, cx| {
                                    this.drop_files_on_tab(pane, id, files, w, cx);
                                },
                            ))
                            .on_drop(cx.listener(move |this, files: &ExternalPaths, w, cx| {
                                this.drop_files_on_tab(pane, id, files, w, cx);
                            }))
                    })
                    .on_drag(TabDrag { id }, {
                        let label = label.clone();
                        let icon = tab_icon.clone();
                        move |_, _, _, cx| {
                            cx.new(|_| TabDragPreview {
                                label: label.clone(),
                                icon: icon.clone(),
                                palette: p,
                            })
                        }
                    })
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        this.set_tab(pane, index, window, cx);
                        if preview && event.click_count() == 2 {
                            this.run("keep-preview", window, cx);
                        }
                    }))
                    .on_aux_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        if event.is_middle_click() {
                            cx.stop_propagation();
                            this.request_close_tab(pane, id, window, cx);
                        }
                    }))
                    .child(tab_icon.render(p))
                    .children(self.file_decorations.badges(
                        tab.content.location(&self.documents).and_then(|location| location.local()),
                        p,
                        cx,
                    ))
                    .child(text(label).min_w_0().when(preview, |text| text.italic()))
                    .when(!matches!(tab.content,TabContent::Welcome{..}), |header| header.child(strip.close(id, index, dirty)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.request_close_tab(pane, id, window, cx);
                            })),
                    ))
                    .children([false, true].map(|after| {
                        div()
                            .id(("tab-drop", usize::from(after)))
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .w(relative(0.5))
                            .when(after, |s| s.right_0())
                            .when(!after, |s| s.left_0())
                            .drag_over::<TabDrag>(move |s, _, _, _| {
                                let s = s.border_color(p.accent);
                                if after {
                                    s.border_r_2()
                                } else {
                                    s.border_l_2()
                                }
                            })
                            .on_drop(cx.listener(move |this, drag: &TabDrag, window, cx| {
                                this.drop_tab(
                                    drag.id,
                                    pane,
                                    index + usize::from(after),
                                    window.modifiers().alt,
                                    window,
                                    cx,
                                );
                            }))
                    }))
                    .context_menu({
                        let app = cx.weak_entity();
                        move |menu, _, cx| Self::tab_context_menu(menu, &app, pane, id, cx)
                    }),
            )
        }
        let end = tab_count;
        let tab_bar = div()
            .id(("tab-bar", pane))
            .relative()
            .on_hover(cx.listener(move |this, hovered: &bool, window, cx| {
                let scroll = &mut this.tab_strip_scrolls[pane];
                if *hovered {
                    scroll.return_timer = None;
                } else if scroll.manually_scrolled && scroll.return_timer.is_none() {
                    scroll.return_timer = Some(cx.spawn_in(window, async move |this, cx| {
                        cx.background_executor().timer(Duration::from_secs(2)).await;
                        let _ = cx.update(|window, cx| {
                            let _ = this.update(cx, |this, cx| {
                                this.tab_strip_scrolls[pane].return_to_active();
                                window.refresh();
                                cx.notify();
                            });
                        });
                    }));
                }
            }))
            .flex()
            .h(TAB_BAR_HEIGHT)
            .flex_shrink_0()
            .items_center()
            .gap(px(3.))
            .pr(px(5.))
            .pt(PANEL_TAB_INSET)
            .child(
                tabs.child(
                    div()
                        .id(("tab-drop-end", pane))
                        .flex_1()
                        .h_full()
                        .drag_over::<TabDrag>(move |s, _, _, _| {
                            s.border_l_2().border_color(p.accent)
                        })
                        .on_drop(cx.listener(move |this, drag: &TabDrag, window, cx| {
                            this.drop_tab(drag.id, pane, end, window.modifiers().alt, window, cx);
                        })),
                ),
            )
            .child(
                div()
                    .id(("pane-menu", pane))
                    .role(Role::Button)
                    .aria_label(if pane == 0 {
                        tr_static!("panels-render-pane-left-panel-actions")
                    } else {
                        tr_static!("panels-render-pane-right-panel-actions")
                    })
                    .aria_expanded(
                        matches!(&self.modal, Some(Modal::PanelMenu(menu)) if menu.pane == pane),
                    )
                    .w(px(24.))
                    .h(px(21.))
                    .mb(px(3.))
                    .tooltip(move |w, cx| {
                        let action = crate::commands::RunCommand {
                            id: if pane == 0 {
                                "left-panel-menu"
                            } else {
                                "right-panel-menu"
                            }
                            .into(),
                        };
                        let mut tip =
                            String::from(tr_static!("panels-render-pane-choose-location"));
                        if let Some(b) = w.highest_precedence_binding_for_action(&action) {
                            for k in b.keystrokes() {
                                tip.push(' ');
                                tip.push_str(
                                    &crate::keystrokes::keycap_labels(k, cx.platform_info().os)
                                        .join(if cfg!(target_os = "macos") { "" } else { "+" }),
                                );
                            }
                        }
                        gpui_kit::component::tooltip::Tooltip::new(tip).build(w, cx)
                    })
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(5.))
                    .hover(move |s| s.bg(p.selected))
                    .cursor_pointer()
                    .child(icon(IconName::EllipsisVertical, p.muted))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_panel_menu(pane, window, cx);
                    })),
            );
        let viewer_tab = self.panes[pane].tabs[self.panes[pane].active].id();
        let (displayed, retained) =
            self.panes[pane].tabs[self.panes[pane].active].displayed_content();
        let content = match displayed {
            TabContent::Welcome { folder, .. } => self.render_welcome(pane, viewer_tab, folder, cx),
            TabContent::Terminal { id, focus } => {
                self.render_editor_terminal(*id, focus, window, cx)
            }
            TabContent::Directory(b) => {
                let menu = b
                    .current()
                    .path
                    .archive_source()
                    .map(|p| self.viewer_menu(viewer_tab, p, ViewerPresentation::Archive, cx));
                self.render_directory(pane, menu, window, cx)
            }
            TabContent::Pending { path, error, .. } => div()
                .when(active, |s| s.track_focus(&self.focus))
                .flex()
                .size_full()
                .items_center()
                .justify_center()
                .text_color(p.muted)
                .child(error.clone().unwrap_or_else(|| {
                    if path.is_some() {
                        tr_static!("panels-render-pane-loading-preview").into()
                    } else {
                        tr_static!("panels-render-pane-select-a-file-to-preview").into()
                    }
                }))
                .into_any_element(),
            TabContent::Document(id) => {
                let id = *id;
                let (state, readonly) = self.editor_for_pane(pane, id, window, cx);
                let readonly = readonly || retained;
                let has_refs = self.documents[&id]
                    .services
                    .buffers
                    .iter()
                    .any(|b| b.providers.borrow().references);
                let doc = &self.documents[&id];
                let scrollbar =
                    doc.diagnostics
                        .scrollbar_renderer(&state, pane, id, cx.weak_entity());
                state.update(cx, |editor, _| editor.set_scrollbar_renderer(scrollbar));
                let code_action_gutter = !readonly && doc.path.local().is_some();
                let breadcrumbs = self.render_breadcrumbs(pane, &doc.path, true, window, cx);
                let status = if doc.saving() {
                    tr_static!("panels-render-pane-saving")
                } else if doc.readonly {
                    tr_static!("panels-render-pane-read-only")
                } else if doc.dirty() {
                    if cfg!(target_os = "macos") {
                        tr_static!("panels-render-pane-modified-f2-s-to")
                    } else {
                        tr_static!("panels-render-pane-modified-f2-ctrl-s-to")
                    }
                } else {
                    tr_static!("panels-render-pane-saved")
                };
                let status = if self.settings.vim_mode {
                    format!("{} · {status}", doc.vim_label())
                } else {
                    status.to_owned()
                };
                let status = if let Some(error) = &doc.reload_error {
                    crate::tr!("tab-reload-error", status = status, error = error.as_str())
                } else {
                    status
                };
                div()
                    .when(!doc.dirty(), |editor| editor.key_context("CleanDocument"))
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(breadcrumbs)
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .overflow_hidden()
                            .when(!retained, |editor| {
                                editor.key_context(self.editor_navigation_context())
                            })
                            .font_family("Menlo")
                            .when(!readonly, |editor| {
                                editor
                                    .capture_action(cx.listener(
                                        move |this, _: &gpui_kit::component::input::Copy, _, cx| {
                                            this.transfer_copy(id, cx)
                                        },
                                    ))
                                    .capture_action(cx.listener(
                                        move |this,
                                              _: &gpui_kit::component::input::Paste,
                                              w,
                                              cx| {
                                            this.transfer_paste(id, w, cx)
                                        },
                                    ))
                                    .capture_key_down(cx.listener(
                                        |this, event: &KeyDownEvent, _, cx| {
                                            if event.keystroke.key == "escape"
                                                && this.cancel_transfer()
                                            {
                                                cx.stop_propagation()
                                            }
                                        },
                                    ))
                                    .on_drop(cx.listener(
                                        move |this, files: &ExternalPaths, w, cx| {
                                            this.transfer_drop(id, files.paths().to_vec(), w, cx)
                                        },
                                    ))
                                    .on_drop(cx.listener(
                                        move |this, files: &crate::panels::FileDrag, w, cx| {
                                            use crate::panels::DraggedFiles;
                                            let paths = files
                                                .references()
                                                .iter()
                                                .filter_map(|(l, _)| {
                                                    l.local().map(|p| p.to_owned())
                                                })
                                                .collect();
                                            this.transfer_drop(id, paths, w, cx)
                                        },
                                    ))
                                    .capture_action(cx.listener(move |this, _: &Undo, _, cx| {
                                        this.reconcile_after_history(id, cx);
                                    }))
                                    .capture_action(cx.listener(move |this, _: &Redo, _, cx| {
                                        this.reconcile_after_history(id, cx);
                                    }))
                            })
                            .on_action(cx.listener(
                                move |this, action: &references::FormatCode, window, cx| {
                                    this.format_from_menu(pane, id, action.choose, window, cx)
                                },
                            ))
                            .on_action(cx.listener(
                                move |this, action: &references::FindAt, window, cx| {
                                    this.find_at(
                                        action.declaration,
                                        pane,
                                        id,
                                        action.offset,
                                        window,
                                        cx,
                                    );
                                },
                            ))
                            .child(
                                // GPUI adds a 6 px inset inside code editors. Clip that
                                // inset so the change stripe meets the panel border.
                                div().h_full().ml(px(-6.)).child(
                                    Editor::new(&state)
                                        .when(code_action_gutter, |editor| {
                                            editor.gutter_style(
                                                gpui_kit::component::input::GutterStyle::default()
                                                    .with_gap(quick_actions::GUTTER_WIDTH),
                                            )
                                        })
                                        .when(!retained, |editor| {
                                            references::editor_menu(
                                                editor,
                                                &state,
                                                readonly,
                                                has_refs,
                                                doc.services
                                                    .buffers
                                                    .iter()
                                                    .any(|b| b.providers.borrow().declaration),
                                                cx.weak_entity(),
                                                pane,
                                                id,
                                            )
                                        })
                                        .h(relative(1.))
                                        .appearance(false)
                                        .bordered(false)
                                        .readonly(readonly),
                                ),
                            )
                            .children(self.lens_overlay(pane, id, &state, cx))
                            .children(self.hint_overlay(pane, id, &state, cx))
                            .children(
                                doc.services
                                    .primary()
                                    .filter(|_| active && !readonly && self.show_quick_action(id))
                                    .map(|_| {
                                        quick_actions::button(
                                            &state,
                                            &doc.services.buffers,
                                            p.accent,
                                            p.selected,
                                        )
                                    }),
                            ),
                    )
                    .children(self.comparison_bar(id, cx))
                    .children(self.review_panel(id, window, cx))
                    .child(
                        panel_status(p)
                            .when_some(
                                doc.restricted_folder.clone().filter(|_| !retained),
                                |bar, folder| {
                                    bar.child(
                                        div()
                                            .id(("restricted-mode", pane))
                                            .role(Role::Button)
                                            .aria_label(tr_static!(
                                                "panels-render-pane-manage-workspace-trust"
                                            ))
                                            .cursor_pointer()
                                            .text_color(p.accent)
                                            .hover(|s| s.underline())
                                            .child(tr_static!("panels-render-pane-restricted-mode"))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.open_workspace_trust(
                                                    folder.canonicalize().ok(),
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                                },
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(self.signature_label(
                                        id,
                                        active && !retained,
                                        status,
                                        p.accent,
                                    )),
                            )
                            .when(active && !retained, |bar| {
                                bar.children(file_suggestion(
                                    cx.weak_entity(),
                                    viewer_tab,
                                    self.file_suggestions(&doc.path, Some(id)),
                                    p,
                                ))
                            })
                            .when(!retained, |bar| {
                                bar.child(
                                    div()
                                        .id(("file-language", viewer_tab))
                                        .role(Role::Button)
                                        .aria_label(tr_static!(
                                            "panels-render-pane-select-file-language"
                                        ))
                                        .cursor_pointer()
                                        .px_1()
                                        .flex_shrink_0()
                                        .text_color(p.muted)
                                        .hover(|s| s.underline())
                                        .child(self.language_label(id))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.pick_file_language(id, window, cx)
                                        })),
                                )
                            })
                            .when(doc.readonly && !retained, |bar| {
                                bar.child(self.viewer_menu(
                                    viewer_tab,
                                    &doc.path,
                                    ViewerPresentation::Text,
                                    cx,
                                ))
                            })
                            .children(
                                (!retained)
                                    .then(|| self.panel_git_status(pane, cx.weak_entity()))
                                    .flatten(),
                            ),
                    )
                    .into_any_element()
            }
            TabContent::Webview(view) if view.panel.failed => {
                let id = view.id;
                div()
                    .p_4()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap_2()
                    .child(view.panel.restore_message())
                    .child(self.button(
                        ("retry-webview", id),
                        tr_static!("panels-render-pane-retry"),
                        move |this, _, cx| this.retry_webview(id, cx),
                        cx,
                    ))
                    .into_any_element()
            }
            TabContent::Webview(view) => self.webview_body(&view.panel, window, cx),
            TabContent::Custom(v) => {
                let mut actions = Vec::new();
                if v.webview.is_none() {
                    actions.push((tr_static!("panels-render-pane-show-editor"), "show"));
                }
                if v.multiple {
                    actions.push((tr_static!("panels-render-pane-new-view"), "another"))
                }
                if v.editable {
                    actions.push((tr_static!("panels-render-pane-save"), "save"));
                    if !v.text {
                        actions.extend([
                            (tr_static!("panels-render-pane-save-a-copy"), "saveAs"),
                            (tr_static!("panels-render-pane-undo"), "undo"),
                            (tr_static!("panels-render-pane-redo"), "redo"),
                            (tr_static!("panels-render-pane-revert"), "revert"),
                        ]);
                    }
                }
                if v.backup {
                    actions.push((tr_static!("panels-render-pane-back-up"), "backup"))
                }
                let id = v.id;
                let buttons = actions.into_iter().map(|(label, action)| {
                    div()
                        .id(action)
                        .cursor_pointer()
                        .text_color(p.accent)
                        .child(label)
                        .on_click(cx.listener(move |this, _, _, _| {
                            for tab in this.panes.iter().flat_map(|p| &p.tabs) {
                                if let TabContent::Custom(view) = &tab.content
                                    && view.id == id
                                {
                                    view.send(action);
                                    return;
                                }
                            }
                        }))
                });
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(div().flex().flex_wrap().gap_3().p_1().children(buttons))
                    .children(
                        v.webview
                            .as_deref()
                            .map(|view| self.webview_body(view, window, cx)),
                    )
                    .into_any_element()
            }
            TabContent::GitDiff(page) => div()
                .size_full()
                .when(active && !retained, |panel| panel.track_focus(&self.focus))
                .child(self.render_git_diff(page, cx))
                .into_any_element(),
            TabContent::SourceControl(page) => self.render_source_control(page, cx),
            TabContent::References(page) => div()
                .size_full()
                .key_context("ResultsPane")
                .when(active && page.counting(), |v| v.track_focus(&self.focus))
                .child(self.render_references(page, cx))
                .into_any_element(),
            TabContent::Marketplace(_) => self.market_page(cx),
            TabContent::Settings(page) => self.render_settings_page(page, cx),
            TabContent::Virtual {
                uri,
                input,
                subscription,
                ..
            } => div()
                .when(subscription.is_none(), |s| {
                    s.capture_key_down(cx.listener(|this, e: &KeyDownEvent, w, cx| {
                        if !this.has_dialog()
                            && e.keystroke.key == "escape"
                            && !e.keystroke.modifiers.modified()
                        {
                            cx.stop_propagation();
                            w.prevent_default();
                            if !e.is_held {
                                this.run("escape", w, cx);
                            }
                        }
                    }))
                })
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .key_context("PreviewPane")
                .child(text(uri.clone()).px(px(12.)).py(px(5.)).text_color(p.muted))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .overflow_hidden()
                        .font_family("Menlo")
                        .child(
                            Editor::new(input)
                                .h_full()
                                .appearance(false)
                                .bordered(false)
                                .readonly(true),
                        ),
                )
                .child(
                    text(tr_static!("panels-render-pane-read-only"))
                        .px(px(12.))
                        .py(px(4.))
                        .text_size(px(12.))
                        .text_color(p.muted),
                )
                .into_any_element(),
            TabContent::Hex { path, view, .. } => {
                let menu = (view.read(cx).readonly && !retained)
                    .then(|| self.viewer_menu(viewer_tab, path, view.read(cx).mode().into(), cx));
                let owner = cx.weak_entity();
                view.update(cx, |view, _| {
                    view.palette = p;
                    view.viewer_menu = menu;
                    view.panel_git = (!retained).then_some(PanelGit { owner, pane });
                });
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_breadcrumbs(pane, path, true, window, cx))
                    .child(div().flex_1().min_h_0().child(view.clone()))
                    .into_any_element()
            }
            TabContent::Media { path, view, .. } => {
                let menu = (!retained)
                    .then(|| self.viewer_menu(viewer_tab, path, ViewerPresentation::Media, cx));
                let owner = cx.weak_entity();
                view.update(cx, |view, _| {
                    view.viewer_menu = menu;
                    view.panel_git = (!retained).then_some(PanelGit { owner, pane });
                });
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_breadcrumbs(pane, path, true, window, cx))
                    .child(div().flex_1().min_h_0().child(view.clone()))
                    .into_any_element()
            }
            TabContent::Image {
                path,
                viewer: Some(view),
                ..
            } => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .when(active && !retained, |s| s.track_focus(&self.focus))
                .key_context("PreviewPane")
                .child(self.render_breadcrumbs(pane, path, true, window, cx))
                .child(view.clone())
                .child(
                    panel_status(p)
                        .justify_end()
                        .child(self.viewer_menu(
                            viewer_tab,
                            path,
                            ViewerPresentation::Extension,
                            cx,
                        ))
                        .children(self.panel_git_status(pane, cx.weak_entity())),
                )
                .into_any_element(),
            TabContent::Image { path, image, .. } => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .when(active && !retained, |s| s.track_focus(&self.focus))
                .key_context("PreviewPane")
                .child(self.render_breadcrumbs(pane, path, true, window, cx))
                .child(
                    div().flex_1().min_h_0().overflow_hidden().child(
                        if let Some(image) = image {
                            img(image.clone())
                        } else {
                            img(path.host_path().expect("local image path").to_path_buf())
                        }
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                    ),
                )
                .when(!retained, |panel| {
                    panel.child(
                        panel_status(p)
                            .justify_end()
                            .child(self.viewer_menu(
                                viewer_tab,
                                path,
                                ViewerPresentation::Media,
                                cx,
                            ))
                            .children(self.panel_git_status(pane, cx.weak_entity())),
                    )
                })
                .into_any_element(),
            TabContent::Listing { id, snapshot } => {
                self.render_listing(pane, *id, snapshot, window, cx)
            }
            TabContent::Panel {
                node,
                extension,
                command,
                title,
                ..
            } => {
                let node = node.clone();
                let (extension, command, title) =
                    (extension.clone(), command.clone(), title.clone());
                div()
                    .id(("extension-panel", pane))
                    .when(active, |s| s.track_focus(&self.focus))
                    .key_context("ExtensionPane")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(16.))
                    .child(self.render_extension_node(node, extension, command, title, cx))
                    .into_any_element()
            }
        };
        let content = if retained {
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(content)
                .child(
                    div()
                        .id(("retained-preview", pane))
                        .absolute()
                        .inset_0()
                        .when(active, |overlay| overlay.track_focus(&self.focus))
                        .occlude(),
                )
                .into_any_element()
        } else {
            content
        };
        let tab = &self.panes[pane].tabs[self.panes[pane].active];
        // Text documents use their current saved state, even when opened as
        // previews or shared by both panes.
        div()
            .debug_selector(move || format!("file-pane-{pane}"))
            .when(
                !matches!(tab.content, TabContent::Document(_)) && tab.tab_switches_panels(),
                |s| s.key_context("PreviewTab"),
            )
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(width))
            .min_w_0()
            .h_full()
            .child(strip.frame(PANEL_TAB_INSET))
            .child(tab_bar)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .px(TAB_BORDER_WIDTH)
                    .pb(TAB_BORDER_WIDTH)
                    .map(|v| {
                        let focus = cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            this.focus_pane_from_click(pane, event, window, cx);
                        });
                        // Result links open in the other pane. Let them consume the
                        // press before activating the results filter.
                        if matches!(tab.content, TabContent::References(_)) {
                            v.on_mouse_down(MouseButton::Left, focus)
                        } else {
                            v.capture_any_mouse_down(focus)
                        }
                    })
                    .on_drop(cx.listener(move |this, drag: &TabDrag, window, cx| {
                        if this.panes[pane].tabs.iter().all(|tab| tab.id() != drag.id) {
                            this.drop_tab(drag.id, pane, end, window.modifiers().alt, window, cx);
                        }
                    }))
                    .child(content),
            )
            .into_any_element()
    }

    fn tab_context_menu(
        menu: PopupMenu,
        app: &WeakEntity<Self>,
        pane: usize,
        id: u64,
        cx: &App,
    ) -> PopupMenu {
        let Some(view) = app.upgrade() else {
            return menu;
        };
        let this = view.read(cx);
        let tabs = &this.panes[pane].tabs;
        let Some(tab) = tabs.iter().find(|tab| tab.id() == id) else {
            return menu;
        };
        let has_path = tab.content.location(&this.documents).is_some();
        let item =
            |label,
             disabled,
             action: fn(&mut Self, usize, u64, &mut Window, &mut Context<Self>)| {
                let app = app.clone();
                PopupMenuItem::new(label)
                    .disabled(disabled)
                    .on_click(move |_, window, cx| {
                        let _ = app.update(cx, |this, cx| {
                            if !this.has_dialog() {
                                action(this, pane, id, window, cx);
                            }
                        });
                    })
            };
        let menu = if matches!(
            tab.content,
            TabContent::Settings(_) | TabContent::Marketplace(_)
        ) {
            menu.item(item(
                tr_static!("panels-tab-context-menu-open-as-floating-panel"),
                false,
                Self::undock,
            ))
            .separator()
        } else {
            menu
        };
        menu.item(item(
            tr_static!("panels-tab-context-menu-copy-path"),
            !has_path,
            |this, pane, id, _, cx| {
                if let Some(path) = this.panes[pane]
                    .tabs
                    .iter()
                    .find(|tab| tab.id() == id)
                    .and_then(|tab| tab.content.location(&this.documents))
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(path.display()));
                    this.status = tr_static!("panels-tab-context-menu-path-copied").into();
                    cx.notify();
                }
            },
        ))
        .item(item(
            tr_static!("panels-tab-context-menu-open-in-new-window"),
            matches!(
                tab.content,
                TabContent::Marketplace(_)
                    | TabContent::References(_)
                    | TabContent::GitDiff(_)
                    | TabContent::SourceControl(_)
            ) || (!has_path && matches!(tab.content, TabContent::Pending { .. })),
            |this, _, id, window, cx| {
                this.open_new_window(Some(id), window, cx);
            },
        ))
        .separator()
        .item(item(
            tr_static!("panels-tab-context-menu-close"),
            false,
            Self::request_close_tab,
        ))
        .item(item(
            tr_static!("panels-tab-context-menu-close-other-tabs"),
            tabs.len() < 2,
            Self::request_close_other_tabs,
        ))
    }
}
