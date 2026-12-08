// Build-time assembly shared by packaging and the standalone integration checks.
pub(crate) const API_VERSION: &str = include_str!("vscode-version.txt").trim_ascii();
pub(crate) const HOST: &str = concat!(
    include_str!("start.mjs"),
    "\n",
    "const compatibilityVersion = `",
    include_str!("vscode-version.txt"),
    "`.trim();\n",
    include_str!("vscode_memento.mjs"),
    "\n",
    include_str!("vscode_configuration.mjs"),
    "\n",
    include_str!("vscode_fs.mjs"),
    "\n",
    include_str!("extension_icons.mjs"),
    "\n",
    include_str!("vscode_prompts.mjs"),
    "\n",
    include_str!("hierarchy.mjs"),
    "\n",
    include_str!("vscode_language.mjs"),
    "\n",
    include_str!("provider_commands.mjs"),
    "\n",
    include_str!("extension_commands.mjs"),
    "\n",
    include_str!("extension_documents.mjs"),
    "\n",
    include_str!("extension_trees.mjs"),
    "\n",
    include_str!("timeline.mjs"),
    "\n",
    include_str!("file_decorations.mjs"),
    "\n",
    include_str!("extension_transfers.mjs"),
    "\n",
    include_str!("extension_status.mjs"),
    "\n",
    include_str!("extension_window.mjs"),
    "\n",
    include_str!("extension_tasks.mjs"),
    "\n",
    include_str!("extension_scm.mjs"),
    "\n",
    include_str!("extension_accounts.mjs"),
    "\n",
    include_str!("extension_webviews.mjs"),
    "\n",
    include_str!("extension_custom.mjs"),
    "\n",
    include_str!("vscode_git.mjs"),
    "\n",
    include_str!("chat.mjs"),
    "\n",
    include_str!("models.mjs"),
    "\n",
    include_str!("command_providers.mjs"),
    include_str!("vscode_host.mjs"),
    "\n",
    include_str!("vscode_transport.mjs")
);

#[cfg(test)]
pub(crate) fn setup(host: &str) -> &str {
    host.strip_suffix(include_str!("vscode_transport.mjs"))
        .expect("production host transport")
}

#[allow(dead_code)]
pub(crate) fn stage(dir: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("adapter.mjs"), HOST)?;
    std::fs::write(dir.join("extension.yaml"), include_bytes!("extension.yaml"))
}
