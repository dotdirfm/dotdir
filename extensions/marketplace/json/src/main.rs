use anyhow::{Context as _, Result, bail, ensure};
use std::{env, ffi::OsStr, path::PathBuf};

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
                    "id": "dotdirfm.json",
                    "version": env!("CARGO_PKG_VERSION"),
                    "protocol": 1,
                    "languages": ["json5"],
                    "capabilities": ["language"]
                }),
            )?;
            Ok(())
        }
        Some("serve") => serve(arg.map(PathBuf::from)),
        _ => bail!("Unknown JSON language service command"),
    }
}

fn serve(root: Option<PathBuf>) -> Result<()> {
    ensure!(
        root.is_none(),
        "JSON language services support local projects only"
    );
    let loader = tabnas_lsp::loaders::fleet();
    let mut entry = tabnas_lsp::Registry::bundled()
        .entries
        .iter()
        .find(|entry| entry.name == "@tabnas/json5")
        .cloned()
        .context("The JSON5 grammar is unavailable")?;
    entry.enabled = Some(true);
    entry.language_id = Some("json5".into());
    entry.extensions = vec![".json5".into()];
    let mut config = tabnas_lsp::Config::new(loader.clone().into_make_instance());
    config.entries = vec![entry];
    config.server_name = "DotDir JSON5".into();
    let shutdown =
        tabnas_lsp::server::serve(config).map_err(|error| anyhow::anyhow!(error.to_string()))?;
    ensure!(shutdown, "JSON5 language server closed without a shutdown");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_remote_roots() {
        let root = serve(Some(PathBuf::from("archive://workspace")))
            .unwrap_err()
            .to_string();
        assert!(root.contains("local projects only"), "{root}");
    }
}
