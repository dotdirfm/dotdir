//! Run the production host fixtures without linking the desktop application.
const HOST: &str = include_str!("../extensions/marketplace/vscode-adapter/dist/adapter.mjs");
const API_VERSION: &str =
    include_str!("../extensions/marketplace/vscode-adapter/vscode-version.txt").trim_ascii();

fn setup(host: &str) -> &str {
    host.strip_suffix("startTransport();\n")
        .expect("production host entry point")
}

#[test]
fn production_hosts() {
    use std::{fs, process::Command};
    let dir = std::env::temp_dir().join(format!("dotdir-host-tests-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    for (name, language, host) in [("command", "0", HOST), ("language", "1", HOST)] {
        let script = dir.join(format!("{name}.mjs"));
        fs::write(&script, host).unwrap();
        assert!(
            Command::new("node")
                .arg("--check")
                .arg(&script)
                .status()
                .unwrap()
                .success()
        );
        let incompatible = Command::new("node")
            .env("DOTDIR_SERVICE_PROTOCOL", "999")
            .env("DOTDIR_VSCODE_LANGUAGE", language)
            .arg(&script)
            .output()
            .unwrap();
        assert!(!incompatible.status.success());
        assert!(
            String::from_utf8_lossy(&incompatible.stderr)
                .contains("Incompatible DotDir host service protocol")
        );
        for fixture in [
            include_str!("../crates/dotdir/tests/fixtures/editor-events.mjs"),
            &include_str!("../crates/dotdir/tests/fixtures/api-audit.mjs").replace(
                "// Additional host probes",
                include_str!("../crates/dotdir/tests/fixtures/audit-services.mjs"),
            ),
        ] {
            fs::write(&script, format!("{}\n{fixture}", setup(host))).unwrap();
            let status = Command::new("node")
                .env("DOTDIR_SERVICE_PROTOCOL", "1")
                .env("DOTDIR_VSCODE_LANGUAGE", language)
                .env("DOTDIR_INTERACTIVE_SERVICES", "1")
                .env("EXPECTED_VERSION", API_VERSION)
                .env("AUDIT_HOST", name)
                .arg(&script)
                .status()
                .unwrap();
            assert!(status.success(), "{name} host fixture failed");
        }
    }
    fs::remove_dir_all(dir).unwrap();
}
