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
        let path = path.to_str().ok_or_else(|| {
            std::io::Error::other(tr_static!("system-open-launch-invalid-folder-path"))
        })?;
        let root = objc2_foundation::NSString::from_str(path);
        if objc2_app_kit::NSWorkspace::sharedWorkspace()
            .selectFile_inFileViewerRootedAtPath(None, &root)
        {
            return Ok(());
        }
        return Err(std::io::Error::other(tr_static!(
            "system-open-launch-finder-could-not-display-this-folder"
        )));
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
        items.push((
            "open-folder-tab",
            tr_static!("system-open-menu-actions-open-in-new-tab").to_owned(),
        ));
        items.push((
            "open-folder-opposite-tab",
            tr_static!("system-open-menu-actions-open-in-new-tab-in-opposite").to_owned(),
        ));
    }
    if local.is_some() {
        let label = if app {
            tr_static!("system-open-menu-actions-launch-application").to_owned()
        } else if folder {
            let manager = if cfg!(target_os = "macos") {
                "Finder"
            } else if cfg!(windows) {
                "Explorer"
            } else {
                tr_static!("system-open-menu-actions-file-manager")
            };
            crate::tr!(
                "system-open-menu-actions-open-in",
                folder = (if parent {
                    tr_static!("system-open-menu-actions-current-folder")
                } else {
                    tr_static!("system-open-menu-actions-folder")
                })
                .to_string(),
                manager = manager.to_string()
            )
        } else {
            tr_static!("system-open-menu-actions-open-with-default-application").to_owned()
        };
        items.push(("open-system", label));
        if !folder && !parent {
            items.push((
                "run-in-terminal",
                tr_static!("system-open-menu-actions-run-in-terminal").into(),
            ));
            items.push((
                "source-in-current-shell",
                tr_static!("system-open-menu-actions-source-in-current-shell").into(),
            ));
        }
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

/// Inspect only fixed-size fields. Unknown, truncated and non-application
/// images keep their normal system association.
#[cfg(any(windows, test))]
fn console_image(mut file: impl std::io::Read + std::io::Seek) -> std::io::Result<bool> {
    use std::io::SeekFrom;
    let mut dos = [0; 64];
    file.read_exact(&mut dos)?;
    if &dos[..2] != b"MZ" {
        return Ok(false);
    }
    let offset = u32::from_le_bytes(dos[60..64].try_into().unwrap());
    if offset < 64 {
        return Ok(false);
    }
    file.seek(SeekFrom::Start(offset.into()))?;
    let mut pe = [0; 24 + 70];
    file.read_exact(&mut pe)?;
    let word = |i| u16::from_le_bytes([pe[i], pe[i + 1]]);
    // COFF SizeOfOptionalHeader and Characteristics, then optional header
    // Magic and Subsystem (same offset in PE32 and PE32+).
    Ok(&pe[..4] == b"PE\0\0"
        && word(20) >= 70
        && word(22) & 0x2002 == 2
        && matches!(word(24), 0x10b | 0x20b)
        && word(24 + 68) == 3)
}

pub(crate) fn runs_in_terminal(path: &Path) -> bool {
    let Ok(meta) = path.metadata() else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(windows)]
    {
        match path
            .extension()
            .and_then(|v| v.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "bat" | "cmd" | "ps1" => true,
            "exe" | "com" => std::fs::File::open(path)
                .and_then(console_image)
                .unwrap_or(false),
            _ => false,
        }
    }
}

#[test]
fn pe_subsystem_distinguishes_console_gui_dll_and_truncated_images() {
    use std::io::Cursor;
    for magic in [0x10bu16, 0x20b] {
        let mut image = vec![0; 128 + 94];
        image[..2].copy_from_slice(b"MZ");
        image[60] = 128;
        image[128..132].copy_from_slice(b"PE\0\0");
        image[148] = 70;
        image[150] = 2;
        image[152..154].copy_from_slice(&magic.to_le_bytes());
        image[220] = 3;
        assert!(console_image(Cursor::new(&image)).unwrap());
        assert!(console_image(Cursor::new(&image[..221])).is_err());
        image[220] = 2;
        assert!(!console_image(Cursor::new(&image)).unwrap());
        image[220] = 3;
        image[151] = 32;
        assert!(!console_image(Cursor::new(&image)).unwrap());
        image[151] = 0;
        image[148] = 0;
        assert!(!console_image(Cursor::new(&image)).unwrap());
    }
}

#[cfg(windows)]
#[test]
fn routes_windows_system_programs_and_scripts() {
    let system = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
    assert!(runs_in_terminal(&system.join("cmd.exe")));
    assert!(!runs_in_terminal(&system.join("notepad.exe")));
    let tmp = tempfile::tempdir().unwrap();
    for name in [
        "script.BAT",
        "script.cmd",
        "script.Ps1",
        "broken.exe",
        "file.txt",
    ] {
        let path = tmp.path().join(name);
        std::fs::write(&path, b"").unwrap();
        assert_eq!(runs_in_terminal(&path), name.starts_with("script"));
    }
}
