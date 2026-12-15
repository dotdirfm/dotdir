//! Directory presentations share selection, commands, watches and icon assets.
use crate::{app::*, column_scroll::COLUMN_WIDTH, icon_theme::IconKind, model::*, ui::text};
use gpui_kit::{
    base::Scrollbar,
    component::{Sizable, spinner::Spinner},
    prelude::FluentBuilder,
    *,
};

#[path = "file_drag.rs"]
mod file_drag;
pub(crate) use file_drag::{DraggedFiles, FileDrag, FilePress, TabHover};

fn modified(entry: &Entry) -> String {
    if entry.parent || (entry.path.local().is_none() && entry.modified == 0.) {
        return String::new();
    }
    chrono::DateTime::from_timestamp_millis(entry.modified as i64)
        .map(|date| {
            date.with_timezone(&chrono::Local)
                .format("%d.%m.%Y %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}
fn kind(entry: &Entry) -> String {
    if entry.parent {
        tr_static!("panels-kind-parent").into()
    } else if entry.symlink {
        tr_static!("panels-kind-link").into()
    } else if entry.directory {
        tr_static!("panels-kind-folder").into()
    } else {
        entry
            .path
            .extension()
            .map(|s| s.to_string_lossy().to_uppercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| tr_static!("panels-kind-file").into())
    }
}

/// The one viewport renderer for filesystem and provider entries. Only the
/// data source knows how to populate a cell and route its actions.
pub(crate) fn panel_grid(
    layout: PanelLayout,
    top: usize,
    scroll_position: f32,
    len: usize,
    p: crate::theme::Palette,
    mut render: impl FnMut(usize) -> AnyElement,
) -> Div {
    let mut content = div().flex().flex_1().min_h_0().overflow_hidden();
    if layout.presentation == Presentation::Icons {
        let first_row = scroll_position.floor() as usize;
        let fraction = scroll_position.fract();
        let mut grid = div()
            .absolute()
            .top(px(-fraction * layout.cell_height))
            .left_0()
            .right_0()
            .flex()
            .flex_col();
        for row in first_row..first_row + layout.rows + usize::from(fraction > 0.) {
            let mut line = div().flex().h(px(layout.cell_height)).flex_shrink_0();
            for col in 0..layout.columns {
                let index = layout.cell_index(row, col);
                if index < len {
                    line = line.child(render(index));
                } else {
                    line = line.child(div().flex_1().min_w_0());
                }
            }
            grid = grid.child(line);
        }
        content = content.flex_col().child(
            div()
                .relative()
                .w_full()
                .h(px(layout.rows as f32 * layout.cell_height))
                .max_h_full()
                .flex_shrink_0()
                .overflow_hidden()
                .child(grid),
        );
    } else {
        for col in 0..layout.columns {
            let mut line = div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .when(col + 1 < layout.columns, |s| {
                    s.border_r_1().border_color(p.inactive_outline())
                });
            for row in 0..layout.rows {
                let index = top + layout.cell_index(row, col);
                if index < len {
                    line = line.child(render(index));
                }
            }
            content = content.child(line);
        }
    }

    content
}
pub(crate) struct PanelCell {
    pub layout: PanelLayout,
    pub top: usize,
    pub index: usize,
    pub active: bool,
    pub interactive: bool,
    pub cursor: bool,
}
impl PanelCell {
    pub fn frame(
        self,
        item: Stateful<Div>,
        p: crate::theme::Palette,
        is_marked: impl Fn(usize) -> bool,
    ) -> Stateful<Div> {
        let Self {
            layout,
            top,
            index,
            active,
            interactive,
            cursor,
        } = self;
        let marked = is_marked(index);
        let icons = layout.presentation == Presentation::Icons;
        item.aria_selected(marked || cursor)
            .when(cursor && active && interactive, |s| {
                s.aria_active_descendant()
            })
            .relative()
            .flex()
            .flex_shrink_0()
            .overflow_hidden()
            .cursor_default()
            .when(marked, |s| {
                let (round_top, round_bottom) = if icons {
                    (true, true)
                } else {
                    let row = (index - top) % layout.rows;
                    (
                        row == 0 || !is_marked(index - 1),
                        row + 1 == layout.rows || !is_marked(index + 1),
                    )
                };
                s.child(
                    div()
                        .absolute()
                        .inset_0()
                        .left(px(4.))
                        .right(px(4.))
                        .bg(p.marked)
                        .when(round_top, |s| s.rounded_t(px(4.)))
                        .when(round_bottom, |s| s.rounded_b(px(4.))),
                )
            })
            .when(cursor, |s| {
                s.child(
                    div()
                        .absolute()
                        .inset_0()
                        .bg(p.accent.alpha(0.1))
                        .when(active, |s| s.border_1().border_color(p.accent))
                        .when(icons, |s| s.rounded(px(5.))),
                )
            })
            .when(interactive && !cursor && !marked, |s| {
                s.hover(move |s| s.bg(p.selected))
            })
    }
}
pub(crate) fn icon_caption() -> Div {
    div()
        .w_full()
        .h(px(32.))
        .text_center()
        .text_size(px(12.))
        .line_clamp(2)
}
pub(crate) fn icon_cell(item: Stateful<Div>, icon: AnyElement) -> Stateful<Div> {
    item.flex_col()
        .items_center()
        .justify_center()
        .h(px(112.))
        .flex_1()
        .min_w_0()
        .mx(px(3.))
        .my(px(2.))
        .rounded(px(5.))
        .gap(px(5.))
        .px(px(4.))
        .child(icon)
}
pub(crate) fn line_cell(item: Stateful<Div>, icon: AnyElement) -> Stateful<Div> {
    item.items_center()
        .h(px(26.))
        .px(px(10.))
        .gap(px(8.))
        .child(icon)
}
impl DotDir {
    pub(crate) fn panel_scroll_delta(
        &self,
        layout: PanelLayout,
        event: &ScrollEvent,
    ) -> Option<f32> {
        let delta = event.delta.pixel_delta(px(layout.cell_height));
        let (x, y): (f32, f32) = (delta.x.into(), delta.y.into());
        if event.modifiers.shift || x.abs() > y.abs() || y == 0. {
            return None;
        }
        let scale = if event.source == ScrollSource::Pointer {
            self.settings.panel_wheel_scale()
        } else {
            1.
        };
        Some(-y * scale)
    }

    pub(crate) fn panel_view_selector(&self, pane: usize, cx: &Context<Self>) -> Div {
        let p = self.palette;
        let selected = self.settings.presentation(pane);
        let mut selector = div().flex().flex_1().min_w_0().items_center().gap(px(3.));
        for (index, mode) in Presentation::ALL.into_iter().enumerate() {
            let activate: crate::mnemonics::Activate = std::rc::Rc::new(move |this, window, cx| {
                this.set_presentation(pane, mode, window, cx)
            });
            selector = selector.child(
                div()
                    .id(("view-mode", pane * 10 + index))
                    .role(Role::Button)
                    .aria_label(format!("View: {}", mode.label()))
                    .aria_selected(selected == mode)
                    .min_w_0()
                    .flex()
                    .items_center()
                    .py(px(3.))
                    .rounded(px(3.))
                    .text_size(px(11.))
                    .cursor_pointer()
                    .bg(if selected == mode { p.selected } else { p.bg })
                    .text_color(if selected == mode {
                        p.selected_fg.unwrap_or(p.accent)
                    } else {
                        p.muted
                    })
                    .hover(move |s| match p.selected_fg {
                        Some(fg) => s.bg(p.selected).text_color(fg),
                        None => s.bg(p.selected),
                    })
                    // Let the side spacing shrink before a label or the scroll buttons.
                    .child(div().w(px(8.)).min_w_0())
                    .child(
                        div()
                            .flex_none()
                            .whitespace_nowrap()
                            .child(self.mnemonics.label(mode.label().into(), activate.clone())),
                    )
                    .child(div().w(px(8.)).min_w_0())
                    .on_click(cx.listener(move |this, _, window, cx| activate(this, window, cx))),
            );
        }
        selector
    }
    fn panel_item(
        &self,
        location: (usize, usize),
        index: usize,
        directory: &Directory,
        layout: PanelLayout,
        state: (bool, bool),
        cx: &Context<Self>,
    ) -> AnyElement {
        let (pane, column) = location;
        let (active, interactive) = state;
        let p = self.palette;
        let entry = &directory.entries[index];
        if entry.loading {
            let item = if layout.presentation == Presentation::Icons {
                div()
                    .id(SharedString::from(format!(
                        "file-{pane}-{}-{index}",
                        directory.id
                    )))
                    .role(Role::Label)
                    .aria_label(tr_static!("panels-panel-item-loading"))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .h(px(112.))
                    .flex_1()
                    .min_w_0()
                    .mx(px(3.))
                    .my(px(2.))
                    .gap(px(5.))
                    .px(px(4.))
                    .child(Spinner::new().small())
                    .child(
                        text(tr_static!("panels-panel-item-loading-305"))
                            .text_size(px(12.))
                            .text_color(p.muted),
                    )
            } else {
                div()
                    .id(SharedString::from(format!(
                        "file-{pane}-{}-{index}",
                        directory.id
                    )))
                    .role(Role::Label)
                    .aria_label(tr_static!("panels-panel-item-loading"))
                    .flex()
                    .items_center()
                    .h(px(26.))
                    .px(px(10.))
                    .gap(px(8.))
                    .text_size(px(12.))
                    .text_color(p.muted)
                    .child(Spinner::new().small())
                    .child(
                        text(tr_static!("panels-panel-item-loading-322"))
                            .flex_1()
                            .min_w_0(),
                    )
            };
            return item.into_any_element();
        }
        let cursor = directory.cursor == index;

        let presentation = layout.presentation;
        let icons = presentation == Presentation::Icons;
        let gutter = self
            .native_git
            .change(directory, entry, !interactive)
            .map(|change| {
                use crate::git_client::Change;
                match change {
                    Change::Conflict => (p.git.conflict, crate::tr!("git-gutter-conflict")),
                    Change::Deleted => (p.git.deleted, crate::tr!("git-gutter-deleted")),
                    Change::Added => (p.git.added, crate::tr!("git-gutter-added")),
                    Change::Untracked => (p.git.untracked, crate::tr!("git-gutter-untracked")),
                    Change::Renamed => (p.git.renamed, crate::tr!("git-gutter-renamed")),
                    Change::Modified => (p.git.modified, crate::tr!("git-gutter-modified")),
                    Change::Mixed => (p.git.modified, crate::tr!("git-gutter-mixed")),
                }
            });
        let mut description = format!(
            "{}; {} bytes; {}; mode {:o}",
            kind(entry),
            entry.size,
            modified(entry),
            entry.mode & 0o7777
        );
        if let Some((_, label)) = &gutter {
            description.push_str(". ");
            description.push_str(label);
        }
        let mut item = div()
            .id(SharedString::from(format!(
                "file-{pane}-{}-{index}",
                directory.id
            )))
            .role(Role::ListBoxOption)
            .aria_label(crate::display_name::display_name(&entry.name).into_owned())
            .aria_description(description);
        item = PanelCell {
            layout,
            top: directory.top,
            index,
            active,
            interactive,
            cursor,
        }
        .frame(item, p, |i| {
            directory
                .entries
                .get(i)
                .is_some_and(|e| directory.marked.contains(&e.path))
        });
        let warning = (!entry.parent)
            .then(|| crate::display_name::name_warning(&entry.name))
            .flatten();
        let name = format!(
            "{}{}",
            crate::display_name::display_name(&entry.name),
            if entry.symlink { " ↗" } else { "" }
        );
        let expanded = entry.parent
            || (entry.directory
                && presentation == Presentation::Columns
                && self
                    .browser(pane)
                    .and_then(|browser| browser.columns.get(column + 1))
                    .is_some_and(|next| next.path == entry.path));
        let icon_kind = if expanded {
            IconKind::ExpandedFolder
        } else if entry.directory {
            IconKind::Folder
        } else {
            IconKind::File
        };
        let icon_name = if entry.parent {
            directory
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
        } else {
            entry.name.as_str().into()
        };
        let (folders, arrows) = self
            .icon_theme
            .as_ref()
            .filter(|_| entry.directory)
            .map(|t| {
                self.icon_styles.borrow_mut().folder_visibility(
                    t,
                    &self.settings.vscode,
                    directory.settings_root.as_deref(),
                )
            })
            .unwrap_or((true, true));
        let icon = if folders {
            self.entry_icon_at(
                directory.settings_root.as_deref(),
                &icon_name,
                icon_kind,
                if icons { 56. } else { 16. },
            )
        } else {
            div().into_any_element()
        };
        let decorations =
            self.file_decorations
                .badges(entry.path.local().filter(|_| !entry.parent), p, cx);
        if icons {
            item = icon_cell(item, icon)
                .children(decorations.map(|d| d.absolute().top(px(6.)).left(px(8.))))
                .child(
                    icon_caption()
                        .when(warning.is_some(), |s| s.text_color(p.error))
                        .child(if warning.is_some() {
                            format!("⚠ {name}")
                        } else {
                            name
                        }),
                );
        } else {
            item = line_cell(item, icon)
                .when_some(warning, |item, warning| {
                    item.child(
                        div()
                            .id("name-warning")
                            .flex_shrink_0()
                            .text_color(p.error)
                            .aria_label(warning)
                            .child("⚠"),
                    )
                })
                .child(
                    text(name)
                        .flex_1()
                        .min_w_0()
                        .when(entry.directory, |s| s.font_weight(FontWeight::SEMIBOLD))
                        .when(entry.hidden && !entry.directory, |s| s.text_color(p.muted))
                        .when(warning.is_some(), |s| s.text_color(p.error)),
                )
                .children(decorations);
            if presentation == Presentation::Details {
                item = item
                    .child(
                        text(if entry.directory {
                            "—".into()
                        } else {
                            human_size(entry.size)
                        })
                        .w(px(64.))
                        .text_right()
                        .text_color(p.muted)
                        .text_size(px(11.)),
                    )
                    .child(
                        text(kind(entry))
                            .w(px(60.))
                            .text_color(p.muted)
                            .text_size(px(11.)),
                    )
                    .child(
                        text(modified(entry))
                            .w(px(126.))
                            .text_color(p.muted)
                            .text_size(px(11.)),
                    );
            } else if presentation == Presentation::Columns {
                if entry.directory && (entry.parent || arrows) {
                    item =
                        item.child(text(if entry.parent { "↑" } else { "›" }).text_color(p.muted));
                }
            } else if !entry.directory {
                item = item.child(
                    text(human_size(entry.size))
                        .text_size(px(11.))
                        .text_color(p.muted),
                );
            }
        }
        // Keep the cursor outline visible and leave the filename and size columns untouched.
        if let Some((color, label)) = gutter {
            let inset = px(if icons { 8. } else { 1. });
            item = item.child(
                div()
                    .id("git-change")
                    .absolute()
                    .left(px(1.))
                    .top(inset)
                    .bottom(inset)
                    .w(px(7.))
                    .child(div().w(px(3.)).h_full().bg(color))
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(label.clone()).build(w, cx)
                    }),
            );
        }
        let expected_listing = (directory.id, directory.generation);
        item.when(interactive, |item| {
            let item = item.when(!entry.parent, |item| {
                self.file_drag_source(item, expected_listing, index, cx)
            });
            let item =
                self.file_drop_target(item, expected_listing, Some(index), entry.directory, cx);
            item.on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    if !this.focus_context_entry(pane, column, expected_listing, index, window, cx)
                    {
                        return;
                    }
                    let menu = this.explorer_resources(pane, expected_listing, index, window, cx);
                    if !menu.is_empty() {
                        cx.stop_propagation();
                        menu.show(event.position, window, cx)
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.select_panel_entry(
                        (pane, column),
                        expected_listing,
                        index,
                        event,
                        window,
                        cx,
                    );
                }),
            )
        })
        .into_any_element()
    }
    fn panel_entries(
        &mut self,
        location: (usize, usize),
        directory: Directory,
        layout: PanelLayout,
        active: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (pane, column) = location;
        let p = self.palette;
        let now = std::time::Instant::now();
        let (mut directory, retained_at) = directory.into_display(now);
        directory.insert_loading_entry();
        let interactive = retained_at.is_none();
        if let Some(retained_at) = retained_at {
            self.redraw_at(retained_at + PREVIOUS_LISTING_DURATION, window, cx);
        }
        // Keep missing paths out of the selectable listing and all file operations.
        // A separately scrollable tail also works when every file was deleted.
        let mut layout = layout;
        let deleted =
            if interactive && !directory.loading && directory.error.is_none() && layout.rows > 1 {
                self.native_git
                    .deleted_names(&directory, self.settings.show_hidden)
            } else {
                vec![]
            };
        let reserved = deleted.len().min((layout.rows / 4).max(1));
        layout.rows -= reserved;
        let deleted_height = (reserved as f32 * layout.cell_height).min(deleted.len() as f32 * 26.);
        layout.ensure_visible(&mut directory);
        let scroll_position = if let Some(retained_at) = retained_at {
            if layout.presentation == Presentation::Icons {
                directory
                    .icon_scroll_position(layout, cx.reduce_motion(), retained_at)
                    .0
            } else {
                0.
            }
        } else if let Some(actual) = self.directory_by_id(directory.id) {
            actual.top = directory.top;
            if layout.presentation == Presentation::Icons {
                let (position, animating) =
                    actual.icon_scroll_position(layout, cx.reduce_motion(), now);
                if animating {
                    window.request_animation_frame();
                }
                position
            } else {
                0.
            }
        } else {
            (directory.top / layout.columns) as f32
        };
        let mut content = panel_grid(
            layout,
            directory.top,
            scroll_position,
            directory.entries.len(),
            p,
            |index| {
                self.panel_item(
                    (pane, column),
                    index,
                    &directory,
                    layout,
                    (active, interactive),
                    cx,
                )
            },
        );
        if let Some(error) = directory.error.clone() {
            content = content.child(div().p(px(10.)).text_color(p.error).child(error));
        }
        let id = directory.id;
        div()
            .id(SharedString::from(format!("file-list-{pane}-{id}")))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .when(interactive, |list| {
                self.file_drop_target(list, (id, directory.generation), None, false, cx)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            if let Some(browser) = this.browser_mut(pane) {
                                browser.select_column(column);
                            }
                            this.focus_pane(pane, window, cx);
                        }),
                    )
                    .on_scroll(cx.listener(move |this, event: &ScrollEvent, window, cx| {
                        let Some(pixels) = this.panel_scroll_delta(layout, event) else {
                            return;
                        };
                        if layout.presentation == Presentation::Columns
                            && let Some(browser) = this.browser(pane)
                        {
                            let browser_id = browser.id;
                            this.panel_scrolls
                                .entry(browser_id)
                                .or_default()
                                .hold_position();
                        }
                        let changed = this
                            .directory_by_id(id)
                            .is_some_and(|directory| layout.scroll_pixels(directory, pixels));
                        cx.stop_propagation();
                        if changed {
                            if let Some(browser) = this.browser_mut(pane) {
                                browser.select_column(column);
                            }
                            this.update_column_preview(pane);
                            cx.notify();
                            window.refresh();
                        }
                    }))
            })
            .child(content.when(!deleted.is_empty(), |grid| {
                let count = directory.entries.len().saturating_sub(directory.top);
                let lines = if layout.presentation == Presentation::Icons {
                    count.div_ceil(layout.columns)
                } else {
                    count
                };
                grid.max_h(px(lines.min(layout.rows) as f32 * layout.cell_height))
            }))
            .when(!deleted.is_empty(), |list| {
                let status = crate::tr!("git-gutter-deleted");
                list.child(
                    uniform_list(
                        ("deleted-files", id as usize),
                        deleted.len(),
                        move |range, _, _| {
                            range
                                .map(|i| {
                                    let name =
                                        crate::display_name::display_name(&deleted[i]).into_owned();
                                    let strike = HighlightStyle {
                                        strikethrough: Some(StrikethroughStyle {
                                            thickness: px(1.),
                                            ..Default::default()
                                        }),
                                        ..Default::default()
                                    };
                                    let span = 0..name.len();
                                    div()
                                        .id(("deleted", i))
                                        .role(Role::Label)
                                        .aria_label(name.clone())
                                        .aria_description(status.clone())
                                        .flex()
                                        .items_center()
                                        .h(px(26.))
                                        .pl(px(1.))
                                        .gap(px(6.))
                                        .child(
                                            div()
                                                .w(px(3.))
                                                .h(px(24.))
                                                .flex_shrink_0()
                                                .bg(p.git.deleted),
                                        )
                                        .child(
                                            div()
                                                .min_w_0()
                                                .text_ellipsis()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_color(p.muted)
                                                .child(
                                                    StyledText::new(name)
                                                        .with_highlights([(span, strike)]),
                                                ),
                                        )
                                })
                                .collect::<Vec<_>>()
                        },
                    )
                    .h(px(deleted_height))
                    .flex_shrink_0(),
                )
            })
            .into_any_element()
    }
    pub(crate) fn render_directory(
        &mut self,
        pane: usize,
        menu: Option<crate::viewer_presentation::ViewerMenu>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let active = self.active == pane;
        let layout = self.layout_for(pane, window);
        let browser_id = self.browser(pane).expect("directory tab").id;
        if layout.presentation == Presentation::Columns
            && let Some((id, top)) = self
                .panel_scrolls
                .get(&browser_id)
                .and_then(|s| s.pending.take())
            && let Some(browser) = self.browser_mut(pane)
            && let Some(index) = browser.columns.iter().position(|d| d.id == id)
        {
            browser.select_column(index);
            let directory = browser.current_mut();
            let delta = top as isize - directory.top as isize;
            layout.scroll_pixels(directory, delta as f32 * layout.cell_height);
            self.panel_scrolls
                .get_mut(&browser_id)
                .unwrap()
                .hold_position();
            self.update_column_preview(pane);
        }
        let browser = self.browser(pane).expect("directory tab").clone();
        let d = browser.current();
        let breadcrumbs = self.render_breadcrumbs(pane, &d.path, false, cx);
        let mut header = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .child(div().flex_1().min_w_0().child(breadcrumbs));
        let contents = if layout.presentation == Presentation::Columns {
            let motion = self.panel_scrolls.entry(browser.id).or_insert_with(|| {
                crate::column_scroll::ColumnScroll::restored(browser.restored_scroll)
            });
            let column_count = browser.columns.len();
            let animating = motion.advance(column_count, std::time::Instant::now());
            if cx.reduce_motion() {
                motion.finish();
            }
            if animating && !cx.reduce_motion() {
                window.request_animation_frame();
            }
            let trailing_space = motion.trailing_space(column_count);
            let scroll = motion.handle.clone();
            let pending = motion.pending.clone();
            let browser_id = browser.id;
            for (direction, label) in [(-1, "‹"), (1, "›")] {
                header = header.child(
                    div()
                        .id(("scroll-columns", pane * 2 + usize::from(direction > 0)))
                        .h(px(34.))
                        .flex()
                        .items_center()
                        .border_b_1()
                        .border_color(p.inactive_outline())
                        .role(Role::Button)
                        .flex_none()
                        .aria_label(if direction < 0 {
                            tr_static!("panels-render-directory-scroll-columns-left")
                        } else {
                            tr_static!("panels-render-directory-scroll-columns-right")
                        })
                        .px(px(8.))
                        .text_color(p.muted)
                        .cursor_pointer()
                        .child(label)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if let Some(motion) = this.panel_scrolls.get_mut(&browser_id) {
                                motion.step(direction, column_count);
                            }
                            window.refresh();
                            cx.notify();
                        })),
                );
            }
            let mut columns = div()
                .id(("finder-columns", browser.id))
                .flex()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .w_full()
                // The scroll handler below owns the horizontal input.
                .overflow_hidden()
                .track_scroll(&scroll)
                .on_scroll(cx.listener(move |this, event: &ScrollEvent, window, cx| {
                    let delta = event.delta.pixel_delta(px(26.));
                    let (x, y): (f32, f32) = (delta.x.into(), delta.y.into());
                    let amount = if event.modifiers.shift {
                        if x == 0. { y } else { x }
                    } else if x.abs() > y.abs() {
                        x
                    } else {
                        return;
                    };
                    if amount == 0. {
                        return;
                    }
                    let Some(motion) = this.panel_scrolls.get_mut(&browser_id) else {
                        return;
                    };
                    motion.scroll_by(amount, column_count);
                    cx.stop_propagation();
                    window.refresh();
                    cx.notify();
                }));
            for (index, directory) in browser.columns.iter().enumerate() {
                let title = directory.path.label();
                columns = columns.child(
                    div()
                        .w(px(COLUMN_WIDTH))
                        .min_w(px(COLUMN_WIDTH))
                        .h_full()
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .border_r_1()
                        .border_color(p.inactive_outline())
                        .child(
                            div()
                                .id(("column-header", directory.id))
                                .role(Role::Button)
                                .aria_label(crate::tr!("panel-column", title = title.clone()))
                                .h(px(26.))
                                .flex_shrink_0()
                                .px(px(10.))
                                .py(px(4.))
                                .text_size(px(11.))
                                .bg(p.secondary)
                                .text_color(if active && browser.active == index {
                                    p.accent
                                } else {
                                    p.muted
                                })
                                .child(text(title))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if let Some(browser) = this.browser_mut(pane) {
                                        browser.select_column(index);
                                    }
                                    this.focus_pane(pane, window, cx);
                                    this.persist(cx);
                                })),
                        )
                        .child(
                            div()
                                .relative()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_h_0()
                                .child(self.panel_entries(
                                    (pane, index),
                                    directory.clone(),
                                    layout,
                                    active && browser.active == index,
                                    window,
                                    cx,
                                ))
                                .when(directory.entries.len() > layout.rows, |list| {
                                    let rows = crate::column_scroll::Rows {
                                        bounds: Default::default(),
                                        id: directory.id,
                                        top: directory.top,
                                        visible: layout.rows,
                                        total: directory.entries.len(),
                                        pending: pending.clone(),
                                    };
                                    let bounds = rows.bounds.clone();
                                    list.child(
                                        canvas(move |rect, _, _| bounds.set(rect), |_, _, _, _| ())
                                            .absolute()
                                            .size_full(),
                                    )
                                    .child(
                                        crate::column_scroll::thin(
                                            Scrollbar::vertical(&rows)
                                                .id(("column-rows", directory.id)),
                                        ),
                                    )
                                }),
                        ),
                );
            }
            let blank_space = div()
                .id(("columns-drop-space", browser.id))
                .w(px(trailing_space))
                .flex_grow(1.)
                .flex_shrink_0()
                .h_full();
            columns = columns.child(self.file_drop_target(
                blank_space,
                (d.id, d.generation),
                None,
                false,
                cx,
            ));
            // Keep the overlay outside the scrolling strip: an absolute child
            // of that strip inherits its content extent and scroll offset.
            div()
                .id(("columns-viewport", browser.id))
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .w_full()
                .overflow_hidden()
                .child(columns)
                .child(crate::column_scroll::thin(
                    Scrollbar::horizontal(&scroll)
                        .id(("column-strip", browser.id))
                        .viewport_from_layout(),
                ))
                .into_any_element()
        } else {
            let mut list = div().flex().flex_col().flex_1().min_h_0();
            if layout.presentation == Presentation::Details {
                let mut header = div()
                    .flex()
                    .items_center()
                    .h(px(26.))
                    .flex_shrink_0()
                    .px(px(10.))
                    .gap(px(8.))
                    .text_size(px(11.))
                    .text_color(p.muted)
                    .bg(p.secondary);
                for (label, command, width) in [
                    (tr_static!("panels-render-directory-name"), "sort-name", 0.),
                    (tr_static!("panels-render-directory-size"), "sort-size", 64.),
                    (
                        tr_static!("panels-render-directory-kind"),
                        "sort-extension",
                        60.,
                    ),
                    (
                        tr_static!("panels-render-directory-modified"),
                        "sort-date",
                        126.,
                    ),
                ] {
                    header = header.child(
                        div()
                            .id(SharedString::from(format!("sort-{pane}-{command}")))
                            .role(Role::Button)
                            .aria_label(crate::tr!("panel-sort", label = label))
                            .when(width == 0., |s| s.flex_1().min_w_0())
                            .when(width > 0., |s| s.w(px(width)))
                            .when(command == "sort-size", |s| s.text_right())
                            .cursor_pointer()
                            .hover(move |s| s.text_color(p.accent))
                            .child(label)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.active = pane;
                                this.run(command, window, cx);
                            })),
                    );
                }
                list = list.child(header);
            }
            list.child(self.panel_entries(
                (pane, browser.active),
                d.clone(),
                layout,
                active,
                window,
                cx,
            ))
            .into_any_element()
        };
        let count = d
            .entries
            .iter()
            .filter(|e| !e.parent && !e.directory)
            .count();
        let bytes = d
            .entries
            .iter()
            .filter(|e| !e.parent && !e.directory)
            .map(|e| e.size)
            .sum();
        let summary = if d.loading {
            tr_static!("panels-render-directory-loading").into()
        } else if !d.marked.is_empty() {
            crate::tr!(
                "panel-marked",
                count = d.marked.len(),
                size = human_size(d.selected().iter().map(|e| e.size).sum())
            )
        } else {
            crate::tr!("panel-files", count = count, size = human_size(bytes))
        };
        let focused = d.focused();
        let status = focused
            .map(|e| {
                if e.directory {
                    let size = self.folder_sizes.readout(e.path_or_current(&d.path));
                    if e.parent {
                        size.map(|s| crate::tr!("panel-current", size = s))
                            .unwrap_or_else(|| tr_static!("panels-render-directory-up").into())
                    } else {
                        size.unwrap_or_else(|| "<DIR>".into())
                    }
                } else {
                    human_size(e.size)
                }
            })
            .unwrap_or_default();
        let focus = self.focus.clone();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(header)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .key_context(crate::system_open::file_context(pane,focused.is_some_and(|e|e.directory),focused.is_some_and(|e|e.parent),focused.and_then(|e|e.path.local()),window,cx))
                    .when(active, |s| s.track_focus(&focus))
                    .on_key_down(cx.listener(Self::pane_key))
                    .child(contents),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .h(px(26.))
                    .flex_shrink_0()
                    .px(px(12.))
                    .border_t_1()
                    .border_color(p.inactive_outline())
                    .text_size(px(11.))
                    .text_color(p.muted)
                    .child(
                        text(
                            focused
                                .map(|e| match crate::display_name::name_warning(&e.name) {
                                    Some(warning) if !e.parent => format!(
                                        "⚠ {} — {warning}",
                                        crate::display_name::display_name(&e.name)
                                    ),
                                    _ => crate::display_name::display_name(&e.name).into_owned(),
                                })
                                .unwrap_or_default(),
                        )
                        .flex_1(),
                    )
                    .child(
                        div()
                            .id(("focused-entry-size", pane))
                            .role(Role::Label)
                            .aria_label(status.clone())
                            .child(text(status)),
                    )
                    .child(text(focused.map(modified).unwrap_or_default())),
            )
            .child(
                crate::ui::panel_status(p)
                    .child(text(summary).flex_1().min_w_0().truncate())
                    .children(focused.filter(|e|active&&!e.directory&&!e.parent).and_then(|e|crate::ui::file_suggestion(cx.weak_entity(),pane as u64,self.file_suggestions(&e.path,None),p)))
                    .when(d.is_restricted(&self.settings), |bar| {
                        bar.child(
                            div()
                                .id(("folder-restricted-mode", pane))
                                .role(Role::Button)
                                .aria_label(tr_static!("panels-render-directory-restricted-mode-manage-workspace-trust"))
                                .flex()
                                .items_center()
                                .flex_shrink_0()
                                .gap_1()
                                .px_1()
                                .rounded_sm()
                                .cursor_pointer()
                                .text_color(p.accent)
                                .hover(move |s| s.bg(p.secondary))
                                .child(gpui_kit::component::Icon::from(gpui_kit::assets::IconName::Shield).size(px(13.)))
                                .child(tr_static!("panels-render-directory-restricted-mode"))
                                .tooltip(|window, cx| gpui_kit::component::tooltip::Tooltip::new(
                                    tr_static!("panels-render-directory-review-folder-trust-to-enable-restricted")
                                ).build(window, cx))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.focus_pane(pane, window, cx);
                                    this.run("manage-workspace-trust", window, cx);
                                })),
                        )
                    }).children(menu).children(self.panel_git_status(pane, cx.weak_entity())),
            )
            .into_any_element()
    }
}
