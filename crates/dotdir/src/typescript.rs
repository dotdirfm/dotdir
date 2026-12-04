mod bridge;
use std::{io, sync::Arc, time::Duration};
use tsrs_core::context::Context;
use tsrs_vfs::{bundled, osvfs};

pub(crate) const PROVIDER: crate::lsp::Registration = crate::lsp::Registration {
    id: ID,
    restricted_mode: false,
};
pub const ID: &str = "dotdir.typescript";

pub const SETTING: &str = "editor.typescriptProvider";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Auto,
    Bundled,
    External,
    Disabled,
}

impl Mode {
    // None falls through to the bundled provider for supported languages.
    pub fn external<T>(self, find: impl FnOnce() -> Option<T>) -> Result<Option<T>, &'static str> {
        match self {
            Self::Auto => Ok(find()),
            Self::Bundled => Ok(None),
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
    pub language: &'static str,
    pub trusted: bool,
    pub mode: Mode,
}

impl Selection {
    pub fn load(
        root: &std::path::Path,
        language: &'static str,
        trusted: bool,
        catalog: &crate::configuration::Catalog,
        settings: &mut crate::vscode::Settings,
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
            language,
            trusted,
            mode: Mode::Auto,
        };
        selection.mode = selection.configured(catalog, settings);
        selection
    }

    pub fn configured(
        &self,
        catalog: &crate::configuration::Catalog,
        settings: &crate::vscode::Settings,
    ) -> Mode {
        let value = catalog.runtime_value(
            SETTING,
            settings,
            Some(&self.root),
            Some(self.language),
            self.trusted,
        );
        match value.as_ref().and_then(serde_json::Value::as_str) {
            Some("bundled") => Mode::Bundled,
            Some("external") => Mode::External,
            Some("disabled") => Mode::Disabled,
            _ => Mode::Auto,
        }
    }
}

pub fn language(path: &std::path::Path) -> Option<&'static str> {
    by_id(crate::vscode::language_id(path))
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
    settings: &crate::vscode::Settings,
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
        name: "TypeScript (bundled)".into(),
        script: None,
        command: Box::new(move || {
            let mut command = crate::vscode::background_command(&executable);
            command
                .args(["--language-server", "typescript"])
                .args(root.iter());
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

/// Runs in a separate process, before GPUI initializes or opens a user profile.
pub fn serve(root: Option<std::path::PathBuf>) -> anyhow::Result<()> {
    let (in_, out, fs, cwd, typings_location) = if let Some(root) = root {
        let (input, output, fs) = bridge::connect(root.clone());
        (
            input,
            output,
            fs,
            root.to_string_lossy().replace('\\', "/"),
            String::new(),
        )
    } else {
        (
            tsrs_lsp::to_reader(io::stdin()),
            tsrs_lsp::to_writer(io::stdout()),
            Arc::new(osvfs::fs()) as Arc<dyn tsrs_vfs::FS>,
            osvfs::getwd().map_err(|error| anyhow::anyhow!("{error}"))?,
            osvfs::get_global_typings_cache_location(),
        )
    };
    let server = tsrs_lsp::new_server(tsrs_lsp::ServerOptions {
        in_,
        out,
        err: Box::new(io::stderr()),
        cwd,
        fs: Some(Arc::new(bundled::wrap_fs(fs))),
        default_library_path: bundled::default_lib_path(),
        typings_location,
        parse_cache: None,
        // Project content mappers and automatic package installation can run external code.
        npm_install: None,
        spawn: None,
        progress_delay: Duration::from_millis(250),
        set_parent_process_id: None,
    });
    // tsrs cancels its dispatch context on the LSP exit notification.
    match server.run(&Context::background()) {
        Ok(()) => Ok(()),
        Err(error) if error.is(tsrs_lsproto::ErrorTag::ContextCanceled) => Ok(()),
        Err(error) => anyhow::bail!("{error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn provider_preference_and_trusted_overrides() {
        assert_eq!(Mode::Auto.external(|| Some(1)), Ok(Some(1)));
        assert_eq!(Mode::Auto.external(|| None::<u8>), Ok(None));
        assert_eq!(Mode::Bundled.external::<u8>(|| panic!()), Ok(None));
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
        let mut prefs = crate::vscode::Settings::default();
        let original = prefs.clone();
        prefs
            .configuration
            .insert(SETTING.into(), json!("external"));
        assert!(!original.requires_host_reload(&prefs));
        let mut mode =
            |lang, trusted| Selection::load(root, lang, trusted, &catalog, &mut prefs).mode;
        assert_eq!(mode("typescript", true), Mode::Disabled);
        assert_eq!(mode("typescriptreact", true), Mode::Bundled);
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
