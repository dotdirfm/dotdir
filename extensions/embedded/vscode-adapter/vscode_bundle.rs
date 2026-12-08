// The desktop and signed packages consume the same checked-in esbuild output.
pub(crate) const API_VERSION: &str = include_str!("vscode-version.txt").trim_ascii();
pub(crate) const HOST: &str = include_str!("dist/adapter.mjs");

#[cfg(test)]
pub(crate) fn setup(host: &str) -> &str {
    host.strip_suffix("startTransport();\n")
        .expect("production host entry point")
}

#[allow(dead_code)]
pub(crate) fn stage(dir: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join("adapter.mjs"), HOST)?;
    std::fs::write(dir.join("extension.yaml"), include_bytes!("extension.yaml"))
}
