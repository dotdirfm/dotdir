use std::path::Path;

// The v1 Git worker serializes libgit2 errors as strings. Never take the
// directory to trust from that string. Use the scanner's canonical root.
pub(super) fn is_owner_error(message: &str) -> bool {
    message.ends_with("; class=Config (7); code=Owner (-36)")
}

fn safe_directory(root: &Path) -> Result<String, String> {
    let path = root.to_str().ok_or_else(|| crate::tr!("git-trust-path"))?;
    if !root.is_absolute() || path.contains('*') || path.contains(char::is_control) {
        return Err(crate::tr!("git-trust-path"));
    }
    #[cfg(windows)]
    {
        if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
            return Ok(format!("//{}", unc.replace('\\', "/")));
        }
        return Ok(path
            .strip_prefix(r"\\?\")
            .unwrap_or(path)
            .replace('\\', "/"));
    }
    #[cfg(not(windows))]
    Ok(path.to_owned())
}

pub(super) fn trust(root: &Path) -> Result<(), String> {
    add_safe_directory(
        root,
        crate::extension_adapter::background_command(Path::new("git")),
    )
}

fn add_safe_directory(root: &Path, mut git: std::process::Command) -> Result<(), String> {
    let value = safe_directory(root)?;
    if !root.canonicalize().is_ok_and(|p| p == root) || !root.join(".git").exists() {
        return Err(crate::tr!("git-trust-changed"));
    }
    let output = git
        .args(["config", "--global", "--add", "safe.directory"])
        .arg(value)
        .output()
        .map_err(|e| crate::tr!("git-trust-launch", error = e.to_string()))?;
    if !output.status.success() {
        return Err(crate::tr!(
            "git-trust-write",
            error = String::from_utf8_lossy(&output.stderr).trim().to_owned()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_owner_errors_offer_trust() {
        assert!(is_owner_error(
            "repository path '/repo' is not owned by current user; class=Config (7); code=Owner (-36)"
        ));
        assert!(!is_owner_error("permission denied"));
        assert!(!is_owner_error(
            "bad config; class=Config (7); code=Invalid (-21)"
        ));
    }

    #[test]
    fn trust_preserves_existing_entries_and_adds_only_the_exact_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join("shared repo");
        let config = dir.path().join("gitconfig");
        std::fs::write(&config, "[safe]\n    directory = /existing\n").unwrap();
        let git = || {
            let mut command = std::process::Command::new("git");
            command
                .env("HOME", dir.path())
                .env("GIT_CONFIG_GLOBAL", &config);
            command
        };
        std::fs::create_dir(&root).unwrap();
        assert!(add_safe_directory(&root, git()).is_err());
        std::fs::create_dir(root.join(".git")).unwrap();
        add_safe_directory(&root, git()).unwrap();
        let output = git()
            .args(["config", "--global", "--get-all", "safe.directory"])
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(
            String::from_utf8(output.stdout)
                .unwrap()
                .lines()
                .collect::<Vec<_>>(),
            vec!["/existing", safe_directory(&root).unwrap().as_str()]
        );
    }

    #[test]
    fn trust_requires_one_absolute_path() {
        let root = std::env::temp_dir().join("shared repository");
        assert!(
            safe_directory(&root)
                .unwrap()
                .ends_with("shared repository")
        );
        assert!(safe_directory(&root.join("*")).is_err());
        assert!(safe_directory(Path::new("relative")).is_err());
        assert!(safe_directory(&root.join("a\nb")).is_err());
    }
}
