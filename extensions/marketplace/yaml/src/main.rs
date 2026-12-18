#[macro_use(tr_static)]
extern crate dotdir_i18n;
use dotdir_i18n::tr;
dotdir_i18n::catalog!("ru", "zh-CN");

mod schema_server;

use anyhow::{Result, bail, ensure};
use std::{env, ffi::OsStr, path::PathBuf};
use tower_lsp::{LspService, Server};

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    ensure!(
        args.next().as_deref() == Some(OsStr::new(dotdir_language_protocol::PROTOCOL)),
        "Unsupported DotDir protocol"
    );
    let command = args.next();
    let arg = args.next();
    ensure!(args.next().is_none(), "Unexpected arguments");
    match command.as_deref().and_then(OsStr::to_str) {
        Some("describe") if arg.is_none() => {
            serde_json::to_writer(
                std::io::stdout().lock(),
                &serde_json::json!({
                    "id": "dotdirfm.yaml",
                    "version": env!("CARGO_PKG_VERSION"),
                    "protocol": 1,
                    "languages": ["yaml"],
                    "capabilities": ["language"]
                }),
            )?;
            Ok(())
        }
        Some("serve") => serve(arg.map(PathBuf::from)),
        Some("serve-schema") => serve_schema(arg.map(PathBuf::from)),
        _ => bail!("Unknown YAML language service command"),
    }
}

fn serve(root: Option<PathBuf>) -> Result<()> {
    ensure!(
        root.is_none(),
        "YAML language services support local projects only"
    );
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let store = dotdir_schema_store::Store::default();
        let (service, socket) = LspService::new(move |client| {
            let backend = rlsp_yaml::server::Backend::new(client);
            if let Some(value) = store.catalog_value()
                && let Some(catalog) = rlsp_yaml::schema::parse_schemastore_catalog(&value)
            {
                backend.seed_schemastore_catalog(catalog);
            }
            backend
        });
        Server::new(tokio::io::stdin(), tokio::io::stdout(), socket)
            .serve(service)
            .await;
        Ok::<_, anyhow::Error>(())
    })
}

fn serve_schema(root: Option<PathBuf>) -> Result<()> {
    ensure!(
        root.is_none(),
        "YAML language services support local projects only"
    );
    schema_server::serve()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_describe_and_rejects_remote_roots() {
        let root = serve(Some(PathBuf::from("archive://workspace")))
            .unwrap_err()
            .to_string();
        assert!(root.contains("local projects only"), "{root}");
    }
}
