#[macro_use(tr_static)]
extern crate dotdir_i18n;
dotdir_i18n::catalog!("ru", "zh-CN");

mod bridge;
use anyhow::{Context as _, Result, bail, ensure};
use std::{io, sync::Arc, time::Duration};
use tsrs_core::context::Context;
use tsrs_vfs::FS;
use tsrs_vfs::{bundled, osvfs};

fn serve(root: Option<std::path::PathBuf>) -> anyhow::Result<()> {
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

fn library(name: &str) -> Result<&'static str> {
    ensure!(
        name.ends_with(".d.ts") && !name.contains(['/', '\\']),
        "Invalid declaration name"
    );
    bundled::embedded_file(&format!("{}/{name}", bundled::lib_path()))
        .context("Unknown TypeScript declaration")
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    ensure!(
        args.next().as_deref() == Some(std::ffi::OsStr::new(dotdir_language_protocol::PROTOCOL)),
        "Unsupported DotDir protocol"
    );
    let command = args.next();
    let arg = args.next();
    ensure!(args.next().is_none(), "Unexpected arguments");
    match command.as_deref().and_then(|a| a.to_str()) {
        Some("describe") if arg.is_none() => {
            serde_json::to_writer(
                io::stdout().lock(),
                &serde_json::json!({
                    "id":"dotdirfm.typescript",
                    "version":env!("CARGO_PKG_VERSION"),
                    "protocol":1,
                    "languages":["javascript","javascriptreact","typescript","typescriptreact"],
                    "capabilities":["projectedDocuments","readOnlyWorkspace","standardLibraries"]
                }),
            )?;
            Ok(())
        }
        Some("serve") => serve(arg.map(Into::into)),
        Some("list-libraries") if arg.is_none() => {
            let mut files = vec![];
            for name in bundled::wrap_fs(osvfs::fs())
                .get_accessible_entries(&bundled::lib_path())
                .files
            {
                let size = library(&name)?.len();
                files.push(serde_json::json!({"name":name,"size":size}));
            }
            serde_json::to_writer(io::stdout().lock(), &files)?;
            Ok(())
        }
        Some("read-library") => {
            use io::Write;
            let name = arg
                .as_deref()
                .and_then(|a| a.to_str())
                .context("Expected declaration name")?;
            io::stdout().lock().write_all(library(name)?.as_bytes())?;
            Ok(())
        }
        _ => bail!("Unknown TypeScript server command"),
    }
}
