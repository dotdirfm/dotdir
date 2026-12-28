use super::*;

impl DotDir {
    pub(crate) fn dropdown_button(&self, id: impl Into<ElementId>, cx: &App) -> Button {
        let p = self.palette;
        let bg = p.dropdown_field_bg;
        let fg = p.dropdown_field_fg;
        let border = p.dropdown_border.unwrap_or_else(|| p.inactive_outline());
        Button::new(id)
            .custom(
                ButtonCustomVariant::new(cx)
                    .color(border)
                    .foreground(fg)
                    .hover(bg.blend(fg.opacity(0.07)))
                    .active(bg.blend(fg.opacity(0.12))),
            )
            .bg(bg)
            .text_color(fg)
            .border_1()
            .border_color(border)
            .rounded(px(3.))
            .h(px(CONTROL_HEIGHT))
            .px(px(8.))
            .icon(IconName::ChevronDown)
    }

    pub(crate) fn dialog_dropdown<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        label: &'static str,
        selected: T,
        choices: Vec<(&'static str, T)>,
        set: fn(&mut Self, T),
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let title = choices
            .iter()
            .find_map(|(name, value)| (*value == selected).then_some(*name))
            .unwrap_or(choices[0].0);
        let view = cx.weak_entity();
        let trigger_label = self.field_label(
            id.into(),
            label,
            Rc::new(move |this, _, cx| {
                this.modal_dropdown_open = Some(id);
                cx.notify();
            }),
            cx,
        );
        let popup_view = view.clone();
        let popup = Popover::new(id)
            .appearance(false)
            .open(self.modal_dropdown_open == Some(id))
            .trigger(
                self.dropdown_button(id, cx)
                    .accessibility_label(format!("{label}, {title}"))
                    .label(title),
            )
            .on_open_change(move |open, _, cx| {
                let _ = view.update(cx, |this, cx| {
                    if *open {
                        this.modal_dropdown_open = Some(id);
                    } else if this.modal_dropdown_open == Some(id) {
                        this.modal_dropdown_open = None;
                    }
                    cx.notify();
                });
            })
            .content(move |_, window, cx| {
                let slot = window.use_keyed_state(id, cx, |window, cx| {
                    let menu = PopupMenu::build(window, cx, |mut menu, _, _| {
                        for &(name, value) in &choices {
                            let view = popup_view.clone();
                            menu = menu.item(
                                PopupMenuItem::new(name)
                                    .checked(value == selected)
                                    .on_click(move |_, _, cx| {
                                        let _ = view.update(cx, |this, cx| {
                                            set(this, value);
                                            cx.notify();
                                        });
                                    }),
                            );
                        }
                        menu
                    });
                    let view = popup_view.clone();
                    window
                        .subscribe(&menu, cx, move |_, _: &DismissEvent, window, cx| {
                            let _ = view.update(cx, |this, cx| {
                                if this.modal_dropdown_open == Some(id) {
                                    this.modal_dropdown_open = None;
                                    this.focus_modal(window, cx);
                                    cx.notify();
                                }
                            });
                        })
                        .detach();
                    let focus = menu.focus_handle(cx);
                    window.defer(cx, move |window, cx| focus.focus(window, cx));
                    menu
                });
                slot.read(cx).clone()
            });
        div()
            .debug_selector(|| id.to_owned())
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(trigger_label)
            .child(popup)
    }

    fn import_checkbox(&self, cx: &Context<Self>) -> Checkbox {
        self.dialog_checkbox(
            "update-imports",
            tr_static!("dialogs-import-checkbox-update-imports"),
            self.update_imports,
            |this, checked, _, cx| {
                this.update_imports = checked;
                cx.notify();
            },
            cx,
        )
    }

    pub(crate) fn dialog_checkbox(
        &self,
        id: &'static str,
        label: &'static str,
        checked: bool,
        change: impl Fn(&mut Self, bool, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Checkbox {
        let change = Rc::new(change);
        let shortcut = change.clone();
        let p = self.palette;
        let line_height = rems(1.25);
        let indicator = div()
            .size(rems(1.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .border_1()
            .border_color(if checked { p.accent } else { p.checkbox_border })
            .when(checked, |s| {
                s.bg(p.accent)
                    .child(icon(IconName::Check, p.accent_fg).size(rems(0.75)))
            });
        let focus_border = component::Theme::global(cx).colors.ring;
        Checkbox::new(id)
            .accessibility_label(label)
            .flex()
            .items_start()
            .gap_2()
            .text_sm()
            .line_height(line_height)
            .px(px(3.))
            .py(px(1.))
            .rounded(px(4.))
            .border_1()
            .border_color(p.accent.opacity(0.))
            .focus_visible(move |s| s.border_color(focus_border))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            // Center on the first line even when the label wraps.
            .child(
                div()
                    .flex()
                    .items_center()
                    .h(line_height)
                    .flex_shrink_0()
                    .child(indicator),
            )
            .child(div().flex_1().min_w_0().child(self.mnemonics.label(
                label.into(),
                Rc::new(move |this, window, cx| shortcut(this, !checked, window, cx)),
            )))
            .checked(checked)
            .on_change({
                let view = cx.weak_entity();
                move |value, _, window, cx| {
                    window.prevent_default();
                    let _ = view.update(cx, |this, cx| {
                        change(this, value == CheckboxState::Checked, window, cx)
                    });
                }
            })
    }

    pub(crate) fn render_path_input(&self, field: Input, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let mut field = div().relative().flex().flex_col().min_w_0().child(
            div()
                .id("destination-completion-input")
                .child(field)
                .on_click(cx.listener(|this, _, window, cx| {
                    if this.path_input.as_ref().is_some_and(|input| !input.open) {
                        this.refresh_path_suggestions(true, false, window, cx);
                    }
                })),
        );
        if let Some(input) = &self.path_input
            && input.visible()
        {
            let header = |title| {
                text(title)
                    .px(px(6.))
                    .py(px(3.))
                    .text_size(px(11.))
                    .text_color(p.muted)
            };
            let mut list = div()
                .id("path-suggestions")
                .absolute()
                .top(relative(1.))
                .left_0()
                .right_0()
                .shadow_lg()
                .occlude()
                .role(Role::ListBox)
                .max_h(px(164.))
                .overflow_y_scroll()
                .track_scroll(&input.scroll)
                .border_1()
                .border_color(p.inactive_outline())
                .rounded(px(4.))
                .bg(p.dropdown_bg);
            let history = input.history.iter().map(|entry| {
                let name = input
                    .resolve(&entry.value)
                    .map(|p| p.label())
                    .unwrap_or_default();
                (entry.value.clone(), name, entry.folder())
            });
            let suggestions = input.paths.iter().map(|entry| {
                let name = entry.label.trim_end_matches(std::path::is_separator);
                (entry.label.clone(), name.to_owned(), entry.folder)
            });
            for (i, (label, name, folder)) in history.chain(suggestions).enumerate() {
                if i == 0 && !input.history.is_empty() {
                    list = list.child(header(tr_static!("dialogs-render-path-input-history")));
                }
                if i == input.history.len() {
                    list = list.child(header(
                        if input.mode == crate::path_input::PathMode::Directory {
                            tr_static!("dialogs-render-path-input-folders")
                        } else {
                            tr_static!("dialogs-render-path-input-files-and-folders")
                        },
                    ));
                }
                list =
                    list.child(
                        div()
                            .id(("destination-suggestion", i))
                            .role(Role::ListBoxOption)
                            .aria_label(label.clone())
                            .aria_selected(input.cursor == Some(i))
                            .px(px(8.))
                            .py(px(2.))
                            .border_l_2()
                            .border_color(p.accent.opacity(0.))
                            .when(input.cursor == Some(i), |s| {
                                s.bg(p.selected).border_color(p.accent)
                            })
                            .hover(move |s| s.bg(p.selected))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap(px(7.))
                            .child(self.entry_icon(
                                &name,
                                if folder {
                                    IconKind::Folder
                                } else {
                                    IconKind::File
                                },
                                16.,
                            ))
                            .child(
                                div()
                                    .min_w_0()
                                    .text_ellipsis()
                                    .child(crate::display_name::display_name(&label).into_owned()),
                            )
                            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.accept_path_suggestion(i, w, cx)
                            })),
                    );
            }
            field = field.child(deferred(list).with_priority(base::POPUP_PRIORITY));
        }
        field
    }

    fn render_transfer_options(
        &self,
        kind: OperationKind,
        sources: &[Location],
        cx: &Context<Self>,
    ) -> Div {
        let p = self.palette;
        let value = self.dialog_input.read(cx).value();
        let target = self.path_input.as_ref().and_then(|input| {
            input
                .resolve(&crate::path_input::expand_variables(value.trim()))
                .ok()
        });
        let virtual_target = target
            .as_ref()
            .filter(|d| !self.copy_multiple && d.local().is_none());
        let moving = matches!(kind, OperationKind::Move);
        let local = matches!(kind, OperationKind::Copy | OperationKind::Move)
            && virtual_target.is_none()
            && sources.iter().all(|source| source.local().is_some());
        for label in [
            tr_static!("dialogs-render-transfer-options-symbolic-links"),
            tr_static!("dialogs-render-transfer-options-multiple-destinations"),
            tr_static!("dialogs-render-transfer-options-also-ask-about-read-only-files"),
            tr_static!("dialogs-render-transfer-options-copy-permissions"),
            tr_static!("dialogs-render-transfer-options-copy-extended-attributes"),
            tr_static!("dialogs-render-transfer-options-disable-write-cache"),
            tr_static!("dialogs-render-transfer-options-produce-sparse-files"),
            tr_static!("dialogs-render-transfer-options-use-copy-on-write-if-possible"),
            tr_static!("dialogs-render-transfer-options-use-file-filter"),
            tr_static!("dialogs-render-transfer-options-file-filter"),
        ] {
            self.mnemonics.reserve(label);
        }
        let options = if moving {
            &self.move_options
        } else {
            &self.copy_options
        };
        let choices = [
            (
                tr_static!("dialogs-render-transfer-options-ask"),
                ConflictPolicy::Ask,
            ),
            (
                tr_static!("dialogs-render-transfer-options-overwrite"),
                ConflictPolicy::Overwrite,
            ),
            (
                tr_static!("dialogs-render-transfer-options-skip"),
                ConflictPolicy::Skip,
            ),
            (
                tr_static!("dialogs-render-transfer-options-rename"),
                ConflictPolicy::Rename,
            ),
            (
                tr_static!("dialogs-render-transfer-options-append"),
                ConflictPolicy::Append,
            ),
            (
                tr_static!("dialogs-render-transfer-options-resume"),
                ConflictPolicy::Resume,
            ),
            (
                tr_static!("dialogs-render-transfer-options-only-newer-files"),
                ConflictPolicy::OnlyNewer,
            ),
        ]
        .into_iter()
        .filter(|(_, policy)| self.transfer_supports_policy(kind, sources, virtual_target, *policy))
        .collect();
        let mut form = div().flex().flex_col().gap(px(10.))
            .child(div().flex().flex_col().gap(px(4.))
                .child(self.input_label(tr_static!("dialogs-render-transfer-options-destination"), &self.dialog_input, cx).text_color(p.muted))
                .child(self.render_path_input(Input::new(&self.dialog_input).aria_label(tr_static!("dialogs-render-transfer-options-destination")),cx))
                .when(self.copy_multiple, |s| s.child(text(tr_static!("dialogs-render-transfer-options-separate-paths-with-commas-or-semicolons"))
                    .text_color(p.muted).text_size(px(12.))))
            )
            .child(self.dialog_dropdown("transfer-policy", tr_static!("dialogs-render-transfer-options-existing-files"), options.conflict_policy, choices,
                |this, policy| this.dialog_transfer_options_mut().conflict_policy = policy, cx));
        let quarantine = cfg!(target_os = "macos") && virtual_target.is_none() && !moving;
        self.mnemonics.reserve(tr_static!(
            "dialogs-render-transfer-options-remove-quarantine-from-copies"
        ));
        if !local && !quarantine {
            return form;
        }
        if moving && local {
            form = form.child(
                text(tr_static!(
                    "dialogs-render-transfer-options-copy-options-apply-when-moving-between"
                ))
                .text_color(p.muted)
                .text_size(px(12.)),
            );
        }
        if local && !moving {
            form = form.child(self.dialog_dropdown(
                "copy-symlinks",
                tr_static!("dialogs-render-transfer-options-symbolic-links"),
                options.symlink_mode,
                vec![
                    (
                        tr_static!("dialogs-render-transfer-options-always-copy-link"),
                        SymlinkMode::AlwaysLink,
                    ),
                    (
                        tr_static!("dialogs-render-transfer-options-smart"),
                        SymlinkMode::Smart,
                    ),
                    (
                        tr_static!("dialogs-render-transfer-options-always-copy-target"),
                        SymlinkMode::AlwaysTarget,
                    ),
                ],
                |this, mode| this.dialog_transfer_options_mut().symlink_mode = mode,
                cx,
            ));
            if options.symlink_mode == SymlinkMode::Smart {
                form = form.child(
                    text(tr_static!(
                        "dialogs-render-transfer-options-keep-links-within-the-selection-and"
                    ))
                    .text_color(p.muted)
                    .text_size(px(12.)),
                );
            }
        }
        form.child(
            div()
                .flex()
                .gap(px(24.))
                .border_t_1()
                .border_color(p.inactive_outline())
                .pt(px(10.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .gap(px(7.))
                        .when(local && moving, |s| s.child(self.import_checkbox(cx)))
                        .when(local && !moving, |s| {
                            s.child(self.dialog_checkbox(
                                "copy-multiple",
                                tr_static!("dialogs-render-transfer-options-multiple-destinations"),
                                self.copy_multiple,
                                |this, checked, window, cx| {
                                    this.set_copy_multiple(checked, window, cx);
                                },
                                cx,
                            ))
                        })
                        .when(local, |s| {
                            s.child(self.dialog_checkbox(
                                "copy-read-only",
                                tr_static!("dialogs-render-transfer-options-also-ask-about-read-only-files"),
                                options.ask_read_only,
                                |this, checked, _, cx| {
                                    this.dialog_transfer_options_mut().ask_read_only = checked;
                                    cx.notify();
                                },
                                cx,
                            ))
                        })
                        .when(local && cfg!(unix), |s| {
                            s.child(self.dialog_checkbox(
                                "copy-permissions",
                                tr_static!("dialogs-render-transfer-options-copy-permissions"),
                                options.copy_permissions,
                                |this, checked, _, cx| {
                                    this.dialog_transfer_options_mut().copy_permissions = checked;
                                    cx.notify();
                                },
                                cx,
                            ))
                        })
                        .when(local && cfg!(unix), |s| {
                            s.child(self.dialog_checkbox(
                                "copy-xattrs",
                                tr_static!("dialogs-render-transfer-options-copy-extended-attributes"),
                                options.copy_xattrs,
                                |this, checked, _, cx| {
                                    this.dialog_transfer_options_mut().copy_xattrs = checked;
                                    cx.notify();
                                },
                                cx,
                            ))
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .gap(px(7.))
                        .when(local && cfg!(target_os = "macos"), |s| {
                            s.child(self.dialog_checkbox(
                                "copy-write-cache",
                                tr_static!("dialogs-render-transfer-options-disable-write-cache"),
                                options.disable_write_cache,
                                |this, checked, _, cx| {
                                    this.dialog_transfer_options_mut().disable_write_cache =
                                        checked;
                                    cx.notify();
                                },
                                cx,
                            ))
                        })
                        .when(local && cfg!(unix), |s| {
                            s.child(self.dialog_checkbox(
                                "copy-sparse",
                                tr_static!("dialogs-render-transfer-options-produce-sparse-files"),
                                options.sparse_files,
                                |this, checked, _, cx| {
                                    this.dialog_transfer_options_mut().sparse_files = checked;
                                    cx.notify();
                                },
                                cx,
                            ))
                        })
                        .when(
                            local && cfg!(any(target_os = "macos", target_os = "linux")),
                            |s| {
                                s.child(self.dialog_checkbox(
                                    "copy-cow",
                                    tr_static!("dialogs-render-transfer-options-use-copy-on-write-if-possible"),
                                    options.use_cow,
                                    |this, checked, _, cx| {
                                        this.dialog_transfer_options_mut().use_cow = checked;
                                        cx.notify();
                                    },
                                    cx,
                                ))
                            },
                        )
                        .when(local && !moving, |s| {
                            s.child(self.dialog_checkbox(
                                "copy-filter-enabled",
                                tr_static!("dialogs-render-transfer-options-use-file-filter"),
                                self.copy_use_filter,
                                |this, checked, _, cx| {
                                    this.copy_use_filter = checked;
                                    cx.notify();
                                },
                                cx,
                            ))
                        })
                        .when(quarantine, |s| {
                            s.child(self.dialog_checkbox(
                                "copy-remove-quarantine",
                                tr_static!("dialogs-render-transfer-options-remove-quarantine-from-copies"),
                                options.remove_quarantine,
                                |this, checked, _, cx| {
                                    this.dialog_transfer_options_mut().remove_quarantine = checked;
                                    cx.notify();
                                },
                                cx,
                            ))
                        }),
                ),
        )
        .when(local && !moving && self.copy_use_filter, |s| {
            s.child(self.input_label(tr_static!("dialogs-render-transfer-options-file-filter"), &self.copy_filter, cx))
                .child(Input::new(&self.copy_filter).aria_label(tr_static!("dialogs-render-transfer-options-file-filter")))
        })
    }

    fn dialog_close(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let p = self.palette;
        div()
            .id("close-modal")
            .role(Role::Button)
            .aria_label(tr_static!("dialogs-dialog-close-close"))
            .cursor_pointer()
            .w(px(42.))
            .min_h(px(38.))
            .self_stretch()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded_tr(px(6.))
            .hover(move |s| s.bg(p.selected))
            .child(icon(IconName::Close, p.fg).size(px(16.)))
            .on_click(cx.listener(|this, _, window, cx| this.dismiss(window, cx)))
    }

    fn dialog_actions(&self, actions: Div) -> Div {
        div()
            .flex_shrink_0()
            .border_t_1()
            .border_color(self.palette.inactive_outline())
            .px(px(20.))
            .py(px(12.))
            .child(actions)
    }

    fn command_row(
        &self,
        index: usize,
        command: &(String, String, &'static str),
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let (id, title, source) = command.clone();
        let selected = index == self.palette_cursor;
        let p = self.palette;
        div().h(COMMAND_ROW_HEIGHT).child(
            div()
                .id(("command", index))
                .role(Role::Button)
                .aria_label(title.clone())
                .flex()
                .items_center()
                .h(px(32.))
                .px(px(8.))
                .rounded(px(3.))
                .when(selected, |s| {
                    s.bg(p.selected)
                        .when_some(p.selected_fg, |style, fg| style.text_color(fg))
                })
                .cursor_pointer()
                .hover(move |s| s.bg(p.selected))
                .gap(px(8.))
                .child(text(title).min_w_0().flex_1())
                .map(|row| {
                    if let Some(binding) = self.palette_bindings.get(&id) {
                        row.child(crate::keystrokes::shortcut_keycaps(
                            binding,
                            cx.platform_info().os,
                            p,
                        ))
                    } else if !source.is_empty() {
                        row.child(text(source).text_size(px(11.)).text_color(if selected {
                            p.selected_fg.unwrap_or(p.accent)
                        } else {
                            p.accent
                        }))
                    } else {
                        row
                    }
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.run_palette_command(&id, window, cx);
                })),
        )
    }

    pub(crate) fn market_page(&self, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let content = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .p(px(10.))
            .child(self.render_marketplace(cx));
        self.mnemonics
            .reserve(tr_static!("dialogs-market-page-extension-tools"));
        self.mnemonics
            .reserve(tr_static!("dialogs-market-page-install-from-file"));
        let install_vsix = if !self.market.operations.busy() {
            self.button(
                "install-vsix",
                tr_static!("dialogs-market-page-install-from-file"),
                |this, window, cx| this.choose_vsix(window, cx),
                cx,
            )
            .into_any_element()
        } else if self.market.operations.local_package() {
            text(tr_static!("dialogs-market-page-installing-vsix"))
                .text_color(p.muted)
                .into_any_element()
        } else {
            text(tr_static!(
                "dialogs-market-page-another-installation-is-running"
            ))
            .text_color(p.muted)
            .into_any_element()
        };
        let content = content.when_some(self.market.vsix_result.as_ref(), |content, result| {
            content.child(match result {
                Ok(message) => text(message.clone()).text_color(p.accent),
                Err(message) => text(message.clone()).text_color(p.error),
            })
        });
        let actions = div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .child(install_vsix)
            .child(self.button(
                "extension-tools",
                tr_static!("dialogs-market-page-extension-tools"),
                |this, window, cx| this.show_modal(Modal::ExtensionTools, window, cx),
                cx,
            ));
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(content)
            .child(self.dialog_actions(actions))
            .into_any_element()
    }

    pub(super) fn render_modal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let Some(modal) = &self.modal else {
            return div().into_any_element();
        };
        if let Modal::PanelMenu(menu) = modal {
            return self.render_panel_menu(menu, window, cx);
        }
        let (title, description) = match modal {
            Modal::Timeline(view) => (view.title(), String::new()),
            Modal::WorkspaceTrust { .. } => (
                tr_static!("dialogs-render-modal-workspace-trust").into(),
                String::new(),
            ),
            Modal::Prompt {
                title, description, ..
            } => (title.clone(), description.clone()),
            Modal::Toolbar(_) => (
                tr_static!("dialogs-render-modal-customize-toolbar").into(),
                String::new(),
            ),
            Modal::Palette => (
                tr_static!("dialogs-render-modal-commands").into(),
                String::new(),
            ),
            Modal::CreateArchive(dialog) => (
                tr_static!("dialogs-render-modal-create-archive").into(),
                crate::tr!("transfer-count", count = dialog.selection_count()),
            ),
            Modal::SshPrompt { request, .. } => (
                if request.confirm {
                    tr_static!("ssh-verify")
                } else {
                    tr_static!("ssh-authenticate")
                }
                .into(),
                request.destination.clone(),
            ),
            Modal::ArchivePassword { request, .. } => (
                tr_static!("dialogs-render-modal-unlock-archive").into(),
                if request.member.as_os_str().is_empty() {
                    request.archive.clone()
                } else {
                    format!("{}\n{}", request.archive, request.member.display())
                },
            ),
            Modal::ExtensionPrompt(form) => (form.heading(), String::new()),
            Modal::QuickPick { request, .. } => (
                request
                    .title
                    .clone()
                    .unwrap_or_else(|| tr_static!("dialogs-render-modal-select-an-option").into()),
                request.place_holder.clone().unwrap_or_default(),
            ),
            Modal::PanelMenu(_) => unreachable!(),
            Modal::RemoteConnections { form, .. } => (
                match form {
                    Some(form) => form.title(),
                    None => tr_static!("dialogs-render-modal-remote-connections"),
                }
                .into(),
                String::new(),
            ),
            Modal::ExtensionTools => (
                tr_static!("dialogs-render-modal-extension-tools").into(),
                String::new(),
            ),
            Modal::NodeRuntime => (
                tr_static!("dialogs-render-modal-node-js-runtimes").into(),
                String::new(),
            ),
            Modal::InstallExtensionPackage(path) => (
                tr_static!("dialogs-render-modal-install-this-extension-in-dotdir").into(),
                format!(
                    "{}\n\n{}",
                    crate::display_name::display_name(&path.to_string_lossy()),
                    self.runtime_install_hint()
                ),
            ),
            Modal::ExtensionLogs => (
                tr_static!("dialogs-render-modal-extension-logs").into(),
                String::new(),
            ),
            Modal::FileGroup(f) => (
                crate::tr!("dialogs-render-modal-group", name = f.action().to_string()),
                String::new(),
            ),
            Modal::Search => (
                if self.find.replace {
                    tr_static!("dialogs-render-modal-replace-in-files")
                } else {
                    tr_static!("dialogs-render-modal-find-in-files")
                }
                .into(),
                String::new(),
            ),
            Modal::ExternalChange {
                id,
                target,
                observed,
            } => {
                let question = if observed.is_none() {
                    tr_static!("dialogs-render-modal-the-file-was-removed-by-an")
                } else if self.documents.get(id).is_some_and(|d| &d.path != target) {
                    tr_static!("dialogs-render-modal-the-destination-already-exists-replace-it")
                } else {
                    tr_static!("dialogs-render-modal-the-file-was-changed-by-an")
                };
                (
                    tr_static!("dialogs-render-modal-editor").into(),
                    format!("{question}\n{}", target.display()),
                )
            }
            #[cfg(windows)]
            Modal::DeleteLocked {
                path,
                message,
                lockers,
                confirm,
                ..
            } => {
                if let Some(locker) = confirm.and_then(|index| lockers.get(index)) {
                    (
                        tr_static!("dialogs-render-modal-force-quit-this-process").into(),
                        crate::tr!(
                            "dialogs-render-modal-pid-unsaved-work-in-this-process",
                            name = (locker
                                .image
                                .as_deref()
                                .unwrap_or(tr_static!("dialogs-render-modal-unknown-process")))
                            .to_string(),
                            pid = locker.pid.to_string(),
                            path = path.display().to_string()
                        ),
                    )
                } else {
                    (
                        tr_static!("dialogs-render-modal-item-is-in-use").into(),
                        format!("{}\n{message}", path.display()),
                    )
                }
            }
            Modal::Conflict {
                source,
                destination,
                ..
            } => (
                tr_static!("dialogs-render-modal-file-already-exists").into(),
                format!("{}\n→ {}", source.display(), destination.display()),
            ),
        };
        let frame = div()
            .id("modal-frame")
            .track_focus(&self.modal_focus)
            .key_context("Modal")
            .role(Role::Dialog)
            .aria_label(title.clone())
            .tab_group()
            .flex()
            .flex_col()
            .w(px(if matches!(modal, Modal::Toolbar(_)) {
                760.
            } else if matches!(modal, Modal::WorkspaceTrust { .. } | Modal::Search) {
                800.
            } else {
                620.
            }))
            .max_w(relative(0.9))
            .max_h(relative(0.82))
            .when(matches!(modal, Modal::Toolbar(_)), |s| s.h(px(570.)))
            .rounded(px(7.))
            .bg(p.bg)
            .border_1()
            .border_color(p.inactive_outline())
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .pl(px(20.))
                    .border_b_1()
                    .border_color(p.inactive_outline())
                    .child(
                        text(title)
                            .py(px(9.))
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .flex_1(),
                    )
                    .when_some(
                        if let Modal::ExtensionPrompt(f) = modal {
                            Some(f.as_ref())
                        } else {
                            None
                        },
                        |heading, f| {
                            heading.children(
                                f.state
                                    .buttons
                                    .iter()
                                    .filter(|b| b.location.unwrap_or(1) == 1)
                                    .map(|b| self.prompt_button(b, None, cx)),
                            )
                        },
                    )
                    .child(self.dialog_close(cx)),
            );
        let mut footer: Option<Div> = None;
        let viewport = div()
            .id("modal-content")
            .min_h_0()
            .overflow_y_scroll()
            .when(matches!(modal, Modal::Toolbar(_)), |s| s.flex_1())
            .px(px(20.))
            .py(px(16.))
            .flex()
            .flex_col();
        let mut content = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .when(matches!(modal, Modal::Toolbar(_)), |s| s.flex_1().min_h_0())
            .when(!matches!(modal, Modal::Toolbar(_)), |s| s.flex_shrink_0());

        if !description.is_empty() {
            content = content.child(
                div()
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(crate::display_name::sanitize_label(&description).into_owned()),
            );
        }
        match modal {
            Modal::Timeline(view) => {
                content = content.child(view.render(self, window, cx));
            }
            Modal::WorkspaceTrust {
                folder,
                trust_parent,
                expanded,
            } => {
                content = content.child(self.render_workspace_trust(
                    folder.as_deref(),
                    *trust_parent,
                    *expanded,
                    &mut footer,
                    window,
                    cx,
                ));
            }
            Modal::PanelMenu(_) => unreachable!(),
            Modal::SshPrompt {
                request,
                input,
                remember,
            } => {
                if request.confirm {
                    content = content.child(
                        div()
                            .text_color(p.accent)
                            .child(tr_static!("ssh-verify-help")),
                    );
                }
                if request.retry {
                    content =
                        content.child(div().text_color(p.error).child(tr_static!("ssh-retry")));
                }
                content = content.child(div().text_size(px(13.)).child(request.message.clone()));
                if !request.confirm {
                    content = content.child(Input::new(input).aria_label(tr_static!("ssh-answer")));
                }
                if request.password {
                    content = content.child(self.dialog_checkbox(
                        "remember-ssh",
                        tr_static!("ssh-remember"),
                        *remember,
                        |this, checked, _, cx| {
                            if let Some(Modal::SshPrompt { remember, .. }) = &mut this.modal {
                                *remember = checked;
                            }
                            cx.notify();
                        },
                        cx,
                    ));
                }
                footer = Some(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(self.button(
                            "ssh-cancel",
                            tr_static!("dialogs-render-modal-cancel"),
                            |this, w, cx| this.dismiss(w, cx),
                            cx,
                        ))
                        .child(self.primary_button(
                            "ssh-submit",
                            if request.confirm {
                                tr_static!("ssh-trust")
                            } else {
                                tr_static!("ssh-continue")
                            },
                            |this, w, cx| this.accept_modal(w, cx),
                            cx,
                        )),
                );
            }
            Modal::ArchivePassword { request, input } => {
                if request.incorrect {
                    content = content.child(
                        text(tr_static!(
                            "dialogs-render-modal-incorrect-password-try-again"
                        ))
                        .text_color(p.error),
                    );
                }
                content = content
                    .child(self.input_label(
                        tr_static!("dialogs-render-modal-archive-password"),
                        input,
                        cx,
                    ))
                    .child(
                        Input::new(input)
                            .aria_label(tr_static!("dialogs-render-modal-archive-password")),
                    );
                footer = Some(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .when(request.skip.is_some(), |bar| {
                            let mut bar = bar;
                            for (id, label, all) in [
                                (
                                    "skip-password",
                                    tr_static!("dialogs-render-modal-skip-archive"),
                                    false,
                                ),
                                (
                                    "skip-all-passwords",
                                    tr_static!("dialogs-render-modal-skip-all-locked"),
                                    true,
                                ),
                            ] {
                                bar = bar.child(self.button(
                                    id,
                                    label,
                                    move |this, w, cx| {
                                        if let Some(Modal::ArchivePassword { request, input }) =
                                            this.modal.take()
                                        {
                                            if let Some(skip) = request.skip {
                                                skip.skip(&request.archive, all)
                                            }
                                            input.update(cx, |s, cx| s.set_value("", w, cx));
                                            this.focus_pane(this.active, w, cx);
                                            cx.notify();
                                        }
                                    },
                                    cx,
                                ));
                            }
                            bar
                        })
                        .child(self.button(
                            "password-cancel",
                            tr_static!("dialogs-render-modal-cancel"),
                            |this, window, cx| this.dismiss(window, cx),
                            cx,
                        ))
                        .child(self.primary_button(
                            "password-unlock",
                            tr_static!("dialogs-render-modal-unlock"),
                            |this, window, cx| this.accept_modal(window, cx),
                            cx,
                        )),
                );
            }
            Modal::CreateArchive(dialog) => {
                use crate::app::ArchiveOption;
                use dotdir_archive_api::OptionKind;

                for format in crate::archive_formats::ARCHIVE_FORMATS.creators() {
                    let schema = format.creation().unwrap();
                    for field in schema.fields {
                        match &field.kind {
                            OptionKind::Choice(choices) => {
                                for choice in *choices {
                                    self.mnemonics.reserve(choice.label);
                                }
                            }
                            _ => self.mnemonics.reserve(field.label),
                        }
                    }
                }
                let mut formats = div().flex().flex_wrap().gap(px(6.));
                for format in crate::archive_formats::ARCHIVE_FORMATS.creators() {
                    let selected = dialog.format.info().id == format.info().id;
                    formats = formats.child(
                        self.button(
                            format.info().id,
                            format.creation().unwrap().name,
                            move |this, window, cx| this.select_archive_format(format, window, cx),
                            cx,
                        )
                        .when(selected, |button| button.border_color(p.accent)),
                    );
                }
                content = content
                    .child(text(tr_static!("dialogs-render-modal-format")))
                    .child(formats)
                    .child(self.input_label(
                        tr_static!("dialogs-render-modal-output-file"),
                        &self.dialog_input,
                        cx,
                    ))
                    .child(
                        Input::new(&self.dialog_input)
                            .aria_label(tr_static!("dialogs-render-modal-output-file")),
                    );
                let schema = dialog.format.creation().unwrap();
                for (index, (field, value)) in schema.fields.iter().zip(&dialog.options).enumerate()
                {
                    match (value, &field.kind) {
                        (ArchiveOption::Choice(selected), OptionKind::Choice(choices)) => {
                            content = content.child(text(field.label));
                            let mut buttons = div().flex().flex_wrap().gap(px(6.));
                            for choice in *choices {
                                let value = choice.value;
                                buttons = buttons.child(
                                    self.button(
                                        SharedString::from(format!("archive-{}-{value}", field.id)),
                                        choice.label,
                                        move |this, window, cx| {
                                            this.select_archive_option(index, value, window, cx)
                                        },
                                        cx,
                                    )
                                    .when(*selected == value, |button| {
                                        button.border_color(p.accent)
                                    }),
                                );
                            }
                            content = content.child(buttons);
                        }
                        (ArchiveOption::Text(input), _) => {
                            content = content
                                .child(self.input_label(field.label, input, cx))
                                .child(Input::new(input).aria_label(field.label));
                        }
                        _ => {}
                    }
                }
                footer = Some(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(self.button(
                            "cancel",
                            tr_static!("dialogs-render-modal-cancel"),
                            |this, window, cx| this.dismiss(window, cx),
                            cx,
                        ))
                        .child(self.primary_button(
                            "create",
                            tr_static!("dialogs-render-modal-create-archive"),
                            |this, window, cx| this.accept_modal(window, cx),
                            cx,
                        )),
                );
            }
            Modal::Toolbar(draft) => {
                content = content.child(self.toolbar_editor(&mut footer, draft, cx));
            }
            Modal::Palette => {
                content = content
                    .child(self.input_label(
                        tr_static!("dialogs-render-modal-search"),
                        &self.dialog_input,
                        cx,
                    ))
                    .child(Input::new(&self.dialog_input));
                let commands = self.filtered_commands(window, cx);
                self.palette_cursor = self.palette_cursor.min(commands.len().saturating_sub(1));
                let count = commands.len();
                if count == 0 {
                    content = content.child(
                        text(tr_static!("dialogs-render-modal-no-available-commands"))
                            .text_color(p.muted),
                    );
                } else {
                    let view = cx.entity();
                    content = content.child(
                        uniform_list("palette-commands", count, move |range, _, cx| {
                            view.update(cx, |this, cx| {
                                range
                                    .map(|index| this.command_row(index, &commands[index], cx))
                                    .collect()
                            })
                        })
                        .track_scroll(&self.command_scroll)
                        .h(COMMAND_ROW_HEIGHT * count.min(COMMAND_ROWS) as f32)
                        .flex_shrink_0(),
                    );
                }
            }
            Modal::ExtensionPrompt(form) => {
                content = content.child(self.prompt_content(&mut footer, form, cx))
            }
            Modal::QuickPick { request, action } => {
                let label = if matches!(action, crate::app::QuickPickAction::Arguments(_)) {
                    tr_static!("command-arguments-label")
                } else {
                    tr_static!("dialogs-render-modal-search")
                };
                content = content
                    .child(self.input_label(label, &self.dialog_input, cx))
                    .child(Input::new(&self.dialog_input));
                let indices = action.matches(request, &self.dialog_input.read(cx).value());
                self.palette_cursor = self.palette_cursor.min(indices.len().saturating_sub(1));
                let start = self
                    .palette_cursor
                    .saturating_sub(PICKER_ROWS - 2)
                    .min(indices.len().saturating_sub(PICKER_ROWS));
                let mut list = div().flex().flex_col().gap(px(2.));
                if indices.is_empty() {
                    list = list.child(text(action.empty_message()).text_color(p.muted));
                }
                for (cursor, &index) in indices.iter().enumerate().skip(start).take(PICKER_ROWS) {
                    let group_start = cursor.checked_sub(1).map_or(0, |prev| indices[prev] + 1);
                    if let Some(separator) = request.items[group_start..index]
                        .iter()
                        .rev()
                        .find(|item| item.separator)
                    {
                        list = list.child(
                            div()
                                .border_t_1()
                                .border_color(p.inactive_outline())
                                .px(px(8.))
                                .text_size(px(11.))
                                .text_color(p.muted)
                                .child(separator.label.clone()),
                        );
                    }
                    let item = &request.items[index];
                    let mut heading = div().flex().items_center().gap(px(8.)).child(
                        action
                            .styled_symbol(index, cx)
                            .map(|s| s.into_any_element())
                            .unwrap_or_else(|| text(item.label.clone()).into_any_element()),
                    );
                    if let Some(description) = &item.description {
                        heading = heading.child(text(description.clone()).text_color(p.muted));
                    }
                    let mut row = div()
                        .id(("quick-pick", index))
                        .role(Role::Button)
                        .aria_label(item.label.clone())
                        .flex()
                        .flex_col()
                        .px(px(8.))
                        .py(px(6.))
                        .rounded(px(3.))
                        .when(cursor == self.palette_cursor, |s| {
                            s.bg(p.selected)
                                .when_some(p.selected_fg, |style, fg| style.text_color(fg))
                        })
                        .cursor_pointer()
                        .hover(move |s| s.bg(p.selected))
                        .child(heading)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.accept_quick_pick(index, window, cx);
                        }));
                    if let Some(detail) = &item.detail {
                        row =
                            row.child(text(detail.clone()).text_size(px(11.)).text_color(p.muted));
                    }
                    list = list.child(row);
                }
                content = content.child(list);
            }
            Modal::Prompt { kind, .. } => {
                if let PromptKind::Transfer { kind, sources } = kind {
                    content = content.child(self.render_transfer_options(*kind, sources, cx));
                } else if let PromptKind::EditCell(_, input) = kind {
                    content = content.child(
                        Textarea::new(input)
                            .aria_label(tr_static!("dialogs-render-modal-cell-source"))
                            .bg(p.input)
                            .rounded_md()
                            .p_2(),
                    );
                } else {
                    let label = match kind {
                        PromptKind::SaveCollection | PromptKind::ForgetCollection(..) => {
                            Some(tr_static!("dialogs-render-modal-collection-name"))
                        }
                        PromptKind::SaveAs(_) | PromptKind::NewFile(_) => {
                            Some(tr_static!("dialogs-render-modal-filename"))
                        }
                        PromptKind::IconTheme | PromptKind::ColorTheme => {
                            Some(tr_static!("dialogs-render-modal-theme-path"))
                        }
                        PromptKind::ZedSource => Some(tr_static!("zed-import-location")),
                        PromptKind::Location => Some(tr_static!("dialogs-render-modal-location")),
                        PromptKind::SaveAlias(_) => {
                            Some(tr_static!("dialogs-render-modal-bookmark-name"))
                        }
                        PromptKind::Mkdir(_) => {
                            Some(tr_static!("dialogs-render-modal-folder-name"))
                        }
                        PromptKind::Rename(_) | PromptKind::RenameSymbol { .. } => {
                            Some(tr_static!("dialogs-render-modal-new-name"))
                        }
                        PromptKind::ArchiveCache => {
                            Some(tr_static!("dialogs-render-modal-minutes"))
                        }
                        PromptKind::SshForward(_) => Some(tr_static!("ssh-forward-ports")),
                        PromptKind::RemoteArchiveCache => {
                            Some(tr_static!("dialogs-render-modal-megabytes"))
                        }
                        _ => None,
                    };
                    if let Some(label) = label {
                        let mut field = Input::new(&self.dialog_input).aria_label(label);
                        if matches!(kind, PromptKind::Mkdir(_) | PromptKind::NewFile(_)) {
                            let folder = matches!(kind, PromptKind::Mkdir(_));
                            let value = self.dialog_input.read(cx).value();
                            let (_, name) = crate::path_input::last_destination(
                                &value,
                                folder && self.mkdir_multiple,
                            );
                            let name = std::path::Path::new(&name)
                                .file_name()
                                .and_then(OsStr::to_str)
                                .unwrap_or_default();
                            field = field.prefix(self.entry_icon(
                                name,
                                if folder {
                                    IconKind::Folder
                                } else {
                                    IconKind::File
                                },
                                16.,
                            ));
                        }
                        content = content
                            .child(self.input_label(label, &self.dialog_input, cx))
                            .child(
                                if matches!(
                                    kind,
                                    PromptKind::Location
                                        | PromptKind::Mkdir(_)
                                        | PromptKind::NewFile(_)
                                ) {
                                    self.render_path_input(field, cx).into_any_element()
                                } else {
                                    field.into_any_element()
                                },
                            );
                    }
                }
                if matches!(kind, PromptKind::Rename(_)) {
                    content = content.child(self.import_checkbox(cx));
                }
                if matches!(kind, PromptKind::Mkdir(_)) {
                    content = content
                        .child(self.dialog_checkbox(
                            "mkdir-multiple",
                            tr_static!("dialogs-render-modal-process-multiple-names"),
                            self.mkdir_multiple,
                            |this, checked, _, cx| {
                                this.mkdir_multiple = checked;
                                cx.notify();
                            },
                            cx,
                        ))
                        .when(self.mkdir_multiple, |s| {
                            s.child(
                                text(tr_static!(
                                    "dialogs-render-modal-separate-names-with-commas-or-semicolons"
                                ))
                                .text_color(p.muted)
                                .text_size(px(12.)),
                            )
                        });
                }
                if let PromptKind::OpenExternal { can_skip: true, .. } = kind {
                    content = content.child(self.dialog_checkbox(
                        "skip-run-confirmation",
                        tr_static!("dialogs-render-modal-don-t-ask-again-before-running-programs"),
                        self.skip_run_confirmation,
                        |this, checked, _, cx| {
                            this.skip_run_confirmation = checked;
                            cx.notify();
                        },
                        cx,
                    ));
                }
                let confirm = match kind {
                    PromptKind::RemoveLocal {
                        permanent: true, ..
                    } => tr_static!("dialogs-render-modal-delete-permanently"),
                    PromptKind::RemoveLocal {
                        permanent: false, ..
                    } => tr_static!("dialogs-render-modal-move-to-trash"),
                    PromptKind::DeleteArchive(_) | PromptKind::DeleteRemote(_) => {
                        tr_static!("dialogs-render-modal-delete-entries")
                    }
                    PromptKind::CloseTab { .. } | PromptKind::CloseOtherTabs { .. } => {
                        tr_static!("dialogs-render-modal-discard-changes")
                    }
                    PromptKind::Quit => tr_static!("dialogs-render-modal-close-anyway"),
                    PromptKind::QuitApplication {
                        action: ExitAction::Quit,
                    } => tr_static!("dialogs-render-modal-quit-anyway"),
                    PromptKind::QuitApplication { .. } => {
                        tr_static!("dialogs-render-modal-restart-anyway")
                    }
                    PromptKind::CloseTerminal(_) => tr_static!("dialogs-render-modal-close-anyway"),
                    PromptKind::ZedSource => tr_static!("zed-import-preview"),
                    PromptKind::ZedPreview(p) if p.supported => tr_static!("zed-import-install"),
                    PromptKind::PanelAction(_) => tr_static!("dialogs-render-modal-confirm"),
                    PromptKind::OpenExternal { target, .. } => target.button(),
                    PromptKind::Transfer { .. }
                        if self
                            .path_input
                            .as_ref()
                            .is_some_and(|i| i.mode == crate::path_input::PathMode::File) =>
                    {
                        "Rename/Move"
                    }
                    PromptKind::Transfer { kind, .. } => kind.title(),
                    _ => tr_static!("dialogs-render-modal-ok"),
                };
                footer = Some(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(self.button(
                            "cancel",
                            tr_static!("dialogs-render-modal-cancel"),
                            |this, window, cx| this.dismiss(window, cx),
                            cx,
                        ))
                        .child(self.primary_button(
                            "confirm",
                            confirm,
                            |this, window, cx| this.accept_modal(window, cx),
                            cx,
                        )),
                );
            }
            Modal::RemoteConnections { form, busy } => {
                content = content.child(self.render_remote_connections(
                    &mut footer,
                    form.as_deref(),
                    *busy,
                    cx,
                ));
            }
            Modal::NodeRuntime => {
                content = content.child(self.render_node_dialog(&mut footer, cx));
            }
            Modal::ExtensionTools => {
                content = content.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(8.))
                        .child(self.button(
                            "extension-logs",
                            tr_static!("dialogs-render-modal-extension-logs"),
                            |this, window, cx| {
                                this.extension_log_scroll.scroll_to_bottom();
                                this.show_modal(Modal::ExtensionLogs, window, cx);
                            },
                            cx,
                        ))
                        .child(self.button(
                            "browse-logs",
                            tr_static!("dialogs-render-modal-browse-logs"),
                            |this, window, cx| this.browse_extension_logs(window, cx),
                            cx,
                        ))
                        .child(self.button(
                            "open-dotdir-log",
                            "Open DotDir Log",
                            |this, window, cx| {
                                let path = this
                                    .settings_path
                                    .with_file_name(crate::extension_logs::ERROR_LOG_NAME);
                                this.dismiss_to_workspace(window, cx);
                                this.open_document(this.active, path, true, window, cx);
                            },
                            cx,
                        )),
                );
                content = content.child(self.icon_theme_controls("extension-icons", cx));
                for format in crate::archive_formats::ARCHIVE_FORMATS.iter() {
                    let suffixes = format
                        .suffixes
                        .iter()
                        .map(|suffix| format!(".{suffix}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    content = content.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(8.))
                            .p(px(12.))
                            .border_1()
                            .border_color(p.inactive_outline())
                            .rounded(px(4.))
                            .child(
                                text(format!("{}  {}", format.name, format.version))
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(
                                text(crate::tr!(
                                    "dialogs-render-modal-archive-extension",
                                    suffixes = suffixes.to_string()
                                ))
                                .text_color(p.muted),
                            ),
                    );
                }
                for (title, actions) in [
                    (
                        tr_static!("dialogs-render-modal-temporary-panel"),
                        &[
                            (
                                tr_static!("dialogs-render-modal-new-temporary-panel"),
                                "temp-new",
                            ),
                            (
                                tr_static!("dialogs-render-modal-open-saved-collection"),
                                "temp-open",
                            ),
                            (
                                tr_static!("dialogs-render-modal-send-to-temporary-panel"),
                                "temp-send",
                            ),
                        ][..],
                    ),
                    (
                        crate::bundled::MEDIA.name(),
                        &[(
                            tr_static!("dialogs-render-modal-view-selected-file"),
                            "view",
                        )][..],
                    ),
                ] {
                    let mut row = div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .p(px(12.))
                        .border_1()
                        .border_color(p.inactive_outline())
                        .rounded(px(4.))
                        .child(text(title).font_weight(FontWeight::SEMIBOLD))
                        .child(
                            text(tr_static!("dialogs-render-modal-bundled-extension"))
                                .text_color(p.muted),
                        );
                    for &(label, command) in actions {
                        row = row.child(self.button(
                            SharedString::from(format!("bundled-{command}")),
                            label,
                            move |this, window, cx| {
                                this.dismiss_to_workspace(window, cx);
                                this.run(command, window, cx);
                            },
                            cx,
                        ));
                    }
                    content = content.child(row);
                }
                for e in &self.extensions {
                    let mut row = div()
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .p(px(12.))
                        .border_1()
                        .border_color(p.inactive_outline())
                        .rounded(px(4.))
                        .child(
                            text(format!("{}  {}", e.manifest.name, e.manifest.version))
                                .font_weight(FontWeight::SEMIBOLD),
                        );
                    for c in &e.contributions {
                        if let Some(viewer) = &c.viewer {
                            row = row
                                .child(
                                    text(crate::tr!(
                                        "dialogs-render-modal-file-patterns",
                                        name = c.title.to_string(),
                                        patterns = viewer.patterns.len()
                                    ))
                                    .text_color(p.muted),
                                )
                                .child(self.button(
                                    SharedString::from(format!("viewer-{}", c.id)),
                                    tr_static!("dialogs-render-modal-view-selected-file"),
                                    |this, window, cx| {
                                        this.dismiss_to_workspace(window, cx);
                                        this.run("view", window, cx);
                                    },
                                    cx,
                                ));
                            continue;
                        }
                        let (extension, command, title) =
                            (e.manifest.id.clone(), c.id.clone(), c.title.clone());
                        row = row.child(self.button(
                            SharedString::from(format!("extension-{}", c.id)),
                            c.title.clone(),
                            move |this, window, cx| {
                                this.dismiss_to_workspace(window, cx);
                                this.invoke_extension(
                                    extension.clone(),
                                    command.clone(),
                                    title.clone(),
                                    json!(null),
                                    cx,
                                );
                            },
                            cx,
                        ));
                    }
                    content = content.child(row);
                }
                for extension in self.vscode_extensions.iter() {
                    let id = extension.id.clone();
                    let enabled = self.settings.vscode.enabled(&id);
                    content = content.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.))
                            .p(px(12.))
                            .border_1()
                            .border_color(p.inactive_outline())
                            .rounded(px(4.))
                            .child(
                                div()
                                    .flex_1()
                                    .child(text(format!(
                                        "{}  {}",
                                        extension.title, extension.version
                                    )))
                                    .child(text(format!("VS Code · {id}")).text_color(p.muted)),
                            )
                            .child(self.button(
                                SharedString::from(format!("vscode-extension-{id}")),
                                if enabled {
                                    tr_static!("dialogs-render-modal-disable")
                                } else {
                                    tr_static!("dialogs-render-modal-enable")
                                },
                                move |this, _, cx| this.toggle_vscode_extension(&id, cx),
                                cx,
                            )),
                    );
                }
                for error in &self.extension_errors {
                    content = content.child(text(error.clone()).text_color(p.error));
                }
                footer = Some(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(self.button(
                            "tools-back",
                            tr_static!("dialogs-render-modal-back-to-extensions"),
                            |this, window, cx| this.open_marketplace(window, cx),
                            cx,
                        ))
                        .child(self.button(
                            "reload-extensions",
                            tr_static!("dialogs-render-modal-reload-extensions"),
                            |this, _, cx| {
                                this.reload_shared_extensions(cx);
                            },
                            cx,
                        )),
                );
            }
            Modal::ExtensionLogs => {
                let output = div()
                    .whitespace_normal()
                    .child(SharedString::from(self.extension_logs.snapshot()));
                content = content.child(tr_static!("extension-inspector")).child(
                    div()
                        .id("extension-metrics")
                        .overflow_y_scroll()
                        .max_h(window.viewport_size().height * 0.21)
                        .font_family("Menlo")
                        .text_size(px(11.))
                        .child(SharedString::from(self.extension_report())),
                );
                content = content.child(
                    div()
                        .id("extension-log-output")
                        .track_scroll(&self.extension_log_scroll)
                        .overflow_y_scroll()
                        .h(px(400.))
                        .max_h(window.viewport_size().height * 0.32)
                        .p(px(10.))
                        .border_1()
                        .border_color(p.inactive_outline())
                        .rounded(px(4.))
                        .font_family("Menlo")
                        .text_size(px(11.))
                        .child(output),
                );
                footer = Some(
                    div()
                        .flex()
                        .gap(px(8.))
                        .flex_wrap()
                        .child(self.button(
                            "extension-report",
                            tr_static!("extension-report-copy"),
                            |this, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    this.extension_report(),
                                ))
                            },
                            cx,
                        ))
                        .child(self.button(
                            "diagnostics-reload",
                            tr_static!("dialogs-render-modal-reload-extensions"),
                            |this, _, cx| this.reload_shared_extensions(cx),
                            cx,
                        ))
                        .child(self.button(
                            "diagnostics-bisect",
                            tr_static!("diagnostics-bisect"),
                            |this, w, cx| {
                                this.dismiss(w, cx);
                                this.run("bisect", w, cx);
                            },
                            cx,
                        ))
                        .child(self.button(
                            "extension-log-back",
                            tr_static!("diagnostics-back"),
                            |this, window, cx| this.open_marketplace(window, cx),
                            cx,
                        ))
                        .child(self.button(
                            "copy-extension-log",
                            tr_static!("diagnostics-copy-logs"),
                            |this, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    this.extension_logs.snapshot(),
                                ));
                            },
                            cx,
                        )),
                );
            }
            Modal::FileGroup(f) => {
                content = content.child(self.group_form(f, cx));
                footer = Some(
                    div()
                        .flex()
                        .gap_2()
                        .child(self.button(
                            "cancel-group",
                            tr_static!("dialogs-render-modal-cancel"),
                            Self::dismiss,
                            cx,
                        ))
                        .child(self.primary_button(
                            "apply-group",
                            f.action(),
                            Self::apply_group,
                            cx,
                        )),
                );
            }
            Modal::Search => {
                content = content.child(self.find_form(window, cx));
                footer = Some(
                    div()
                        .flex()
                        .w_full()
                        .items_center()
                        .gap_2()
                        .child(self.compact_action(
                            "reset-find",
                            "discard",
                            tr_static!("dialogs-render-modal-reset-search-options"),
                            Self::reset_find,
                            cx,
                        ))
                        .child(div().flex_1())
                        .child(self.button(
                            "cancel-find",
                            tr_static!("dialogs-render-modal-cancel"),
                            Self::dismiss,
                            cx,
                        ))
                        .child(self.primary_button(
                            "search",
                            if self.find.replace {
                                tr_static!("dialogs-render-modal-preview")
                            } else {
                                tr_static!("dialogs-render-modal-find")
                            },
                            Self::begin_search,
                            cx,
                        )),
                );
            }
            Modal::InstallExtensionPackage(_) => {
                footer = Some(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(self.button(
                            "cancel-extension-package",
                            tr_static!("dialogs-render-modal-cancel"),
                            Self::dismiss,
                            cx,
                        ))
                        .child(self.button(
                            "install-package-runtime",
                            tr_static!("dialogs-render-modal-install-with-runtime"),
                            |a, w, cx| a.install_opened_package(true, w, cx),
                            cx,
                        ))
                        .child(self.primary_button(
                            "confirm-extension-package",
                            tr_static!("dialogs-render-modal-install"),
                            |a, w, cx| a.install_opened_package(false, w, cx),
                            cx,
                        )),
                );
            }
            Modal::ExternalChange {
                observed, target, ..
            } => {
                let mut buttons = div().flex().justify_end().gap(px(8.));
                let mut labels = vec![
                    tr_static!("dialogs-render-modal-yes"),
                    tr_static!("dialogs-render-modal-save-as"),
                ];
                if observed.is_some() && target.local().is_some() {
                    labels.push(tr_static!("compare-title"));
                }
                labels.push(tr_static!("dialogs-render-modal-cancel"));
                for (i, label) in labels.into_iter().enumerate() {
                    buttons = buttons.child(
                        self.button(
                            ("external-change", i),
                            label,
                            move |this, window, cx| this.resolve_external_change(i, window, cx),
                            cx,
                        )
                        .when(i == self.palette_cursor, |button| {
                            button.border_color(p.accent)
                        }),
                    );
                }
                footer = Some(buttons);
            }
            #[cfg(windows)]
            Modal::DeleteLocked {
                lockers, confirm, ..
            } => {
                use crate::delete_lock::Resolution;
                let resolve =
                    |choice, this: &mut DotDir, window: &mut Window, cx: &mut Context<DotDir>| {
                        if let Some(Modal::DeleteLocked { reply, .. }) = this.modal.take() {
                            let _ = reply.send(choice);
                        }
                        this.focus_pane(this.active, window, cx);
                    };
                if let Some(index) = *confirm {
                    footer = Some(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(self.button(
                                "lock-back",
                                tr_static!("dialogs-render-modal-back"),
                                |this, window, cx| {
                                    if let Some(Modal::DeleteLocked { confirm, .. }) =
                                        &mut this.modal
                                    {
                                        *confirm = None;
                                    }
                                    this.focus_modal(window, cx);
                                    cx.notify();
                                },
                                cx,
                            ))
                            .child(self.button(
                                "lock-force-confirm",
                                tr_static!("dialogs-render-modal-force-quit-and-retry"),
                                move |this, window, cx| {
                                    resolve(Resolution::ForceQuit(index), this, window, cx);
                                },
                                cx,
                            )),
                    );
                } else {
                    content = content.child(text(if lockers.is_empty() {
                        tr_static!("dialogs-render-modal-close-any-app-using-this-item")
                    } else {
                        tr_static!("dialogs-render-modal-these-processes-may-be-using-the")
                    }));
                    for (index, locker) in lockers.iter().enumerate() {
                        let label = format!(
                            "{} (PID {})",
                            locker
                                .image
                                .as_deref()
                                .unwrap_or(tr_static!("dialogs-render-modal-unknown-process")),
                            locker.pid
                        );
                        content = content.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.))
                                .child(
                                    text(crate::display_name::sanitize_label(&label).into_owned())
                                        .min_w_0()
                                        .flex_1(),
                                )
                                .when(locker.can_quit, |row| {
                                    row.child(self.button(
                                        ("lock-force", index),
                                        tr_static!(
                                            "dialogs-render-modal-force-quit-and-retry-1664"
                                        ),
                                        move |this, window, cx| {
                                            if let Some(Modal::DeleteLocked { confirm, .. }) =
                                                &mut this.modal
                                            {
                                                *confirm = Some(index);
                                            }
                                            this.focus_modal(window, cx);
                                            cx.notify();
                                        },
                                        cx,
                                    ))
                                }),
                        );
                    }
                    footer = Some(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(self.button(
                                "lock-retry",
                                tr_static!("dialogs-render-modal-retry"),
                                move |this, window, cx| {
                                    resolve(Resolution::Retry, this, window, cx);
                                },
                                cx,
                            ))
                            .child(self.button(
                                "lock-cancel",
                                tr_static!("dialogs-render-modal-cancel"),
                                |this, window, cx| this.dismiss(window, cx),
                                cx,
                            )),
                    );
                }
            }
            Modal::Conflict { .. } => {
                let mut buttons = div().flex().flex_wrap().gap(px(8.));
                for (i, (label, resolution)) in [
                    (
                        tr_static!("dialogs-render-modal-overwrite"),
                        ConflictResolution::Overwrite,
                    ),
                    (
                        tr_static!("dialogs-render-modal-skip"),
                        ConflictResolution::Skip,
                    ),
                    (
                        tr_static!("dialogs-render-modal-overwrite-all"),
                        ConflictResolution::OverwriteAll,
                    ),
                    (
                        tr_static!("dialogs-render-modal-skip-all"),
                        ConflictResolution::SkipAll,
                    ),
                    (
                        tr_static!("dialogs-render-modal-cancel"),
                        ConflictResolution::Cancel,
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    buttons = buttons.child(
                        self.button(
                            ("conflict", i),
                            label,
                            move |this, window, cx| {
                                if let Some(Modal::Conflict { reply, .. }) = this.modal.take() {
                                    let _ = reply.send(resolution.clone());
                                }
                                this.focus_pane(this.active, window, cx);
                            },
                            cx,
                        )
                        .when(i == self.palette_cursor, |s| s.border_color(p.accent)),
                    );
                }
                footer = Some(buttons);
            }
        }
        let content = frame
            .child(viewport.child(content))
            .when_some(footer, |s, row| s.child(self.dialog_actions(row)));
        dialog_backdrop(content, window, cx)
            .when(modal.dismiss_on_outside_click(), |backdrop| {
                // The dialog itself consumes mouse-down. Only an outside click reaches here.
                backdrop.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.close_modal(window, cx);
                    }),
                )
            })
            .items_start()
            .pt(px(
                (f32::from(window.viewport_size().height) * 0.12).min(80.)
            ))
            .into_any_element()
    }

    pub(super) fn render_overlay(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let bar = |id: ElementId, title: &'static str, fraction: Option<f32>| {
            Progress::new(id)
                .color(p.accent)
                .loading(fraction.is_none())
                .value(fraction.unwrap_or_default() * 100.)
                .accessibility_label(title)
        };
        let (title, role, body, button) = if let Some(error) = self.error_messages.front() {
            (
                error.title.as_str(),
                Role::AlertDialog,
                div().child(error.message.clone()),
                Some(
                    self.primary_button(
                        "dismiss-error",
                        tr_static!("dialogs-render-overlay-ok"),
                        Self::dismiss,
                        cx,
                    )
                    .into_any_element(),
                ),
            )
        } else if let Some(operation) = self.operation.active() {
            let title = operation.kind.title();
            let fraction = operation.fraction;
            let cancelled = operation.token.is_cancelled();
            let body = div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(bar(
                    ("file-operation-progress", operation.id as usize).into(),
                    title,
                    fraction,
                ))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .text_color(p.muted)
                        .child(text(operation.progress.to_owned()).flex_1().min_w_0())
                        .when_some(fraction, |line, fraction| {
                            line.child(
                                div()
                                    .flex_shrink_0()
                                    .child(format!("{:.0}%", fraction * 100.)),
                            )
                        }),
                );
            let button = if cancelled {
                div()
                    .text_color(p.muted)
                    .child(tr_static!("dialogs-render-overlay-cancelling"))
                    .into_any_element()
            } else {
                self.button(
                    "cancel-operation",
                    tr_static!("dialogs-render-overlay-cancel"),
                    Self::dismiss,
                    cx,
                )
                .into_any_element()
            };
            (title, Role::Dialog, body, Some(button))
        } else if let Some(path) = &self.saving_file {
            (
                tr_static!("dialogs-render-overlay-saving-file"),
                Role::Dialog,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(bar(
                        "save-progress".into(),
                        tr_static!("dialogs-render-overlay-saving-file"),
                        None,
                    ))
                    .child(div().text_color(p.muted).child(path.clone())),
                None,
            )
        } else {
            return div().into_any_element();
        };
        let content = div()
            .id("blocking-dialog")
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .track_focus(&self.overlay_focus)
            .key_context("Modal")
            .role(role)
            .aria_label(title.to_owned())
            .flex()
            .flex_col()
            .w(px(480.))
            .max_w(relative(0.9))
            .max_h(relative(0.86))
            .rounded(px(7.))
            .bg(p.bg)
            .border_1()
            .border_color(p.inactive_outline())
            .shadow_lg()
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .pl(px(20.))
                    .border_b_1()
                    .border_color(p.inactive_outline())
                    .child(
                        div()
                            .flex_1()
                            .py(px(9.))
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title.to_owned()),
                    )
                    .when(button.is_some(), |s| s.child(self.dialog_close(cx))),
            )
            .child(
                div()
                    .id("blocking-body")
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(20.))
                    .child(body),
            )
            .when_some(button, |s, b| {
                s.child(self.dialog_actions(div().flex().justify_end().child(b)))
            });
        dialog_backdrop(content, window, cx)
            .when(
                !self.error_messages.is_empty() && self.operation.active().is_none(),
                |backdrop| {
                    backdrop.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, w, cx| {
                            cx.stop_propagation();
                            this.dismiss(w, cx);
                        }),
                    )
                },
            )
            .items_center()
            .into_any_element()
    }
}
