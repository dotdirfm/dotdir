use std::io::BufRead;
// Keep the VS Code bridge outside the source control wire protocol.
#[derive(serde::Deserialize)]
#[serde(untagged)]
enum Message {
    Repository(dotdir_git::Request),
    Adapter {
        #[serde(rename = "Extension")]
        request: (Option<std::path::PathBuf>, bool, serde_json::Value),
    },
}
fn main() -> anyhow::Result<()> {
    anyhow::ensure!(
        std::env::args().nth(1).as_deref() == Some("--dotdir-v1"),
        "Expected provider protocol v1"
    );
    let mut input = std::io::stdin().lock();
    while !input.fill_buf()?.is_empty() {
        let req = dotdir_provider_api::recv(&mut input)?;
        let result: dotdir_git::Response = match req {
            Message::Repository(req) => dotdir_git::dispatch(req),
            Message::Adapter {
                request: (folder, trusted, params),
            } => dotdir_git::extension_request(folder.as_deref(), trusted, &params),
        }
        .map_err(|e| format!("{e:#}"));
        dotdir_provider_api::send(std::io::stdout(), &result)?;
    }
    Ok(())
}
