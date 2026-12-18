use dotdir_i18n::tr;
dotdir_i18n::catalog!("ru", "zh-CN");

use anyhow::{Context as _, Result, bail, ensure};
use std::{
    collections::HashSet,
    env,
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const NAME: &str = "rust-analyzer";
const OVERRIDE_ENV: &str = "DOTDIR_RUST_ANALYZER";

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    ensure!(
        args.next().as_deref() == Some(OsStr::new(dotdir_language_protocol::PROTOCOL)),
        "Unsupported DotDir protocol"
    );
    let command = args.next();
    let arg = args.next();
    ensure!(args.next().is_none(), "Unexpected arguments");
    match command.as_deref().and_then(OsStr::to_str) {
        Some("describe") if arg.is_none() => {
            serde_json::to_writer(
                std::io::stdout().lock(),
                &serde_json::json!({
                    "id": "dotdirfm.rust",
                    "version": env!("CARGO_PKG_VERSION"),
                    "protocol": 1,
                    "languages": ["rust"],
                    "capabilities": ["language"]
                }),
            )?;
            Ok(())
        }
        Some("serve") => serve(arg.map(PathBuf::from)),
        _ => bail!("Unknown Rust language service command"),
    }
}

fn serve(root: Option<PathBuf>) -> Result<()> {
    ensure!(
        root.is_none(),
        "Rust language services support local projects only"
    );
    let analyzer = locate()?;
    let mut command = Command::new(&analyzer);
    command
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .env("PATH", child_path(&analyzer));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let error = command.exec();
        Err(error).with_context(|| {
            crate::tr!(
                "main-serve-cannot-start",
                name = analyzer.display().to_string()
            )
        })
    }
    #[cfg(not(unix))]
    {
        let status = command.status().with_context(|| {
            crate::tr!(
                "main-serve-cannot-start",
                name = analyzer.display().to_string()
            )
        })?;
        ensure!(
            status.success(),
            "rust-analyzer exited unsuccessfully ({status})"
        );
        Ok(())
    }
}

fn locate() -> Result<PathBuf> {
    if let Some(path) =
        env::var_os(dotdir_language_protocol::EXECUTABLE_ENV).or_else(|| env::var_os(OVERRIDE_ENV))
    {
        return resolve_explicit(PathBuf::from(path));
    }
    let cargo_home = cargo_home();
    if let Some(rustup) = find_tool("rustup", cargo_home.as_deref())
        && let Some(path) = rustup_which(&rustup)
    {
        return Ok(path);
    }
    if let Some(path) = find_tool(NAME, cargo_home.as_deref()).filter(|path| usable(path)) {
        return Ok(path);
    }
    if let Some(path) = default_toolchain(rustup_home().as_deref()).filter(|path| usable(path)) {
        return Ok(path);
    }
    bail!(
        "rust-analyzer was not found. Install it with `rustup component add rust-analyzer rust-src`, \
         or set `rust-analyzer.server.path` in Settings."
    )
}

fn resolve_explicit(path: PathBuf) -> Result<PathBuf> {
    let path = match path.strip_prefix("~") {
        Ok(rest) => dirs::home_dir().map(|home| home.join(rest)).unwrap_or(path),
        Err(_) => path,
    };
    let path = if path.is_relative() {
        env::current_dir()?.join(path)
    } else {
        path
    };
    let path = if path.is_dir() {
        path.join(binary_name(NAME))
    } else {
        path
    };
    ensure!(
        path.is_file(),
        "rust-analyzer was not found at {}. Set `rust-analyzer.server.path` or install it with \
         `rustup component add rust-analyzer rust-src`.",
        path.display()
    );
    Ok(path)
}

fn find_tool(name: &str, cargo_home: Option<&Path>) -> Option<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(path) = env::var_os("PATH") {
        dirs.extend(env::split_paths(&path));
    }
    if let Some(home) = cargo_home {
        dirs.push(home.join("bin"));
    }
    dirs.extend(common_dirs());
    find_in(name, dirs)
}

fn find_in(name: &str, dirs: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    let file = binary_name(name);
    let mut seen = HashSet::new();
    dirs.into_iter()
        .filter(|dir| dir.is_absolute() && seen.insert(dir.clone()))
        .map(|dir| dir.join(&file))
        .find(|path| path.is_file())
}

fn rustup_which(rustup: &Path) -> Option<PathBuf> {
    let output = Command::new(rustup).args(["which", NAME]).output().ok()?;
    if !output.status.success() {
        return None;
    }
    let path = PathBuf::from(String::from_utf8(output.stdout).ok()?.trim());
    path.is_file().then_some(path)
}

fn usable(path: &Path) -> bool {
    Command::new(path)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn default_toolchain(rustup_home: Option<&Path>) -> Option<PathBuf> {
    let home = rustup_home?;
    let toolchains = home.join("toolchains");
    let binary = binary_name(NAME);
    let default = fs::read_to_string(home.join("settings.toml"))
        .ok()
        .and_then(|settings| {
            settings
                .lines()
                .find_map(|line| {
                    let value = line.trim().strip_prefix("default_toolchain")?;
                    Some(
                        value
                            .trim_start_matches('=')
                            .trim()
                            .trim_matches('"')
                            .to_owned(),
                    )
                })
                .filter(|value| !value.is_empty())
        });
    if let Some(default) = default {
        let path = toolchains.join(default).join("bin").join(&binary);
        if path.is_file() {
            return Some(path);
        }
    }
    let mut entries = fs::read_dir(&toolchains)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect::<Vec<_>>();
    entries.sort();
    if let Some(stable) = entries.iter().find(|path| {
        path.file_name()
            .is_some_and(|name| name.to_string_lossy().contains("stable"))
    }) {
        let path = stable.join("bin").join(&binary);
        if path.is_file() {
            return Some(path);
        }
    }
    entries
        .into_iter()
        .map(|dir| dir.join("bin").join(&binary))
        .find(|path| path.is_file())
}

fn child_path(analyzer: &Path) -> OsString {
    let mut dirs = Vec::new();
    if let Some(parent) = analyzer.parent() {
        dirs.push(parent.to_owned());
    }
    if let Some(home) = cargo_home() {
        dirs.push(home.join("bin"));
    }
    if let Some(path) = env::var_os("PATH") {
        dirs.extend(env::split_paths(&path));
    }
    dirs.extend(common_dirs());
    let mut seen = HashSet::new();
    let dirs = dirs
        .into_iter()
        .filter(|dir| dir.is_absolute() && seen.insert(dir.clone()))
        .collect::<Vec<_>>();
    env::join_paths(dirs).unwrap_or_else(|_| env::var_os("PATH").unwrap_or_default())
}

fn cargo_home() -> Option<PathBuf> {
    env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|home| home.join(".cargo")))
}

fn rustup_home() -> Option<PathBuf> {
    env::var_os("RUSTUP_HOME")
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|home| home.join(".rustup")))
}

fn common_dirs() -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        vec![
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ]
    } else if cfg!(unix) {
        vec![PathBuf::from("/usr/local/bin"), PathBuf::from("/usr/bin")]
    } else {
        Vec::new()
    }
}

fn binary_name(name: &str) -> String {
    format!("{name}{}", env::consts::EXE_SUFFIX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_paths_accept_files_and_directories() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join(binary_name(NAME));
        fs::write(&file, b"fixture").unwrap();
        assert_eq!(resolve_explicit(file.clone()).unwrap(), file);
        assert_eq!(resolve_explicit(temp.path().to_owned()).unwrap(), file);
        assert!(resolve_explicit(temp.path().join("missing")).is_err());
    }

    #[test]
    fn finds_the_platform_executable_in_search_directories() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join(binary_name(NAME));
        fs::write(&file, b"fixture").unwrap();
        assert_eq!(find_in(NAME, [temp.path().to_owned()]), Some(file));
    }

    #[test]
    fn child_path_contains_the_analyzer_directory() {
        let temp = tempfile::tempdir().unwrap();
        let analyzer = temp.path().join(binary_name(NAME));
        let path = child_path(&analyzer);
        assert!(
            env::split_paths(&path).any(|dir| dir == temp.path()),
            "{path:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn rejects_a_binary_that_cannot_run() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().unwrap();
        let runnable = |name: &str, code: u8| {
            let path = temp.path().join(name);
            fs::write(&path, format!("#!/bin/sh\nexit {code}\n")).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        assert!(usable(&runnable("working", 0)));
        assert!(!usable(&runnable("broken", 1)));
    }
}
