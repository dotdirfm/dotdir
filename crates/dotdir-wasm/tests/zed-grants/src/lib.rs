use zed::settings::LspSettings;
use zed_extension_api as zed;

struct Probe;

impl zed::Extension for Probe {
    fn new() -> Self {
        Self
    }

    fn language_server_workspace_configuration(
        &mut self,
        id: &zed::LanguageServerId,
        tree: &zed::Worktree,
    ) -> zed::Result<Option<zed::serde_json::Value>> {
        let settings = LspSettings::for_worktree(id.as_ref(), tree)?.settings;
        let text = tree.read_text_file("package.json")?;
        if tree.read_text_file("../outside").is_ok()
            || tree.which("sh").is_some()
            || LspSettings::for_worktree("other", tree).is_ok()
            || zed::download_file(
                "https://example.net/server.cjs",
                "server.cjs",
                zed::DownloadedFileType::Uncompressed,
            )
            .is_ok()
        {
            return Err("Unexpected access".into());
        }
        zed::download_file(
            "https://example.org/server.cjs",
            "server.cjs",
            zed::DownloadedFileType::Uncompressed,
        )?;
        Ok(Some(
            zed::serde_json::json!({"project": text, "settings": settings}),
        ))
    }
}

zed::register_extension!(Probe);
