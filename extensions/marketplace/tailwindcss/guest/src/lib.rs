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
        let binary = "tailwindcss-language-server";
        Ok(zed::Command {
            command: tree.which(binary).ok_or_else(|| binary.to_string())?,
            args: vec!["--stdio".into()],
            env: vec![],
        })
    }

    fn language_server_workspace_configuration(
        &mut self,
        id: &zed::LanguageServerId,
        tree: &zed::Worktree,
    ) -> zed::Result<Option<zed::serde_json::Value>> {
        LspSettings::for_worktree(id.as_ref(), tree).map(|config| config.settings)
    }
}

zed::register_extension!(Server);
