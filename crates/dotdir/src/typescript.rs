use std::{io, sync::Arc, time::Duration};
use tsrs_core::context::Context;
use tsrs_vfs::{bundled, osvfs};

pub const ID: &str = "dotdir.typescript";

pub fn language(path: &std::path::Path) -> Option<&'static str> {
    match crate::vscode::language_id(path) {
        id @ ("typescript" | "typescriptreact" | "javascript" | "javascriptreact") => Some(id),
        _ => None,
    }
}

pub fn launch(executable: std::path::PathBuf) -> crate::lsp::Launch {
    crate::lsp::Launch {
        name: "TypeScript (bundled)".into(),
        script: None,
        command: Box::new(move || {
            let mut command = crate::vscode::background_command(&executable);
            command.args(["--language-server", "typescript"]);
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
pub fn serve() -> anyhow::Result<()> {
    let server = tsrs_lsp::new_server(tsrs_lsp::ServerOptions {
        in_: tsrs_lsp::to_reader(io::stdin()),
        out: tsrs_lsp::to_writer(io::stdout()),
        err: Box::new(io::stderr()),
        cwd: osvfs::getwd().map_err(|error| anyhow::anyhow!("{error}"))?,
        fs: Some(Arc::new(bundled::wrap_fs(osvfs::fs()))),
        default_library_path: bundled::default_lib_path(),
        typings_location: osvfs::get_global_typings_cache_location(),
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
