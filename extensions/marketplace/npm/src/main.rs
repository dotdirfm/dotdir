#[macro_use(tr_static)]
extern crate dotdir_i18n;
use dotdir_i18n::tr;
dotdir_i18n::catalog!("ru", "zh-CN");

mod advisory;
mod features;
mod network;
mod project;
mod registry;
mod server;

use anyhow::{Result, bail, ensure};
use dotdir_language_protocol::PROTOCOL;
use serde_json::json;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    ensure!(
        args.next().as_deref() == Some(PROTOCOL),
        "Unsupported DotDir protocol"
    );
    let command = args.next();
    ensure!(args.next().is_none(), "Local projects only");
    match command.as_deref() {
        Some("describe") => serde_json::to_writer(
            std::io::stdout().lock(),
            &json!({
                "id":"dotdirfm.npm","version":env!("CARGO_PKG_VERSION"),"protocol":1,
                "languages":["json","yaml"],"capabilities":["language"]
            }),
        )?,
        Some("serve") => server::run()?,
        _ => bail!("Unknown npm language service command"),
    }
    Ok(())
}
