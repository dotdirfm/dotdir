use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    path::Path,
};
fn main() -> Result<()> {
    ensure!(
        std::env::args().nth(1).as_deref() == Some("--dotdir-view-v1"),
        "Expected viewer protocol v1"
    );
    let path = std::env::args_os().nth(2).context("Missing file")?;
    let request: Value = serde_json::from_reader(std::io::stdin().take(1024 * 1024))?;
    let page = request["page"].as_u64().unwrap_or(0) as usize;
    let response = view(Path::new(&path), page, &request)?;
    std::io::stdout().write_all(&serde_json::to_vec(&response)?)?;
    Ok(())
}

#[test]
fn rejects_missing_file() {
    assert!(view(Path::new("missing-viewer-fixture/file"), 0, &json!({})).is_err());
}
