use zed::settings::LspSettings;
use zed_extension_api as zed;

struct Server;

impl zed::Extension for Server {
    fn new() -> Self {
        Self
    }

    fn language_server_command(
        &mut self,
        _: &zed::LanguageServerId,
        tree: &zed::Worktree,
    ) -> zed::Result<zed::Command> {
        let binary = "vscode-css-language-server";
        Ok(zed::Command {
            command: tree.which(binary).ok_or_else(|| binary.to_string())?,
            args: vec!["--stdio".into()],
            env: vec![],
        })
    }

    fn language_server_initialization_options(
        &mut self,
        _: &zed::LanguageServerId,
        _: &zed::Worktree,
    ) -> zed::Result<Option<zed::serde_json::Value>> {
        Ok(Some(zed::serde_json::json!({"provideFormatter": true})))
    }

    fn language_server_workspace_configuration(
        &mut self,
        id: &zed::LanguageServerId,
        tree: &zed::Worktree,
    ) -> zed::Result<Option<zed::serde_json::Value>> {
        // The CSS server expects each requested section to be an object,
        // even in projects without a stylesheet configuration.
        let mut settings = LspSettings::for_worktree(id.as_ref(), tree)?
            .settings
            .unwrap_or_else(|| zed::serde_json::json!({}));
        for language in ["css", "scss", "less"] {
            if !settings[language].is_object() {
                settings[language] = zed::serde_json::json!({});
            }
        }
        Ok(Some(settings))
    }
}

zed::register_extension!(Server);
