pub(crate) const PROVIDER: crate::lsp::Registration<'static> = crate::lsp::Registration {
    id: ID,
    restricted_mode: false,
};
pub const ID: &str = "dotdir.typescript";

pub const SETTING: &str = "editor.typescriptProvider";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Auto,
    Native,
    External,
    Disabled,
}

impl Mode {
    // A projection owns its component files in Auto. Explicit External still
    // lets the user choose an installed framework language server.
    pub fn for_document(self, projected: bool) -> Self {
        if projected && self == Self::Auto {
            Self::Native
        } else {
            self
        }
    }

    // None falls through to the installed native provider for supported languages.
    pub fn external<T>(self, find: impl FnOnce() -> Option<T>) -> Result<Option<T>, &'static str> {
        match self {
            Self::Auto => Ok(find()),
            Self::Native => Ok(None),
            Self::External => find()
                .map(Some)
                .ok_or("No matching TypeScript extension enabled. Install or enable one in F11."),
            Self::Disabled => Err("TypeScript language services disabled"),
        }
    }
}

// Keep the settings scope even when no server is attached.
pub struct Selection {
    pub root: std::path::PathBuf,
    pub language: String,
    pub trusted: bool,
    pub mode: Mode,
}

impl Selection {
    pub fn load(
        root: &std::path::Path,
        language: &str,
        trusted: bool,
        catalog: &crate::configuration::Catalog,
        settings: &mut crate::extension_adapter::Settings,
    ) -> Self {
        // Resolve the initial override before starting either server. Subsequent
        // edits come from the shared workspace settings watcher.
        if trusted
            && !settings.project_layers.contains_key(root)
            && let Ok(values) = crate::project_settings::read(root)
        {
            settings.project_layers.insert(root.to_owned(), values);
        }
        let mut selection = Self {
            root: root.into(),
            language: language.into(),
            trusted,
            mode: Mode::Auto,
        };
        selection.mode = selection.configured(catalog, settings);
        selection
    }

    pub fn configured(
        &self,
        catalog: &crate::configuration::Catalog,
        settings: &crate::extension_adapter::Settings,
    ) -> Mode {
        let value = catalog.runtime_value(
            SETTING,
            settings,
            Some(&self.root),
            Some(&self.language),
            self.trusted,
        );
        match value.as_ref().and_then(serde_json::Value::as_str) {
            Some("native" | "bundled") => Mode::Native,
            Some("external") => Mode::External,
            Some("disabled") => Mode::Disabled,
            _ => Mode::Auto,
        }
    }
}

pub fn language(path: &std::path::Path) -> Option<&'static str> {
    by_id(crate::extension_adapter::language_id(path))
}
pub fn by_id(id: &str) -> Option<&'static str> {
    match id {
        "typescript" => Some("typescript"),
        "typescriptreact" => Some("typescriptreact"),
        "javascript" => Some("javascript"),
        "javascriptreact" => Some("javascriptreact"),
        _ => None,
    }
}

// tsrs requests one nested configuration per project, without a document URI.
pub fn preferences(
    catalog: &crate::configuration::Catalog,
    settings: &crate::extension_adapter::Settings,
    root: &std::path::Path,
) -> serde_json::Value {
    use serde_json::{Value, json};
    let workspace = settings.workspace_layer(root);
    let keys = catalog
        .defaults
        .keys()
        .chain(settings.configuration.keys())
        .chain(workspace.iter().flat_map(|m| m.keys()))
        .collect::<std::collections::BTreeSet<_>>();
    let mut result = json!({});
    for key in keys {
        if !["js/ts.", "typescript.", "javascript."]
            .iter()
            .any(|prefix| key.starts_with(prefix))
            && !matches!(key.as_str(), "editor.tabSize" | "editor.insertSpaces")
        {
            continue;
        }
        let Some(value) = catalog.runtime_value(key, settings, Some(root), None, true) else {
            continue;
        };
        let mut target = &mut result;
        for part in key.split('.') {
            if !target.is_object() {
                *target = json!({});
            }
            target = target
                .as_object_mut()
                .unwrap()
                .entry(part)
                .or_insert(Value::Null);
        }
        *target = value;
    }
    result
}

pub fn launch(executable: std::path::PathBuf) -> crate::lsp::Launch {
    launch_at(executable, None)
}
pub fn launch_at(
    executable: std::path::PathBuf,
    root: Option<std::path::PathBuf>,
) -> crate::lsp::Launch {
    crate::lsp::Launch {
        protocol: crate::lsp::Protocol::Standard,
        name: "TypeScript (native)".into(),
        script: None,
        command: Box::new(move || {
            let mut command = server_command(&executable)?;
            command.arg("serve").args(root.iter());
            Ok(command)
        }),
        options: serde_json::json!({}),
    }
}

pub const NOTICES: &str = concat!(
    include_str!("../assets/tsrs/NOTICE"),
    "\n",
    include_str!("../assets/tsrs/LICENSE")
);

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn server_test_fixture_accepts_a_sibling() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("dotdir");
        assert!(server_command(std::path::Path::new("dotdir")).is_err());
        assert!(
            server_command(&app)
                .unwrap_err()
                .to_string()
                .contains("TypeScript server missing")
        );
        let helper = dir
            .path()
            .join(format!("dotdir-typescript{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&helper, b"fixture").unwrap();
        let command = server_command(&app).unwrap();
        assert_eq!(command.get_program(), helper.as_os_str());
        assert_eq!(command.get_args().next().unwrap(), "--dotdir-v1");
    }

    #[test]
    fn provider_preference_and_trusted_overrides() {
        assert_eq!(
            Mode::Auto.for_document(true).external::<u8>(|| panic!()),
            Ok(None)
        );
        assert_eq!(
            Mode::External.for_document(true).external(|| Some(1)),
            Ok(Some(1))
        );
        assert_eq!(
            Mode::Auto.for_document(false).external(|| Some(1)),
            Ok(Some(1))
        );
        assert_eq!(Mode::Auto.external(|| None::<u8>), Ok(None));
        assert_eq!(Mode::Native.external::<u8>(|| panic!()), Ok(None));
        assert!(Mode::External.external(|| None::<u8>).is_err());
        assert!(Mode::Disabled.external::<u8>(|| panic!()).is_err());
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::create_dir(root.join(".vscode")).unwrap();
        std::fs::write(
            root.join(".vscode/settings.json"),
            json!({
                (SETTING):"disabled","[typescriptreact]":{(SETTING):"bundled"}
            })
            .to_string(),
        )
        .unwrap();
        let catalog = crate::configuration::Catalog::builtin();
        let mut prefs = crate::extension_adapter::Settings::default();
        let original = prefs.clone();
        prefs
            .configuration
            .insert(SETTING.into(), json!("external"));
        assert!(!original.requires_host_reload(&prefs));
        let mut mode =
            |lang, trusted| Selection::load(root, lang, trusted, &catalog, &mut prefs).mode;
        assert_eq!(mode("typescript", true), Mode::Disabled);
        assert_eq!(mode("typescriptreact", true), Mode::Native);
        assert_eq!(mode("typescriptreact", false), Mode::External);

        // A disabled editor must still react when its override disappears.
        let selection = Selection::load(root, "typescript", true, &catalog, &mut prefs);
        let before = crate::project_settings::poll(root.to_owned(), None).unwrap();
        std::fs::remove_file(root.join(".vscode/settings.json")).unwrap();
        let change = crate::project_settings::poll(root.to_owned(), Some(before.revision)).unwrap();
        prefs
            .project_layers
            .insert(root.into(), change.values.unwrap());
        assert_eq!(selection.configured(&catalog, &prefs), Mode::External);
    }
}

pub fn server_command(app: &std::path::Path) -> anyhow::Result<std::process::Command> {
    anyhow::ensure!(
        app.is_absolute(),
        "Expected an absolute DotDir executable path"
    );
    #[cfg(test)]
    let path = app.with_file_name(format!(
        "{}{}",
        dotdir_language_protocol::SERVER,
        std::env::consts::EXE_SUFFIX
    ));
    #[cfg(not(test))]
    let path = crate::native_package::resolve(&crate::profile::config().join("extensions"))?;
    anyhow::ensure!(
        path.is_file(),
        "TypeScript server missing at {}. Install TypeScript from the DotDir Marketplace.",
        path.display()
    );
    let mut command = crate::extension_adapter::background_command(&path);
    command.arg(dotdir_language_protocol::PROTOCOL);
    Ok(command)
}

pub fn serve(root: Option<std::path::PathBuf>) -> anyhow::Result<()> {
    let mut cmd = server_command(&std::env::current_exe()?)?;
    cmd.arg("serve").args(root);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Err(cmd.exec().into())
    }
    #[cfg(not(unix))]
    {
        anyhow::ensure!(
            cmd.status()?.success(),
            "TypeScript server exited unsuccessfully"
        );
        Ok(())
    }
}

pub fn library(args: &[&str]) -> anyhow::Result<Vec<u8>> {
    #[cfg(test)]
    let app = std::env::var_os("DOTDIR_TEST_BINARY")
        .map(std::path::PathBuf::from)
        .unwrap_or(std::env::current_exe()?);
    #[cfg(not(test))]
    let app = std::env::current_exe()?;
    let output = server_command(&app)?.args(args).output()?;
    anyhow::ensure!(
        output.status.success(),
        "TypeScript library request failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(output.stdout)
}
