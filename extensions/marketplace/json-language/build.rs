// The optional provider embeds the guest in the signed executable. No
// workspace path, downloaded native code or sidecar is loaded at runtime.
use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=syntax");
    println!("cargo:rerun-if-changed=../../../Cargo.lock");
    if env::var_os("CARGO_FEATURE_WASM").is_none() {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let status = Command::new(env::var_os("CARGO").unwrap())
        .args([
            "build",
            "--locked",
            "--release",
            "--target",
            "wasm32-unknown-unknown",
            "--manifest-path",
            "syntax/Cargo.toml",
            "--target-dir",
        ])
        .arg(&out)
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .status()
        .expect("Build JSON syntax guest");
    assert!(
        status.success(),
        "Install wasm32-unknown-unknown with rustup target add wasm32-unknown-unknown"
    );
}
