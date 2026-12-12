use serde_json::Value;
use std::process::{Command, Output};

fn call(args: &[&str], env: &[(&str, &str)]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dotdir-rust"))
        .args(args)
        .envs(env.iter().copied())
        .output()
        .unwrap()
}

#[test]
fn describes_the_native_language_service() {
    let output = call(&["--dotdir-v1", "describe"], &[]);
    assert!(output.status.success());
    let info: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(info["id"], "dotdirfm.rust");
    assert_eq!(info["protocol"], 1);
    assert_eq!(info["languages"], serde_json::json!(["rust"]));
    assert_eq!(info["capabilities"], serde_json::json!(["language"]));
}

#[test]
fn rejects_archives_and_incompatible_hosts() {
    let root = std::env::temp_dir();
    let output = call(&["--dotdir-v1", "serve", root.to_str().unwrap()], &[]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("local projects only"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(!call(&["--dotdir-v2", "serve"], &[]).status.success());
}

#[test]
fn reports_a_missing_analyzer() {
    let temp = tempfile::tempdir().unwrap();
    let missing = temp.path().join("rust-analyzer");
    let output = call(
        &["--dotdir-v1", "serve"],
        &[("DOTDIR_NATIVE_EXECUTABLE", missing.to_str().unwrap())],
    );
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("rust-analyzer was not found"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
