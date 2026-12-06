use anyhow::{Context, Result, ensure};
use std::{fs, path::PathBuf, process::Command};

pub fn register() -> Result<()> {
    let binary = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .map_or_else(std::env::current_exe, Ok)?
        .canonicalize()?;
    let data = dirs::data_dir().context("Could not locate the XDG data directory")?;
    let executable = binary.to_str().context("The launcher path must be UTF-8")?;
    ensure!(
        !executable.chars().any(char::is_control),
        "Invalid launcher path"
    );
    let desktop = include_str!("../../../packaging/linux/dev.dotdir.native.desktop").replace(
        "Exec=dotdir %u",
        &format!("Exec=\"{}\" %u", escape_exec(executable)),
    );
    let applications = data.join("applications");
    let mime = data.join("mime");
    let mime_packages = mime.join("packages");
    let icons = data.join("icons/hicolor/256x256/apps");
    for folder in [&applications, &mime_packages, &icons] {
        fs::create_dir_all(folder)?;
    }
    fs::write(
        mime_packages.join("dev.dotdir.extension.xml"),
        include_str!("../../../packaging/linux/dev.dotdir.extension.xml"),
    )?;
    fs::write(
        icons.join("dev.dotdir.native.png"),
        include_bytes!("../../../packaging/linux/dev.dotdir.native.png"),
    )?;
    fs::write(applications.join("dev.dotdir.native.desktop"), desktop)?;
    let status = Command::new("update-mime-database")
        .arg(mime)
        .status()
        .context("Install shared-mime-info to update the MIME database")?;
    ensure!(status.success(), "Could not update the MIME database");
    match Command::new("update-desktop-database")
        .arg(applications)
        .status()
    {
        Ok(status) => ensure!(status.success(), "Could not update the desktop database"),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

fn escape_exec(path: &str) -> String {
    // Desktop Entry string escaping is applied before Exec argument quoting.
    let quoted = path
        .chars()
        .flat_map(|ch| match ch {
            '\\' | '"' | '`' | '$' => [Some('\\'), Some(ch)],
            '%' => [Some('%'), Some('%')],
            _ => [None, Some(ch)],
        })
        .flatten()
        .collect::<String>();
    quoted.replace('\\', r"\\")
}
