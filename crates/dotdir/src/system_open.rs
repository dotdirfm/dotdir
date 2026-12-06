use std::path::Path;

#[cfg(not(target_os = "macos"))]
pub fn is_application(_: &Path) -> bool {
    false
}

#[cfg(target_os = "macos")]
pub fn is_application(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
    {
        return false;
    }
    let contents = path.join("Contents");
    let Ok(info) = plist::Value::from_file(contents.join("Info.plist")) else {
        return false;
    };
    let Some(dict) = info.as_dictionary() else {
        return false;
    };
    if dict
        .get("CFBundlePackageType")
        .is_some_and(|v| v.as_string() != Some("APPL"))
    {
        return false;
    }
    let Some(name) = dict.get("CFBundleExecutable").and_then(|v| v.as_string()) else {
        return false;
    };
    if Path::new(name).file_name() != Some(std::ffi::OsStr::new(name)) {
        return false;
    }
    contents
        .join("MacOS")
        .join(name)
        .metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

pub fn launch(path: &Path, folder: bool) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    if folder {
        // Ask Finder to display the directory itself, even inside a package.
        let path = path
            .to_str()
            .ok_or_else(|| std::io::Error::other("Invalid folder path"))?;
        let root = objc2_foundation::NSString::from_str(path);
        if objc2_app_kit::NSWorkspace::sharedWorkspace()
            .selectFile_inFileViewerRootedAtPath(None, &root)
        {
            return Ok(());
        }
        return Err(std::io::Error::other(
            "Finder could not display this folder",
        ));
    }
    #[cfg(not(target_os = "macos"))]
    let _ = folder;
    open::that(path)
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn requires_a_real_bundle_executable() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path().join("Test.app");
    let contents = app.join("Contents");
    fs::create_dir_all(contents.join("MacOS")).unwrap();
    assert!(!is_application(&app));
    fs::write(contents.join("Info.plist"),"<plist version=\"1.0\"><dict><key>CFBundleExecutable</key><string>Test</string></dict></plist>").unwrap();
    let exe = contents.join("MacOS/Test");
    fs::write(&exe, "#!/bin/sh").unwrap();
    assert!(!is_application(&app));
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(is_application(&app));
}

pub(crate) fn file_context(
    pane: usize,
    folder: bool,
    parent: bool,
    path: Option<&Path>,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) -> gpui_kit::KeyContext {
    // Cache only the focused candidate. Launch always validates the bundle again.
    let candidate = path.filter(|p| {
        cfg!(target_os = "macos")
            && folder
            && !parent
            && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("app"))
    });
    let cache = window.use_keyed_state(("focused-app", pane), cx, |_, _| {
        (None::<std::path::PathBuf>, false)
    });
    if cache.read(cx).0.as_deref() != candidate {
        cache.update(cx, |state, _| {
            *state = (
                candidate.map(ToOwned::to_owned),
                candidate.is_some_and(is_application),
            )
        });
    }
    context_for(folder, parent, cache.read(cx).1)
}
fn context_for(folder: bool, parent: bool, app: bool) -> gpui_kit::KeyContext {
    use gpui_kit::KeyContext;
    let mut context = KeyContext::default();
    context.add("FilePane");
    if folder {
        context.add("isFolder");
        context.add("explorerResourceIsFolder");
    }
    if parent {
        context.add("isParentEntry");
    }
    if app {
        context.add("isApplicationBundle");
    }
    context
}

pub(crate) fn menu_actions(
    folder: bool,
    parent: bool,
    local: Option<&Path>,
    cx: &gpui_kit::App,
) -> Vec<(&'static str, String)> {
    use gpui_kit::*;
    let app = folder && !parent && local.is_some_and(is_application);
    let mut items = Vec::new();
    if folder && !parent {
        items.push(("open-folder-tab", "Open in New Tab".to_owned()));
        items.push((
            "open-folder-opposite-tab",
            "Open in New Tab in Opposite Panel".to_owned(),
        ));
    }
    if local.is_some() {
        let label = if app {
            "Launch Application".to_owned()
        } else if folder {
            let manager = if cfg!(target_os = "macos") {
                "Finder"
            } else if cfg!(windows) {
                "Explorer"
            } else {
                "File Manager"
            };
            format!(
                "Open {} in {manager}",
                if parent { "Current Folder" } else { "Folder" }
            )
        } else {
            "Open with Default Application".to_owned()
        };
        items.push(("open-system", label));
    }
    // Right-click can change the focused row before the next render.
    let mut root = KeyContext::default();
    root.add("DotDir");
    let bindings = crate::commands::palette_bindings(
        &cx.key_bindings().borrow(),
        &[root, context_for(folder, parent, app)],
    );
    for (id, label) in &mut items {
        if let Some(binding) = bindings.get(*id) {
            label.push_str("    ");
            for stroke in binding.keystrokes() {
                label.push(' ');
                label.push_str(
                    &crate::keystrokes::keycap_labels(stroke, cx.platform_info().os)
                        .join(if cfg!(target_os = "macos") { "" } else { "+" }),
                );
            }
        }
    }
    items
}
