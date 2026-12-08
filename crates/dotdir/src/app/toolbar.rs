//! Window-wide actions surround a replaceable group for the active panel.
use super::*;
use gpui_kit::{
    component::{
        Disableable, IconName,
        button::{Button, ButtonVariants},
        input::{Input, Redo, Undo},
        menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem},
        tooltip::Tooltip,
    },
    prelude::FluentBuilder,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "kebab-case")]
enum Display {
    #[default]
    Icons,
    IconsAndText,
    LabelsBelow,
    Text,
    Hidden,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default)]
pub(crate) struct Settings {
    display: Display,
    /// Ordered command IDs. "|" separates groups, "*" adds flexible space and "@panel" inserts the contextual group.
    layouts: BTreeMap<String, Vec<String>>,
}
const MODES: [(Display, &str); 5] = [
    (Display::Icons, "Icons only"),
    (Display::IconsAndText, "Labels beside icons"),
    (Display::LabelsBelow, "Labels below icons"),
    (Display::Text, "Text only"),
    (Display::Hidden, "Hide toolbar"),
];

fn display_menu(mut menu: PopupMenu, current: Display, owner: &WeakEntity<DotDir>) -> PopupMenu {
    menu = menu.separator();
    for (mode, label) in MODES {
        let owner = owner.clone();
        menu = menu.item(PopupMenuItem::new(label).checked(mode == current).on_click(
            move |_, _, cx| {
                let _ = owner.update(cx, |app, cx| {
                    if let Err(e) = app.update_shared_settings(|s| s.toolbar.display = mode, cx) {
                        app.error(e, cx);
                    }
                    cx.notify();
                });
            },
        ));
    }
    menu
}

fn action_picker(
    button: Button,
    enabled: bool,
    menu: impl Fn(PopupMenu) -> PopupMenu + 'static,
) -> Div {
    let wrap = div().flex_1();
    if enabled {
        wrap.child(button.dropdown_menu(move |m, _, _| menu(m)))
    } else {
        wrap.child(button.disabled(true))
    }
}
fn view_width(display: Display) -> f32 {
    if matches!(display, Display::IconsAndText) {
        184.
    } else {
        96.
    }
}

// Draw each view at the same optical size, independent of the selected icon font.
fn view_symbol(mode: Presentation, color: Hsla) -> Div {
    let mut symbol = div().relative().size(px(16.)).flex_none();
    let (cols, rows, width, height) = match mode {
        Presentation::Brief => (2, 4, 6., 1.5),
        Presentation::Icons => (2, 2, 6., 6.),
        Presentation::Details => (1, 4, 15., 1.5),
        Presentation::Columns => (3, 1, 4., 14.),
    };
    for col in 0..cols {
        for row in 0..rows {
            let center = |i, count| (i as f32 + 0.5) * 16. / count as f32;
            symbol = symbol.child(
                div()
                    .absolute()
                    .left(px(center(col, cols) - width / 2.))
                    .top(px(center(row, rows) - height / 2.))
                    .w(px(width))
                    .h(px(height))
                    .rounded(px(1.))
                    .when(height > 2., |s| s.border_1().border_color(color))
                    .when(height <= 2., |s| s.bg(color)),
            );
        }
    }
    symbol
}

impl DotDir {
    fn view_switcher(&self, cx: &Context<Self>) -> Div {
        let pane = self.active;
        let selected = self.settings.presentation(pane);
        let p = self.palette;
        let enabled = !self.has_dialog();
        let display = self.settings.toolbar.display;
        let stacked = display == Display::LabelsBelow;
        let sort = self.directory(pane).map(|d| d.sort);
        let mut group = div()
            .flex()
            .occlude()
            .flex_none()
            .w(px(view_width(display)))
            .items_center();
        for is_view in [true, false] {
            let label = if is_view { "View" } else { "Sort" };
            let owner = cx.weak_entity();
            let content = div()
                .flex()
                .items_center()
                .gap_1()
                .when(display != Display::Text, |v| {
                    v.child(if is_view {
                        view_symbol(selected, p.fg)
                    } else {
                        glyph("sort-name")
                    })
                })
                .when(
                    matches!(display, Display::Text | Display::IconsAndText),
                    |v| v.child(label),
                )
                .child(prompt_ui::glyph("chevron-down").unwrap().text_size(px(12.)));
            let content = if stacked {
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(content)
                    .child(div().text_size(px(11.)).child(label))
            } else {
                content
            };
            let button = Button::new(if is_view {
                "toolbar-view"
            } else {
                "toolbar-sort"
            })
            .ghost()
            .w_full()
            .h(px(if stacked { 44. } else { 28. }))
            .tooltip(label)
            .child(content);
            group = group.child(action_picker(button, enabled, move |mut m| {
                if is_view {
                    for mode in Presentation::ALL {
                        let owner = owner.clone();
                        m = m.item(
                            PopupMenuItem::new(mode.label())
                                .checked(mode == selected)
                                .on_click(move |_, w, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        this.set_presentation(pane, mode, w, cx)
                                    });
                                }),
                        );
                    }
                } else {
                    for (label, id, order) in [
                        ("Name", "sort-name", SortOrder::Name),
                        ("Extension", "sort-extension", SortOrder::Extension),
                        ("Size", "sort-size", SortOrder::Size),
                        ("Modified", "sort-date", SortOrder::Modified),
                    ] {
                        let owner = owner.clone();
                        m = m.item(
                            PopupMenuItem::new(label)
                                .checked(sort == Some(order))
                                .on_click(move |_, w, cx| {
                                    let _ = owner.update(cx, |this, cx| this.run(id, w, cx));
                                }),
                        );
                    }
                }
                m
            }));
        }
        group
    }
}

const GLOBAL: &str = "Everywhere";
fn defaults(scope: &str) -> Vec<String> {
    let layout = match scope {
        GLOBAL => {
            "navigate-back navigate-forward | @panel * find-in-files palette extensions terminal settings"
        }
        "Files" => {
            "parent | new-file view edit | copy move rename mkdir trash | create-archive refresh"
        }
        "Archive" | "Remote" => {
            "parent | new-file view edit | copy move rename mkdir trash | refresh"
        }
        "Processes" => "view refresh trash",
        "Temporary" => "view edit | copy move trash",
        "FileReferences" => "view edit | copy move",
        "Editor" => {
            "save undo redo | editor-find toggle-line-wrap | format-document code-actions definition references rename-symbol"
        }
        "Viewer" => "editor-find toggle-line-wrap toggle-line-numbers presentation",
        "Bytes" => "presentation",
        "Hex editor" => "save",
        "Images" => {
            "imageViewer.navigatePrev imageViewer.navigateNext | zoom-out zoom-fit zoom-actual zoom-in | presentation media-refresh"
        }
        "Video" => {
            "imageViewer.navigatePrev media-play-pause imageViewer.navigateNext | presentation media-refresh"
        }
        "Source Control" => "git-refresh git-stage-all git-commit | git-repository git-history",
        "Terminal" => "terminal-new terminal-clear panels",
        _ => "close-tab",
    };
    layout.split_whitespace().map(str::to_owned).collect()
}
impl Settings {
    pub(crate) fn height(&self) -> Pixels {
        if self.display == Display::LabelsBelow {
            px(50.)
        } else {
            component::TITLE_BAR_HEIGHT
        }
    }
    pub fn visible(&self) -> bool {
        self.display != Display::Hidden
    }
    fn layout(&self, scope: &str) -> Vec<String> {
        self.layouts
            .get(scope)
            .cloned()
            .unwrap_or_else(|| defaults(scope))
    }
    fn actions(&self, scope: &str) -> Vec<String> {
        let mut all = self.layout(GLOBAL);
        let index = all
            .iter()
            .position(|id| id == "@panel")
            .unwrap_or(all.len());
        all.retain(|id| id != "@panel");
        let panel: Vec<_> = self
            .layout(scope)
            .into_iter()
            .filter(|id| matches!(id.as_str(), "|" | "*") || !all.contains(id))
            .collect();
        all.splice(index..index, panel);
        let mut seen = std::collections::HashSet::new();
        all.retain(|id| matches!(id.as_str(), "|" | "*") || seen.insert(id.clone()));
        all
    }
}
const EXTRA: &[(&str, &str)] = &[
    ("editor-find", "Find in Document"),
    ("zoom-actual", "Actual Size"),
    ("code-actions", "Code Actions"),
    ("terminal-clear", "Clear Screen"),
    ("undo", "Undo"),
    ("redo", "Redo"),
    ("terminal-new", "New Terminal"),
    ("presentation", "Presentation"),
    ("as-media", "Media"),
    ("as-text", "Text"),
    ("as-hex", "Hex"),
    ("as-dump", "Dump"),
    ("as-auto", "Automatic"),
    ("zoom-in", "Zoom In"),
    ("zoom-out", "Zoom Out"),
    ("zoom-fit", "Fit"),
    ("git-stage-all", "Stage All Saved Changes"),
    ("git-refresh", "Refresh"),
    ("git-repository", "Repository…"),
    ("git-history", "History"),
    ("git-commit", "Commit Staged"),
    ("|", "Separator"),
    ("*", "Flexible Space"),
    ("@panel", "Panel Actions"),
];
fn alternatives(id: &str) -> &'static [&'static str] {
    match id {
        "new-file" => &["new-file", "mkdir", "create-archive"],
        "view" => &["view", "quick-view", "view-hex", "view-dump"],
        "edit" => &["edit", "quick-edit", "edit-hex"],
        "copy" => &["copy", "copy-cursor", "copy-path"],
        "move" => &["move", "rename-move"],
        "trash" => &["trash", "delete-permanently"],
        "presentation" => &["as-auto", "as-media", "as-text", "as-hex", "as-dump"],
        _ => &[],
    }
}
const ICON_SIZE: f32 = 16.;

// Codicons have a fixed advance, but their ink can sit against the left edge.
// Center the visible outline without changing the button or its hit area.
fn icon_offset(character: char) -> Option<f32> {
    static FONT: std::sync::LazyLock<Option<ttf_parser::Face<'static>>> =
        std::sync::LazyLock::new(|| {
            ttf_parser::Face::parse(include_bytes!("../../assets/codicons/codicon.ttf"), 0).ok()
        });
    let face = FONT.as_ref()?;
    let id = face.glyph_index(character)?;
    let bounds = face.glyph_bounding_box(id)?;
    let left = f32::from(face.glyph_hor_side_bearing(id)?);
    let width = f32::from(bounds.x_max) - f32::from(bounds.x_min);
    let advance = f32::from(face.glyph_hor_advance(id)?);
    Some(((advance - width) / 2. - left) * ICON_SIZE / f32::from(face.units_per_em()))
}

fn glyph(id: &str) -> Div {
    let name = match id {
        "navigate-back" => "arrow-left",
        "navigate-forward" => "arrow-right",
        "parent" | "desktop-restart" => "arrow-up",
        "new-file" => "new-file",
        "mkdir" => "new-folder",
        "view" | "quick-view" => "eye",
        "edit" | "quick-edit" => "edit",
        "copy" | "copy-cursor" => "copy",
        "move" | "rename-move" => "arrow-swap",
        "rename" | "rename-symbol" => "rename",
        "trash" | "delete-permanently" => "trash",
        "create-archive" => "file-zip",
        "refresh" | "git-refresh" | "media-refresh" => "refresh",
        "find-in-files" => "search",
        "find" | "editor-find" => "search",
        "palette" => "symbol-keyword",
        "extensions" => "extensions",
        "terminal" => "terminal",
        "settings" => "settings-gear",
        "save" => "save",
        "undo" => "discard",
        "redo" => "redo",
        "toggle-line-wrap" => "word-wrap",
        "toggle-line-numbers" => "list-ordered",
        "format-document" => "indent",
        "definition" => "go-to-file",
        "references" => "references",
        "presentation" => "layout",
        "imageViewer.navigatePrev" => "chevron-left",
        "imageViewer.navigateNext" => "chevron-right",
        "media-play-pause" => "play",
        "zoom-actual" => "screen-normal",
        "code-actions" => "lightbulb",
        "terminal-clear" => "clear-all",
        "zoom-in" => "zoom-in",
        "zoom-out" => "zoom-out",
        "zoom-fit" => "screen-full",
        "git-repository" | "source-control" => "source-control",
        "git-history" => "history",
        "git-stage-all" => "add",
        "git-commit" => "git-commit",
        "terminal-new" => "add",
        "panels" => "layout-panel",
        "close-tab" => "close",
        "copy-path" => "link",
        "|" => "gripper",
        "*" => "arrow-both",
        "@panel" => "layout",
        "customize-toolbar" => "settings",
        "hidden" => "eye-closed",
        "new-tab" => "add",
        "location" => "folder-opened",
        "home" => "home",
        "remote-connections" => "remote",
        "select-color-theme" => "color-mode",
        "document-symbols" => "symbol-class",
        "sort-name" => "sort-precedence",
        "keep-preview" => "pin",
        _ => "run",
    };
    let text = prompt_ui::icon_character(name).unwrap_or("•");
    let offset = text
        .chars()
        .next()
        .and_then(icon_offset)
        .unwrap_or_default();
    div()
        .relative()
        .left(px(offset))
        .font_family("codicon")
        .font_weight(FontWeight::NORMAL)
        .w(px(ICON_SIZE))
        .h(px(18.))
        .flex_none()
        .text_center()
        .text_size(px(ICON_SIZE))
        .line_height(px(18.))
        .child(text)
}

impl DotDir {
    // content_bounds already deducts the standard native title bar.
    pub(crate) fn toolbar_extra_height(&self, w: &Window) -> f32 {
        let toolbar = &self.settings.toolbar;
        if !toolbar.visible() {
            return 0.;
        }
        f32::from(toolbar.height())
            - if workspace::show_title_bar(w) {
                f32::from(component::TITLE_BAR_HEIGHT)
            } else {
                0.
            }
    }
    fn toolbar_scope(&self, w: &Window, cx: &App) -> &'static str {
        if !self.panels_visible || (self.terminal_visible && self.terminal_has_focus(w, cx)) {
            return "Terminal";
        }
        let pane = &self.panes[self.active];
        match pane.tabs.get(pane.active).map(|t| &t.content) {
            Some(TabContent::Listing { snapshot, .. }) if snapshot.processes() => "Processes",
            Some(TabContent::Listing { snapshot, .. }) if snapshot.temporary() => "Temporary",
            Some(TabContent::Listing { snapshot, .. }) if snapshot.file_panel() => "FileReferences",
            Some(TabContent::Directory(_)) => match self.pane_location(self.active) {
                Location::Archive { .. } => "Archive",
                Location::Provider(_) => "Remote",
                _ => "Files",
            },
            Some(TabContent::Document(id)) => {
                if self.documents.get(id).is_some_and(|d| d.readonly) {
                    "Viewer"
                } else {
                    "Editor"
                }
            }
            Some(TabContent::Hex { view, .. }) => {
                if view.read(cx).readonly {
                    "Bytes"
                } else {
                    "Hex editor"
                }
            }
            Some(TabContent::Media { path, .. }) => {
                if crate::media::is_video(path.name_path()) {
                    "Video"
                } else {
                    "Images"
                }
            }
            Some(TabContent::SourceControl(_)) => "Source Control",
            _ => "Other",
        }
    }
    fn toolbar_title(&self, id: &str, state: &CommandState) -> Option<String> {
        if let Some(c) = COMMANDS.iter().find(|c| c.id == id) {
            return Some(c.title(state).into());
        }
        if let Some((_, s)) = EXTRA.iter().find(|(k, _)| *k == id) {
            return Some((*s).into());
        }
        self.vscode_commands()
            .find(|(_, c)| c.id == id)
            .map(|(_, c)| c.title.clone())
            .or_else(|| {
                self.extensions
                    .iter()
                    .flat_map(|e| &e.contributions)
                    .find(|c| c.id == id && c.viewer.is_none())
                    .map(|c| c.title.clone())
            })
    }
    fn toolbar_enabled(
        &self,
        id: &str,
        scope: &str,
        state: &CommandState,
        w: &Window,
        cx: &App,
    ) -> bool {
        if self.has_dialog() {
            return false;
        }
        match id {
            "editor-find" => matches!(scope, "Editor" | "Viewer"),
            "undo" | "redo" => scope == "Editor",
            "code-actions" => scope == "Editor" && state.language_server,
            "terminal-clear" => scope == "Terminal" && !self.terminals.is_empty(),
            "terminal-new" => true,
            "as-media" => {
                matches!(scope, "Viewer" | "Bytes" | "Images" | "Video")
                    && self
                        .active_file_path()
                        .is_some_and(|path| self.has_media_viewer(path))
            }
            "presentation" | "as-auto" | "as-text" | "as-hex" | "as-dump" => {
                matches!(scope, "Viewer" | "Bytes" | "Images" | "Video")
            }
            "zoom-in" | "zoom-out" | "zoom-fit" | "zoom-actual" => scope == "Images",
            "git-stage-all" | "git-refresh" | "git-history" | "git-repository" | "git-commit" => {
                self.git_toolbar_enabled(id)
            }
            "save" if scope == "Editor" => {
                state.can_save
                    && self
                        .active_document()
                        .and_then(|i| self.documents.get(&i))
                        .is_some_and(Document::dirty)
            }
            _ => COMMANDS
                .iter()
                .find(|c| c.id == id)
                .map_or_else(|| self.command_available(id, w, cx), |c| c.available(state)),
        }
    }
    fn toolbar_run(&mut self, id: &str, w: &mut Window, cx: &mut Context<Self>) {
        if self.has_dialog() {
            return;
        }
        match id {
            "editor-find" => {
                self.focus_active_content(w, cx);
                w.dispatch_action(Box::new(component::input::Search), cx)
            }
            "code-actions" => {
                self.focus_active_content(w, cx);
                w.dispatch_action(Box::new(component::input::ToggleCodeActions), cx)
            }
            "terminal-clear" => self.clear_terminal(cx),
            "undo" | "redo" => {
                self.focus_active_content(w, cx);
                if id == "undo" {
                    w.dispatch_action(Box::new(Undo), cx)
                } else {
                    w.dispatch_action(Box::new(Redo), cx)
                }
            }
            "terminal-new" => {
                self.pick_terminal(w, cx);
            }
            "git-stage-all" | "git-refresh" | "git-history" | "git-repository" | "git-commit" => {
                self.git_toolbar_run(id, w, cx)
            }
            "as-media" | "as-auto" | "as-text" | "as-hex" | "as-dump" => {
                let pane = &self.panes[self.active];
                if let (Some(tab), Some(path)) =
                    (pane.tabs.get(pane.active), self.active_file_path().cloned())
                {
                    self.select_viewer_presentation(
                        tab.id(),
                        &path,
                        match id {
                            "as-media" => ViewerPresentation::Media,
                            "as-text" => ViewerPresentation::Text,
                            "as-hex" => ViewerPresentation::Hex,
                            "as-dump" => ViewerPresentation::Dump,
                            _ => ViewerPresentation::Auto,
                        },
                        w,
                        cx,
                    );
                }
            }
            "zoom-in" | "zoom-out" | "zoom-fit" | "zoom-actual" => {
                let pane = &self.panes[self.active];
                if let Some(TabContent::Media { view, .. }) =
                    pane.tabs.get(pane.active).map(|t| &t.content)
                {
                    view.update(cx, |v, cx| v.command(id, w, cx));
                }
            }
            _ => self.run(id, w, cx),
        }
        cx.notify();
    }
}

#[derive(Clone)]
struct Item {
    scope: &'static str,
    id: String,
    label: String,
    enabled: bool,
}
fn action_menu(button: Button, enabled: bool, items: Vec<Item>, owner: WeakEntity<DotDir>) -> Div {
    // A disabled button alone still lets the surrounding popover open.
    if enabled {
        div()
            .occlude()
            .child(button.dropdown_menu(move |m, _, _| menu(m, &items, &owner)))
    } else {
        div().occlude().child(button.disabled(true))
    }
}
fn menu(mut menu: PopupMenu, items: &[Item], owner: &WeakEntity<DotDir>) -> PopupMenu {
    for item in items {
        if item.id == "|" {
            menu = menu.separator();
            continue;
        }
        let owner = owner.clone();
        let id = item.id.clone();
        let scope = item.scope;
        menu = menu.item(
            PopupMenuItem::new(item.label.clone())
                .disabled(!item.enabled)
                .on_click(move |_, w, cx| {
                    let _ = owner.update(cx, |app, cx| {
                        if id == "customize-toolbar" {
                            app.customize_scope(scope, w, cx)
                        } else {
                            app.toolbar_run(&id, w, cx)
                        }
                    });
                }),
        );
    }
    menu.scrollable(true)
}
fn compact_label(id: &str, title: &str) -> String {
    match id {
        "git-stage-all" => "Stage All",
        "editor-find" => "Find",
        "navigate-back" => "Back",
        "navigate-forward" => "Forward",
        "parent" => "Up",
        "new-file" => "New",
        "mkdir" => "Folder",
        "rename" => "Rename",
        "view" => "View",
        "edit" => "Edit",
        "copy" if title == "Extract Archive" => "Extract",
        "copy" => "Copy",
        "move" => "Move",
        "trash" if title == "Remove references" => "Remove",
        "trash" if title.contains("Terminate") => "Terminate",
        "trash" if title.starts_with("Delete") => "Delete",
        "trash" => "Trash",
        "create-archive" => "Archive",
        "find-in-files" => "Search",
        "palette" => "Commands",
        "settings" => "Settings",
        "terminal" => "Terminal",
        "extensions" => "Extensions",
        "format-document" => "Format",
        "toggle-line-wrap" => "Wrap",
        "toggle-line-numbers" => "Lines",
        "imageViewer.navigatePrev" => "Previous",
        "imageViewer.navigateNext" => "Next",
        "media-refresh" => "Refresh",
        "media-play-pause" => "Play / Pause",
        "definition" => "Definition",
        "references" => "References",
        "save" => "Save",
        _ => title,
    }
    .into()
}
impl DotDir {
    const UPDATE_WIDTH: f32 = 36.;

    fn show_update_button(&self) -> bool {
        self.update_mode() != "none" && desktop_update_ui::ready()
    }

    pub(crate) fn update_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        self.show_update_button().then(|| {
            div()
                .id("desktop-update")
                .occlude()
                .role(Role::Button)
                .aria_label("Restart to update DotDir")
                .w(px(Self::UPDATE_WIDTH))
                .h_full()
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(move |s| s.bg(p.selected))
                .child(
                    div()
                        .size(px(21.))
                        .rounded_full()
                        .bg(rgb(0x45c77a))
                        .text_color(rgb(0x082718))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(glyph("desktop-restart")),
                )
                .tooltip(|w, cx| Tooltip::new("Restart to update DotDir").build(w, cx))
                .on_mouse_down(MouseButton::Left, |_, w, cx| {
                    w.prevent_default();
                    cx.stop_propagation();
                })
                .on_click(
                    cx.listener(|this, _, w, cx| this.desktop_action("desktop-restart", w, cx)),
                )
                .into_any_element()
        })
    }

    pub(crate) fn render_toolbar(&self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let scope = self.toolbar_scope(w, cx);
        let state = self.command_state(cx);
        let contexts = if w.focused(cx).is_some_and(|f| f.is_rendered(w)) {
            w.context_stack()
        } else {
            vec![]
        };
        // Resolving the winning chords scans the keymap. Reuse them while typing.
        let keys = cx.key_bindings();
        let keys = keys.borrow();
        let cache = w.use_keyed_state("toolbar-bindings", cx, |_, _| {
            (
                keys.version(),
                contexts.clone(),
                crate::commands::palette_bindings(&keys, &contexts),
            )
        });
        if cache.read(cx).0 != keys.version() || cache.read(cx).1 != contexts {
            cache.update(cx, |entry, _| {
                *entry = (
                    keys.version(),
                    contexts.clone(),
                    crate::commands::palette_bindings(&keys, &contexts),
                )
            });
        }
        let bindings = &cache.read(cx).2;
        let shortcut = |id: &str| {
            let native = match id {
                "undo" => w.highest_precedence_binding_for_action(&Undo),
                "redo" => w.highest_precedence_binding_for_action(&Redo),
                "editor-find" => w.highest_precedence_binding_for_action(&component::input::Search),
                "code-actions" => {
                    w.highest_precedence_binding_for_action(&component::input::ToggleCodeActions)
                }
                _ => None,
            };
            native
                .as_ref()
                .or_else(|| bindings.get(id))
                .map(|b| {
                    b.keystrokes()
                        .iter()
                        .map(|s| {
                            crate::keystrokes::keycap_labels(s, cx.platform_info().os)
                                .join(if cfg!(target_os = "macos") { "" } else { "+" })
                        })
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .unwrap_or_default()
        };
        let item = |id: &str| {
            self.toolbar_title(id, &state).map(|mut label| {
                let key = shortcut(id);
                if !key.is_empty() {
                    label.push_str("    ");
                    label.push_str(&key)
                }
                Item {
                    scope,
                    id: id.into(),
                    label,
                    enabled: self.toolbar_enabled(id, scope, &state, w, cx),
                }
            })
        };
        let display = self.settings.toolbar.display;
        let mut bar = div()
            .id("context-toolbar")
            .h(self.settings.toolbar.height())
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(2.))
            .px_2()
            .text_color(p.fg)
            .text_size(px(12.))
            .font_weight(FontWeight::NORMAL);
        // Leave a draggable strip even at compact widths, and reserve native caption controls.
        let controls = if !workspace::show_title_bar(w) {
            0.
        } else if cfg!(target_os = "macos") {
            84.
        } else {
            156.
        };
        let stacked = display == Display::LabelsBelow;
        let separator = p.inactive_outline();
        let mut views =
            matches!(scope, "Files" | "Archive" | "Remote").then(|| self.view_switcher(cx));
        let mut room = f32::from(workspace::content_bounds(w).size.width)
            - controls
            - if self.show_update_button() {
                Self::UPDATE_WIDTH
            } else {
                0.
            }
            - 112.
            - if views.is_some() {
                view_width(display)
            } else {
                0.
            };
        let mut overflow = vec![];
        let mut divider = false;
        let mut shown = false;
        let mut spacer = false;
        let pane = &self.panes[self.active];
        let external_scm = matches!(
            pane.tabs.get(pane.active).map(|tab| &tab.content),
            Some(TabContent::SourceControl(page)) if page.has_external_provider()
        );
        for (i, id) in self.settings.toolbar.actions(scope).into_iter().enumerate() {
            if external_scm
                && matches!(
                    id.as_str(),
                    "git-stage-all"
                        | "git-refresh"
                        | "git-history"
                        | "git-repository"
                        | "git-commit"
                )
            {
                continue;
            }
            if id == "|" {
                divider = shown;
                continue;
            }
            if id == "*" {
                bar = bar.child(div().flex_1().min_w(px(8.)));
                spacer = true;
                divider = false;
                continue;
            }
            if matches!(
                id.as_str(),
                "format-document" | "definition" | "references" | "rename-symbol"
            ) && !self.command_available(&id, w, cx)
                && !self.settings.toolbar.layouts.contains_key(scope)
            {
                continue;
            }
            let Some(main) = item(&id) else { continue };
            let split = match scope {
                "Temporary" | "FileReferences" => false,
                "Processes" => id == "trash" && !cfg!(windows),
                _ => true,
            };
            let alt: Vec<_> = if split {
                alternatives(&id).iter().filter_map(|k| item(k)).collect()
            } else {
                vec![]
            };
            let caption = compact_label(&id, &self.toolbar_title(&id, &state).unwrap());
            let show_icon = display != Display::Text;
            let show_text = display != Display::Icons;
            let width = if stacked {
                (caption.chars().count() as f32 * 6. + 14.).clamp(40., 132.)
            } else if show_text {
                (caption.chars().count() as f32 * 7.5 + 20. + if show_icon { 22. } else { 0. })
                    .min(180.)
            } else {
                32.
            };
            let cost =
                width + 2. + if alt.is_empty() { 0. } else { 19. } + if divider { 13. } else { 0. };
            if cost > room {
                if divider && !overflow.is_empty() {
                    overflow.push(item("|").unwrap())
                }
                if alt.is_empty() {
                    overflow.push(main)
                } else {
                    overflow.extend(alt.into_iter().map(|mut entry| {
                        entry.enabled &= main.enabled;
                        entry
                    }))
                }
                continue;
            }
            room -= cost;
            shown = true;
            if divider {
                bar = bar.child(
                    div()
                        .mx(px(5.))
                        .w(px(1.))
                        .h(px(if stacked { 27. } else { 17. }))
                        .bg(separator),
                );
                divider = false
            }
            if id == "find-in-files"
                && let Some(group) = views.take()
            {
                bar = bar.child(group);
            }
            // Exclude interactive controls from native title-bar drag hit testing.
            let owner = cx.weak_entity();
            if id == "presentation" {
                let trigger = Button::new(("presentation", i))
                    .ghost()
                    .when(stacked, |b| {
                        b.h(px(44.)).child(
                            div()
                                .flex()
                                .flex_col()
                                .items_center()
                                .child(glyph("presentation"))
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .line_height(px(14.))
                                        .child("Presentation"),
                                ),
                        )
                    })
                    .when(!stacked && show_icon, |b| b.icon(IconName::LayoutDashboard))
                    .when(!stacked && show_text, |b| b.label("Presentation"))
                    .tooltip("Switch presentation");
                bar = bar.child(action_menu(trigger, main.enabled, alt, owner));
                continue;
            }
            let tip = main.label.clone();
            let enabled = main.enabled;
            let key = shortcut(&id);
            let mut button = div()
                .id(("toolbar-action", i))
                .occlude()
                .role(Role::Button)
                .aria_label(tip.clone())
                .w(px(width))
                .h(px(if stacked { 44. } else { 26. }))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .gap_1()
                .when(stacked, |s| s.flex_col().gap(px(1.)))
                .rounded(px(5.))
                .when(enabled, |s| {
                    s.cursor_pointer().hover(move |s| s.bg(p.selected))
                })
                .when(!enabled, |s| s.opacity(0.38))
                .when(show_icon, |s| s.child(glyph(&id)))
                .when(show_text, |s| {
                    s.child(
                        div()
                            .truncate()
                            .when(stacked, |s| s.text_size(px(11.)).line_height(px(14.)))
                            .child(caption),
                    )
                })
                .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                .on_mouse_down(MouseButton::Left, |_, w, cx| {
                    w.prevent_default();
                    cx.stop_propagation()
                });
            if w.modifiers().alt && !key.is_empty() {
                button = button.relative().child(
                    deferred(
                        div()
                            .absolute()
                            .top(px(if stacked { 40. } else { 23. }))
                            .left_0()
                            .whitespace_nowrap()
                            .text_size(px(10.))
                            .line_height(px(15.))
                            .px_1()
                            .rounded_sm()
                            .bg(p.accent)
                            .text_color(p.accent_fg)
                            .child(key),
                    )
                    .with_priority(2),
                );
            }
            bar = bar.child(button.on_click(cx.listener(move |this, _, w, cx| {
                if enabled {
                    this.toolbar_run(&id, w, cx)
                }
            })));
            if !alt.is_empty() {
                let trigger = Button::new(("toolbar-more", i))
                    .ghost()
                    .compact()
                    .w(px(17.))
                    .h(px(25.))
                    .icon(IconName::ChevronDown)
                    .accessibility_label("More actions");
                bar = bar.child(action_menu(trigger, enabled, alt, owner));
            }
        }
        if !spacer {
            bar = bar.child(div().flex_1())
        }
        // Keep the selector accessible when Search is hidden or overflows.
        if let Some(group) = views {
            bar = bar.child(group);
        }
        if !overflow.is_empty() {
            let owner = cx.weak_entity();
            bar = bar.child(
                div().occlude().child(
                    Button::new("toolbar-overflow")
                        .ghost()
                        .icon(IconName::ChevronRight)
                        .accessibility_label("More actions")
                        .tooltip("More actions")
                        .dropdown_menu_with_anchor(Anchor::TopRight, move |m, _, _| {
                            menu(m, &overflow, &owner)
                        }),
                ),
            );
        }
        let customize = item("customize-toolbar").unwrap();
        let context = cx.weak_entity();
        bar.context_menu(move |m, _, _| {
            display_menu(
                menu(m, std::slice::from_ref(&customize), &context),
                display,
                &context,
            )
        })
        .into_any_element()
    }
}

pub(crate) struct Draft {
    settings: Settings,
    scope: &'static str,
    global: bool,
}
impl Draft {
    fn target(&self) -> &'static str {
        if self.global { GLOBAL } else { self.scope }
    }
    fn insert(&mut self, drag: &Drag, mut index: usize) {
        let scope = self.target();
        let mut list = self.settings.layout(scope);
        if let Some(from) = drag.from {
            if list.get(from) != Some(&drag.id) {
                return;
            }
            list.remove(from);
            if from < index {
                index -= 1
            }
        } else if !matches!(drag.id.as_str(), "|" | "*") && list.contains(&drag.id) {
            return;
        }
        list.insert(index.min(list.len()), drag.id.clone());
        self.settings.layouts.insert(scope.into(), list);
    }
    fn remove(&mut self, index: usize) {
        let scope = self.target();
        let mut list = self.settings.layout(scope);
        if index < list.len() && list[index] != "@panel" {
            list.remove(index);
            self.settings.layouts.insert(scope.into(), list);
        }
    }
}
#[derive(Clone)]
struct Drag {
    id: String,
    from: Option<usize>,
    label: String,
}
impl Render for Drag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded_md()
            .bg(rgb(0x303643))
            .text_color(rgb(0xffffff))
            .p_2()
            .child(self.label.clone())
    }
}
impl DotDir {
    pub(crate) fn customize_toolbar(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.customize_scope(self.toolbar_scope(w, cx), w, cx);
    }
    fn customize_scope(&mut self, scope: &'static str, w: &mut Window, cx: &mut Context<Self>) {
        self.show_modal(
            Modal::Toolbar(Box::new(Draft {
                settings: self.settings.toolbar.clone(),
                scope,
                global: false,
            })),
            w,
            cx,
        );
    }
    pub(crate) fn apply_toolbar(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::Toolbar(d)) = &self.modal else {
            return;
        };
        let settings = d.settings.clone();
        if let Err(e) = self.update_shared_settings(|s| s.toolbar = settings, cx) {
            self.error(e, cx);
            return;
        }
        self.dismiss(w, cx);
        cx.notify();
    }
    fn draft(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Draft)) {
        if let Some(Modal::Toolbar(d)) = &mut self.modal {
            f(d);
            cx.notify()
        }
    }
    pub(crate) fn toolbar_editor(
        &self,
        footer: &mut Option<Div>,
        d: &Draft,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let state = self.command_state(cx);
        let query = self.dialog_input.read(cx).value().to_lowercase();
        let mut choices: Vec<_> = COMMANDS
            .iter()
            .map(|c| (c.id.to_owned(), c.title(&state).to_owned()))
            .chain(
                EXTRA
                    .iter()
                    .filter(|(k, _)| *k != "@panel")
                    .map(|(k, v)| (k.to_string(), v.to_string())),
            )
            .chain(
                self.vscode_commands()
                    .map(|(_, c)| (c.id.clone(), c.title.clone())),
            )
            .chain(self.extensions.iter().flat_map(|e| {
                e.contributions
                    .iter()
                    .filter(|c| c.viewer.is_none())
                    .map(|c| (c.id.clone(), c.title.clone()))
            }))
            .filter(|(id, label)| {
                query
                    .split_whitespace()
                    .all(|q| id.to_lowercase().contains(q) || label.to_lowercase().contains(q))
            })
            .collect();
        choices
            .sort_by_key(|(id, label)| (!matches!(id.as_str(), "|" | "*"), label.to_lowercase()));
        let mut modes = div().flex().gap_1();
        for (i, (mode, label)) in MODES.into_iter().enumerate() {
            modes = modes.child(
                self.button(
                    ("toolbar-mode", i),
                    label,
                    move |s, _, cx| s.draft(cx, |d| d.settings.display = mode),
                    cx,
                )
                .when(mode == d.settings.display, |b| b.border_color(p.accent)),
            );
        }
        let tabs = div()
            .flex()
            .gap_2()
            .child(
                self.button(
                    "panel-tools",
                    d.scope,
                    |s, _, cx| s.draft(cx, |d| d.global = false),
                    cx,
                )
                .when(!d.global, |b| b.border_color(p.accent)),
            )
            .child(
                self.button(
                    "global-tools",
                    GLOBAL,
                    |s, _, cx| s.draft(cx, |d| d.global = true),
                    cx,
                )
                .when(d.global, |b| b.border_color(p.accent)),
            )
            .child(div().flex_1())
            .child(self.button(
                "reset-tools",
                "Restore Defaults",
                |s, _, cx| {
                    s.draft(cx, |d| {
                        d.settings.layouts.remove(d.target());
                    })
                },
                cx,
            ));
        let mut strip = div()
            .flex()
            .id("toolbar-strip")
            .max_h(px(114.))
            .overflow_y_scroll()
            .flex_wrap()
            .gap_1()
            .p_2()
            .rounded_md()
            .bg(p.secondary);
        for (i, id) in d.settings.layout(d.target()).into_iter().enumerate() {
            let label = self
                .toolbar_title(&id, &state)
                .unwrap_or_else(|| id.clone());
            let label = compact_label(&id, &label);
            let removable = id != "@panel";
            strip =
                strip.child(
                    div()
                        .id(("tool-chip", i))
                        .flex()
                        .items_center()
                        .gap_1()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(p.bg)
                        .cursor_pointer()
                        .child(glyph(&id))
                        .child(label.clone())
                        .when(removable, |s| s.child("×"))
                        .drag_over::<Drag>(move |s, _, _, _| s.border_l_2().border_color(p.accent))
                        .on_drag(
                            Drag {
                                id,
                                from: Some(i),
                                label,
                            },
                            |d, _, _, cx| cx.new(|_| d.clone()),
                        )
                        .on_drop(cx.listener(move |s, drag: &Drag, _, cx| {
                            s.draft(cx, |d| d.insert(drag, i))
                        }))
                        .on_click(cx.listener(move |s, _, _, cx| s.draft(cx, |d| d.remove(i)))),
                );
        }
        strip =
            strip.child(
                div()
                    .id("tools-end")
                    .p_1()
                    .text_color(p.muted)
                    .child("Drop here")
                    .on_drop(cx.listener(|s, drag: &Drag, _, cx| {
                        s.draft(cx, |d| d.insert(drag, usize::MAX))
                    })),
            );
        let mut list = div()
            .id("tool-choices")
            .flex_1()
            .min_h(px(70.))
            .overflow_y_scroll()
            .on_drop(cx.listener(|s, drag: &Drag, _, cx| {
                if let Some(i) = drag.from {
                    s.draft(cx, |d| d.remove(i))
                }
            }));
        for (i, (id, label)) in choices.into_iter().enumerate() {
            let drag = Drag {
                id: id.clone(),
                from: None,
                label: label.clone(),
            };
            list =
                list.child(
                    div()
                        .id(("tool-choice", i))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .cursor_pointer()
                        .hover(move |s| s.bg(p.selected))
                        .child(glyph(&id))
                        .child(div().flex_1().truncate().child(label))
                        .child(
                            div()
                                .max_w(px(210.))
                                .truncate()
                                .text_color(p.muted)
                                .child(id),
                        )
                        .on_drag(drag.clone(), |d, _, _, cx| cx.new(|_| d.clone()))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.draft(cx, |d| d.insert(&drag, usize::MAX))
                        })),
                );
        }
        *footer = Some(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(self.button("cancel-toolbar", "Cancel", |s, w, cx| s.dismiss(w, cx), cx))
                .child(self.primary_button(
                    "save-toolbar",
                    "Done",
                    |s, w, cx| s.apply_toolbar(w, cx),
                    cx,
                )),
        );
        div()
            .flex()
            .flex_col()
            .gap_2()
            .text_size(px(13.))
            .min_h_0()
            .flex_1()
            .child(modes.items_center().gap_2())
            .child(tabs)
            .child("Click to add or remove an action. Drag to reorder.")
            .child(strip)
            .child(Input::new(&self.dialog_input))
            .child(list)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{COMMANDS, Display, Draft, Drag, EXTRA, GLOBAL, Settings, alternatives, defaults};

    #[test]
    fn stacked_labels_round_trip_and_reserve_height() {
        let settings: Settings = serde_json::from_str(r#"{"display":"labels-below"}"#).unwrap();
        assert_eq!(settings.display, Display::LabelsBelow);
        assert!(settings.height() > Settings::default().height());
        assert_eq!(
            serde_json::to_value(settings).unwrap()["display"],
            "labels-below"
        );
    }

    #[test]
    fn default_layouts_resolve_including_split_actions() {
        let settings: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings.display, Display::Icons);
        assert_eq!(settings.height(), gpui_kit::component::TITLE_BAR_HEIGHT);
        for scope in [
            "Files",
            "Archive",
            "Remote",
            "Editor",
            "Viewer",
            "Bytes",
            "Hex editor",
            "Images",
            "Video",
            "Temporary",
            "FileReferences",
            "Processes",
            "Source Control",
            "Terminal",
            "Other",
        ] {
            for id in settings.actions(scope) {
                for key in std::iter::once(id.as_str()).chain(alternatives(&id).iter().copied()) {
                    assert!(
                        COMMANDS.iter().any(|c| c.id == key) || EXTRA.iter().any(|c| c.0 == key),
                        "unknown {scope} action {key}"
                    );
                }
            }
        }
    }

    #[test]
    fn customization_preserves_panel_slot_and_round_trips() {
        let mut d = Draft {
            settings: Settings::default(),
            scope: "Files",
            global: true,
        };
        let slot = defaults(GLOBAL).iter().position(|s| s == "@panel").unwrap();
        d.remove(slot);
        assert_eq!(d.settings.layout(GLOBAL)[slot], "@panel");
        let drag = |id: &str, from| Drag {
            id: id.into(),
            label: id.into(),
            from,
        };
        d.insert(&drag("copy", None), 0);
        d.global = false;
        d.insert(&drag("parent", Some(0)), usize::MAX);
        d.insert(&drag("ext.custom", None), 0);
        d.insert(&drag("ext.custom", None), 0);
        d.settings.display = Display::Hidden;

        let saved: Settings =
            serde_json::from_value(serde_json::to_value(&d.settings).unwrap()).unwrap();
        assert!(!saved.visible());
        let files = saved.actions("Files");
        assert_eq!(files[0], "copy");
        assert_eq!(files.iter().filter(|s| *s == "copy").count(), 1);
        assert_eq!(files.iter().filter(|s| *s == "ext.custom").count(), 1);
        assert_eq!(saved.layout("Files").last().unwrap(), "parent");
        assert!(!saved.actions("Editor").contains(&"ext.custom".into()));
    }
}
