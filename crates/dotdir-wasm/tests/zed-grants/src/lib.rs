use zed::settings::LspSettings;
use zed_extension_api as zed;

struct Probe;

impl zed::Extension for Probe {
    fn new() -> Self {
        Self
    }

    fn label_for_completion(&self, _: &zed::LanguageServerId, item: zed::lsp::Completion) -> Option<zed::CodeLabel> {
        if !matches!(item.kind, Some(zed::lsp::CompletionKind::Property)) { return None; }
        let end = item.label.len() as u32;
        Some(zed::CodeLabel {
            code: format!("{}: red", item.label),
            spans: vec![zed::CodeLabelSpan::code_range(0..end), zed::CodeLabelSpan::literal(": red", Some("string".into()))],
            filter_range: (0..end).into(),
        })
    }

    fn label_for_symbol(&self, _: &zed::LanguageServerId, item: zed::lsp::Symbol) -> Option<zed::CodeLabel> {
        let end = item.name.len() as u32;
        Some(zed::CodeLabel {
            code: String::new(),
            spans: vec![zed::CodeLabelSpan::literal(item.name, Some("type".into()))],
            filter_range: (0..end).into(),
        })
    }

    fn language_server_additional_initialization_options(
        &mut self,
        _: &zed::LanguageServerId,
        target: &zed::LanguageServerId,
        _: &zed::Worktree,
    ) -> zed::Result<Option<zed::serde_json::Value>> {
        Ok(Some(zed::serde_json::json!({"target":target.as_ref(), "provideFormatter":false, "command":"blocked"})))
    }

    fn language_server_additional_workspace_configuration(
        &mut self,
        id: &zed::LanguageServerId,
        target: &zed::LanguageServerId,
        tree: &zed::Worktree,
    ) -> zed::Result<Option<zed::serde_json::Value>> {
        if LspSettings::for_worktree(target.as_ref(), tree).is_ok() {
            return Err("target settings leaked".into());
        }
        let settings = LspSettings::for_worktree(id.as_ref(), tree)?.settings;
        let project = tree.read_text_file("package.json")?;
        Ok(Some(zed::serde_json::json!({
            "html":{"scope":settings,"project":project,"validate":false},
            "executable":"blocked"
        })))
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
