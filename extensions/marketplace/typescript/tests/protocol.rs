use serde_json::Value;
use std::process::{Command, Output};

fn call(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dotdir-typescript"))
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn describes_projected_documents_and_rejects_incompatible_hosts() {
    let output = call(&["--dotdir-v1", "describe"]);
    assert!(output.status.success());
    let info: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(info["id"], "dotdirfm.typescript");
    assert_eq!(info["protocol"], 1);
    assert!(
        info["capabilities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "projectedDocuments")
    );
    assert!(!call(&["--dotdir-v2", "serve"]).status.success());
}

#[test]
fn serves_only_its_own_declarations() {
    let list = call(&["--dotdir-v1", "list-libraries"]);
    assert!(list.status.success());
    let files: Vec<Value> = serde_json::from_slice(&list.stdout).unwrap();
    let es5 = files.iter().find(|v| v["name"] == "lib.es5.d.ts").unwrap();
    let source = call(&["--dotdir-v1", "read-library", "lib.es5.d.ts"]);
    assert!(source.status.success());
    assert_eq!(es5["size"], source.stdout.len());
    assert!(
        String::from_utf8(source.stdout)
            .unwrap()
            .contains("toFixed(")
    );
    for name in ["../lib.es5.d.ts", "missing.d.ts", "..\\lib.es5.d.ts"] {
        let result = call(&["--dotdir-v1", "read-library", name]);
        assert!(!result.status.success());
        assert!(result.stdout.is_empty());
    }
}
