mod notices;
use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use std::collections::BTreeSet;
use std::{
    env, fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use tempfile::TempDir;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Platform {
    Macos,
    Windows,
    Linux,
}

impl Platform {
    fn native() -> Result<Self> {
        match env::consts::OS {
            "macos" => Ok(Self::Macos),
            "windows" => Ok(Self::Windows),
            "linux" => Ok(Self::Linux),
            other => bail!("DotDir packaging is unavailable on {other}"),
        }
    }

    fn directory(self) -> &'static str {
        match self {
            Self::Macos => "macos",
            Self::Windows => "windows",
            Self::Linux => "linux",
        }
    }

    fn artifact(self) -> &'static str {
        match self {
            Self::Macos => "DotDir.app",
            Self::Windows => "dotdir.exe",
            Self::Linux => "dotdir",
        }
    }
}

// Cargo can reuse this binary across worktrees sharing a target directory.
fn workspace_root(start: &Path) -> Result<&Path> {
    start
        .ancestors()
        .find(|dir| dir.join("xtask/Cargo.toml").is_file() && dir.join("Cargo.toml").is_file())
        .with_context(|| {
            format!(
                "Could not locate the DotDir workspace from {}",
                start.display()
            )
        })
}

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let mode = args.next();
    let mode = mode.as_deref().map(|mode| mode.to_string_lossy());
    ensure!(
        matches!(
            mode.as_deref(),
            None | Some("debug" | "release" | "typescript" | "astro" | "pdf" | "font" | "sqlite")
        ) && args.next().is_none(),
        "Usage: cargo dist [debug|release|typescript|astro|pdf|font|sqlite]"
    );
    let platform = Platform::native()?;
    let cwd = env::current_dir()?;
    let workspace = workspace_root(&cwd)?;
    let standalone = mode
        .as_deref()
        .filter(|m| matches!(*m, "typescript" | "astro" | "pdf" | "font" | "sqlite"));
    let (executable, server, manifests) =
        build(workspace, mode.as_deref() != Some("debug"), standalone)?;
    if let Some(name) = standalone {
        let out = workspace.join("dist").join(name);
        fs::create_dir_all(&out)?;
        fs::copy(
            &server,
            out.join(server.file_name().context("Missing binary name")?),
        )?;
        stage_notices(&out, &notices::generate(workspace, &manifests)?)?;
        return Ok(());
    }
    let executable = executable.context("Cargo did not report a DotDir executable")?;

    let dist = workspace.join("dist");
    fs::create_dir_all(&dist)?;
    let staging = tempfile::Builder::new()
        .prefix(".dotdir-")
        .tempdir_in(&dist)?;
    let package = staging.path().join("package");
    let licenses = notices::generate(workspace, &manifests)?;
    stage_package(
        platform,
        workspace,
        &executable,
        &server,
        &package,
        &licenses,
    )?;
    if platform == Platform::Macos {
        let status = Command::new("codesign")
            .args(["--force", "--deep", "--sign", "-"])
            .arg(package.join(platform.artifact()))
            .status()
            .context("Could not run codesign")?;
        ensure!(status.success(), "Could not sign the macOS bundle");
    }

    let destination = dist.join(platform.directory());
    publish_package(staging, &destination)?;
    println!("{}", destination.join(platform.artifact()).display());
    Ok(())
}

fn build(
    workspace: &Path,
    release: bool,
    standalone: Option<&str>,
) -> Result<(Option<PathBuf>, PathBuf, BTreeSet<PathBuf>)> {
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo.current_dir(workspace).args([
        "build",
        "--locked",
        "--package",
        &format!("dotdir-{}", standalone.unwrap_or("typescript")),
        "--bins",
        "--message-format=json-render-diagnostics",
    ]);
    if standalone.is_none() {
        cargo.args(["--package", "dotdir"]);
    }
    if release {
        cargo.arg("--release");
    } else if env::var_os("DOTDIR_UI_BACKEND").as_deref() != Some(std::ffi::OsStr::new("pre")) {
        cargo.args(["--features", "fast-ui"]);
    }
    let mut child = cargo
        .stdout(Stdio::piped())
        .spawn()
        .with_context(|| format!("Could not start Cargo in {}", workspace.display()))?;
    let mut manifests = BTreeSet::new();
    let mut executable = None;
    let mut server = None;
    for line in BufReader::new(child.stdout.take().unwrap()).lines() {
        let line = line?;
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            println!("{line}");
            continue;
        };
        if message["reason"] == "compiler-artifact" {
            manifests.insert(PathBuf::from(
                message["manifest_path"]
                    .as_str()
                    .context("Missing Cargo manifest path")?,
            ));
        }
        if message["reason"] == "compiler-artifact"
            && let Some(path) = message["executable"].as_str()
        {
            match message["target"]["name"].as_str() {
                Some("dotdir") => executable = Some(PathBuf::from(path)),
                Some(
                    "dotdir-typescript" | "dotdir-astro" | "dotdir-pdf" | "dotdir-font"
                    | "dotdir-sqlite",
                ) => server = Some(PathBuf::from(path)),
                _ => {}
            }
        }
    }
    ensure!(child.wait()?.success(), "DotDir build failed");
    Ok((
        executable,
        server.context("Cargo did not report a provider executable")?,
        manifests,
    ))
}

fn stage_package(
    platform: Platform,
    workspace: &Path,
    executable: &Path,
    server: &Path,
    package: &Path,
    licenses: &str,
) -> Result<()> {
    let artifact = package.join(platform.artifact());
    let binary = if platform == Platform::Macos {
        let contents = artifact.join("Contents");
        let resources = contents.join("Resources");
        fs::create_dir_all(&resources)?;
        fs::copy(
            workspace.join("assets/icon.icns"),
            resources.join("icon.icns"),
        )?;
        let plist = include_str!("Info.plist").replace("@VERSION@", env!("CARGO_PKG_VERSION"));
        fs::write(contents.join("Info.plist"), plist)?;
        contents.join("MacOS/dotdir")
    } else {
        artifact
    };

    fs::create_dir_all(binary.parent().unwrap())?;
    let docs = if platform == Platform::Macos {
        package.join(platform.artifact()).join("Contents/Resources")
    } else {
        package.to_owned()
    };
    stage_notices(&docs, licenses)?;
    let helper = binary.with_file_name(if platform == Platform::Windows {
        "dotdir-typescript.exe"
    } else {
        "dotdir-typescript"
    });
    fs::copy(server, &helper).with_context(|| format!("Could not stage {}", helper.display()))?;
    fs::copy(executable, &binary)
        .with_context(|| format!("Could not stage {}", binary.display()))?;
    Ok(())
}

fn stage_notices(docs: &Path, licenses: &str) -> Result<()> {
    fs::write(docs.join(notices::FILE), licenses)?;
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let sysroot = Command::new(rustc).args(["--print", "sysroot"]).output()?;
    ensure!(
        sysroot.status.success(),
        "Cannot locate Rust standard library notices"
    );
    let copyright = Path::new(std::str::from_utf8(&sysroot.stdout)?.trim())
        .join("share/doc/rust/COPYRIGHT-library.html");
    fs::copy(&copyright, docs.join("RUST-STD-NOTICES.html"))
        .with_context(|| format!("Copying {}", copyright.display()))?;
    Ok(())
}

fn publish_package(staging: TempDir, destination: &Path) -> Result<()> {
    let previous = staging.path().join("previous");
    let replacing = destination.exists();
    if replacing {
        ensure!(
            destination.symlink_metadata()?.is_dir(),
            "Expected a package directory at {}",
            destination.display()
        );
        fs::rename(destination, &previous).with_context(|| {
            format!("Could not replace the package at {}", destination.display())
        })?;
    }
    if let Err(error) = fs::rename(staging.path().join("package"), destination) {
        if replacing && let Err(restore) = fs::rename(&previous, destination) {
            let saved = staging.keep().join("previous");
            bail!(
                "Could not publish the package: {error}. Could not restore the previous package: {restore}. It is at {}",
                saved.display()
            );
        }
        return Err(error).context("Could not publish the DotDir package");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_the_current_checkout_from_nested_directories() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        fs::create_dir(root.join("xtask"))?;
        fs::write(root.join("Cargo.toml"), "")?;
        fs::write(root.join("xtask/Cargo.toml"), "")?;
        assert_eq!(workspace_root(&root.join("scripts"))?, root);
        assert_eq!(workspace_root(&root.join("xtask"))?, root);
        assert_eq!(workspace_root(root)?, root);
        Ok(())
    }

    #[test]
    fn stages_each_platform_with_typescript_server() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let cwd = env::current_dir()?;
        let workspace = workspace_root(&cwd)?;
        let binary = temp.path().join("fake-binary");
        fs::write(&binary, b"binary")?;
        let server = temp.path().join("server");
        fs::write(&server, b"server")?;
        for (platform, executable) in [
            (Platform::Macos, "DotDir.app/Contents/MacOS/dotdir"),
            (Platform::Windows, "dotdir.exe"),
            (Platform::Linux, "dotdir"),
        ] {
            let package = temp.path().join(platform.directory());
            stage_package(
                platform,
                workspace,
                &binary,
                &server,
                &package,
                "sample notices",
            )?;
            let docs = if platform == Platform::Macos {
                package.join("DotDir.app/Contents/Resources")
            } else {
                package.clone()
            };
            assert_eq!(
                fs::read_to_string(docs.join(notices::FILE))?,
                "sample notices"
            );
            assert!(docs.join("RUST-STD-NOTICES.html").is_file());
            assert_eq!(fs::read(package.join(executable))?, b"binary");
            assert_eq!(
                fs::read(package.join(executable).with_file_name(
                    if platform == Platform::Windows {
                        "dotdir-typescript.exe"
                    } else {
                        "dotdir-typescript"
                    }
                ))?,
                b"server"
            );
        }
        let contents = temp.path().join("macos/DotDir.app/Contents");
        assert!(contents.join("Resources/icon.icns").is_file());
        assert!(!contents.join("Resources/extensions").exists());
        let plist = fs::read_to_string(contents.join("Info.plist"))?;
        assert!(plist.contains("<key>CFBundleExecutable</key><string>dotdir</string>"));
        assert!(plist.contains(env!("CARGO_PKG_VERSION")));
        Ok(())
    }
}
