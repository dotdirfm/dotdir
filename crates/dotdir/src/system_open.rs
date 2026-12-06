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
