use std::io::BufRead;
fn main() -> anyhow::Result<()> {
    anyhow::ensure!(
        std::env::args().nth(1).as_deref() == Some("--dotdir-v1"),
        "Expected provider protocol v1"
    );
    let mut input = std::io::stdin().lock();
    while !input.fill_buf()?.is_empty() {
        let req = dotdir_provider_api::recv(&mut input)?;
        let result: dotdir_git::Response = dotdir_git::dispatch(req).map_err(|e| format!("{e:#}"));
        dotdir_provider_api::send(std::io::stdout(), &result)?;
    }
    Ok(())
}
