// Shared by the desktop binary and the standalone Node integration checks.
// Each host stays a self-contained script. Only language sessions need LSP.
pub(crate) const API_VERSION: &str = include_str!("vscode-version.txt").trim_ascii();
macro_rules! host {
    ($($extra:literal),*) => {
        concat!(
            "const compatibilityVersion = `", include_str!("vscode-version.txt"), "`.trim();\n",
            include_str!("vscode_memento.mjs"), "\n",
            include_str!("vscode_configuration.mjs"), "\n",
            include_str!("vscode_fs.mjs"), "\n",
            include_str!("extension_icons.mjs"), "\n", include_str!("vscode_prompts.mjs"), "\n",
            $(include_str!($extra), "\n",)*
            include_str!("provider_commands.mjs"), "\n",
            include_str!("extension_commands.mjs"), "\n",
            include_str!("extension_documents.mjs"), "\n",
            include_str!("extension_trees.mjs"), "\n",
            include_str!("timeline.mjs"), "\n",
            include_str!("file_decorations.mjs"), "\n",
            include_str!("extension_transfers.mjs"), "\n",
            include_str!("extension_status.mjs"), "\n", include_str!("extension_window.mjs"), "\n",
            include_str!("extension_tasks.mjs"), "\n",
            include_str!("extension_scm.mjs"), "\n",
            include_str!("extension_accounts.mjs"), "\n",
            include_str!("extension_webviews.mjs"), "\n",
            include_str!("extension_custom.mjs"), "\n",
            include_str!("vscode_git.mjs"), "\n",
            include_str!("chat.mjs"), "\n",
            include_str!("models.mjs"), "\n",
            include_str!("vscode_host.mjs"), "\n",
            include_str!("vscode_transport.mjs")
        )
    }
}
pub(crate) const HOST: &str = host!();
pub(crate) const LANGUAGE_HOST: &str = host!("hierarchy.mjs", "vscode_language.mjs");

#[cfg(test)]
pub(crate) fn setup(host: &str) -> &str {
    host.strip_suffix(include_str!("vscode_transport.mjs"))
        .expect("production host transport")
}
