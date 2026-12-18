use super::*;
use gpui_kit::component::tooltip::Tooltip;

impl DotDir {
    fn close_terminal_tab(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.terminals.position(id) else {
            return;
        };
        let Some(t) = self.terminals.get(index) else {
            return;
        };
        if t.pending_on_exit()
            || t.pid()
                .is_some_and(|pid| crate::process_client::process_parents().contains(&pid))
        {
            self.prompt(
                PromptKind::CloseTerminal(t.id),
                tr_static!("terminal-panel-close-terminal-tab-close-terminal"),
                tr_static!(
                    "terminal-panel-close-terminal-tab-this-terminal-has-running-or-pending"
                )
                .into(),
                String::new(),
                window,
                cx,
            );
            return;
        }
        self.terminal_focus.focus(window, cx);
        self.remove_terminal(index, window, cx);
    }

    fn terminal_mouse(
        &mut self,
        code: u8,
        release: bool,
        (x, y): (usize, usize),
        m: Modifiers,
        cx: &mut Context<Self>,
    ) {
        let code = code | (m.shift as u8) * 4 | (m.alt as u8) * 8 | (m.control as u8) * 16;
        if let Some(t) = self.terminals.active_mut()
            && let Err(e) = t.report_mouse(code, release, x, y)
        {
            self.error(e, cx);
        }
        cx.stop_propagation();
    }
    pub(crate) fn terminal_caret(&self) -> CellCaret {
        let settings = &self.settings.vscode.configuration;
        CellCaret {
            shape: match settings
                .get("terminal.integrated.cursorStyle")
                .and_then(|v| v.as_str())
            {
                Some("line") => CellCaretShape::Line,
                Some("underline") => CellCaretShape::Underline,
                _ => CellCaretShape::Block,
            },
            blink: settings
                .get("terminal.integrated.cursorBlinking")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            background: self.palette.accent,
            foreground: self.palette.accent_fg,
        }
    }

    pub(super) fn render_command_line(&self, window: &Window, cx: &Context<Self>) -> Div {
        let location = self.pane_location(self.active);
        let path = if matches!(location, Location::Provider(_)) {
            location.display()
        } else {
            crate::archive::display_local_path(&self.cwd(self.active))
        };

        let prompt = self.command_prompt(&path);
        let p = self.palette;
        let highlights = prompt.spans.into_iter().map(|(range, style)| {
            let bg = style.bg.map(|c| terminal::color(c, &p, p.bg));
            let mut fg = style
                .fg
                .map(|c| terminal::color(c, &p, p.fg))
                .unwrap_or(p.fg);
            if !p.mode.is_dark() && (style.fg.is_some() || bg.is_some()) {
                fg = p.terminal_foreground(fg, bg.unwrap_or(p.bg));
            }
            (
                range,
                HighlightStyle {
                    color: Some(fg),
                    background_color: bg,
                    ..Default::default()
                },
            )
        });
        let height = px(self.line_state.rows() as f32 * TERMINAL_ROW_HEIGHT);
        div()
            .h(height)
            .flex_shrink_0()
            .flex()
            .items_start()
            .px(px(8.))
            .font_family(crate::hex_view::MONO_FONT)
            .text_size(px(13.))
            .line_height(px(TERMINAL_ROW_HEIGHT))
            .key_context("ShellPrompt")
            .child(
                div()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .child(StyledText::new(prompt.text).with_highlights(highlights)),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .children(self.shell_menu(window, cx))
                    .child(
                        Textarea::new(&self.command_line)
                            .content_padding(false)
                            .pl_0()
                            .appearance(false)
                            .bordered(false)
                            .py_0()
                            .text_size(px(13.))
                            .line_height(px(TERMINAL_ROW_HEIGHT))
                            .h(height),
                    ),
            )
    }
    fn terminal_geometry(&self, window: &mut Window) -> (f32, f32, usize, usize) {
        let area = workspace::content_bounds(window).size;
        let width = f32::from(area.width) - 2. * PANEL_MARGIN;
        let height = if self.panels_visible {
            self.terminal_height_for(window, self.settings.terminal_height) + COMMAND_LINE_HEIGHT
        } else {
            f32::from(area.height)
                - WINDOW_STATUS_HEIGHT
                - PANEL_MARGIN
                - self.toolbar_extra_height(window)
                - if self.output_view.is_some() {
                    OUTPUT_HEIGHT
                } else {
                    0.
                }
        };
        let height = (height - f32::from(TAB_BAR_HEIGHT)).max(0.);
        let fonts = window.text_system();
        let cell = f32::from(
            fonts
                .advance(
                    fonts.resolve_font(&font(crate::hex_view::MONO_FONT)),
                    px(13.),
                    'M',
                )
                .map_or(px(7.83), |s| s.width.max(px(1.))),
        );
        let cols = ((width - 16.) / cell) as usize;
        let rows = ((height - 2. * TERMINAL_PADDING) / TERMINAL_ROW_HEIGHT) as usize;
        (height, cell, cols, rows)
    }

    // Size the PTY before a fast first command can print wider lines than
    // the panel can hold. Shrinking the grid later can discard trailing cells.
    pub(crate) fn terminal_grid_size(&self, window: &mut Window) -> (usize, usize) {
        let (_, _, cols, rows) = self.terminal_geometry(window);
        (cols, rows)
    }

    pub(super) fn render_editor_terminal(
        &self,
        id: u64,
        focus: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(t) = self.editor_terminal(id) else {
            return div().into_any_element();
        };
        let (_, cell, _, _) = self.terminal_geometry(window);
        let view = cx.weak_entity();
        let body = div()
            .id(("terminal-editor", id))
            .relative()
            .size_full()
            .overflow_hidden()
            .px(px(8.))
            .key_context("TerminalPane")
            .track_focus(focus)
            .text_color(self.palette.fg)
            .font_family(crate::hex_view::MONO_FONT)
            .text_size(px(13.))
            .line_height(px(TERMINAL_ROW_HEIGHT))
            .child(
                canvas(
                    move |bounds, _, cx| {
                        let cols = ((f32::from(bounds.size.width) - 16.) / cell) as usize;
                        let rows = (f32::from(bounds.size.height) / TERMINAL_ROW_HEIGHT) as usize;
                        if cols > 1 && rows > 0 {
                            let _ = view.update(cx, |this, _| {
                                if let Some(t) = this.editor_terminal_mut(id) {
                                    t.resize(cols, rows);
                                }
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    if let Some((pane, _)) = this.tab_position(id) {
                        this.focus_pane(pane, window, cx);
                    }
                }),
            )
            .on_scroll(cx.listener(move |this, e: &ScrollEvent, _, cx| {
                if let Some(t) = this.editor_terminal_mut(id) {
                    let delta = f32::from(e.delta.pixel_delta(px(TERMINAL_ROW_HEIGHT)).y);
                    let lines = t.wheel_lines(delta / TERMINAL_ROW_HEIGHT);
                    t.scroll(lines);
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, _, cx| {
                let Some(t) = this.editor_terminal_mut(id) else {
                    return;
                };
                let key = &event.keystroke;
                let result = if key.modifiers.platform && key.key == "v" {
                    let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) else {
                        return;
                    };
                    t.paste(&text)
                } else if !key.modifiers.platform
                    && let Some(text) = t.key_sequence(key)
                {
                    t.write(text.as_bytes())
                } else {
                    return;
                };
                if let Err(e) = result {
                    this.error(e, cx);
                }
                cx.stop_propagation();
            }));
        self.render_terminal_rows(body, t.display().rows, cell, 0., false, cx)
            .into_any_element()
    }

    fn render_terminal_rows(
        &self,
        mut body: Stateful<Div>,
        rows: Vec<Vec<terminal::CellRun>>,
        cell: f32,
        top: f32,
        links_enabled: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let caret = self.terminal_caret();
        let mut cursor_overlay = None;
        let mut readable_colors = std::collections::HashMap::new();
        for (row, runs) in rows.into_iter().enumerate() {
            let mut line = String::new();
            let mut highlights = vec![];
            for run in runs {
                let start = line.len();
                line.push_str(&run.text);
                let cursor = run.cursor.filter(|_| !self.terminal_cursor_hidden);
                if let Some((column, width)) = cursor
                    && caret.shape != CellCaretShape::Block
                {
                    let bounds = caret.shape.bounds(Bounds::new(
                        point(
                            px(8. + column as f32 * cell),
                            px(top + row as f32 * TERMINAL_ROW_HEIGHT),
                        ),
                        size(px(width as f32 * cell), px(TERMINAL_ROW_HEIGHT)),
                    ));
                    cursor_overlay = Some(
                        div()
                            .absolute()
                            .left(bounds.left())
                            .top(bounds.top())
                            .w(bounds.size.width)
                            .h(bounds.size.height)
                            .bg(caret.background),
                    );
                }
                let (fg, bg) = if cursor.is_some() && caret.shape == CellCaretShape::Block {
                    (caret.foreground, caret.background)
                } else if run.selected {
                    (p.accent_fg, p.accent)
                } else {
                    let mut fg = terminal::color(run.fg, &p, p.fg);
                    let bg = terminal::color(run.bg, &p, p.bg);
                    // Identical terminal colors can intentionally conceal text.
                    if !p.mode.is_dark() && run.fg != run.bg {
                        fg = *readable_colors
                            .entry((fg, bg))
                            .or_insert_with(|| p.terminal_foreground(fg, bg));
                    }
                    (fg, bg)
                };
                highlights.push((
                    start..line.len(),
                    HighlightStyle {
                        color: Some(fg),
                        background_color: Some(bg),
                        ..Default::default()
                    },
                ));
            }
            let links = if !links_enabled {
                vec![]
            } else {
                self.line_links(row, &line)
            };
            if links.is_empty() {
                body = body.child(
                    div()
                        .h(px(TERMINAL_ROW_HEIGHT))
                        .child(StyledText::new(line).with_highlights(highlights)),
                );
                continue;
            }
            let part = |a: usize, b: usize| {
                StyledText::new(line[a..b].to_string()).with_highlights(
                    highlights
                        .iter()
                        .filter_map(|(r, h)| {
                            let start = a.max(r.start);
                            let end = b.min(r.end);
                            (start < end).then(|| (start - a..end - a, h.clone()))
                        })
                        .collect::<Vec<_>>(),
                )
            };
            let mut strip = div().flex().h(px(TERMINAL_ROW_HEIGHT)).whitespace_nowrap();
            let mut pos = 0;
            for link in links {
                if pos < link.start {
                    strip = strip.child(part(pos, link.start))
                }
                let action = link.action;
                let tip = link.tip;
                strip = strip.child(
                    div()
                        .id(("terminal-link", row * 100000 + link.start))
                        .flex_shrink_0()
                        .underline()
                        .cursor_pointer()
                        .child(part(link.start, link.end))
                        .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.open_terminal_link(&action, cx)),
                        ),
                );
                pos = link.end;
            }
            if pos < line.len() {
                strip = strip.child(part(pos, line.len()))
            }
            body = body.child(strip);
        }
        body.children(cursor_overlay)
    }
    pub(super) fn render_terminal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let (height, cell, cols, rows) = self.terminal_geometry(window);
        let prompt_rows = self.line_state.rows();
        let display = self
            .terminals
            .active_mut()
            .map(|t| {
                t.prompt_rows = prompt_rows;
                t.resize(cols, rows);
                t.display()
            })
            .unwrap_or_default();
        // Keep the input mounted so scrolling never redirects draft keystrokes
        // to the raw PTY. The first keystroke brings the prompt back into view.
        let prompt = display.reserve_prompt.then(|| {
            if display.scrolled {
                div()
                    .key_context("ShellPrompt")
                    .h_0()
                    .overflow_hidden()
                    .flex_shrink_0()
                    .capture_key_down(cx.listener(|this, _: &KeyDownEvent, _, cx| {
                        if let Some(t) = this.terminals.active_mut() {
                            t.scroll_to_bottom();
                            cx.notify();
                        }
                    }))
                    .child(Textarea::new(&self.command_line).appearance(false))
            } else {
                self.render_command_line(window, cx).on_scroll(cx.listener(
                    |this, e: &ScrollEvent, _, cx| {
                        if let Some(t) = this.terminals.active_mut() {
                            let delta = f32::from(e.delta.pixel_delta(px(TERMINAL_ROW_HEIGHT)).y);
                            let lines = t.wheel_lines(delta / TERMINAL_ROW_HEIGHT);
                            if lines != 0 {
                                t.scroll(lines);
                                cx.notify();
                            }
                        }
                    },
                ))
            }
        });
        let height = height
            - TERMINAL_PADDING
            - if display.reserve_prompt && !display.scrolled {
                prompt_rows as f32 * TERMINAL_ROW_HEIGHT
            } else {
                0.
            };
        let top = if display.fixed {
            TERMINAL_PADDING
        } else {
            (height - display.rows.len() as f32 * TERMINAL_ROW_HEIGHT).max(0.)
        };
        let origin = Rc::new(std::cell::Cell::new(Point::<Pixels>::default()));
        let measured = origin.clone();
        let grid = move |pos: Point<Pixels>| {
            let d = pos - origin.get();
            (
                (f32::from(d.x) - 8.).div_euclid(cell) as usize,
                (f32::from(d.y) - top).div_euclid(TERMINAL_ROW_HEIGHT) as usize,
            )
        };
        let grid = Rc::new(grid);
        let tracking = self
            .terminals
            .active()
            .is_some_and(terminal::Terminal::tracks_mouse);
        let button = |b| match b {
            MouseButton::Left => Some(0u8),
            MouseButton::Middle => Some(1),
            MouseButton::Right => Some(2),
            _ => None,
        };
        let mut body = div()
            .relative()
            .child(
                canvas(
                    move |bounds, _, _| measured.set(bounds.origin),
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .id("terminal")
            .key_context("TerminalPane")
            .track_focus(&self.terminal_focus)
            .h(px(height))
            .flex_shrink_0()
            .overflow_hidden()
            .text_color(p.fg)
            .font_family(crate::hex_view::MONO_FONT)
            .text_size(px(13.))
            .line_height(px(TERMINAL_ROW_HEIGHT))
            .px(px(8.))
            .pt(px(top))
            .on_key_down(cx.listener(Self::terminal_key));
        for b in [MouseButton::Left, MouseButton::Middle, MouseButton::Right] {
            let code = button(b).unwrap();
            let down = grid.clone();
            let up = grid.clone();
            body = body
                .on_mouse_down(
                    b,
                    cx.listener(move |this, e: &MouseDownEvent, w, cx| {
                        this.terminal_focus.focus(w, cx);
                        if b == MouseButton::Left
                            && (!tracking || e.modifiers.shift)
                            && let Some(t) = this.terminals.active()
                        {
                            t.select(down(e.position + point(px(cell / 2.), px(0.))), true);
                            cx.notify();
                        } else if tracking {
                            this.terminal_mouse(code, false, down(e.position), e.modifiers, cx);
                        }
                    }),
                )
                .on_mouse_up(
                    b,
                    cx.listener(move |this, e: &MouseUpEvent, _, cx| {
                        if tracking && !(b == MouseButton::Left && e.modifiers.shift) {
                            this.terminal_mouse(code, true, up(e.position), e.modifiers, cx);
                        }
                    }),
                );
        }
        let motion = grid.clone();
        body = body
            .on_mouse_move(cx.listener(move |this, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button == Some(MouseButton::Left)
                    && (!tracking || e.modifiers.shift)
                    && let Some(t) = this.terminals.active()
                {
                    t.select(motion(e.position + point(px(cell / 2.), px(0.))), false);
                    cx.notify();
                } else if tracking {
                    this.terminal_mouse(
                        32 + e.pressed_button.and_then(button).unwrap_or(3),
                        false,
                        motion(e.position),
                        e.modifiers,
                        cx,
                    );
                }
            }))
            .on_scroll(cx.listener(move |this, e: &ScrollEvent, _, cx| {
                let delta: f32 = e.delta.pixel_delta(px(TERMINAL_ROW_HEIGHT)).y.into();
                let Some(t) = this.terminals.active_mut() else {
                    return;
                };
                let lines = t.wheel_lines(delta / TERMINAL_ROW_HEIGHT);
                if tracking {
                    for _ in 0..lines.unsigned_abs().min(64) {
                        this.terminal_mouse(
                            if lines > 0 { 64 } else { 65 },
                            false,
                            grid(e.position),
                            e.modifiers,
                            cx,
                        );
                    }
                } else if lines != 0 {
                    t.scroll(lines);
                    cx.notify();
                }
            }));
        if let Some(t) = self.terminals.active() {
            let id = t.id;
            let rows = display.rows;
            self.terminal_lines(
                id,
                rows.iter()
                    .map(|runs| {
                        runs.iter()
                            .map(|r| r.text.as_str())
                            .collect::<String>()
                            .trim_end()
                            .to_owned()
                    })
                    .collect(),
            );
            body = self.render_terminal_rows(body, rows, cell, top, !tracking, cx);
        }
        if let Some(t) = self.terminals.active() {
            self.terminal_scroll.follow(
                self.terminals.selected(),
                t.id,
                cx.reduce_motion(),
                window,
            );
        }
        let strip = TabStrip {
            palette: p,
            selected: self.terminals.selected(),
            count: self.terminals.len(),
            scroll: &self.terminal_scroll.handle,
            outline: p.surface_outline(self.terminal_has_focus(window, cx)),
        };
        let mut tabs = div()
            .id("terminal-sessions")
            .role(Role::TabList)
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_x_scroll()
            .track_scroll(strip.scroll)
            .on_scroll(
                cx.listener(|this, _: &ScrollEvent, _, _| this.terminal_scroll.manual_scroll()),
            );
        let titles: Vec<_> = self
            .terminals
            .iter()
            .map(|t| crate::display_name::sanitize_label(&t.tab_title()).into_owned())
            .collect();
        for (i, (t, label)) in self
            .terminals
            .iter()
            .zip(terminal_tab_labels(&titles))
            .enumerate()
        {
            let session_id = t.id;
            let title = titles[i].clone();
            let closed = t.closed.load(std::sync::atomic::Ordering::Relaxed);
            let label = if closed {
                format!("{label} (exited)")
            } else {
                label
            };
            let progress = t.tab_progress();
            let title = if let Some(status) = progress {
                format!("{title} — {}", status.label())
            } else if let Some(code) = t.unread_exit {
                crate::tr!(
                    "terminal-panel-render-terminal-exited-with-code",
                    title = title.to_string(),
                    code = code.to_string()
                )
            } else if closed {
                format!("{title} (exited)")
            } else {
                title
            };
            let marker = progress
                .map(|status| {
                    let (color, value) = match status {
                        terminal::Progress::Running(None) => {
                            return div()
                                .size(px(7.))
                                .rounded_full()
                                .bg(p.accent)
                                .into_any_element();
                        }
                        terminal::Progress::Running(Some(n)) => (p.accent, n),
                        terminal::Progress::Error(n) => (p.error, n),
                        terminal::Progress::Warning(n) => (p.ansi[3], n),
                    };
                    ProgressCircle::new(("terminal-progress", t.id as usize))
                        .color(color)
                        .accessibility_label(status.label())
                        .value(f32::from(value))
                        .size(px(14.))
                        .into_any_element()
                })
                .or_else(|| {
                    let (name, color) = match t.unread_exit? {
                        0 => ("check", p.git.added),
                        _ => ("error", p.error),
                    };
                    Some(
                        prompt_ui::glyph(name)?
                            .text_color(color)
                            .text_size(px(16.))
                            .into_any_element(),
                    )
                });
            tabs = tabs.child(
                strip
                    .header(("terminal-tab", t.id as usize), i, title.clone())
                    .aria_description(t.shell.clone())
                    .child(shell_icon(&t.shell, strip.foreground(i)))
                    .child(text(label).min_w_0().text_ellipsis_start())
                    .tooltip(move |w, cx| Tooltip::new(title.clone()).build(w, cx))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if !this.terminals.activate(session_id) {
                            return;
                        }
                        this.terminal_focus.focus(window, cx);
                        cx.notify();
                    }))
                    .on_aux_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                        if e.is_middle_click() {
                            cx.stop_propagation();
                            this.close_terminal_tab(session_id, window, cx);
                        }
                    }))
                    .child(
                        strip
                            .close_with_marker(t.id, i, marker)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.close_terminal_tab(session_id, window, cx);
                            })),
                    ),
            );
        }
        // Mouse-aware terminal programs own right-click. Shift-drag and
        // keyboard copy remain available in those programs.
        let body = if tracking {
            body.into_any_element()
        } else {
            let view = cx.weak_entity();
            body.context_menu(move |menu, _, cx| {
                let enabled = view.upgrade().is_some_and(|view| {
                    let this = view.read(cx);
                    this.terminals
                        .active()
                        .is_some_and(terminal::Terminal::has_selection)
                });
                let clear = view.clone();
                let view = view.clone();
                menu.item(
                    PopupMenuItem::new(tr_static!("terminal-panel-render-terminal-copy"))
                        .disabled(!enabled)
                        .on_click(move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| this.copy_terminal_selection(cx));
                        }),
                )
                .item(
                    PopupMenuItem::new(tr_static!("terminal-panel-render-terminal-clear"))
                        .on_click(move |_, _, cx| {
                            let _ = clear.update(cx, |this, cx| this.clear_terminal(cx));
                        }),
                )
            })
            .into_any_element()
        };
        let header = div()
            .flex()
            .items_center()
            .h(TAB_BAR_HEIGHT)
            .pr(px(8.))
            .gap(px(6.))
            .child(tabs)
            .child(
                Button::new("new-terminal")
                    .ghost()
                    .compact()
                    .label("+")
                    .accessibility_label(tr_static!("terminal-panel-render-terminal-new-terminal"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.pick_terminal(window, cx);
                        cx.notify();
                    })),
            );
        div()
            .flex_shrink_0()
            .px(px(PANEL_MARGIN))
            .bg(p.window_background(window.is_window_active()))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .child(strip.frame(px(0.)))
                    .child(header)
                    .child(body)
                    .children(prompt)
                    .pb(px(TERMINAL_PADDING)),
            )
            .into_any_element()
    }
}
