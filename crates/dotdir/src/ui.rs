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
            .aria_label("Close tab")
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
    if kind == IconKind::Folder {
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
        let (glyph, color) = if kind == IconKind::ExpandedFolder {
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
impl DotDir {
    pub(crate) fn native_settings(&self, query: &str, cx: &Context<Self>) -> Option<Div> {
        let mut found = false;
        let mut matches = |label: &str| {
            let yes = query.split_whitespace().all(|term| label.contains(term));
            found |= yes;
            yes
        };
        let mut content = div().flex().flex_col().gap(px(10.));
        if matches("extensions automatic updates check interval open vsx") {
            content = content.child(self.update_settings_controls(cx));
        }
        if matches("node node.js runtime vscode.node vscode.node_mirror mirror extensions download")
        {
            content = content
                .child(text("Node.js runtimes").font_weight(FontWeight::SEMIBOLD))
                .child(format!(
                    "Distribution source  {}",
                    self.settings
                        .vscode
                        .node_mirror
                        .as_deref()
                        .unwrap_or(crate::node_runtime::OFFICIAL)
                ))
                .child(self.button(
                    "settings-node",
                    "Manage runtimes and mirror…",
                    |s, w, cx| s.manage_node(w, cx),
                    cx,
                ));
        }
        if matches("icons file icon theme appearance") {
            content = content.child(self.icon_theme_controls("settings-icons", cx));
        }
        if matches("appearance color theme") {
            content = content.child(text("Appearance").font_weight(FontWeight::SEMIBOLD));
            let mut themes = div().flex().flex_wrap().gap(px(8.));
            for t in crate::theme::BUILTINS {
                let selected = if self.color_theme_name.is_none() && self.settings.theme == t.id {
                    "✓ "
                } else {
                    ""
                };
                themes = themes.child(self.button(
                    t.id,
                    format!("{selected}{}", t.label),
                    move |this, _, cx| this.use_builtin_theme(t, cx),
                    cx,
                ));
            }
            content = content.child(themes);
            if let Some(name) = &self.color_theme_name {
                content = content.child(text(name.clone()));
            }
            content = content.child(self.button(
                "load-vscode-color-theme",
                "Load VS Code Color Theme…",
                |this, window, cx| this.prompt_color_theme(window, cx),
                cx,
            ));
        }
        if matches("files show hidden files") {
            content = content.child(self.dialog_checkbox(
                "hidden",
                "Show hidden files",
                self.settings.show_hidden,
                |this, checked, _, cx| {
                    this.settings.show_hidden = checked;
                    this.refresh_all();
                    this.persist(cx);
                    cx.notify();
                },
                cx,
            ));
        }
        if matches("security ask before running programs and scripts") {
            content = content.child(self.dialog_checkbox(
                "confirm-run-programs",
                "Ask before running programs and scripts",
                self.settings.confirm_run_programs,
                |this, checked, _, cx| {
                    if let Err(error) =
                        this.update_shared_settings(|s| s.confirm_run_programs = checked, cx)
                    {
                        this.error(error, cx);
                    }
                    cx.notify();
                },
                cx,
            ));
        }
        if matches("files active pane presentation") {
            content = content
                .child(text("Active pane presentation"))
                .child(self.panel_view_selector(self.active, cx));
        }
        if matches("appearance interface font family typeface monospace") {
            let name = self
                .settings
                .ui_font_family
                .as_deref()
                .unwrap_or("System Default");
            content = content.child(self.button(
                "interface-font",
                format!("Interface Font · {name}…"),
                |this, window, cx| this.choose_interface_font(window, cx),
                cx,
            ));
        }
        if matches("appearance font size") {
            content = content.child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(text(format!("Font size: {} px", self.settings.font_size)).flex_1())
                    .child(self.button(
                        "font-minus",
                        "−",
                        |this, _, cx| {
                            this.settings.font_size = (this.settings.font_size - 1.).max(10.);
                            this.persist(cx);
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(self.button(
                        "font-plus",
                        "+",
                        |this, _, cx| {
                            this.settings.font_size = (this.settings.font_size + 1.).min(24.);
                            this.persist(cx);
                            cx.notify();
                        },
                        cx,
                    )),
            );
        }
        if matches("archive password cache") {
            let minutes = self.settings.archive_password_cache_minutes;
            let label = if minutes == 0 {
                "Archive password cache · Off".into()
            } else {
                format!("Archive password cache · {minutes} min")
            };
            content = content.child(self.button("archive-cache", label, |this, window, cx| {
                    this.prompt(
                        PromptKind::ArchiveCache,
                        "Archive Password Cache",
                        "Enter how many minutes to remember a password, or 0 to ask on the next operation.".into(),
                        this.settings.archive_password_cache_minutes.to_string(),
                        window, cx,
                    );
                }, cx));
        }
        if matches("remote archive cache") {
            let megabytes = self.settings.remote_archive_cache_mb;
            let label = if megabytes == 0 {
                "Remote archive cache · Off".into()
            } else {
                format!("Remote archive cache · {megabytes} MB")
            };
            content = content.child(self.button(
                "remote-archive-cache",
                label,
                |this, window, cx| {
                    this.prompt(
                        PromptKind::RemoteArchiveCache,
                        "Remote Archive Cache",
                        "Enter the largest remote archive to keep locally in megabytes, or 0 to disable the cache.".into(),
                        this.settings.remote_archive_cache_mb.to_string(),
                        window,
                        cx,
                    );
                },
                cx,
            ));
        }
        if matches("files file panel wheel scroll mouse sensitivity") {
            let percent = self.settings.panel_wheel_sensitivity();
            content = content.child(self.button(
                "panel-wheel-sensitivity",
                format!("File Panel Wheel Sensitivity · {percent}%…"),
                |this, window, cx| this.choose_wheel_sensitivity(window, cx),
                cx,
            ));
        }
        if matches("keyboard shortcut profile keymap ide") {
            content = content.child(self.button(
                "keyboard-profile",
                "Keyboard Shortcut Profile…",
                |this, window, cx| this.choose_keymap(window, cx),
                cx,
            ));
        }
        if matches("keyboard editor vim mode") {
            content = content.child(self.dialog_checkbox(
                "vim-mode",
                "Vim mode in text editors",
                self.settings.vim_mode,
                |this, _, window, cx| this.run("toggle-vim-mode", window, cx),
                cx,
            ));
        }
        if matches("keyboard edit keybindings.json") {
            content = content.child(self.button(
                "keybindings", "Edit keybindings.json",
                |this, window, cx| {
                    let path = this.settings_path.with_file_name("keybindings.json");
                    if !path.exists() {
                        let example = "[\n  {\"key\": \"secondary-shift-c\", \"command\": \"copy-path\", \"context\": \"DotDir\"}\n]\n";
                        if let Err(error) = std::fs::write(&path, example) {
                            this.error(error, cx);
                            return;
                        }
                    }
                    this.open_document(this.active, path, false, window, cx);
                }, cx,
            ));
        }
        found.then_some(content)
    }
    fn icon_theme_controls(&self, prefix: &'static str, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(text(format!(
                "File icons: {}",
                self.icon_theme
                    .as_ref()
                    .map(|theme| format!("{} {}", theme.name, theme.version))
                    .unwrap_or_else(|| "Built-in".into())
            )))
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(self.button(
                        (prefix, 0usize),
                        "Load icon theme…",
                        |this, window, cx| this.prompt_icon_theme(window, cx),
                        cx,
                    ))
                    .child(self.button(
                        (prefix, 1usize),
                        "Use built-in icons",
                        |this, _, cx| this.clear_icon_theme(cx),
                        cx,
                    )),
            )
    }
    fn themed_file_icon(&self, name: &str, kind: IconKind, size: f32) -> Option<ImageSource> {
        self.icon_theme.as_ref()?.image(
            name,
            kind,
            !self.palette.mode.is_dark(),
            size,
            self.palette.fg,
        )
    }
    fn file_tab_label(&self, name: &OsStr, kind: IconKind) -> (String, TabIcon) {
        let name = name.to_string_lossy();
        let label = crate::display_name::display_name(&name).into_owned();
        let icon = self
            .themed_file_icon(&name, kind, 16.)
            .map(TabIcon::Themed)
            .unwrap_or(TabIcon::File(kind));
        (label, icon)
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
    pub(crate) fn render_breadcrumbs(
        &self,
        pane: usize,
        location: &Location,
        file: bool,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let p = self.palette;
        let bar = div()
            .id(("breadcrumbs", pane))
            .flex()
            .items_center()
            .gap(px(5.))
            .h(px(34.))
            .min_w_0()
            .flex_shrink_0()
            .px(px(12.))
            .border_b_1()
            .border_color(p.inactive_outline())
            .text_size(px(12.))
            .overflow_hidden();
        let mut ancestors = div()
            .id("breadcrumb-ancestors")
            .flex()
            .items_center()
            .gap(px(5.))
            .min_w_0()
            .overflow_hidden()
            .overflow_x_scroll();
        let crumbs =
            std::iter::successors(Some(location.clone()), Location::parent).collect::<Vec<_>>();
        let depth = crumbs.len();
        let mut separator = "";
        for (index, path) in crumbs.into_iter().rev().enumerate() {
            let last = index + 1 == depth;
            let label = path.label();
            let divider = (!separator.is_empty())
                .then(|| text(separator).flex_shrink_0().text_color(p.muted));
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
            let caption = text(label.clone())
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis();
            let crumb = if file && last {
                caption.into_any_element()
            } else {
                div()
                    .id(("crumb", index))
                    .role(Role::Button)
                    .aria_label(label)
                    .cursor_pointer()
                    .hover(move |s| s.text_color(p.accent))
                    .child(caption)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.navigate(pane, path.clone(), window, cx)
                    }))
                    .into_any_element()
            };
            if last {
                return bar
                    .when(index > 0, |bar| bar.child(ancestors))
                    .children(divider)
                    .child(
                        div()
                            .flex_shrink_0()
                            .overflow_hidden()
                            .when(index > 0, |s| s.max_w(relative(0.5)))
                            .child(crumb),
                    );
            }
            ancestors = ancestors
                .children(divider)
                .child(div().flex_shrink_0().child(crumb));
        }
        bar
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

    fn render_pane(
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
                TabContent::Marketplace(_) => {
                    ("Extensions".into(), TabIcon::Codicon("extensions".into()))
                }
                TabContent::Settings(_) => ("Settings".into(), TabIcon::Glyph(IconName::Settings)),
                TabContent::Directory(browser) => {
                    let path = &browser.current().path;
                    let archive_root = matches!(path, Location::Archive { member, .. } if member.as_os_str().is_empty());
                    let label = path.label();
                    self.file_tab_label(
                        OsStr::new(&label),
                        if archive_root {
                            IconKind::File
                        } else {
                            IconKind::ExpandedFolder
                        },
                    )
                }
                TabContent::Document(id) => {
                    let doc = &self.documents[id];
                    self.file_tab_label(doc.path.file_name().unwrap_or_default(), IconKind::File)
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
                    .unwrap_or_else(|| ("Preview".into(), TabIcon::Glyph(IconName::Eye))),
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
                        "Unsaved changes"
                    } else if preview {
                        "Preview tab; double-click to keep"
                    } else {
                        "Permanent tab"
                    })
                    .when(matches!(tab.content, TabContent::Directory(_))||matches!(&tab.content,TabContent::Listing{snapshot,..} if snapshot.temporary()), |header| {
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
                        self.tab_location(&tab.content).and_then(|location| location.local()),
                        p,
                        cx,
                    ))
                    .child(text(label).min_w_0().when(preview, |text| text.italic()))
                    .child(strip.close(id, index, dirty)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.request_close_tab(pane, id, window, cx);
                            })),
                    )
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
                        "Left panel actions"
                    } else {
                        "Right panel actions"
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
                        let mut tip = String::from("Choose location");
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
                        "Loading preview…".into()
                    } else {
                        "Select a file to preview".into()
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
                let breadcrumbs = self.render_breadcrumbs(pane, &doc.path, true, cx);
                let status = if doc.saving() {
                    "Saving…"
                } else if doc.readonly {
                    "Read only"
                } else if doc.dirty() {
                    if cfg!(target_os = "macos") {
                        "Modified · F2 / ⌘S to save"
                    } else {
                        "Modified · F2 / Ctrl+S to save"
                    }
                } else {
                    "Saved"
                };
                let status = if self.settings.vim_mode {
                    format!("{} · {status}", doc.vim_label())
                } else {
                    status.to_owned()
                };
                let status = if let Some(language) = &doc.lsp_status {
                    format!("{status} · {language}")
                } else {
                    status
                };
                let status = if let Some(error) = &doc.reload_error {
                    format!("{status} · Could not reload: {error}")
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
                                            .aria_label("Manage Workspace Trust")
                                            .cursor_pointer()
                                            .text_color(p.accent)
                                            .hover(|s| s.underline())
                                            .child("Restricted Mode")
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
                                        .aria_label("Select file language")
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
                            }),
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
                        "Retry",
                        move |this, _, cx| this.retry_webview(id, cx),
                        cx,
                    ))
                    .into_any_element()
            }
            TabContent::Webview(view) => self.webview_body(&view.panel, window, cx),
            TabContent::Custom(v) => {
                let mut actions = Vec::new();
                if v.webview.is_none() {
                    actions.push(("Show Editor", "show"));
                }
                if v.multiple {
                    actions.push(("New View", "another"))
                }
                if v.editable {
                    actions.push(("Save", "save"));
                    if !v.text {
                        actions.extend([
                            ("Save a Copy…", "saveAs"),
                            ("Undo", "undo"),
                            ("Redo", "redo"),
                            ("Revert", "revert"),
                        ]);
                    }
                }
                if v.backup {
                    actions.push(("Back Up", "backup"))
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
            TabContent::GitDiff(page) => self.render_git_diff(page, cx),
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
                    text("Read only")
                        .px(px(12.))
                        .py(px(4.))
                        .text_size(px(12.))
                        .text_color(p.muted),
                )
                .into_any_element(),
            TabContent::Hex { path, view, .. } => {
                let menu = (view.read(cx).readonly && !retained)
                    .then(|| self.viewer_menu(viewer_tab, path, view.read(cx).mode().into(), cx));
                view.update(cx, |view, _| {
                    view.palette = p;
                    view.viewer_menu = menu;
                });
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_breadcrumbs(pane, path, true, cx))
                    .child(div().flex_1().min_h_0().child(view.clone()))
                    .into_any_element()
            }
            TabContent::Media { path, view, .. } => {
                let menu = (!retained)
                    .then(|| self.viewer_menu(viewer_tab, path, ViewerPresentation::Media, cx));
                view.update(cx, |view, _| view.viewer_menu = menu);
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_breadcrumbs(pane, path, true, cx))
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
                .child(self.render_breadcrumbs(pane, path, true, cx))
                .child(view.clone())
                .child(panel_status(p).justify_end().child(self.viewer_menu(
                    viewer_tab,
                    path,
                    ViewerPresentation::Extension,
                    cx,
                )))
                .into_any_element(),
            TabContent::Image { path, image, .. } => div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .when(active && !retained, |s| s.track_focus(&self.focus))
                .key_context("PreviewPane")
                .child(self.render_breadcrumbs(pane, path, true, cx))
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
                    panel.child(panel_status(p).justify_end().child(self.viewer_menu(
                        viewer_tab,
                        path,
                        ViewerPresentation::Media,
                        cx,
                    )))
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
        let has_path = this.tab_location(&tab.content).is_some();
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
            menu.item(item("Open as Floating Panel", false, Self::undock))
                .separator()
        } else {
            menu
        };
        menu.item(item("Copy Path", !has_path, |this, pane, id, _, cx| {
            if let Some(path) = this.panes[pane]
                .tabs
                .iter()
                .find(|tab| tab.id() == id)
                .and_then(|tab| this.tab_location(&tab.content))
            {
                cx.write_to_clipboard(ClipboardItem::new_string(path.display()));
                this.status = "Path copied".into();
                cx.notify();
            }
        }))
        .item(item(
            "Open in New Window",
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
        .item(item("Close", false, Self::request_close_tab))
        .item(item(
            "Close Other Tabs",
            tabs.len() < 2,
            Self::request_close_other_tabs,
        ))
    }

    fn render_terminal_splitter(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let height = self.terminal_height_for(window, self.settings.terminal_height);
        div()
            .flex()
            .flex_col()
            .flex_none()
            .justify_center()
            .h(px(PANEL_SPLITTER_WIDTH))
            .w_full()
            .bg(self.palette.window_background(window.is_window_active()))
            .child(
                div().relative().h(px(1.)).w_full().child(
                    resize_handle("terminal-splitter", Axis::Vertical)
                        .with_appearance(component::resizable::indicator_only_appearance())
                        .role(Role::Splitter)
                        .aria_label("Resize terminal")
                        .on_drag(TerminalResize, |_, _, _, cx| cx.new(|_| PanelResize))
                        .on_drag_move(cx.listener(
                            move |this, event: &DragMoveEvent<TerminalResize>, window, cx| {
                                if this.has_dialog()
                                    || event.event.pressed_button != Some(MouseButton::Left)
                                {
                                    return;
                                }
                                // Measure against the rendered divider, including any output pane below it.
                                let delta =
                                    f32::from(event.bounds.center().y - event.event.position.y);
                                let next = this.terminal_height_for(window, height + delta);
                                if next != height {
                                    this.settings.terminal_height = next;
                                    this.split_unsaved = true;
                                    cx.notify();
                                }
                            },
                        ))
                        .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                            if event.click_count() == 2 && !this.has_dialog() {
                                this.settings.terminal_height = DEFAULT_TERMINAL_HEIGHT;
                                this.persist(cx);
                                cx.notify();
                            }
                        })),
                ),
            )
    }

    fn render_panel_splitter(&self, cx: &Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_none()
            .justify_center()
            .w(px(PANEL_SPLITTER_WIDTH))
            .h_full()
            .child(
                div().relative().w(px(1.)).h_full().child(
                    resize_handle("panel-splitter", Axis::Horizontal)
                        .with_appearance(component::resizable::indicator_only_appearance())
                        .role(Role::Splitter)
                        .aria_label("Resize file panels")
                        .on_drag(PanelResize, |_, _, _, cx| cx.new(|_| PanelResize))
                        .on_drag_move(cx.listener(
                            |this, event: &DragMoveEvent<PanelResize>, window, cx| {
                                if this.has_dialog()
                                    || event.event.pressed_button != Some(MouseButton::Left)
                                {
                                    return;
                                }
                                let bounds = workspace::content_bounds(window);
                                let x = event.event.position.x - bounds.left();
                                if let Some(split) =
                                    panel_split_at(bounds.size.width.into(), x.into())
                                    && split != this.settings.panel_split
                                {
                                    this.settings.panel_split = split;
                                    this.split_unsaved = true;
                                    cx.notify();
                                }
                            },
                        ))
                        .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                            if event.click_count() == 2 && !this.has_dialog() {
                                this.settings.panel_split = 0.5;
                                this.persist(cx);
                                cx.notify();
                            }
                        })),
                ),
            )
    }

    fn render_extension_node(
        &self,
        node: PanelNode,
        extension: String,
        command: String,
        title: String,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let row = matches!(node, PanelNode::Row { .. });
        match node {
            PanelNode::Column { children } | PanelNode::Row { children } => {
                let mut view = div().flex().gap(px(12.)).when(!row, |s| s.flex_col());
                for child in children {
                    view = view.child(self.render_extension_node(
                        child,
                        extension.clone(),
                        command.clone(),
                        title.clone(),
                        cx,
                    ));
                }
                view.into_any_element()
            }
            PanelNode::Text { text: value, muted } => text(value)
                .text_color(if muted { p.muted } else { p.fg })
                .into_any_element(),
            PanelNode::Button { id, text: value } => self
                .button(
                    SharedString::from(format!("ext-{id}")),
                    value,
                    move |this, _, cx| {
                        this.invoke_extension(
                            extension.clone(),
                            command.clone(),
                            title.clone(),
                            json!({"id":id}),
                            cx,
                        )
                    },
                    cx,
                )
                .into_any_element(),
            PanelNode::Table { columns, rows } => {
                self.render_panel_table(columns, rows).into_any_element()
            }
        }
    }

    fn render_panel_table(&self, columns: Vec<String>, rows: Vec<Vec<String>>) -> Div {
        let p = self.palette;
        let header = div()
            .flex()
            .bg(p.input)
            .children(columns.into_iter().map(|column| {
                text(column)
                    .flex_1()
                    .p(px(8.))
                    .font_weight(FontWeight::SEMIBOLD)
            }));
        div()
            .flex()
            .flex_col()
            .border_1()
            .border_color(p.border)
            .child(header)
            .children(rows.into_iter().enumerate().map(|(index, row)| {
                div()
                    .flex()
                    .when(index % 2 == 0, |s| s.bg(p.selected))
                    .children(row.into_iter().map(|cell| text(cell).flex_1().p(px(8.))))
            }))
    }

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
            self.prompt(PromptKind::CloseTerminal(t.id),"Close Terminal","This terminal has running or pending work. Closing it may interrupt the command and removes its saved history.".into(),String::new(),window,cx);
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

    fn render_command_line(&self, window: &Window, cx: &Context<Self>) -> Div {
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

    fn render_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        use gpui_kit::component::tooltip::Tooltip;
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
                let links = if tracking {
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
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_terminal_link(&action, cx)
                            })),
                    );
                    pos = link.end;
                }
                if pos < line.len() {
                    strip = strip.child(part(pos, line.len()))
                }
                body = body.child(strip);
            }
            body = body.children(cursor_overlay);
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
                format!("{title} — Exited with code {code}")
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
                menu.item(PopupMenuItem::new("Copy").disabled(!enabled).on_click(
                    move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| this.copy_terminal_selection(cx));
                    },
                ))
                .item(PopupMenuItem::new("Clear").on_click(move |_, _, cx| {
                    let _ = clear.update(cx, |this, cx| this.clear_terminal(cx));
                }))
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
                    .accessibility_label("New Terminal")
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

    fn transfer_dropdown<T: Copy + PartialEq + 'static>(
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
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(trigger_label)
            .child(popup)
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
                    list = list.child(header("History"));
                }
                if i == input.history.len() {
                    list = list.child(header(
                        if input.mode == crate::path_input::PathMode::Directory {
                            "Folders"
                        } else {
                            "Files and folders"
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
            "Symbolic links",
            "Multiple destinations",
            "Also ask about read-only files",
            "Copy permissions",
            "Copy extended attributes",
            "Disable write cache",
            "Produce sparse files",
            "Use copy-on-write if possible",
            "Use file filter",
            "File filter",
        ] {
            self.mnemonics.reserve(label);
        }
        let options = if moving {
            &self.move_options
        } else {
            &self.copy_options
        };
        let choices = [
            ("Ask", ConflictPolicy::Ask),
            ("Overwrite", ConflictPolicy::Overwrite),
            ("Skip", ConflictPolicy::Skip),
            ("Rename", ConflictPolicy::Rename),
            ("Append", ConflictPolicy::Append),
            ("Resume", ConflictPolicy::Resume),
            ("Only newer files", ConflictPolicy::OnlyNewer),
        ]
        .into_iter()
        .filter(|(_, policy)| self.transfer_supports_policy(kind, sources, virtual_target, *policy))
        .collect();
        let mut form = div().flex().flex_col().gap(px(10.))
            .child(div().flex().flex_col().gap(px(4.))
                .child(self.input_label("Destination", &self.dialog_input, cx).text_color(p.muted))
                .child(self.render_path_input(Input::new(&self.dialog_input).aria_label("Destination"),cx))
                .when(self.copy_multiple, |s| s.child(text("Separate paths with commas or semicolons. Quote names containing either separator.")
                    .text_color(p.muted).text_size(px(12.))))
            )
            .child(self.transfer_dropdown("transfer-policy", "Existing files", options.conflict_policy, choices,
                |this, policy| this.dialog_transfer_options_mut().conflict_policy = policy, cx));
        let quarantine = cfg!(target_os = "macos") && virtual_target.is_none() && !moving;
        self.mnemonics.reserve("Remove quarantine from copies");
        if !local && !quarantine {
            return form;
        }
        if moving && local {
            form = form.child(
                text("Copy options apply when moving between volumes.")
                    .text_color(p.muted)
                    .text_size(px(12.)),
            );
        }
        if local && !moving {
            form = form.child(self.transfer_dropdown(
                "copy-symlinks",
                "Symbolic links",
                options.symlink_mode,
                vec![
                    ("Always copy link", SymlinkMode::AlwaysLink),
                    ("Smart", SymlinkMode::Smart),
                    ("Always copy target", SymlinkMode::AlwaysTarget),
                ],
                |this, mode| this.dialog_transfer_options_mut().symlink_mode = mode,
                cx,
            ));
            if options.symlink_mode == SymlinkMode::Smart {
                form = form.child(
                text("Keep links within the selection and copy the contents of external targets. Check that no link points at private files.")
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
                        .when(local && !moving, |s| {
                            s.child(self.dialog_checkbox(
                                "copy-multiple",
                                "Multiple destinations",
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
                                "Also ask about read-only files",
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
                                "Copy permissions",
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
                                "Copy extended attributes",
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
                                "Disable write cache",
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
                                "Produce sparse files",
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
                                    "Use copy-on-write if possible",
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
                                "Use file filter",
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
                                "Remove quarantine from copies",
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
            s.child(self.input_label("File filter", &self.copy_filter, cx))
                .child(Input::new(&self.copy_filter).aria_label("File filter"))
        })
    }

    fn dialog_close(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let p = self.palette;
        div()
            .id("close-modal")
            .role(Role::Button)
            .aria_label("Close")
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
        self.mnemonics.reserve("Extension Tools…");
        self.mnemonics.reserve("Install from File…");
        let install_vsix = match self.market.installing.as_ref() {
            None => self
                .button(
                    "install-vsix",
                    "Install from File…",
                    |this, window, cx| this.choose_vsix(window, cx),
                    cx,
                )
                .into_any_element(),
            Some(crate::open_vsx::InstallSource::Vsix) => text("Installing VSIX…")
                .text_color(p.muted)
                .into_any_element(),
            Some(_) => text("Another installation is running")
                .text_color(p.muted)
                .into_any_element(),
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
                "Extension Tools…",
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

    fn render_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(modal) = &self.modal else {
            return div().into_any_element();
        };
        if let Modal::PanelMenu(menu) = modal {
            return self.render_panel_menu(menu, window, cx);
        }
        let (title, description) = match modal {
            Modal::Timeline(view) => (view.title(), String::new()),
            Modal::WorkspaceTrust { .. } => ("Workspace Trust".into(), String::new()),
            Modal::Prompt {
                title, description, ..
            } => (title.clone(), description.clone()),
            Modal::Toolbar(_) => ("Customize Toolbar".into(), String::new()),
            Modal::Palette => ("Commands".into(), String::new()),
            Modal::CreateArchive(dialog) => (
                "Create Archive".into(),
                format!("{} selected item(s)", dialog.selection_count()),
            ),
            Modal::ArchivePassword { request, .. } => (
                "Unlock Archive".into(),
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
                    .unwrap_or_else(|| "Select an option".into()),
                request.place_holder.clone().unwrap_or_default(),
            ),
            Modal::PanelMenu(_) => unreachable!(),
            Modal::RemoteConnections { form, .. } => (
                match form {
                    Some(form) => form.title(),
                    None => "Remote Connections",
                }
                .into(),
                String::new(),
            ),
            Modal::ExtensionTools => ("Extension Tools".into(), String::new()),
            Modal::NodeRuntime => ("Node.js Runtimes".into(), String::new()),
            Modal::InstallExtensionPackage(path) => (
                "Install this extension in DotDir?".into(),
                format!(
                    "{}\n\n{}",
                    crate::display_name::display_name(&path.to_string_lossy()),
                    self.runtime_install_hint()
                ),
            ),
            Modal::ExtensionLogs => ("Extension Logs".into(), String::new()),
            Modal::FileGroup(f) => (format!("{} Group", f.action()), String::new()),
            Modal::Search => (
                if self.find.replace {
                    "Replace in Files"
                } else {
                    "Find in Files"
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
                    "The file was removed by an external program. Recreate it?"
                } else if self.documents.get(id).is_some_and(|d| &d.path != target) {
                    "The destination already exists. Replace it?"
                } else {
                    "The file was changed by an external program. Save?"
                };
                ("Editor".into(), format!("{question}\n{}", target.display()))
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
                        "Force quit this process?".into(),
                        format!(
                            "{}\nPID {}\n\nUnsaved work in this process may be lost. DotDir will retry the operation on {} after the process exits.",
                            locker.image.as_deref().unwrap_or("Unknown process"),
                            locker.pid,
                            path.display()
                        ),
                    )
                } else {
                    (
                        "Item is in use".into(),
                        format!("{}\n{message}", path.display()),
                    )
                }
            }
            Modal::Conflict {
                source,
                destination,
                ..
            } => (
                "File already exists".into(),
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
            Modal::ArchivePassword { request, input } => {
                if request.incorrect {
                    content =
                        content.child(text("Incorrect password. Try again.").text_color(p.error));
                }
                content = content
                    .child(self.input_label("Archive password", input, cx))
                    .child(Input::new(input).aria_label("Archive password"));
                footer = Some(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .when(request.skip.is_some(), |bar| {
                            let mut bar = bar;
                            for (id, label, all) in [
                                ("skip-password", "Skip archive", false),
                                ("skip-all-passwords", "Skip all locked", true),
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
                            "Cancel",
                            |this, window, cx| this.dismiss(window, cx),
                            cx,
                        ))
                        .child(self.primary_button(
                            "password-unlock",
                            "Unlock",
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
                    .child(text("Format"))
                    .child(formats)
                    .child(self.input_label("Output file", &self.dialog_input, cx))
                    .child(Input::new(&self.dialog_input).aria_label("Output file"));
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
                            "Cancel",
                            |this, window, cx| this.dismiss(window, cx),
                            cx,
                        ))
                        .child(self.primary_button(
                            "create",
                            "Create Archive",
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
                    .child(self.input_label("Search", &self.dialog_input, cx))
                    .child(Input::new(&self.dialog_input));
                let commands = self.filtered_commands(window, cx);
                self.palette_cursor = self.palette_cursor.min(commands.len().saturating_sub(1));
                let count = commands.len();
                if count == 0 {
                    content = content.child(text("No available commands").text_color(p.muted));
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
                content = content
                    .child(self.input_label("Search", &self.dialog_input, cx))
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
                    let mut heading = div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .child(text(item.label.clone()));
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
                } else {
                    let label = match kind {
                        PromptKind::SaveCollection | PromptKind::ForgetCollection(..) => {
                            Some("Collection name")
                        }
                        PromptKind::SaveAs(_) | PromptKind::NewFile(_) => Some("Filename"),
                        PromptKind::IconTheme | PromptKind::ColorTheme => Some("Theme path"),
                        PromptKind::Location => Some("Location"),
                        PromptKind::SaveAlias(_) => Some("Bookmark name"),
                        PromptKind::Mkdir(_) => Some("Folder name"),
                        PromptKind::Rename(_) | PromptKind::RenameSymbol { .. } => Some("New name"),
                        PromptKind::ArchiveCache => Some("Minutes"),
                        PromptKind::RemoteArchiveCache => Some("Megabytes"),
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
                if matches!(kind, PromptKind::Mkdir(_)) {
                    content = content.child(self.dialog_checkbox("mkdir-multiple","Process multiple names",self.mkdir_multiple,|this,checked,_,cx|{
                        this.mkdir_multiple = checked;
                        cx.notify();
                    },cx)).when(self.mkdir_multiple, |s|s.child(text("Separate names with commas or semicolons. Quote names containing either separator.").text_color(p.muted).text_size(px(12.))));
                }
                if let PromptKind::OpenExternal { can_skip: true, .. } = kind {
                    content = content.child(self.dialog_checkbox(
                        "skip-run-confirmation",
                        "Don't ask again before running programs",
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
                    } => "Delete Permanently",
                    PromptKind::RemoveLocal {
                        permanent: false, ..
                    } => "Move to Trash",
                    PromptKind::DeleteArchive(_) | PromptKind::DeleteRemote(_) => "Delete Entries",
                    PromptKind::CloseTab { .. } | PromptKind::CloseOtherTabs { .. } => {
                        "Discard Changes"
                    }
                    PromptKind::Quit => "Close Anyway",
                    PromptKind::QuitApplication { install: true } => "Restart Anyway",
                    PromptKind::QuitApplication { install: false } => "Quit Anyway",
                    PromptKind::CloseTerminal(_) => "Close Anyway",
                    PromptKind::Terminate { force: true, .. } => "Force Terminate",
                    PromptKind::Terminate { .. } => "Terminate",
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
                    _ => "OK",
                };
                footer = Some(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(self.button(
                            "cancel",
                            "Cancel",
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
                            "Extension Logs",
                            |this, window, cx| {
                                this.extension_log_scroll.scroll_to_bottom();
                                this.show_modal(Modal::ExtensionLogs, window, cx);
                            },
                            cx,
                        ))
                        .child(self.button(
                            "browse-logs",
                            "Browse Logs",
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
                                text(format!("Archive extension · {suffixes}")).text_color(p.muted),
                            ),
                    );
                }
                for (title, actions) in [
                    (
                        "Temporary Panel",
                        &[
                            ("New Temporary Panel", "temp-new"),
                            ("Open Saved Collection", "temp-open"),
                            ("Send to Temporary Panel", "temp-send"),
                        ][..],
                    ),
                    ("Processes", &[("Processes", "processes")][..]),
                    (
                        crate::bundled::MEDIA.name(),
                        &[("View selected file", "view")][..],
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
                        .child(text("Bundled extension").text_color(p.muted));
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
                                    text(format!(
                                        "{} · {} file patterns",
                                        c.title,
                                        viewer.patterns.len()
                                    ))
                                    .text_color(p.muted),
                                )
                                .child(self.button(
                                    SharedString::from(format!("viewer-{}", c.id)),
                                    "View selected file",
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
                for extension in &self.vscode_extensions {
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
                                if enabled { "Disable" } else { "Enable" },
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
                            "Back to Extensions",
                            |this, window, cx| this.open_marketplace(window, cx),
                            cx,
                        ))
                        .child(self.button(
                            "reload-extensions",
                            "Reload Extensions",
                            |this, _, cx| {
                                this.reload_shared_extensions(cx);
                            },
                            cx,
                        )),
                );
            }
            Modal::ExtensionLogs => {
                let log = self.extension_logs.snapshot();
                let output = if log.is_empty() {
                    text("No extension output yet").text_color(p.muted)
                } else {
                    div().whitespace_normal().child(SharedString::from(log))
                };
                content = content.child(
                    div()
                        .id("extension-log-output")
                        .track_scroll(&self.extension_log_scroll)
                        .overflow_y_scroll()
                        .h(px(400.))
                        .max_h(window.viewport_size().height * 0.55)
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
                        .child(self.button(
                            "extension-log-back",
                            "Back to Extensions",
                            |this, window, cx| this.open_marketplace(window, cx),
                            cx,
                        ))
                        .child(self.button(
                            "copy-extension-log",
                            "Copy Logs",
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
                        .child(self.button("cancel-group", "Cancel", Self::dismiss, cx))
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
                            "Reset search options",
                            Self::reset_find,
                            cx,
                        ))
                        .child(div().flex_1())
                        .child(self.button("cancel-find", "Cancel", Self::dismiss, cx))
                        .child(self.primary_button(
                            "search",
                            if self.find.replace { "Preview" } else { "Find" },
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
                        .child(self.button("cancel-extension-package", "Cancel", Self::dismiss, cx))
                        .child(self.button(
                            "install-package-runtime",
                            "Install with runtime",
                            |a, w, cx| a.install_opened_package(true, w, cx),
                            cx,
                        ))
                        .child(self.primary_button(
                            "confirm-extension-package",
                            "Install",
                            |a, w, cx| a.install_opened_package(false, w, cx),
                            cx,
                        )),
                );
            }
            Modal::ExternalChange { .. } => {
                let mut buttons = div().flex().justify_end().gap(px(8.));
                for (i, label) in ["Yes", "Save as…", "Cancel"].into_iter().enumerate() {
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
                                "Back",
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
                                "Force quit and retry",
                                move |this, window, cx| {
                                    resolve(Resolution::ForceQuit(index), this, window, cx);
                                },
                                cx,
                            )),
                    );
                } else {
                    content = content.child(text(if lockers.is_empty() {
                        "Close any app using this item, then retry. Windows did not identify a process."
                    } else {
                        "These processes may be using the item. Close the relevant app, then retry."
                    }));
                    for (index, locker) in lockers.iter().enumerate() {
                        let label = format!(
                            "{} (PID {})",
                            locker.image.as_deref().unwrap_or("Unknown process"),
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
                                        "Force quit and retry…",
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
                                "Retry",
                                move |this, window, cx| {
                                    resolve(Resolution::Retry, this, window, cx);
                                },
                                cx,
                            ))
                            .child(self.button(
                                "lock-cancel",
                                "Cancel",
                                |this, window, cx| this.dismiss(window, cx),
                                cx,
                            )),
                    );
                }
            }
            Modal::Conflict { .. } => {
                let mut buttons = div().flex().flex_wrap().gap(px(8.));
                for (i, (label, resolution)) in [
                    ("Overwrite", ConflictResolution::Overwrite),
                    ("Skip", ConflictResolution::Skip),
                    ("Overwrite All", ConflictResolution::OverwriteAll),
                    ("Skip All", ConflictResolution::SkipAll),
                    ("Cancel", ConflictResolution::Cancel),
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

    fn render_overlay(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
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
                    self.primary_button("dismiss-error", "OK", Self::dismiss, cx)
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
                    .child("Cancelling…")
                    .into_any_element()
            } else {
                self.button("cancel-operation", "Cancel", Self::dismiss, cx)
                    .into_any_element()
            };
            (title, Role::Dialog, body, Some(button))
        } else if let Some(path) = &self.saving_file {
            (
                "Saving File",
                Role::Dialog,
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(bar("save-progress".into(), "Saving File", None))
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

impl Modal {
    fn dismiss_on_outside_click(&self) -> bool {
        match self {
            Self::ExtensionPrompt(form) => !form.state.ignore_focus_out,
            Self::RemoteConnections { busy, .. } => !busy,
            Self::Conflict { .. } | Self::ExternalChange { .. } | Self::ArchivePassword { .. } => {
                false
            }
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
                    | PromptKind::Terminate { .. }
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

impl Render for DotDir {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
                    let visible = self.panels_visible && panel.active == index;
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
                        let count = if matches!(this.modal, Some(Modal::ExternalChange { .. })) {
                            3
                        } else {
                            5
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
                .child(self.render_pane(0, left, window, cx))
                .child(self.render_panel_splitter(cx))
                .child(self.render_pane(1, right, window, cx));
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
        let mut status_bar = div()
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
        let document = self
            .active_document()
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
        let location = self.pane_location(self.active);
        let folder = self
            .directory(self.active)
            .and_then(|dir| dir.canonical_folder.as_deref())
            .or_else(|| location.local());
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
                })
                .collect::<Vec<_>>()
        };
        let retained = self
            .directory(self.active)
            .and_then(|d| d.retained_path(std::time::Instant::now()));
        if let Some(repo) = retained
            .and_then(Location::local)
            .and_then(|p| self.native_git.displayed_repository(p))
            .or_else(|| {
                location
                    .local()
                    .and_then(|dir| self.native_git.repository(dir))
            })
            && !self.extension_status.has_repository(&repo.root, &sessions)
        {
            use gpui_kit::component::tooltip::Tooltip;
            let tracking = repo
                .tracking
                .map(|(ahead, behind)| format!("  ↑{ahead} ↓{behind}"))
                .unwrap_or_default();
            let mut tip = format!("Bundled Git · {}", repo.root.display());
            if repo.tracking.is_some() {
                tip.push_str("\nAhead and behind reflect the last fetch. Use Repository → Fetch to check the remote.");
            }
            status_bar = status_bar.child(
                div()
                    .id("native-git-status")
                    .cursor_pointer()
                    .on_click(
                        cx.listener(|this, _, window, cx| this.open_source_control(window, cx)),
                    )
                    .flex()
                    .items_center()
                    .text_size(px(11.))
                    .max_w(px(280.))
                    .overflow_hidden()
                    .child(prompt_ui::icon_label(&format!(
                        "$(source-control) Git {}  $(git-branch) ",
                        repo.count
                    )))
                    .child(text(format!("{}{tracking}", repo.branch)).truncate())
                    .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx)),
            );
        }
        let left_status = status_items(1);
        let right_status = status_items(2);
        status_bar = status_bar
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
        "textmate" | "tree-sitter" => "Add highlighting".to_owned(),
        "pdf" => "Add PDF support".into(),
        "sqlite" => "Add SQLite support".into(),
        _ => format!(
            "Add {}{} support",
            name.chars().next().unwrap_or_default().to_uppercase(),
            name.chars().skip(1).collect::<String>()
        ),
    };
    let tip = format!("Review {id} in Extensions. Right-click for alternatives and dismissal.");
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
                    menu = menu.item(PopupMenuItem::new(format!("View {package}")).on_click(
                        move |_, w, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.open_market_query(&package, None, w, cx)
                            });
                        },
                    ));
                }
                let view = owner.clone();
                let hide = id.clone();
                let permanent = owner.clone();
                let skip = id.clone();
                menu.item(
                    PopupMenuItem::new("Hide for this window").on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.market.dismissed_suggestions.insert(hide.clone());
                            cx.notify();
                        });
                    }),
                )
                .item(
                    PopupMenuItem::new(format!("Don’t suggest {id} again")).on_click(
                        move |_, _, cx| {
                            let _ = permanent.update(cx, |this, cx| {
                                this.dismiss_recommendation(skip.clone(), cx)
                            });
                        },
                    ),
                )
            })
            .into_any_element(),
    )
}
