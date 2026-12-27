use crate::{
    app::*, archive::Location, icon_theme::IconKind, model::*, operations::OperationKind,
    quick_actions, terminal, theme::Palette,
    viewer_presentation::Presentation as ViewerPresentation, workspace,
};
use dotdir_core::copy::{ConflictPolicy, ConflictResolution, SymlinkMode};
use dotdir_extension_host::PanelNode;
use gpui_kit::{
    base::{
        Checkbox, CheckboxState,
        input::{CellCaret, CellCaretShape},
    },
    component::{
        Icon, IconName,
        button::{Button, ButtonCustomVariant, ButtonVariants},
        input::{Editor, Input, Redo, Textarea, Undo},
        menu::{ContextMenuExt, PopupMenu, PopupMenuItem},
        popover::Popover,
        progress::{Progress, ProgressCircle},
        resizable::resize_handle,
    },
    prelude::FluentBuilder,
    *,
};
use serde_json::json;
use std::rc::Rc;
use std::{ffi::OsStr, time::Duration};

pub(crate) const STATUS_FONT_SIZE: f32 = 11.;
pub(crate) const STATUS_HEIGHT: f32 = 18.;
const WINDOW_STATUS_HEIGHT: f32 = 30.;
const CONTROL_HEIGHT: f32 = 26.;

pub(crate) fn panel_status(p: Palette) -> Div {
    div()
        .h(px(STATUS_HEIGHT))
        .flex_shrink_0()
        .min_w_0()
        .px(px(12.))
        .border_t_1()
        .border_color(p.inactive_outline())
        .text_size(px(STATUS_FONT_SIZE))
        .text_color(p.muted)
        .flex()
        .items_center()
        .gap_2()
}

const TAB_BORDER_WIDTH: Pixels = px(1.);
const TAB_BAR_HEIGHT: Pixels = px(TAB_HEIGHT);
const PANEL_TAB_INSET: Pixels = px(3.);
const TAB_RADIUS: Pixels = px(7.);
const COMMAND_ROW_HEIGHT: Pixels = px(34.);
const PANE_CORNER_RADIUS: Pixels = px(8.);

struct TabDrag {
    id: u64,
}

struct TerminalResize;
struct PanelResize;

impl Render for PanelResize {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

struct TabDragPreview {
    label: String,
    icon: TabIcon,
    palette: Palette,
}

#[derive(Clone)]
enum TabIcon {
    WebviewFile(String),
    Codicon(String),
    Themed(ImageSource),
    File(IconKind),
    Glyph(IconName),
}

impl TabIcon {
    fn render(self, palette: Palette) -> AnyElement {
        match self {
            Self::WebviewFile(path) => img(std::path::PathBuf::from(path))
                .size(px(16.))
                .flex_shrink_0()
                .object_fit(ObjectFit::Contain)
                .with_fallback(move || Self::Glyph(IconName::Settings).render(palette))
                .into_any_element(),
            Self::Codicon(name) => prompt_ui::glyph(&name)
                .map(|g| g.text_color(palette.muted).into_any_element())
                .unwrap_or_else(|| Self::Glyph(IconName::Settings).render(palette)),
            Self::Themed(source) => icon_image(source, 16.),
            Self::File(kind) => file_icon(kind, palette, 16.),
            Self::Glyph(name) => icon(name, palette.muted).flex_shrink_0().into_any_element(),
        }
    }
}

impl Render for TabDragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(28.))
            .max_w(px(200.))
            .px(px(8.))
            .rounded(px(6.))
            .border_1()
            .border_color(p.accent)
            .bg(p.bg)
            .text_color(p.fg)
            .text_size(px(12.))
            .child(self.icon.clone().render(p))
            .child(text(self.label.clone()))
    }
}

fn tab_overlaps_pane_corner(tab_left: Pixels, tab_right: Pixels, pane_left: Pixels) -> bool {
    tab_right > pane_left && tab_left < pane_left + PANE_CORNER_RADIUS
}

// Both the selected tab and the strip follow the same curve where they meet.
fn trace_tab_top(path: &mut PathBuilder, left: Pixels, right: Pixels, top: Pixels, radius: Pixels) {
    path.line_to(point(left, top + radius));
    path.curve_to(point(left + radius, top), point(left, top));
    path.line_to(point(right - radius, top));
    path.curve_to(point(right, top + radius), point(right, top));
}

fn trace_tab_edge(path: &mut PathBuilder, bounds: Bounds<Pixels>, flush_left: bool) {
    let radius = TAB_RADIUS.min(bounds.size.height / 2.);
    let left = bounds.left();
    let right = bounds.right();
    let top = bounds.top();
    let bottom = bounds.bottom();

    path.move_to(point(left, bottom));
    let left_side = if flush_left {
        left
    } else {
        // Turn outward to meet the divider when there is room beside the tab.
        path.curve_to(
            point(left + radius, bottom - radius),
            point(left + radius, bottom),
        );
        left + radius
    };
    trace_tab_top(path, left_side, right - radius, top, radius);
    path.line_to(point(right - radius, bottom - radius));
    path.curve_to(point(right, bottom), point(right - radius, bottom));
}

fn shell_icon(shell: &str, color: Hsla) -> AnyElement {
    let name = shell
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(shell)
        .to_ascii_lowercase();
    let glyph = match name.strip_suffix(".exe").unwrap_or(&name) {
        "bash" => "terminal-bash",
        "cmd" => "terminal-cmd",
        "powershell" | "pwsh" => "terminal-powershell",
        "tmux" => "terminal-tmux",
        "wsl" => "terminal-linux",
        "zsh" => {
            return svg()
                .data(include_bytes!("../assets/zsh.svg"))
                .size(px(16.))
                .flex_shrink_0()
                .text_color(color)
                .into_any_element();
        }
        "fish" => {
            return svg()
                .data(include_bytes!("../assets/fish.svg"))
                .size(px(16.))
                .flex_shrink_0()
                .text_color(color)
                .into_any_element();
        }
        _ => "terminal",
    };
    prompt_ui::glyph(glyph)
        .unwrap_or_else(div)
        .text_size(px(16.))
        .text_color(color)
        .flex_shrink_0()
        .into_any_element()
}

// Shell titles often look like user@host:~/project/src. Keep the shortest
// recognizable path suffix, adding parents only when another tab needs them.
fn terminal_tab_labels(titles: &[String]) -> Vec<String> {
    fn path(title: &str) -> Option<&str> {
        let value = title
            .split_once(':')
            .filter(|(prefix, _)| prefix.contains('@') && !prefix.contains(char::is_whitespace))
            .map_or(title, |(_, path)| path.trim_start());
        let drive = value
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
            && value.get(1..3).is_some_and(|s| matches!(s, ":\\" | ":/"));
        if !(drive
            || value.starts_with('/')
            || value.starts_with("~/")
            || value == "~"
            || value.starts_with("\\\\"))
        {
            return None;
        }
        let trimmed = value.trim_end_matches(['/', '\\']);
        Some(if trimmed.is_empty() || (drive && trimmed.len() == 2) {
            value
        } else {
            trimmed
        })
    }

    let paths: Vec<_> = titles.iter().map(|title| path(title)).collect();
    titles
        .iter()
        .enumerate()
        .map(|(i, title)| {
            let Some(path) = paths[i] else {
                return title.clone();
            };
            if paths
                .iter()
                .enumerate()
                .any(|(j, other)| i != j && *other == Some(path) && titles[j] != *title)
            {
                if let Some((host, _)) =
                    title.split_once(':').filter(|(host, _)| host.contains('@'))
                {
                    let leaf = path
                        .rsplit(['/', '\\'])
                        .next()
                        .filter(|s| !s.is_empty())
                        .unwrap_or(path);
                    return format!("{host} · {leaf}");
                }
                return title.clone();
            }
            for (offset, _) in path.rmatch_indices(['/', '\\']) {
                let suffix = &path[offset + 1..];
                if !suffix.is_empty()
                    && !titles.iter().enumerate().any(|(j, other)| {
                        let other = paths[j].unwrap_or(other);
                        other != path
                            && other.strip_suffix(suffix).is_some_and(|prefix| {
                                prefix.is_empty() || prefix.ends_with(['/', '\\'])
                            })
                    })
                {
                    return suffix.to_owned();
                }
            }
            path.to_owned()
        })
        .collect()
}

struct TabStrip<'a> {
    palette: Palette,
    selected: usize,
    count: usize,
    scroll: &'a ScrollHandle,
    outline: Hsla,
}

impl TabStrip<'_> {
    fn frame(&self, inset: Pixels) -> impl IntoElement + use<> {
        let p = self.palette;
        let outline = self.outline;
        let scroll = self.scroll.clone();
        let selected = self.selected;
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let divider = bounds.top() + TAB_BAR_HEIGHT - TAB_BORDER_WIDTH;
                let half = TAB_BORDER_WIDTH / 2.;
                let left = bounds.left() + half;
                let right = bounds.right() - half;
                let top = bounds.top() + inset + half;
                let mut corners = Corners::all(PANE_CORNER_RADIUS);
                let offset = scroll.offset().x;
                if scroll.bounds_for_item(selected).is_some_and(|tab| {
                    tab_overlaps_pane_corner(
                        tab.left() + offset,
                        tab.right() + offset,
                        bounds.left(),
                    )
                }) {
                    corners.top_left = px(0.);
                }

                // Continue the dim sides down to the tangent of each panel corner.
                // Paint behind the tabs so the selected outline takes precedence.
                let mut strip = PathBuilder::stroke(TAB_BORDER_WIDTH);
                strip.move_to(point(left, divider + corners.top_left));
                trace_tab_top(&mut strip, left, right, top, TAB_RADIUS);
                strip.line_to(point(right, divider + corners.top_right));
                if let Ok(path) = strip.build() {
                    window.paint_path(path, p.inactive_outline().opacity(0.55));
                }

                window.paint_quad(quad(
                    Bounds::from_corners(point(bounds.left(), divider), bounds.bottom_right()),
                    corners,
                    p.bg,
                    Edges::all(TAB_BORDER_WIDTH),
                    outline,
                    BorderStyle::Solid,
                ));
            },
        )
        .absolute()
        .inset_0()
    }

    fn foreground(&self, index: usize) -> Hsla {
        if index == self.selected {
            self.palette.fg
        } else {
            self.palette.muted
        }
    }

    fn header(&self, id: impl Into<ElementId>, index: usize, label: String) -> Stateful<Div> {
        let p = self.palette;
        let selected = index == self.selected;
        let tab_fg = self.foreground(index);
        let surface = if selected {
            p.bg
        } else {
            p.bg.blend(black().opacity(if p.mode.is_dark() { 0.10 } else { 0.032 }))
        };
        div()
            .id(id)
            .relative()
            .role(Role::Tab)
            .aria_label(label)
            .aria_selected(selected)
            .group("strip-tab")
            .flex()
            .items_center()
            .gap(px(6.))
            .h_full()
            .flex_shrink_0()
            .min_w(px(64.))
            .max_w(px(200.))
            .px(px(11.))
            .when(index == 0, |tab| tab.pl(px(13.)))
            .text_color(tab_fg)
            .text_size(px(12.))
            .cursor_pointer()
            .child(tab_surface(
                surface,
                self.outline,
                selected.then(|| self.scroll.clone()),
            ))
            .when(
                !selected && index + 1 < self.count && index + 1 != self.selected,
                |tab| {
                    tab.child(
                        div()
                            .absolute()
                            .right_0()
                            .top(px(6.))
                            .bottom(px(6.))
                            .w(px(1.))
                            .bg(p.fg.opacity(0.12))
                            .group_hover("strip-tab", |s| s.invisible()),
                    )
                },
            )
    }

    fn close(&self, id: u64, index: usize, dirty: bool) -> Stateful<Div> {
        let marker = dirty.then(|| {
            div()
                .size(px(8.))
                .rounded_full()
                .bg(self.foreground(index))
                .into_any_element()
        });
        self.close_with_marker(id, index, marker)
    }
    fn close_with_marker(
        &self,
        id: u64,
        index: usize,
        marker: Option<AnyElement>,
    ) -> Stateful<Div> {
        let tab_fg = self.foreground(index);
        let marked = marker.is_some();
        div()
            .id(("close-tab", id as usize))
            .relative()
            .role(Role::Button)
            .aria_label(tr_static!("ui-close-with-marker-close-tab"))
            .group("strip-tab-close")
            .ml_auto()
            .flex()
            .items_center()
            .justify_center()
            .size(px(18.))
            .flex_shrink_0()
            .rounded(px(4.))
            .cursor_pointer()
            .when(!marked, |s| {
                s.invisible().group_hover("strip-tab", |s| s.visible())
            })
            .hover(move |s| s.bg(tab_fg.opacity(0.14)))
            .when_some(marker, |s, marker| {
                s.child(
                    div()
                        .child(marker)
                        .group_hover("strip-tab-close", |s| s.invisible()),
                )
            })
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(marked, |s| {
                        s.invisible()
                            .group_hover("strip-tab-close", |s| s.visible())
                    })
                    .child(icon(IconName::Close, tab_fg).size(px(14.))),
            )
    }
}

fn tab_surface(color: Hsla, border: Hsla, selected: Option<ScrollHandle>) -> impl IntoElement {
    let is_selected = selected.is_some();
    let shape = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let pane_left = selected.as_ref().map(|scroll| scroll.bounds().left());
            let flush_left = pane_left.is_some_and(|left| (bounds.left() - left).abs() < px(0.01));
            let divider_top = bounds.bottom() - TAB_BORDER_WIDTH;
            let edge_bottom = if let Some(pane_left) = pane_left {
                // Keep the pane's left stroke intact when a tab extends past the clip.
                let divider_left = bounds.left().max(pane_left + TAB_BORDER_WIDTH);
                if divider_left < bounds.right() {
                    window.paint_quad(fill(
                        Bounds::from_corners(
                            point(divider_left, divider_top),
                            bounds.bottom_right(),
                        ),
                        color,
                    ));
                }
                divider_top + TAB_BORDER_WIDTH / 2.
            } else {
                divider_top
            };
            // Keep strokes at the viewport edge inside the scroll clip.
            let left = if flush_left {
                bounds.left() + TAB_BORDER_WIDTH / 2.
            } else {
                bounds.left()
            };
            let edge_bounds = Bounds::from_corners(
                point(left, bounds.top() + TAB_BORDER_WIDTH / 2.),
                point(bounds.right(), edge_bottom),
            );
            let mut path = PathBuilder::fill();
            trace_tab_edge(&mut path, edge_bounds, flush_left);
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, color);
            }

            if is_selected {
                let mut edge = PathBuilder::stroke(TAB_BORDER_WIDTH);
                trace_tab_edge(&mut edge, edge_bounds, flush_left);
                if let Ok(edge) = edge.build() {
                    window.paint_path(edge, border);
                }
            }
        },
    )
    .size_full();

    div()
        .absolute()
        .inset_0()
        .when(!is_selected, |surface| {
            surface
                // Leave the strip's top stroke visible through hover changes.
                .top(TAB_BORDER_WIDTH)
                .invisible()
                .group_hover("strip-tab", |s| s.visible())
        })
        .child(shape)
}

pub(crate) fn icon(name: IconName, color: Hsla) -> Icon {
    Icon::new(name).size(px(16.)).text_color(color)
}
fn icon_image(source: ImageSource, size: f32) -> AnyElement {
    img(source)
        .size(px(size))
        .flex_shrink_0()
        .object_fit(ObjectFit::Contain)
        .into_any_element()
}
fn file_icon(kind: IconKind, palette: Palette, size: f32) -> AnyElement {
    if matches!(kind, IconKind::Folder | IconKind::RootFolder) {
        let radius = px(if size > 16. { 4. } else { 1. });
        div()
            .relative()
            .size(px(size))
            .flex_shrink_0()
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(size * 0.18))
                    .w(px(size * 0.44))
                    .h(px(size * 0.28))
                    .rounded(radius)
                    .bg(palette.folder),
            )
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(size * 0.3))
                    .w(px(size))
                    .h(px(size * 0.62))
                    .rounded(radius)
                    .bg(palette.folder),
            )
            .into_any_element()
    } else {
        let (glyph, color) = if matches!(
            kind,
            IconKind::ExpandedFolder | IconKind::ExpandedRootFolder
        ) {
            (IconName::FolderOpen, palette.folder)
        } else {
            (IconName::File, palette.muted)
        };
        icon(glyph, color)
            .size(px(size))
            .flex_shrink_0()
            .into_any_element()
    }
}
pub(crate) fn text(value: impl Into<SharedString>) -> Div {
    let value = value.into();
    // Labels often embed file names; never let them reorder or hide text.
    let value = match crate::display_name::sanitize_label(&value) {
        std::borrow::Cow::Borrowed(_) => value,
        std::borrow::Cow::Owned(escaped) => escaped.into(),
    };
    div()
        .overflow_hidden()
        .text_ellipsis()
        .whitespace_nowrap()
        .child(value)
}
mod dialogs;
mod extension_panels;
mod panels;
mod settings;
mod splitters;
mod terminal_panel;

impl DotDir {
    fn themed_file_icon(&self, name: &str, kind: IconKind, size: f32) -> Option<ImageSource> {
        self.themed_icon_at(
            self.directory(self.active)
                .and_then(|d| d.settings_root.as_deref()),
            name,
            kind,
            size,
        )
    }
    fn themed_icon_at(
        &self,
        root: Option<&std::path::Path>,
        name: &str,
        kind: IconKind,
        size: f32,
    ) -> Option<ImageSource> {
        self.icon_styles.borrow_mut().image(
            self.icon_theme.as_ref()?,
            &self.settings.vscode,
            root,
            name,
            kind,
            !self.palette.mode.is_dark(),
            self.palette.high_contrast,
            size,
            self.palette.fg,
        )
    }
    fn file_tab_label(&self, name: &OsStr, kind: IconKind) -> (String, TabIcon) {
        self.file_tab_at(
            self.directory(self.active)
                .and_then(|d| d.settings_root.as_deref()),
            name,
            kind,
        )
    }
    fn file_tab_at(
        &self,
        root: Option<&std::path::Path>,
        name: &OsStr,
        kind: IconKind,
    ) -> (String, TabIcon) {
        let name = name.to_string_lossy();
        let label = crate::display_name::display_name(&name).into_owned();
        let icon = self
            .themed_icon_at(root, &name, kind, 16.)
            .map(TabIcon::Themed)
            .unwrap_or(TabIcon::File(kind));
        (label, icon)
    }
    pub(crate) fn entry_icon_at(
        &self,
        root: Option<&std::path::Path>,
        name: &str,
        kind: IconKind,
        size: f32,
    ) -> AnyElement {
        self.themed_icon_at(root, name, kind, size)
            .map(|src| icon_image(src, size))
            .unwrap_or_else(|| file_icon(kind, self.palette, size))
    }
    pub(crate) fn entry_icon(&self, name: &str, kind: IconKind, size: f32) -> AnyElement {
        self.themed_file_icon(name, kind, size)
            .map(|source| icon_image(source, size))
            .unwrap_or_else(|| file_icon(kind, self.palette, size))
    }
    pub(crate) fn compact_icon(
        &self,
        id: impl Into<ElementId>,
        icon: &'static str,
        label: &'static str,
    ) -> Stateful<Div> {
        let p = self.palette;
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(label)
            .size(px(24.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .cursor_pointer()
            .text_color(p.fg)
            .hover(move |s| s.bg(p.fg.opacity(0.12)))
            .child(
                div()
                    .font_family("codicon")
                    .font_weight(FontWeight::NORMAL)
                    .text_size(px(16.))
                    .line_height(px(16.))
                    .child(prompt_ui::icon_character(icon).unwrap_or("•")),
            )
            .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(label).build(w, cx))
    }
    pub(crate) fn compact_action(
        &self,
        id: impl Into<ElementId>,
        icon: &'static str,
        label: &'static str,
        f: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        self.compact_icon(id, icon, label)
            .on_click(cx.listener(move |this, _, w, cx| {
                cx.stop_propagation();
                f(this, w, cx)
            }))
    }
    pub(crate) fn button(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        f: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        self.styled_button(id, label, f, false, cx)
    }

    pub(crate) fn primary_button(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        f: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        self.styled_button(id, label, f, true, cx)
    }

    fn styled_button(
        &self,
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        f: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        primary: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let p = self.palette;
        let label = label.into();
        let f: crate::mnemonics::Activate = Rc::new(f);
        let caption = self.mnemonics.label(label.clone(), f.clone());
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(label.clone())
            .tab_index(0)
            .flex()
            .items_center()
            .justify_center()
            .min_h(px(CONTROL_HEIGHT))
            .line_height(px(18.))
            .px(px(12.))
            .py(px(2.))
            .rounded(px(3.))
            .border_1()
            .border_color(if primary {
                p.accent.opacity(0.)
            } else {
                p.inactive_outline()
            })
            .bg(if primary { p.accent } else { p.input })
            .when(primary, |s| s.text_color(p.accent_fg))
            .cursor_pointer()
            .hover(move |s| {
                s.bg(if primary {
                    p.accent.opacity(0.86)
                } else {
                    p.selected
                })
            })
            .child(caption)
            .on_click(cx.listener(move |this, _, window, cx| {
                f(this, window, cx);
                if !this.shutting_down {
                    window.refresh();
                }
            }))
    }
}

impl Modal {
    fn dismiss_on_outside_click(&self) -> bool {
        match self {
            Self::ExtensionPrompt(form) => !form.state.ignore_focus_out,
            Self::RemoteConnections { busy, .. } => !busy,
            Self::Conflict { .. }
            | Self::ExternalChange { .. }
            | Self::SshPrompt { .. }
            | Self::ArchivePassword { .. } => false,
            #[cfg(windows)]
            Self::DeleteLocked { .. } => false,
            Self::Prompt { kind, .. } => !matches!(
                kind,
                PromptKind::CloseTab { .. }
                    | PromptKind::CloseOtherTabs { .. }
                    | PromptKind::Quit
                    | PromptKind::QuitApplication { .. }
                    | PromptKind::RemoveLocal { .. }
                    | PromptKind::DeleteArchive(_)
                    | PromptKind::DeleteRemote(_)
                    | PromptKind::CloseTerminal(_)
                    | PromptKind::PanelAction(_)
                    | PromptKind::OpenExternal { .. }
                    | PromptKind::ForgetCollection(..)
            ),
            _ => true,
        }
    }
}

fn dialog_backdrop(content: impl IntoElement, window: &Window, cx: &App) -> Stateful<Div> {
    let radii = component::window_corner_radii(window, cx);
    div()
        .id("modal-backdrop")
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .justify_center()
        .rounded_bl(radii.bottom_left)
        .rounded_br(radii.bottom_right)
        .bg(gpui_kit::rgba(0x00000070))
        .child(content)
}

// Viewer entities render their own footer, so resolve the current panel at paint time.
#[derive(Clone, IntoElement)]
pub(crate) struct PanelGit {
    pub owner: WeakEntity<DotDir>,
    pub pane: usize,
}

impl RenderOnce for PanelGit {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        self.owner
            .upgrade()
            .and_then(|owner| owner.read(cx).panel_git_status(self.pane, self.owner))
            .map(IntoElement::into_any_element)
            .unwrap_or_else(|| Empty.into_any_element())
    }
}

impl DotDir {
    fn status_items(&self, pane: usize, folder: Option<&std::path::Path>) -> [Vec<AnyElement>; 2] {
        let p = self.palette;
        let document = self
            .pane_document(pane)
            .and_then(|id| self.documents.get(&id));
        let path = document.and_then(|doc| doc.path.local());
        let filter = path.map(|path| {
            let language = document
                .and_then(|d| d.requested_language())
                .or_else(|| {
                    document
                        .and_then(|d| d.services.primary())
                        .map(|b| b.language.as_str())
                })
                .or_else(|| {
                    crate::extension_adapter::language_extension(
                        &self.vscode_extensions,
                        &self.settings.vscode,
                        path,
                    )
                    .map(|(_, l)| l)
                })
                .unwrap_or_else(|| crate::extension_adapter::language_id(path));
            (language, "file", path.to_str().unwrap_or(""))
        });
        let sessions: Vec<_> = document
            .into_iter()
            .flat_map(|doc| doc.services.buffers.iter().map(|buffer| buffer.session()))
            .collect();
        let status_items = |alignment| {
            self.extension_status
                .visible(alignment, &sessions, filter, folder)
                .enumerate()
                .map(move |(i, (item, click))| {
                    let tip = item.tooltip.clone();
                    let markdown = item.markdown;
                    let icons = item.icons;
                    let commands = item.commands.clone();
                    let follow = click.clone();
                    div()
                        .id((
                            if alignment == 1 {
                                "left-status"
                            } else {
                                "right-status"
                            },
                            i,
                        ))
                        .text_size(px(11.))
                        .max_w(px(220.))
                        .truncate()
                        .text_color(match item.severity {
                            2 => p.error,
                            1 => p.accent,
                            _ => p.fg,
                        })
                        .when(item.busy, |el| el.child("◌ "))
                        .child(prompt_ui::icon_label(&item.text))
                        .when(!tip.is_empty(), |el| {
                            use gpui_kit::component::tooltip::Tooltip;
                            if !markdown {
                                return el
                                    .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx));
                            }
                            el.hoverable_tooltip(move |w, cx| {
                                let source = if icons {
                                    crate::markdown_view::theme_icons(&tip)
                                } else {
                                    tip.clone()
                                };
                                let commands = commands.clone();
                                let follow = follow.clone();
                                Tooltip::element(move |window, _| {
                                    let size = window.viewport_size();
                                    div()
                                        .id("status-tooltip-scroll")
                                        .w((size.width * 0.8).min(px(360.)))
                                        .max_h(size.height * 0.55)
                                        .overflow_y_scroll()
                                        .py_1()
                                        .font(crate::markdown_view::icon_font(window))
                                        .child(crate::markdown_view::status_markdown(
                                            source.clone(),
                                            commands.clone(),
                                            follow.clone(),
                                        ))
                                })
                                .build(w, cx)
                            })
                        })
                        .when(item.clickable, |el| {
                            el.cursor_pointer().on_click(move |_, _, _| click(None))
                        })
                        .into_any_element()
                })
                .collect::<Vec<_>>()
        };

        [status_items(1), status_items(2)]
    }

    pub(crate) fn panel_git_status(&self, pane: usize, owner: WeakEntity<Self>) -> Option<Div> {
        use gpui_kit::component::tooltip::Tooltip;
        let location = self.pane_location(pane);
        let directory = self.directory(pane);
        if let Some(d) = directory
            && let Location::Provider(path) = &d.path
            && path.scheme() == "sftp"
            && let Some(state) = self.mount_status(path)
        {
            use crate::filesystems::MountStatus;
            let (id, generation) = (d.id, d.generation);
            let label = match state {
                MountStatus::Authenticating if d.loading => tr_static!("sftp-authenticating"),
                _ if d.loading => tr_static!("sftp-connecting"),
                _ if d.error.is_some() => tr_static!("sftp-failed"),
                MountStatus::Connected => tr_static!("sftp-connected"),
                _ => tr_static!("sftp-disconnected"),
            };
            return Some(
                div().ml_auto().child(
                    div()
                        .id(("sftp-status", pane))
                        .role(Role::Button)
                        .cursor_pointer()
                        .hover(|s| s.underline())
                        .child(label)
                        .on_click(move |_, _, cx| {
                            let _ =
                                owner.update(cx, |this, cx| this.retry_listing(id, generation, cx));
                        }),
                ),
            );
        }
        let retained = directory
            .and_then(|d| d.retained_path(std::time::Instant::now()))
            .and_then(Location::local);
        let folder = retained.or_else(|| location.local())?;
        let canonical = retained
            .or_else(|| directory.and_then(|dir| dir.canonical_folder.as_deref()))
            .unwrap_or(folder);
        let [left, right] = self.status_items(pane, Some(canonical));
        let bar = div()
            .flex()
            .items_center()
            .ml_auto()
            .justify_end()
            .min_w_0()
            .max_w(px(320.))
            .overflow_hidden()
            .text_color(self.palette.fg);
        if !left.is_empty() || !right.is_empty() {
            return Some(
                bar.child(
                    div()
                        .id(("repository-controls", pane))
                        .flex()
                        .items_center()
                        .gap_1()
                        .min_w_0()
                        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                            let _ = owner.update(cx, |this, cx| this.focus_pane(pane, window, cx));
                        })
                        .children(left)
                        .children(right),
                ),
            );
        }
        let button = div()
            .id(("panel-git-status", pane))
            .role(Role::Button)
            .flex()
            .items_center()
            .min_w_0()
            .overflow_hidden()
            .cursor_pointer()
            .hover(|s| s.underline())
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    this.focus_pane(pane, window, cx);
                    this.open_source_control(window, cx);
                });
            });
        if let Some(root) = self.native_git.ownership_blocked(folder) {
            let tip = crate::tr!("git-trust-tip", path = root.display().to_string());
            return Some(
                bar.child(
                    button
                        .aria_label(tip.clone())
                        .text_color(self.palette.accent)
                        .child(prompt_ui::icon_label("$(warning) "))
                        .child(text(crate::tr!("git-trust-status")).truncate())
                        .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx)),
                ),
            );
        }
        let repo = if retained.is_some() {
            self.native_git.displayed_repository(folder)
        } else {
            self.native_git.repository(folder)
        }?;
        let tracking = repo
            .tracking
            .map(|(ahead, behind)| format!("  ↑{ahead} ↓{behind}"))
            .unwrap_or_default();
        let mut tip = crate::tr!("scm-title", repo = repo.root.display().to_string());
        if repo.tracking.is_some() {
            tip.push('\n');
            tip.push_str(&crate::tr!("scm-tracking"));
        }
        Some(
            bar.child(
                button
                    .aria_label(crate::tr!(
                        "panel-git-open",
                        branch = repo.branch.as_str(),
                        count = repo.count,
                        tracking = tracking.as_str()
                    ))
                    .child(prompt_ui::icon_label(&format!(
                        "$(source-control) Git {}  $(git-branch) ",
                        repo.count
                    )))
                    .child(
                        text(format!("{}{tracking}", repo.branch))
                            .min_w_0()
                            .truncate(),
                    )
                    .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx)),
            ),
        )
    }
}

impl Render for DotDir {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.reconcile_editor_layout();
        self.sync_command_owner(window, cx);
        let caret = self.terminal_caret();
        if self.command_line.read(cx).cell_caret() != Some(caret) {
            self.command_line
                .update(cx, |input, cx| input.set_cell_caret(Some(caret), cx));
        }
        self.file_decorations.begin();
        self.update_preview_display(window, cx);
        let mut composed = false;
        for (pane, panel) in self.panes.iter().enumerate() {
            for (index, tab) in panel.tabs.iter().enumerate() {
                if let Some(view) = tab.content.webview() {
                    // A modal covers the surface but the extension still sees a visible tab.
                    let visible = self.pane_visible(pane) && panel.active == index;
                    composed |= visible && view.surface.as_ref().is_some_and(|s| s.composed());
                    view.layout(
                        visible,
                        visible && self.active == pane,
                        pane,
                        self.has_dialog() || self.floating.page.is_some(),
                    );
                }
            }
        }
        let p = self.palette;
        let chrome = p.window_background(window.is_window_active());
        let radii = component::window_corner_radii(window, cx);
        let activity = self.last_window_activity.clone();
        let mut root = div()
            .id("dotdir")
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        macro_rules! observe_input {
                            ($event:ty) => {{
                                let activity = activity.clone();
                                window.on_mouse_event(move |_: &$event, phase, _, _| {
                                    if phase == DispatchPhase::Capture {
                                        activity.set(std::time::Instant::now());
                                    }
                                });
                            }};
                        }
                        observe_input!(MouseMoveEvent);
                        observe_input!(MouseDownEvent);
                        observe_input!(ScrollEvent);
                    },
                )
                .absolute()
                .size_full(),
            )
            .on_drag_move(|event: &DragMoveEvent<ExternalPaths>, window, cx| {
                // GPUI translates native drops to mouse events after it updates input
                // modality. A window last used by keyboard would ignore all drop hitboxes.
                if window.last_input_was_keyboard() {
                    let movement = event.event.clone();
                    window.defer(cx, move |window, cx| {
                        if cx.has_active_drag() && window.last_input_was_keyboard() {
                            window.dispatch_event(PlatformInput::MouseMove(movement), cx);
                        }
                    });
                }
            })
            .map(|root| {
                #[cfg(target_os = "windows")]
                let root = root.on_drag_move(Self::export_windows_drag);
                root
            })
            .key_context(self.extension_key_context(window, cx))
            .relative()
            .w_full()
            .flex_1()
            .min_h_0()
            .rounded_bl(radii.bottom_left)
            .rounded_br(radii.bottom_right)
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(chrome)
            .text_color(p.fg)
            .text_size(px(self.settings.font_size))
            .font_family(
                self.settings
                    .ui_font_family
                    .clone()
                    .unwrap_or_else(|| ".AppleSystemUIFont".into()),
            )
            .on_action(cx.listener(Self::on_command))
            .on_action(cx.listener(Self::on_extension_shortcut))
            .on_action(cx.listener(Self::run_file_menu))
            .on_action(cx.listener(Self::run_resource_menu))
            .on_modifiers_changed(
                cx.listener(|this, event: &ModifiersChangedEvent, window, cx| {
                    if !event.shift {
                        this.end_shift_selection();
                    }
                    cx.notify();
                    window.refresh();
                }),
            )
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let m = event.keystroke.modifiers;
                if m == Modifiers::default()
                    && this.remote_result_key(&event.keystroke.key, window, cx)
                {
                    cx.stop_propagation();
                    window.prevent_default();
                    return;
                }
                if !m.control
                    && !m.platform
                    && !m.alt
                    && matches!(event.keystroke.key.as_str(), "tab" | "escape")
                    && let Some(doc) = this
                        .active_document()
                        .and_then(|id| this.documents.get(&id))
                    && doc.input.read(cx).focus_handle(cx).is_focused(window)
                    && doc.input.read(cx).custom_completion_menu().is_none()
                    && doc.input.update(cx, |s, cx| {
                        if event.keystroke.key == "escape" {
                            s.cancel_snippet()
                        } else {
                            s.step_snippet(m.shift, cx)
                        }
                    })
                {
                    cx.stop_propagation();
                    window.prevent_default();
                    cx.notify();
                    return;
                }
                this.last_window_activity.set(std::time::Instant::now());
                if this.has_dialog()
                    && let Some(action) = this.mnemonics.action(&event.keystroke)
                {
                    if !event.is_held {
                        this.activate_dialog_label(&action, window, cx);
                    }
                    cx.stop_propagation();
                    window.prevent_default();
                    return;
                }
                if this.overlay_visible() {
                    let key = event.keystroke.key.as_str();
                    if !event.is_held
                        && (key == "escape" || key == "enter" && !this.error_messages.is_empty())
                    {
                        this.dismiss(window, cx);
                    }
                    cx.stop_propagation();
                    window.prevent_default();
                    return;
                }
                if !this.has_dialog()
                    && this.market_open()
                    && this
                        .market_input
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window)
                {
                    let key = event.keystroke.key.as_str();
                    match key {
                        "up" | "down" => this.move_market_selection(key == "down", cx),
                        "enter" => {
                            let query = this.market_input.read(cx).value().to_string();
                            if !this.market.installed_only {
                                this.search_marketplace(&query, 0, cx);
                            }
                        }
                        _ => return,
                    }
                    cx.stop_propagation();
                    window.prevent_default();
                    return;
                }
                if this.handle_panel_menu_key(event, window, cx) {
                    cx.stop_propagation();
                    window.prevent_default();
                    return;
                }
                if event.keystroke.key == "escape" {
                    if this.dismiss_hover(cx) {
                        cx.stop_propagation();
                        window.prevent_default();
                        return;
                    }
                } else if !this.hover.contains(window.mouse_position()) {
                    this.dismiss_hover(cx);
                }
                if this.modal.is_some() {
                    let key = event.keystroke.key.as_str();
                    if this.error_messages.is_empty() && this.history_key(key, window, cx) {
                        cx.stop_propagation();
                        window.prevent_default();
                        return;
                    }
                    let transfer = matches!(
                        this.modal,
                        Some(Modal::Prompt {
                            kind: PromptKind::Transfer { .. },
                            ..
                        })
                    );
                    if this.modal_dropdown_open.is_some()
                        || (transfer && window.default_prevented())
                    {
                        return;
                    }
                    if key == "escape" {
                        if !this.close_path_suggestions(cx) {
                            this.dismiss(window, cx);
                        }
                        cx.stop_propagation();
                        window.prevent_default();
                    } else if matches!(
                        this.modal,
                        Some(Modal::Conflict { .. } | Modal::ExternalChange { .. })
                    ) && matches!(key, "left" | "right" | "tab")
                    {
                        let count = match &this.modal {
                            Some(Modal::ExternalChange {
                                observed: Some(_),
                                target,
                                ..
                            }) if target.local().is_some() => 4,
                            Some(Modal::ExternalChange { .. }) => 3,
                            _ => 5,
                        };
                        this.palette_cursor =
                            if key == "left" || (key == "tab" && event.keystroke.modifiers.shift) {
                                (this.palette_cursor + count - 1) % count
                            } else {
                                (this.palette_cursor + 1) % count
                            };
                        cx.notify();
                        window.refresh();
                        cx.stop_propagation();
                        window.prevent_default();
                    } else if key == "enter"
                        && matches!(this.modal, Some(Modal::WorkspaceTrust { .. }))
                        && this.modal_focus.is_focused(window)
                    {
                        this.close_modal(window, cx);
                        cx.stop_propagation();
                        window.prevent_default();
                    } else if key == "enter"
                        && !matches!(this.modal, Some(Modal::WorkspaceTrust { .. }))
                        && !event.keystroke.modifiers.shift
                        && (!transfer
                            || this
                                .dialog_input
                                .read(cx)
                                .focus_handle(cx)
                                .is_focused(window)
                            || this.copy_use_filter
                                && this
                                    .copy_filter
                                    .read(cx)
                                    .focus_handle(cx)
                                    .is_focused(window))
                    {
                        this.accept_modal(window, cx);
                        cx.stop_propagation();
                        window.prevent_default();
                    }
                }
            }));
        self.sync_line(window, cx);
        if self.panels_visible {
            let [left, right] = self.pane_widths(window);
            let panes = div()
                .flex()
                .flex_1()
                .min_h_0()
                .px(px(PANEL_MARGIN))
                .bg(chrome)
                .when(self.pane_visible(0), |row| {
                    row.child(self.render_pane(0, left, window, cx))
                })
                .when(self.maximized_pane().is_none(), |row| {
                    row.child(self.render_panel_splitter(cx))
                })
                .when(self.pane_visible(1), |row| {
                    row.child(self.render_pane(1, right, window, cx))
                });
            root = root.child(panes);
        }
        if self.terminal_visible {
            if self.panels_visible {
                root = root.child(self.render_terminal_splitter(window, cx));
            }
            root = root.child(self.render_terminal(window, cx));
        } else {
            // Paint the frame behind the row just like the terminal tab frame.
            // A layout border would shift the prompt by one pixel.
            root = root.child(
                div()
                    .relative()
                    .flex_shrink_0()
                    .mx(px(PANEL_MARGIN))
                    .mt(px(PANEL_MARGIN))
                    .py(px(TERMINAL_PADDING))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .rounded(PANE_CORNER_RADIUS)
                            .bg(p.bg)
                            .border_1()
                            .border_color(p.surface_outline(self.terminal_has_focus(window, cx))),
                    )
                    .child(self.render_command_line(window, cx)),
            );
        }
        if let Some((owner, handle, editor)) = &self.output_view {
            let mut tabs = div().flex().min_w_0().flex_1().overflow_hidden();
            for (i, (peer, id, c)) in self.output_channels.iter().enumerate() {
                let id = *id;
                let peer = peer.clone();
                let selected = peer.ptr_eq(owner) && id == *handle;
                tabs = tabs.child(
                    self.button(
                        ("output-channel", i),
                        c.name.clone(),
                        move |this, w, cx| {
                            this.handle_output(
                                peer.clone(),
                                id,
                                crate::extension_window::OutputAction::Show {
                                    preserve_focus: false,
                                },
                                w,
                                cx,
                            );
                            cx.notify();
                        },
                        cx,
                    )
                    .aria_description(c.owner.clone())
                    .when(selected, |s| s.border_color(p.accent)),
                );
            }
            root = root.child(
                div()
                    .flex()
                    .flex_col()
                    .h(px(OUTPUT_HEIGHT))
                    .border_t_1()
                    .border_color(p.border)
                    .child(div().flex().child(tabs).child(self.button(
                        "hide-output",
                        "×",
                        |this, w, cx| this.hide_output(w, cx),
                        cx,
                    )))
                    .child(
                        div().flex_1().min_h_0().font_family("Menlo").child(
                            Editor::new(editor)
                                .h_full()
                                .readonly(true)
                                .appearance(false)
                                .bordered(false),
                        ),
                    ),
            );
        }
        let status_bar = div()
            .bg(p.bg)
            .mt(px(PANEL_MARGIN))
            .h(px(WINDOW_STATUS_HEIGHT))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(8.))
            .border_t_1()
            .border_color(p.inactive_outline());
        let [left_status, right_status] = self.status_items(self.active, None);
        let status_bar = status_bar
            .children(left_status)
            .child(
                div()
                    .child(match self.extension_progress.status(cx) {
                        Some(progress) => progress.into_any_element(),
                        None => text(self.status.clone()).into_any_element(),
                    })
                    .flex_1()
                    .min_w_0()
                    .text_size(px(11.))
                    .text_color(p.muted),
            )
            .children(right_status);
        root = root.child(status_bar);
        self.mnemonics
            .begin(self.has_dialog(), cx.keyboard_layout().id());
        if !self.has_dialog() && self.floating.page.is_none() {
            if let Some(menu) = self.render_completions(window, cx) {
                root = root.child(menu);
            } else {
                root = root.children(self.render_hover(window, cx));
            }
        }
        // Deferred elements are painted above GPUI Fast's native surfaces.
        let above_webviews = |element: AnyElement| {
            if composed {
                deferred(element).into_any_element()
            } else {
                element
            }
        };
        if let Some(panel) = self.render_floating(window, cx) {
            root = root.child(above_webviews(panel));
        }
        root = root.child(above_webviews(
            div()
                .absolute()
                .inset_0()
                .child(self.notifications.clone())
                .into_any_element(),
        ));
        if self.overlay_visible() {
            root = root.child(above_webviews(self.render_overlay(window, cx)));
        } else if self.modal.is_some() {
            root = root.child(above_webviews(self.render_modal(window, cx)));
        }
        if !self.has_dialog() {
            root = root.children(
                self.update_prompt(cx)
                    .map(|element| above_webviews(element.into_any_element())),
            );
        }
        self.mnemonics.finish();
        root = root.children(self.render_presentation_keystroke(window));
        div()
            .size_full()
            .flex()
            .flex_col()
            .when(workspace::show_title_bar(window), |frame| {
                frame.child(
                    component::TitleBar::new()
                        .trailing(self.update_button(cx))
                        .h(self.settings.toolbar.height())
                        .bg(chrome)
                        .border_b_0()
                        .text_color(if window.is_window_active() {
                            p.fg
                        } else {
                            p.muted
                        })
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(if self.settings.toolbar.visible() {
                            self.render_toolbar(window, cx)
                        } else {
                            div().child(workspace::WINDOW_TITLE).into_any_element()
                        })
                        .on_close_window(
                            cx.listener(|this, _, window, cx| {
                                this.request_close_window(window, cx)
                            }),
                        ),
                )
            })
            .when(
                !workspace::show_title_bar(window) && self.settings.toolbar.visible(),
                |frame| {
                    frame.child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .h(self.settings.toolbar.height())
                            .bg(chrome)
                            .child(self.render_toolbar(window, cx))
                            .children(self.update_button(cx)),
                    )
                },
            )
            .child(root)
    }
}

#[cfg(test)]
mod tab_outline_tests {
    use super::{px, tab_overlaps_pane_corner};

    #[test]
    fn selected_tab_squares_the_corner_while_it_overlaps_the_left_edge() {
        let pane_left = px(20.);
        assert!(tab_overlaps_pane_corner(px(17.), px(95.), pane_left));
        assert!(tab_overlaps_pane_corner(px(20.), px(98.), pane_left));
        assert!(tab_overlaps_pane_corner(px(23.), px(101.), pane_left));
        assert!(!tab_overlaps_pane_corner(px(-60.), px(20.), pane_left));
        assert!(!tab_overlaps_pane_corner(px(28.), px(106.), pane_left));
    }

    #[test]
    fn terminal_titles_keep_distinguishing_folders_and_preserve_commands() {
        let titles = [
            "mike@iMac:~/.oh-my-zsh",
            "mike@iMac:~/one/src",
            "/work/two/src/",
            r"C:\work\проект",
            "cargo test --workspace",
            "/",
            "user@server:~",
        ]
        .map(String::from);
        assert_eq!(
            super::terminal_tab_labels(&titles),
            [
                ".oh-my-zsh",
                "one/src",
                "two/src",
                "проект",
                "cargo test --workspace",
                "/",
                "~",
            ]
        );
        let hosts = ["me@one:/srv/app", "me@two:/srv/app"].map(String::from);
        assert_eq!(
            super::terminal_tab_labels(&hosts),
            ["me@one · app", "me@two · app"]
        );
    }
}

#[cfg(test)]
mod dialog_tests {
    use super::{Modal, PromptKind};

    #[test]
    fn outside_click_dismisses_browsing_but_preserves_pending_decisions() {
        let prompt = |kind| Modal::Prompt {
            source_watch: None,
            kind,
            title: String::new(),
            description: String::new(),
        };
        assert!(Modal::Palette.dismiss_on_outside_click());
        assert!(prompt(PromptKind::Location).dismiss_on_outside_click());
        assert!(!prompt(PromptKind::CloseTab { pane: 0, id: 1 }).dismiss_on_outside_click());
        assert!(
            !Modal::RemoteConnections {
                form: None,
                busy: true
            }
            .dismiss_on_outside_click()
        );
        let (reply, _) = std::sync::mpsc::channel();
        assert!(
            !Modal::Conflict {
                source: std::path::PathBuf::from("a").into(),
                destination: std::path::PathBuf::from("b").into(),
                reply,
            }
            .dismiss_on_outside_click()
        );
    }
}

pub(crate) fn file_suggestion(
    owner: WeakEntity<DotDir>,
    key: u64,
    choices: Vec<String>,
    p: Palette,
) -> Option<AnyElement> {
    let id = choices.first()?.clone();
    let name = id.strip_prefix("dotdirfm.").unwrap_or(&id);
    let label = match name {
        "textmate" | "tree-sitter" => tr_static!("ui-file-suggestion-add-highlighting").to_owned(),
        "pdf" => tr_static!("ui-file-suggestion-add-pdf-support").into(),
        "sqlite" => tr_static!("ui-file-suggestion-add-sqlite-support").into(),
        _ => crate::tr!(
            "ui-file-suggestion-add-support",
            first = name
                .chars()
                .next()
                .unwrap_or_default()
                .to_uppercase()
                .to_string(),
            rest = (name.chars().skip(1).collect::<String>()).to_string()
        ),
    };
    let tip = crate::tr!(
        "ui-file-suggestion-review-in-extensions-right-click-for-alternatives",
        id = id.to_string()
    );
    let link = owner.clone();
    let selected = id.clone();
    Some(
        div()
            .id(("file-suggestion", key))
            .role(Role::Button)
            .aria_label(label.clone())
            .cursor_pointer()
            .px_1()
            .text_color(p.accent)
            .hover(|s| s.underline())
            .child(label)
            .tooltip(move |w, cx| {
                gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
            })
            .on_click(move |_, w, cx| {
                let _ = link.update(cx, |this, cx| {
                    this.open_market_query(&selected, None, w, cx)
                });
            })
            .context_menu(move |mut menu, _, _| {
                for package in &choices {
                    let view = owner.clone();
                    let package = package.clone();
                    menu = menu.item(
                        PopupMenuItem::new(crate::tr!(
                            "ui-file-suggestion-view",
                            package = package.to_string()
                        ))
                        .on_click(move |_, w, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.open_market_query(&package, None, w, cx)
                            });
                        }),
                    );
                }
                let view = owner.clone();
                let hide = id.clone();
                let permanent = owner.clone();
                let skip = id.clone();
                menu.item(
                    PopupMenuItem::new(tr_static!("ui-file-suggestion-hide-for-this-window"))
                        .on_click(move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.market.dismissed_suggestions.insert(hide.clone());
                                cx.notify();
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new(crate::tr!(
                        "ui-file-suggestion-don-t-suggest-again",
                        id = id.to_string()
                    ))
                    .on_click(move |_, _, cx| {
                        let _ = permanent
                            .update(cx, |this, cx| this.dismiss_recommendation(skip.clone(), cx));
                    }),
                )
            })
            .into_any_element(),
    )
}
