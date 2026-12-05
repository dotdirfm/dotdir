use std::{
    io::Write,
    process::{Command, Stdio},
};
fn run(flag: &str, body: &[u8]) -> std::process::Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_dotdir-astro"))
        .arg(flag)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(body).unwrap();
    child.wait_with_output().unwrap()
}
#[test]
fn rejects_unknown_protocol_and_malformed_input() {
    assert!(!run("--dotdir-project-v2", b"").status.success());
    assert!(!run("--dotdir-project-v1", b"{}").status.success());
}
#[test]
fn bracketed_route_preserves_unicode_and_metadata() {
    let source =
        "---\nimport Card from './Card.astro';\nconst title='😀';\n---\n<Card title={title}/>";
    let out = run(
        "--dotdir-project-v1",
        &serde_json::to_vec(&("[...path].astro", source)).unwrap(),
    );
    assert!(out.status.success());
    let (docs, metadata): (
        Vec<dotdir_core::projection::Output>,
        dotdir_core::projection::Metadata,
    ) = serde_json::from_slice(&out.stdout).unwrap();
    assert!(docs[0].text.contains("😀"));
    assert!(metadata.component.is_some());
    assert!(
        metadata
            .imports
            .iter()
            .any(|r| &docs[0].text[r.clone()] == "./Card.astro")
    );
}
