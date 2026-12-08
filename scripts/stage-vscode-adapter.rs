//! Assemble the VS Code Compatibility package from the committed build output.
use std::path::Path;

fn main() -> std::io::Result<()> {
    let dir = std::env::args_os().nth(1).expect("output directory");
    let root = Path::new("extensions/marketplace/vscode-adapter");
    std::fs::create_dir_all(&dir)?;
    std::fs::copy(root.join("dist/adapter.mjs"), Path::new(&dir).join("adapter.mjs"))?;
    std::fs::copy(root.join("extension.yaml"), Path::new(&dir).join("extension.yaml"))?;
    Ok(())
}
