use anyhow::{Result, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use dotdir_provider_api::{
    Cancellation, Worker,
    component::{Operation, Reply, Request, World},
};
use serde_json::json;
use std::{path::Path, time::Duration};

fn request(world: World, bytes: &[u8], operation: Operation, stop: &Cancellation) -> Result<Reply> {
    let mut worker = Worker::start(
        Path::new(env!("CARGO_BIN_EXE_dotdir-component")),
        "component",
    )?;
    worker
        .request::<Result<Reply, String>>(
            &Request {
                world,
                module: STANDARD.encode(bytes),
                operation,
            },
            Duration::from_secs(30),
            stop,
        )?
        .map_err(anyhow::Error::msg)
}
fn command(id: &str) -> Operation {
    Operation::Command {
        id: id.into(),
        settings: json!({"example.greeting":"Hello from a DotDir component"}),
    }
}
fn server(binary: &str) -> Operation {
    Operation::LanguageServer {
        id: "vscode-html-language-server".into(),
        binary: binary.into(),
        settings: json!({}),
    }
}

#[test]
fn rejects_modules_unversioned_guests_and_unknown_imports() -> Result<()> {
    let run = |world, wat: &str| {
        request(
            world,
            &wat::parse_str(wat).unwrap(),
            command("greet"),
            &Cancellation::default(),
        )
        .unwrap_err()
        .to_string()
    };
    assert!(run(World::DotDir, "(module)").contains("Expected a WebAssembly component"));
    assert!(run(World::Zed, "(component)").contains("Missing Zed API version"));
    assert!(run(World::DotDir, "(component)").contains("Expected DotDir actions v1"));
    assert!(
        run(World::DotDir, r#"(component (import "shell" (func)))"#)
            .contains("Unsupported component import")
    );
    assert!(serde_json::from_str::<World>(r#""zed@9.0.0""#).is_err());
    Ok(())
}

#[test]
#[ignore = "scripts/test-components.py builds both WASIp2 guests"]
fn both_worlds_share_the_supervisor() -> Result<()> {
    let dotdir = std::fs::read(std::env::var("DOTDIR_TEST_DOTDIR_COMPONENT")?)?;
    let mut zed = std::fs::read(std::env::var("DOTDIR_TEST_ZED_COMPONENT")?)?;
    let run = |id| {
        request(
            World::DotDir,
            &dotdir,
            command(id),
            &Cancellation::default(),
        )
    };
    assert!(matches!(run("greet")?, Reply::Message{text} if text=="Hello from a DotDir component"));
    assert!(run("trap").unwrap_err().to_string().contains("unreachable"));
    let stop = Cancellation::default();
    let cancel = stop.clone();
    let handle = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        cancel.cancel();
    });
    let err = request(World::DotDir, &dotdir, command("spin"), &stop).unwrap_err();
    handle.join().unwrap();
    ensure!(err.to_string().contains("cancelled"), "{err}");
    // Restart after a trap and a killed worker must start with a clean store.
    assert!(matches!(run("greet")?, Reply::Message { .. }));
    let name = "vscode-html-language-server";
    for (world, module) in [(World::DotDir, &dotdir), (World::Zed, &zed)] {
        let reply = request(world, module, server(name), &Cancellation::default())?;
        let Reply::Server {
            command,
            args,
            options,
        } = reply
        else {
            panic!("expected a server")
        };
        assert_eq!(command, name);
        assert_eq!(args, ["--stdio"]);
        if world == World::Zed {
            assert_eq!(options, Some(json!({"provideFormatter":true})));
        }
    }
    // Without an approved executable the upstream HTML extension tries to
    // install its own server. Filesystem and package download APIs must trap.
    let denied = request(
        World::Zed,
        &zed,
        server("different"),
        &Cancellation::default(),
    )
    .unwrap_err();
    ensure!(denied.to_string().contains("unknown import"), "{denied}");
    let marker = b"zed:api-version";
    let at = zed.windows(marker.len()).position(|v| v == marker).unwrap() + marker.len();
    zed[at + 3] = 9;
    assert!(
        request(World::Zed, &zed, server(name), &Cancellation::default())
            .unwrap_err()
            .to_string()
            .contains("Unsupported or repeated")
    );
    Ok(())
}
