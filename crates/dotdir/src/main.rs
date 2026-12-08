#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod activation;
mod app;
mod archive;
mod archive_extensions;
mod archive_ops;
mod archive_passwords;
mod archive_typescript;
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
mod downloads;
mod encoding;
mod extension_actions;
mod extension_commands;
mod extension_inventory;
mod extension_logs;
mod extension_progress;
mod extension_secrets;
mod extension_window;
#[cfg(target_os = "linux")]
mod file_association;
mod file_decorations;
mod file_masks;
mod filesystems;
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
mod process_client;
mod profile;
mod project_settings;
mod prompts;
mod quick_actions;
mod remote_connections;
mod remote_transfer;
mod semantic_theme;
mod sorting;
mod state_db;
mod syntax;
mod system_open;
#[cfg(any(windows, target_os = "macos", test))]
mod taskbar;
mod terminal;
mod text_file;
mod textmate;
mod theme;
mod typescript;
mod ui;
mod updates;
mod viewer_presentation;
mod virtual_panel;
mod vscode;
mod vscode_nls;
mod vscode_theme;
mod vscode_when;
mod webview;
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

fn main() {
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
    if first.as_deref() == Some(std::ffi::OsStr::new("--language-server")) {
        match args.next().as_deref().and_then(|arg| arg.to_str()) {
            Some("typescript") => {
                if let Err(error) = typescript::serve(args.next().map(Into::into)) {
                    eprintln!("{error:#}");
                    std::process::exit(1);
                }
            }
            Some("json") => {
                if let Err(error) = json_language::serve() {
                    eprintln!("{error:#}");
                    std::process::exit(1);
                }
            }
            Some("typescript-notices") => print!("{}", typescript::NOTICES),
            _ => {
                eprintln!("Expected json, typescript, or typescript-notices");
                std::process::exit(2);
            }
        }
        return;
    }
    // GPUI's HWND swap chain supports Wry child windows. Respect explicit renderer overrides.
    #[cfg(target_os = "windows")]
    if std::env::var_os("GPUI_DISABLE_DIRECT_COMPOSITION").is_none() {
        // Set the process default before starting GPUI or any worker threads.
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
        if let Err(error) = syntax::register(
            &config.join("extensions"),
            workspace
                .snapshot()
                .settings
                .vscode
                .enabled(syntax::PACKAGE),
        ) {
            eprintln!("Cannot load Tree-sitter Languages: {error:#}");
        }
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
