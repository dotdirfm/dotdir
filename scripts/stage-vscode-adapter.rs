//! Assemble exactly the same program as the desktop distribution.
#[allow(dead_code)]
#[path = "../extensions/embedded/vscode-adapter/vscode_bundle.rs"]
mod adapter;
fn main() -> std::io::Result<()> {
    let dir = std::env::args_os().nth(1).expect("output directory");
    adapter::stage(std::path::Path::new(&dir))
}
