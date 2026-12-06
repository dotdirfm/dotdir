//! Render a single local filename as shell syntax. Never treat the name as a
//! command line, even when the user explicitly chooses to source the file.
use super::Terminal;
use anyhow::{Result, bail, ensure};
use std::path::Path;

impl Terminal {
    pub(crate) fn accepts_file(&self) -> bool {
        self.prompt_directory().is_some() && !self.command_running()
    }
    pub(crate) fn start_file(&mut self, cwd: std::path::PathBuf, command: String) -> Result<()> {
        if !self.stream.lock().unwrap().integrated || self.accepts_file() {
            return self.submit(&cwd, &command);
        }
        // Startup scripts may read stdin. Only submit at the first idle prompt.
        self.pending_file = Some((std::time::Instant::now(), cwd, command));
        Ok(())
    }

    pub(crate) fn poll_file(&mut self) -> Result<bool> {
        let Some((started, cwd, command)) = self.pending_file.take() else {
            return Ok(false);
        };
        ensure!(
            !self.interacted,
            "File launch cancelled because the terminal received input"
        );
        ensure!(
            !self.closed.load(std::sync::atomic::Ordering::Relaxed)
                && started.elapsed().as_secs() < 10,
            "No shell prompt appeared. The file was not run."
        );
        if self.accepts_file() {
            self.submit(&cwd, &command)?;
            return Ok(true);
        }
        self.pending_file = Some((started, cwd, command));
        Ok(false)
    }
    pub(crate) fn file_command(&self, path: &Path, source: bool) -> Result<String> {
        ensure!(path.is_absolute() && path.is_file(), "Choose a local file");
        ensure!(
            path.to_str().is_some(),
            "The shell requires a Unicode filename"
        );
        command(
            &crate::archive::display_local_path(path),
            &self.dialect,
            source,
            cfg!(windows),
        )
    }
}

pub(crate) fn prompt_path(
    name: &str,
    full: bool,
    executable: bool,
    first: bool,
    dialect: &str,
    windows: bool,
) -> Result<String> {
    let ps = matches!(dialect, "powershell" | "pwsh");
    let path = if executable && !full {
        let prefix = if windows && (ps || dialect == "cmd") {
            r".\"
        } else {
            "./"
        };
        format!("{prefix}{name}")
    } else {
        name.to_owned()
    };
    let simple = path.chars().all(|c| {
        c.is_ascii_alphanumeric()
            || "_-./+".contains(c)
            || (windows && (ps || dialect == "cmd") && matches!(c, '\\' | ':'))
    });
    if simple {
        return Ok(path);
    }
    let quoted = quote_path(&path, dialect, false, windows)?;
    // PowerShell needs its call operator for a quoted command, never for arguments.
    Ok(if ps && first && executable {
        format!("& {quoted}")
    } else {
        quoted
    })
}

fn quote_path(path: &str, dialect: &str, source: bool, windows: bool) -> Result<String> {
    ensure!(
        !path.chars().any(char::is_control),
        "Control characters cannot be sent to the terminal"
    );
    let ext = Path::new(path)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    if windows && matches!(ext.as_str(), "bat" | "cmd") {
        ensure!(!source, "Batch files cannot be sourced");
        ensure!(
            !path.contains(['%', '!', '^', '&', '|', '<', '>', '"']),
            "This batch filename cannot be passed safely to cmd.exe"
        );
    }
    let quoted = match dialect {
        "powershell" | "pwsh" => {
            ensure!(
                !path.contains(['‘', '’', '‚', '‛']),
                "Unsupported PowerShell quote in filename"
            );
            format!("'{}'", path.replace('\'', "''"))
        }
        "cmd" if windows => {
            ensure!(!source, "cmd.exe does not support sourcing");
            ensure!(
                !path.contains(['%', '!', '"']),
                "Unsupported cmd.exe filename"
            );
            format!("\"{path}\"")
        }
        "fish" => format!("'{}'", path.replace('\\', "\\\\").replace('\'', "\\'")),
        "bash" | "zsh" | "sh" | "dash" | "ksh" | "ash" => {
            format!("'{}'", path.replace('\'', "'\\''"))
        }
        _ => bail!("Running files is unsupported in {dialect}"),
    };
    Ok(quoted)
}

fn command(path: &str, dialect: &str, source: bool, windows: bool) -> Result<String> {
    let quoted = quote_path(path, dialect, source, windows)?;
    let ps = matches!(dialect, "powershell" | "pwsh");
    if source {
        return Ok(format!(
            "{} {quoted}",
            if dialect == "fish" { "source" } else { "." }
        ));
    }
    if windows && path.to_ascii_lowercase().ends_with(".ps1") && !ps {
        return Ok(format!("powershell.exe -NoProfile -File {quoted}"));
    }
    Ok(if ps { format!("& {quoted}") } else { quoted })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prompt_names_are_shell_words_and_only_commands_get_call_operators() {
        assert_eq!(
            prompt_path("run", false, true, true, "zsh", false).unwrap(),
            "./run"
        );
        assert_eq!(
            prompt_path("my file", false, false, false, "bash", false).unwrap(),
            "'my file'"
        );
        assert_eq!(
            prompt_path("/tmp/run", true, true, true, "fish", false).unwrap(),
            "/tmp/run"
        );
        assert_eq!(
            prompt_path("run.exe", false, true, true, "pwsh", true).unwrap(),
            r".\run.exe"
        );
        assert_eq!(
            prompt_path("my tool.exe", false, true, true, "powershell", true).unwrap(),
            r"& '.\my tool.exe'"
        );
        assert_eq!(
            prompt_path(
                r"C:\My Files\tool.exe",
                true,
                true,
                false,
                "powershell",
                true
            )
            .unwrap(),
            r"'C:\My Files\tool.exe'"
        );
        assert_eq!(
            prompt_path("my file", false, false, false, "cmd", true).unwrap(),
            "\"my file\""
        );
        assert!(prompt_path("bad\nname", false, false, false, "bash", false).is_err());
    }

    #[test]
    fn paths_are_data_and_sourcing_is_explicit() {
        let p = r"C:\My Files\O'Brien $x.ps1";
        assert_eq!(
            command(p, "powershell", false, true).unwrap(),
            r"& 'C:\My Files\O''Brien $x.ps1'"
        );
        assert_eq!(
            command(p, "pwsh", true, true).unwrap(),
            r". 'C:\My Files\O''Brien $x.ps1'"
        );
        assert!(
            command(p, "cmd", false, true)
                .unwrap()
                .starts_with("powershell.exe -NoProfile -File \"")
        );
        assert_eq!(
            command("/a b", "fish", true, false).unwrap(),
            "source '/a b'"
        );
        assert_eq!(command("/a'b", "zsh", false, false).unwrap(), r"'/a'\''b'");
        assert!(command("/a\nb", "bash", false, false).is_err());
        assert!(command("a’b", "powershell", false, true).is_err());
        assert!(command("a%PATH%.cmd", "powershell", false, true).is_err());
        assert!(command("abc", "unknown", false, false).is_err());
    }
}

#[cfg(unix)]
#[test]
fn sourced_environment_survives_into_executable_in_same_pty() {
    use std::{
        fs,
        os::unix::fs::PermissionsExt,
        time::{Duration, Instant},
    };
    for shell in ["/bin/bash", "/bin/zsh", "fish", "pwsh"] {
        if std::process::Command::new(shell)
            .arg("--version")
            .output()
            .is_err()
        {
            continue;
        }
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let dir = root.join("a b's $HOME");
        fs::create_dir(&dir).unwrap();
        let script = dir.join("set env.ps1");
        fs::write(
            &script,
            match shell {
                "pwsh" => "$env:DOTDIR_TEST_SOURCE = 'inherited'\n",
                "fish" => "set -gx DOTDIR_TEST_SOURCE inherited\n",
                _ => "export DOTDIR_TEST_SOURCE=inherited\n",
            },
        )
        .unwrap();
        let exe = dir.join("run; echo wrong");
        fs::write(
            &exe,
            "#!/bin/sh\nprintf %s \"$DOTDIR_TEST_SOURCE\" > result\n",
        )
        .unwrap();
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!crate::system_open::runs_in_terminal(&script));
        assert!(crate::system_open::runs_in_terminal(&exe));
        let options = serde_json::json!({"shell":shell,"env":{"HOME":root,"ZDOTDIR":root,"XDG_CONFIG_HOME":root}});
        let mut t = Terminal::launch(1, &root, &options, &[], None, true, true).unwrap();
        let wait = |t: &Terminal| {
            let end = Instant::now() + Duration::from_secs(12);
            while !t.accepts_file() {
                assert!(Instant::now() < end, "{shell} did not return to its prompt");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        wait(&t);
        for (path, source) in [(&script, true), (&exe, false)] {
            let command = t.file_command(path, source).unwrap();
            t.submit(&dir, &command).unwrap();
            wait(&t);
        }
        assert_eq!(
            fs::read_to_string(dir.join("result")).unwrap_or_default(),
            "inherited",
            "{shell}"
        );
    }
}
