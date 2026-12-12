use anyhow::{Result, bail, ensure};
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
                    "id": "dotdirfm.toml",
                    "version": env!("CARGO_PKG_VERSION"),
                    "protocol": 1,
                    "languages": ["toml"],
                    "capabilities": ["language"]
                }),
            )?;
            Ok(())
        }
        Some("serve") => serve(arg.map(PathBuf::from)),
        _ => bail!("Unknown TOML language service command"),
    }
}

fn serve(root: Option<PathBuf>) -> Result<()> {
    ensure!(
        root.is_none(),
        "TOML language services support local projects only"
    );
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    runtime.block_on(async {
        let server = taplo_lsp::create_server();
        let world =
            taplo_lsp::create_world(taplo_common::environment::native::NativeEnvironment::new());
        server
            .listen_stdio(world, futures_util::stream::pending())
            .await?;
        Ok::<_, anyhow::Error>(())
    })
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
