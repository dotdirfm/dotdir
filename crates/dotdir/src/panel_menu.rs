use crate::mounts::{Drive, mounted_roots};
use crate::{
    app::{DotDir, Message, Modal},
    archive::Location,
    model::{Entry, PANEL_MARGIN, PANEL_SPLITTER_WIDTH},
    ui::text,
};
use gpui_kit::{component::input::Input, prelude::FluentBuilder, *};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Locations,
    Jump { regexp: bool, index: usize },
}

pub(crate) struct PanelMenu {
    pub pane: usize,
    page: Page,
    cursor: usize,
}

impl PanelMenu {
    pub fn is_jump(&self) -> bool {
        matches!(self.page, Page::Jump { .. })
    }
}

enum Action {
    Virtual(String),
    Location(Location),
    Bookmark(String),
    EnterPath,
    SaveAlias,
}

struct Item {
    drive: Option<Drive>,
    label: SharedString,
    action: Option<Action>,
    section: Option<&'static str>,
}

impl Item {
    fn new(label: impl Into<SharedString>, action: Option<Action>) -> Self {
        Self {
            label: label.into(),
            action,
            section: None,
            drive: None,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum JumpStep {
    First,
    Next,
    Previous,
}

impl DotDir {
    pub(crate) fn open_panel_menu(
        &mut self,
        pane: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match &self.modal {
            Some(Modal::PanelMenu(menu)) if menu.pane == pane => {
                self.dismiss(window, cx);
                return;
            }
            Some(Modal::PanelMenu(_)) | None => {}
            _ => return,
        }
        if self.panels_visible {
            self.dismiss_hover(cx);
            if !self.pane_visible(pane) {
                self.focus_pane(pane, window, cx);
            }
            self.show_panel_menu(pane, Page::Locations, 0, window, cx);
            let tx = self.tx.clone();
            std::thread::spawn(move || {
                let _ = tx.send(Message::MountedRoots(mounted_roots()));
            });
        }
    }

    fn show_panel_menu(
        &mut self,
        pane: usize,
        page: Page,
        cursor: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.active = pane;
        self.panel_menu_scroll.set_offset(point(px(0.), px(0.)));
        self.show_modal(
            Modal::PanelMenu(PanelMenu { pane, page, cursor }),
            window,
            cx,
        );
        if matches!(page, Page::Jump { .. }) {
            self.jump_input.update(cx, |input, cx| {
                input.set_value("", window, cx);
                input.focus(window, cx);
            });
        }
        window.refresh();
    }

    fn location_actions<'a>(
        opposite: Location,
        panels: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Vec<Item> {
        let mut items = vec![
            Item::new(
                tr_static!("panel-menu-location-actions-same-path-as-opposite-panel"),
                Some(Action::Location(opposite)),
            ),
            Item::new(
                tr_static!("panel-menu-location-actions-home-folder"),
                dirs::home_dir().map(|path| Action::Location(path.into())),
            ),
            Item::new(
                tr_static!("panel-menu-location-actions-enter-path"),
                Some(Action::EnterPath),
            ),
            Item::new(
                tr_static!("panel-menu-location-actions-save-current-folder-as"),
                Some(Action::SaveAlias),
            ),
        ];
        let panel_item = |(owner, title): (&str, &str)| {
            Item::new(title.to_owned(), Some(Action::Virtual(owner.to_owned())))
        };
        items.extend(panels.into_iter().map(panel_item));
        items.extend(crate::bundled::reference_panels().map(panel_item));
        items
    }

    fn panel_menu_items(&self, menu: &PanelMenu) -> Vec<Item> {
        let opposite = self.pane_location(1 - menu.pane);
        let mut items = Self::location_actions(opposite, self.registered_panels());
        for (index, (alias, path)) in self
            .aliases()
            .iter()
            .filter(|(_, path)| !path.trim().is_empty())
            .enumerate()
        {
            let mut item = Item::new(alias.clone(), Some(Action::Bookmark(path.clone())));
            item.section =
                (index == 0).then_some(tr_static!("panel-menu-panel-menu-items-bookmarks"));
            items.push(item);
        }
        for (index, root) in self.mounted_roots.iter().enumerate() {
            let mut item = Item::new(
                crate::display_name::sanitize_label(&root.path.to_string_lossy()).into_owned(),
                Some(Action::Location(root.path.clone().into())),
            );
            item.drive = root.removable().then(|| root.clone());
            item.section =
                (index == 0).then_some(tr_static!("panel-menu-panel-menu-items-mounted-drives"));
            items.push(item);
        }
        items
    }

    fn confirm_unmount(&mut self, d: Drive, window: &mut Window, cx: &mut Context<Self>) {
        self.close_modal(window, cx);
        let name = crate::display_name::sanitize_label(&d.path.to_string_lossy()).into_owned();
        let details = crate::tr!(
            "panel-menu-confirm-unmount-unmount-close-files-on-this",
            name = name.to_string(),
            warning = (if cfg!(windows) {
                tr_static!("panel-menu-confirm-unmount-windows-may-eject-the-entire-device")
            } else {
                ""
            })
            .to_string()
        );
        let answer = window.prompt(
            PromptLevel::Warning,
            tr_static!("panel-menu-confirm-unmount-unmount-drive"),
            Some(&details),
            &[
                gpui_kit::PromptButton::cancel(tr_static!("panel-menu-confirm-unmount-cancel")),
                gpui_kit::PromptButton::new(tr_static!("panel-menu-confirm-unmount-unmount")),
            ],
            cx,
        );
        let worker = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            if !matches!(answer.await, Ok(1)) {
                return;
            }
            let path = d.path.clone();
            let (result, roots) = worker
                .spawn(async move { (d.unmount(), mounted_roots()) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.mounted_roots = roots;
                match result {
                    Ok(()) => this.leave_unmounted_drive(&path, cx),
                    Err(e) => this.error(
                        crate::tr!(
                            "panel-menu-confirm-unmount-could-not-unmount",
                            name = name.to_string(),
                            e = format!("{e:#}")
                        ),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn select_panel_menu_item(
        &mut self,
        index: usize,
        alternate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Modal::PanelMenu(menu)) = &self.modal else {
            return;
        };
        let pane = menu.pane;
        let Some(action) = self
            .panel_menu_items(menu)
            .into_iter()
            .nth(index)
            .and_then(|item| item.action)
        else {
            return;
        };
        match action {
            Action::Virtual(owner) => {
                self.modal = None;
                self.open_native_panel(pane, &owner, window, cx);
            }
            Action::SaveAlias => {
                let path = self.pane_location(pane);
                self.prompt(
                    crate::app::PromptKind::SaveAlias(path.clone()),
                    tr_static!("panel-menu-select-panel-menu-item-save-current-folder-as"),
                    path.display(),
                    String::new(),
                    window,
                    cx,
                );
            }
            Action::EnterPath => {
                self.modal = None;
                self.run("location", window, cx);
            }
            Action::Location(path) => {
                self.modal = None;
                self.open_panel_location(pane, path, alternate, window, cx);
            }
            Action::Bookmark(value) => {
                self.modal = None;
                match self.bookmark_location(&value) {
                    Ok(path) => self.open_panel_location(pane, path, alternate, window, cx),
                    Err(error) => {
                        self.focus_pane(pane, window, cx);
                        self.error(error, cx);
                    }
                }
            }
        }
        window.refresh();
    }

    pub(crate) fn open_jump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_panel_menu(
            self.active,
            Page::Jump {
                regexp: false,
                index: 0,
            },
            0,
            window,
            cx,
        );
    }

    pub(crate) fn handle_panel_menu_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(Modal::PanelMenu(menu)) = &self.modal else {
            return false;
        };
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        if key == "escape" {
            self.dismiss(window, cx);
            window.refresh();
            return true;
        }
        if menu.is_jump() {
            match key {
                "up" => self.select_jump_match(JumpStep::Previous, window, cx),
                "down" => self.select_jump_match(JumpStep::Next, window, cx),
                "enter" => self.confirm_jump(window, cx),
                _ => return false,
            }
            return true;
        }

        let cursor = menu.cursor;
        if key == "enter" {
            self.select_panel_menu_item(cursor, modifiers.shift || modifiers.platform, window, cx);
            return true;
        }
        let items = self.panel_menu_items(menu);
        if key == "delete" || (cfg!(target_os = "macos") && key == "backspace") {
            if let Some(d) = items.get(cursor).and_then(|i| i.drive.clone()) {
                self.confirm_unmount(d, window, cx);
            }
            return true;
        }
        let enabled = items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.action.is_some())
            .map(|(index, _)| index)
            .collect::<Vec<_>>();
        let position = enabled
            .iter()
            .position(|index| *index == cursor)
            .unwrap_or(0);
        let next = match key {
            "up" => (position + enabled.len() - 1) % enabled.len(),
            "down" => (position + 1) % enabled.len(),
            "tab" if modifiers.shift => (position + enabled.len() - 1) % enabled.len(),
            "tab" => (position + 1) % enabled.len(),
            "home" | "pageup" => 0,
            "end" | "pagedown" => enabled.len() - 1,
            _ => return false,
        };
        if let Some(Modal::PanelMenu(menu)) = &mut self.modal {
            menu.cursor = enabled[next];
            self.panel_menu_scroll.scroll_to_item(menu.cursor);
        }
        cx.notify();
        window.refresh();
        true
    }

    pub(crate) fn select_jump_match(
        &mut self,
        step: JumpStep,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Modal::PanelMenu(PanelMenu {
            pane,
            page: Page::Jump { regexp, index },
            ..
        })) = &self.modal
        else {
            return;
        };
        let (pane, regexp, index) = (*pane, *regexp, *index);
        let query = self.jump_input.read(cx).value();
        let Some(directory) = self.directory(pane) else {
            return;
        };
        let matches = jump_matches(&directory.entries, query.as_ref(), regexp);
        if matches.is_empty() {
            return;
        }
        let next = match step {
            JumpStep::First => 0,
            JumpStep::Next => (index + 1) % matches.len(),
            JumpStep::Previous => (index + matches.len() - 1) % matches.len(),
        };
        if let Some(Modal::PanelMenu(menu)) = &mut self.modal {
            menu.page = Page::Jump {
                regexp,
                index: next,
            };
        }
        let layout = self.layout_for(pane, window);
        if let Some(directory) = self.directory_mut(pane) {
            directory.cursor = matches[next];
            directory.marked.clear();
            directory.reset_icon_scroll();
            layout.ensure_visible(directory);
        }
        self.update_column_preview(pane);
        self.reveal_column(pane, true);
        cx.notify();
        window.refresh();
    }

    fn confirm_jump(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Modal::PanelMenu(PanelMenu {
            pane,
            page: Page::Jump { regexp, .. },
            ..
        })) = &self.modal
        else {
            return;
        };
        let query = self.jump_input.read(cx).value();
        if self
            .directory(*pane)
            .is_some_and(|d| jump_matches(&d.entries, query.as_ref(), *regexp).contains(&d.cursor))
        {
            self.dismiss(window, cx);
            self.run("open", window, cx);
        }
    }

    pub(crate) fn render_panel_menu(
        &self,
        menu: &PanelMenu,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let widths = self.pane_widths(window);
        let right = PANEL_MARGIN
            + 1.
            + if menu.pane == 0 && self.maximized_pane().is_none() {
                widths[1] + PANEL_SPLITTER_WIDTH
            } else {
                0.
            };
        let mut surface = div()
            .id("panel-menu-surface")
            .absolute()
            .top(px(29.))
            .right(px(right))
            .w(px(if menu.is_jump() { 336. } else { 270. }))
            .max_w(px(widths[menu.pane] - 2.))
            .track_focus(&self.modal_focus)
            .key_context("Modal")
            .tab_group()
            .role(if menu.is_jump() {
                Role::Dialog
            } else {
                Role::Menu
            })
            .aria_label(match menu.page {
                Page::Locations => tr_static!("panel-menu-render-panel-menu-go-to"),
                Page::Jump { .. } => tr_static!("panel-menu-render-panel-menu-jump-to"),
            })
            .occlude()
            .bg(p.dropdown_bg)
            .text_color(p.dropdown_fg)
            .border_1()
            .border_color(p.inactive_outline())
            .rounded(px(4.))
            .shadow_lg()
            .p(px(4.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if let Page::Jump { regexp, .. } = menu.page {
            surface = surface.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .p(px(2.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(self.input_label(
                                tr_static!("panel-menu-render-panel-menu-jump-to-453"),
                                &self.jump_input,
                                cx,
                            ))
                            .child(
                                Input::new(&self.jump_input)
                                    .aria_label(tr_static!(
                                        "panel-menu-render-panel-menu-jump-to-456"
                                    ))
                                    .h(px(26.)),
                            ),
                    )
                    .child(
                        self.button(
                            "jump-up",
                            "↑",
                            |this, window, cx| {
                                this.select_jump_match(JumpStep::Previous, window, cx)
                            },
                            cx,
                        )
                        .aria_label(tr_static!("panel-menu-render-panel-menu-previous-match")),
                    )
                    .child(
                        self.button(
                            "jump-down",
                            "↓",
                            |this, window, cx| this.select_jump_match(JumpStep::Next, window, cx),
                            cx,
                        )
                        .aria_label(tr_static!("panel-menu-render-panel-menu-next-match")),
                    )
                    .child(
                        self.button(
                            "jump-regexp",
                            ".*",
                            |this, window, cx| {
                                if let Some(Modal::PanelMenu(menu)) = &mut this.modal
                                    && let Page::Jump { regexp, .. } = menu.page
                                {
                                    menu.page = Page::Jump {
                                        regexp: !regexp,
                                        index: 0,
                                    };
                                    this.select_jump_match(JumpStep::First, window, cx);
                                    cx.notify();
                                }
                            },
                            cx,
                        )
                        .aria_label(tr_static!(
                            "panel-menu-render-panel-menu-use-regular-expression"
                        ))
                        .when(regexp, |button| button.bg(p.selected)),
                    ),
            );
        } else {
            let mut rows = div()
                .id("panel-menu-rows")
                .track_scroll(&self.panel_menu_scroll)
                .max_h(window.viewport_size().height * 0.65)
                .overflow_y_scroll();
            for (index, item) in self.panel_menu_items(menu).into_iter().enumerate() {
                let enabled = item.action.is_some();
                let opens_location = matches!(
                    &item.action,
                    Some(Action::Location(_) | Action::Bookmark(_))
                );
                let caption = if enabled {
                    self.mnemonics.label(
                        item.label.clone(),
                        std::rc::Rc::new(move |this, window, cx| {
                            this.select_panel_menu_item(index, false, window, cx);
                        }),
                    )
                } else {
                    self.mnemonics.reserve(item.label.clone());
                    item.label.clone().into_any_element()
                };
                let mut row = div()
                    .id(("panel-menu-item", index))
                    .role(Role::MenuItem)
                    .aria_label(item.label.clone())
                    .when(!enabled, |row| {
                        row.aria_description(tr_static!(
                            "panel-menu-render-panel-menu-unavailable-for-this-tab"
                        ))
                    })
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(27.))
                    .px(px(8.))
                    .rounded(px(3.))
                    .when(index == menu.cursor && enabled, |row| {
                        row.bg(p.selected).aria_active_descendant()
                    })
                    .text_color(if enabled { p.dropdown_fg } else { p.muted })
                    .child(div().child(caption).flex_1().min_w_0());
                if enabled {
                    row = row
                        .cursor_pointer()
                        .on_hover(cx.listener(move |this, hovered, _, cx| {
                            if *hovered
                                && let Some(Modal::PanelMenu(menu)) = &mut this.modal
                                && menu.cursor != index
                            {
                                menu.cursor = index;
                                cx.notify();
                            }
                        }))
                        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                            this.select_panel_menu_item(
                                index,
                                event.modifiers().platform,
                                window,
                                cx,
                            );
                        }));
                }
                if opens_location {
                    row = row.on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.select_panel_menu_item(index, true, window, cx);
                        }),
                    );
                }
                rows = rows.child(
                    div()
                        .when_some(item.section, |group, section| {
                            group.child(
                                text(section)
                                    .px(px(8.))
                                    .pt(px(8.))
                                    .pb(px(3.))
                                    .text_size(px(11.))
                                    .text_color(p.muted),
                            )
                        })
                        .child(row),
                );
            }
            surface = surface.child(rows);
        }
        div()
            .id("panel-menu-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.dismiss(window, cx);
                    window.refresh();
                }),
            )
            .child(surface)
            .into_any_element()
    }
}

fn jump_matches(entries: &[Entry], query: &str, regexp: bool) -> Vec<usize> {
    let query = query.trim();
    if query.is_empty() {
        return Vec::new();
    }
    let pattern = if regexp {
        query.to_owned()
    } else {
        regex::escape(query)
    };
    let Ok(pattern) = regex::RegexBuilder::new(&pattern)
        .case_insensitive(true)
        .build()
    else {
        return Vec::new();
    };
    let mut matches = entries
        .iter()
        .enumerate()
        .filter(|(_, entry)| !entry.parent && pattern.is_match(&entry.name))
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    matches.sort_by_cached_key(|&index| {
        (
            !entries[index].directory,
            entries[index].name.to_lowercase(),
        )
    });
    matches
}

#[cfg(test)]
mod tests {
    use super::{Action, DotDir, jump_matches};
    use crate::model::{SortOrder, read_directory};

    #[test]
    fn locations_follow_registered_providers() {
        for enabled in [false, true] {
            let items = DotDir::location_actions(
                std::env::temp_dir().into(),
                enabled.then_some(("example.jobs", "Jobs")),
            );
            assert_eq!(
                items.iter().any(
                    |item| matches!(&item.action, Some(Action::Virtual(id)) if id=="example.jobs")
                ),
                enabled
            );
            assert!(
                items
                    .iter()
                    .any(|item| matches!(&item.action, Some(Action::Virtual(owner)) if owner==crate::bundled::TEMPORARY.id()))
            );
        }
    }

    #[test]
    fn jump_matches_visible_entries_in_folder_first_name_order() {
        let temp = tempfile::tempdir().unwrap();
        std::fs::create_dir(temp.path().join("Project files")).unwrap();
        for name in [
            "project-02.txt",
            "Project-01.txt",
            ".project-hidden",
            "notes.txt",
        ] {
            std::fs::write(temp.path().join(name), "").unwrap();
        }
        let entries = read_directory(temp.path(), false, SortOrder::Extension).unwrap();
        let names = |query, regexp| {
            jump_matches(&entries, query, regexp)
                .into_iter()
                .map(|i| entries[i].name.as_str())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            names(" pROJECT ", false),
            ["Project files", "Project-01.txt", "project-02.txt"]
        );
        assert_eq!(
            names(r"-0[12]\.TXT$", true),
            ["Project-01.txt", "project-02.txt"]
        );
        assert!(names("[", true).is_empty());
        assert!(names("..", false).is_empty());
    }
}
