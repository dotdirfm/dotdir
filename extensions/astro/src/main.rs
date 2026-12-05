use dotdir_core::projection::Provider;
use std::io::{Read, Write};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().nth(1).as_deref() != Some("--dotdir-project-v1") {
        return Err("Expected --dotdir-project-v1".into());
    }
    let mut input = Vec::new();
    std::io::stdin()
        .take(52 * 1024 * 1024 + 1)
        .read_to_end(&mut input)?;
    if input.len() > 52 * 1024 * 1024 {
        return Err("Request too large".into());
    }
    let (name, text): (String, String) = serde_json::from_slice(&input)?;
    let result = dotdir_astro::Astro.project_with_metadata(std::path::Path::new(&name), &text)?;
    let bytes = serde_json::to_vec(&result)?;
    if bytes.len() > 64 * 1024 * 1024 {
        return Err("Projection too large".into());
    }
    std::io::stdout().write_all(&bytes)?;
    Ok(())
}
