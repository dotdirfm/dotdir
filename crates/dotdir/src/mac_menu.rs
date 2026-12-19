//! Native menu items dispatch through the same focused window as keyboard commands.
use crate::commands::{COMMANDS, RunCommand};
use gpui_kit::{
    self as gpui, App, KeyBinding, Menu, MenuItem as Item, OsAction, SystemMenuType, base::input,
};

gpui::actions!(
    dotdir,
    [Hide, HideOthers, ShowAll, Minimize, Zoom, UserGuide]
);

fn command(id: &str) -> Item {
    let command = COMMANDS
        .iter()
        .find(|c| c.id == id)
        .expect("unknown macOS menu command");
    let title = match id {
        "configure-display-language" => tr_static!("language-command"),
        "source-control" => tr_static!("scm-open"),
        "trash" => tr_static!("mac-menu-remove"),
        "about" => tr_static!("mac-menu-about"),
        "desktop-check" => tr_static!("mac-menu-updates"),
        "settings" => tr_static!("mac-menu-settings"),
        _ => crate::translated_actions::title(command.title),
    };
    Item::action(title, RunCommand { id: id.into() })
}

fn menus() -> Vec<Menu> {
    let sep = Item::separator;
    vec![
        Menu::new("DotDir").items([
            command("about"),
            command("desktop-check"),
            sep(),
            command("settings"),
            sep(),
            Item::os_submenu(tr_static!("mac-menu-services"), SystemMenuType::Services),
            sep(),
            Item::action(tr_static!("mac-menu-hide"), Hide),
            Item::action(tr_static!("mac-menu-hide-others"), HideOthers),
            Item::action(tr_static!("mac-menu-show-all"), ShowAll),
            sep(),
            command("quit-app"),
        ]),
        Menu::new(tr_static!("mac-menu-file")).items([
            command("new-window"),
            command("new-tab"),
            command("new-file"),
            command("mkdir"),
            sep(),
            command("open-system"),
            command("view"),
            command("edit"),
            command("save"),
            sep(),
            command("rename"),
            command("copy"),
            command("move"),
            command("create-archive"),
            command("trash"),
            sep(),
            command("close-tab"),
            command("quit"),
        ]),
        Menu::new(tr_static!("mac-menu-edit")).items([
            Item::os_action(tr_static!("action-undo"), input::Undo, OsAction::Undo),
            Item::os_action(tr_static!("action-redo"), input::Redo, OsAction::Redo),
            sep(),
            Item::os_action(tr_static!("mac-menu-cut"), input::Cut, OsAction::Cut),
            Item::os_action(tr_static!("mac-menu-copy"), input::Copy, OsAction::Copy),
            Item::os_action(tr_static!("mac-menu-paste"), input::Paste, OsAction::Paste),
            Item::os_action(
                tr_static!("mac-menu-select-all"),
                input::SelectAll,
                OsAction::SelectAll,
            ),
            sep(),
            command("copy-path"),
            command("undo-files"),
            command("select-group"),
            command("unselect-group"),
            sep(),
            command("find"),
            command("find-in-files"),
            command("replace-in-files"),
        ]),
        Menu::new(tr_static!("mac-menu-view")).items([
            command("view-brief"),
            command("view-details"),
            command("view-icons"),
            command("view-columns"),
            Item::submenu(Menu::new(tr_static!("mac-menu-sort")).items([
                command("sort-name"),
                command("sort-extension"),
                command("sort-size"),
                command("sort-date"),
            ])),
            sep(),
            command("hidden"),
            command("refresh"),
            command("quick-view"),
            command("panels"),
            sep(),
            command("toggle-line-wrap"),
            command("toggle-line-numbers"),
            command("toggle-inlay-hints"),
            sep(),
            command("select-color-theme"),
            command("customize-toolbar"),
        ]),
        Menu::new(tr_static!("mac-menu-go")).items([
            command("navigate-back"),
            command("navigate-forward"),
            sep(),
            command("parent"),
            command("home"),
            command("location"),
            command("jump-to"),
            sep(),
            command("sync"),
            command("open-folder-opposite-tab"),
            sep(),
            command("remote-connections"),
            command("ssh-connect"),
        ]),
        Menu::new(tr_static!("mac-menu-tools")).items([
            command("palette"),
            command("extensions"),
            command("configure-display-language"),
            sep(),
            command("compare-panels"),
            command("compare-marked"),
            command("source-control"),
            sep(),
            command("new-terminal"),
            command("focus-terminal"),
            command("ssh-terminal"),
            command("ssh-forward"),
        ]),
        Menu::new(tr_static!("mac-menu-window")).items([
            Item::action(tr_static!("mac-menu-minimize"), Minimize),
            Item::action(tr_static!("mac-menu-zoom"), Zoom),
            sep(),
            command("next-tab"),
            command("duplicate-panel-tab"),
        ]),
        Menu::new(tr_static!("mac-menu-help")).items([
            Item::action(tr_static!("mac-menu-guide"), UserGuide),
            command("desktop-notes"),
        ]),
    ]
}

pub(super) fn init(cx: &mut App) {
    cx.on_action(|_: &Hide, cx| cx.hide())
        .on_action(|_: &HideOthers, cx| cx.hide_other_apps())
        .on_action(|_: &ShowAll, cx| cx.unhide_other_apps())
        .on_action(|_: &UserGuide, cx| {
            cx.open_url("https://github.com/dotdirfm/dotdir/blob/main/docs/guide.md")
        })
        .on_action(|_: &Minimize, cx| with_window(cx, gpui::Window::minimize_window))
        .on_action(|_: &Zoom, cx| with_window(cx, gpui::Window::zoom_window));
    cx.bind_keys([
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("cmd-alt-h", HideOthers, None),
        KeyBinding::new("cmd-m", Minimize, None),
    ]);
    cx.set_menus(menus());
    register_system_menus();
}

// GPUI recognizes the literal English "Window" title. Give AppKit the
// localized menus explicitly so it can manage the window list and Help search.
fn register_system_menus() {
    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return;
    };
    let app = objc2_app_kit::NSApplication::sharedApplication(mtm);
    let Some(bar) = app.mainMenu() else { return };
    let submenu = |title: &str| {
        bar.itemWithTitle(&objc2_foundation::NSString::from_str(title))?
            .submenu()
    };
    if let Some(window) = submenu(tr_static!("mac-menu-window")) {
        app.setWindowsMenu(Some(&window));
    }
    if let Some(help) = submenu(tr_static!("mac-menu-help")) {
        app.setHelpMenu(Some(&help));
    }
}

fn with_window(cx: &mut App, f: fn(&gpui::Window)) {
    if let Some(window) = cx.active_window() {
        let _ = window.update(cx, |_, window, _| f(window));
    }
}

#[test]
fn menu_commands_exist() {
    assert_eq!(menus().len(), 8);
}
