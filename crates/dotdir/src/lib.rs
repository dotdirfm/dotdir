//! DotDir desktop application core.
//!
//! `src/main.rs` is a thin binary that calls [`run`]; everything else lives in
//! this library target so the shell logic can be exercised through unit tests.

#[macro_use(tr_static)]
extern crate dotdir_i18n;
use dotdir_i18n::tr;
dotdir_i18n::catalog!("ru", "zh-CN");

mod activation;
mod app;
mod editor_snippets;
mod translated_actions;
mod wasm_grammars;
mod archive {
    pub(crate) use dotdir_storage::archive::*;
}
mod archive_formats;
mod archive_ops {
    pub(crate) use dotdir_storage::archive_ops::*;
}
mod archive_passwords {
    pub(crate) use dotdir_storage::archive_passwords::*;
}
mod archive_registry;
mod bundled;
mod callback;
mod column_scroll;
mod commands;
mod completion_popup;
mod configuration;
mod contributions;
mod cursor_history;
#[cfg(windows)]
mod delete_lock;
mod desktop_update;
mod detection;
mod diagnostics;
mod display_name;
#[cfg(target_os = "macos")]
mod mac_menu;
mod toolbar_layout;
mod document {
    pub(crate) use dotdir_storage::document::*;
}
mod downloads;
mod encoding;
mod extension_actions;
mod extension_adapter;
mod extension_commands;
mod extension_inventory;
mod extension_logs;
mod extension_progress;
mod extension_secrets;
mod extension_storage;
mod extension_window;
#[cfg(target_os = "linux")]
mod file_association;
mod file_decorations;
mod file_masks;
mod filesystems {
    pub(crate) use dotdir_storage::filesystems::*;
}
mod folder_sizes;
mod git_client;
mod hex_file;
mod hex_view;
mod hover;
mod icon_theme;
mod json_language;
mod keymaps;
mod keystrokes;
mod lsp;
mod markdown_view;
mod marketplace;
mod media;
#[cfg(any(target_os = "windows", target_os = "linux"))]
mod media_mpv;
mod media_native;
mod mnemonics;
mod model;
mod mounts;
mod native_language;
mod native_package;
mod node_runtime;
mod notifications;
mod open_vsx;
mod open_vsx_features;
mod open_vsx_media;
mod operations;
mod panel_menu;
mod panels;
mod path_input;
mod policy;
mod power;
mod process_client;
mod profile;
mod project_settings;
mod prompts;
mod quick_actions;
mod recommendations;
mod remote_connections;
mod remote_transfer {
    pub(crate) use dotdir_storage::remote_transfer::*;
}
mod local_history;
mod schema_store;
mod semantic_theme;
mod sorting;
mod state_db;
mod syntax;
mod system_open;
#[cfg(any(windows, target_os = "macos", test))]
mod taskbar;
mod terminal;
mod textmate;
mod theme;
mod ui;
mod updates;
mod viewer_presentation;
mod virtual_panel;
mod virtual_workspace;
mod vscode_nls;
mod vscode_theme;
mod webview;
mod when;
mod workspace;

use gpui_kit::{
    assets::{Assets, icon_assets},
    *,
};
use std::borrow::Cow;

icon_assets!(ExtraIcons, [Lightbulb, Shield]);

struct DotDirAssets;

impl AssetSource for DotDirAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match ExtraIcons.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => Assets.load(path),
        }
    }

    fn list(&self, prefix: &str) -> Result<Vec<SharedString>> {
        let mut paths = Assets.list(prefix)?;
        paths.extend(ExtraIcons.list(prefix)?);
        Ok(paths)
    }
}

#[cfg(debug_assertions)]
fn window_benchmark() -> Option<String> {
    std::env::var_os("DOTDIR_CONFIG_DIR")?;
    std::env::var("DOTDIR_WINDOW_BENCH")
        .ok()
        .filter(|v| matches!(v.as_str(), "fixed" | "adaptive"))
}

pub fn run() {
    if std::env::var_os("DOTDIR_SSH_ASKPASS").is_some() {
        std::process::exit(if dotdir_remote::askpass::helper().is_ok() {
            0
        } else {
            1
        });
    }
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    #[cfg(target_os = "linux")]
    if first.as_deref() == Some(std::ffi::OsStr::new("--register-file-types")) {
        if let Err(error) = file_association::register() {
            eprintln!("{error:#}");
            std::process::exit(1);
        }
        println!("Registered DotDir in Open With for .dotdirext files.");
        return;
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("--extension-webview")) {
        if let Err(e) = webview::run() {
            eprintln!("{e}");
            std::process::exit(1)
        }
        return;
    }
    // GPUI's HWND swap chain supports Wry child windows. Respect explicit renderer overrides.
    #[cfg(target_os = "windows")]
    if std::env::var_os("GPUI_DISABLE_DIRECT_COMPOSITION").is_none() {
        // SAFETY: main() is still single-threaded at this point — no GPUI worker
        // threads or other readers of the process environment exist yet, so mutating
        // it cannot race with a concurrent getenv/setenv.
        unsafe { std::env::set_var("GPUI_DISABLE_DIRECT_COMPOSITION", "true") };
    }
    let config = profile::config();
    let package = first.as_deref().and_then(callback::package_argument);
    let link = package.as_deref().or_else(|| {
        first.as_deref().and_then(|arg| arg.to_str()).filter(|s| {
            s.get(..7)
                .is_some_and(|p| p.eq_ignore_ascii_case("dotdir:"))
        })
    });
    if callback::start(&config, link).unwrap_or(false) {
        return;
    }
    let initial = if link.is_some() {
        None
    } else {
        first.map(std::path::PathBuf::from)
    };
    policy::start();
    schema_store::start_refresh();
    let app = gpui_kit::application().with_assets(DotDirAssets);
    app.on_open_urls(|urls| {
        for url in urls {
            callback::enqueue(&url)
        }
    });
    app.run(move |cx| {
        gpui_kit::init(cx);
        app::prompt_ui::load_icon_font(cx);
        commands::bind(cx, &config.join("keybindings.json"));
        cx.set_quit_mode(QuitMode::LastWindowClosed);
        let workspace = workspace::Workspace::load(config.join("settings.json"), cx);
        // Workspace loading initializes the locale used by native menu titles.
        #[cfg(target_os = "macos")]
        mac_menu::init(cx);
        let mut sessions = workspace.startup_sessions();
        if let (Some(session), Some(path)) = (sessions.first_mut(), initial) {
            if session.has_drafts() {
                let mut extra = session.clone();
                extra.id = workspace.new_id();
                for pane in &mut extra.panes {
                    pane.tabs.clear();
                    pane.active = 0;
                }
                extra.open_initial_path(path);
                if extra.panes.iter().any(|p| !p.tabs.is_empty()) {
                    sessions.push(extra);
                }
            } else {
                session.open_initial_path(path);
            }
        }
        #[cfg(debug_assertions)]
        if window_benchmark().is_some() && sessions.len() == 1 {
            sessions[0].terminal_visible = true;
            let file = profile::config().join("probe.txt");
            if file.is_file() {
                sessions[0].panes[0].tabs = vec![workspace::SavedTab::File {
                    path: archive::SavedLocation::Local(file),
                    readonly: false,
                    byte_mode: None,
                }];
                sessions[0].panes[0].active = 0;
            }
            let mut second = sessions[0].clone();
            second.id = workspace.new_id();
            sessions.push(second);
        }
        for session in sessions {
            if let Err(error) = workspace::open_window(workspace.clone(), session, None, cx) {
                eprintln!("Could not restore DotDir window: {error:#}");
            }
        }
        if cx.windows().is_empty() {
            cx.quit();
        } else {
            cx.activate(true);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::{AssetSource as _, DotDirAssets, quick_actions};
    use gpui_kit::assets::IconName;

    #[test]
    fn editor_gutter_and_default_icons_are_bundled() {
        for path in [
            quick_actions::ICON_PATH,
            IconName::Close.path().as_ref(),
            IconName::Info.path().as_ref(),
            IconName::TriangleAlert.path().as_ref(),
            IconName::CircleX.path().as_ref(),
        ] {
            assert!(DotDirAssets.load(path).unwrap().is_some(), "{path}");
        }
    }
}

#[cfg(feature = "visual-tests")]
pub mod visual;

#[cfg(feature = "workflow-bench")]
fn workflow_bench() -> bool {
    std::env::var_os("DOTDIR_CONFIG_DIR").is_some()
        && std::env::var("DOTDIR_WORKFLOW_BENCH").as_deref() == Ok("1")
}
