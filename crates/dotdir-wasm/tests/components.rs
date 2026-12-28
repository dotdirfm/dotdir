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

#[test]
#[ignore = "scripts/test-components.py builds marketplace components and a grant probe"]
fn marketplace_components_use_the_worker_protocol() -> Result<()> {
    use dotdir_provider_api::component::HostRequest;
    let cases: Vec<serde_json::Value> =
        serde_json::from_slice(&std::fs::read(std::env::var("DOTDIR_MATRIX")?)?)?;
    for case in cases {
        let binary = case["binary"].as_str().unwrap();
        let reply = request(
            serde_json::from_value(case["world"].clone())?,
            &std::fs::read(case["module"].as_str().unwrap())?,
            Operation::LanguageServer {
                id: case["id"].as_str().unwrap().into(),
                binary: binary.into(),
                settings: json!({}),
            },
            &Cancellation::default(),
        )?;
        let Reply::Server { command, args, .. } = reply else {
            panic!("missing server")
        };
        assert_eq!(command, binary);
        assert_eq!(json!(args), case["args"]);
    }
    let guest = std::fs::read(std::env::var("DOTDIR_TEST_ZED_GRANTS")?)?;
    for locator in ["direct", "built"] {
        let config = json!({"request":"locator","locator":locator,"task":{"command":"built.dll","label":"test"}});
        let Reply::Debug {
            command,
            configuration,
            ..
        } = request(
            World::Zed,
            &guest,
            Operation::Debug {
                adapter: "probe".into(),
                binary: "probe".into(),
                config,
            },
            &Cancellation::default(),
        )?
        else {
            anyhow::bail!("missing debug plan")
        };
        assert_eq!(command, "probe");
        assert_eq!(configuration["program"], format!("{locator}.dll"));
        if locator == "built" {
            assert_eq!(configuration["args"], json!(["custom"]));
        }
    }
    let slash = |id: &str, complete: bool, args: Vec<String>| {
        request(
            World::Zed,
            &guest,
            Operation::Arguments {
                spec: dotdir_provider_api::component::ArgumentSpec {
                    description: "Insert city".into(),
                    tooltip: "City".into(),
                    required: true,
                },
                id: id.into(),
                args,
                complete,
            },
            &Cancellation::default(),
        )
    };
    let args = || vec!["東京".into(), "San José".into()];
    assert!(
        matches!(slash("city",true,args())?,Reply::Suggestions{items} if items[0].label=="Insert city" && items[0].text=="東京 San José" && items[0].run)
    );
    assert!(
        matches!(slash("city",false,args())?,Reply::Output{text,sections} if text=="東京|San José" && sections[0].label=="City" && text[sections[0].range.clone()]==text)
    );
    assert!(matches!(slash("city",true,vec![])?,Reply::Suggestions{items} if items.is_empty()));
    assert!(slash("city", false, vec![]).is_err());
    assert!(slash("split", false, args()).is_err());
    assert!(
        slash("error", false, args())
            .unwrap_err()
            .to_string()
            .contains("guest rejected input")
    );
    let module = STANDARD.encode(guest);
    use dotdir_provider_api::component::{LabelInput, LabelTarget};
    for (target, expected) in [
        (LabelTarget::Symbols, "é"),
        (LabelTarget::Completions, "é: red"),
    ] {
        let op = Operation::Labels {
            id: "probe".into(),
            target,
            items: vec![LabelInput {
                label: "é".into(),
                kind: Some(10),
                detail: None,
                label_details: None,
                insert_text_format: None,
            }],
        };
        let Reply::Labels { items } = request(
            World::Zed,
            &STANDARD.decode(&module)?,
            op,
            &Cancellation::default(),
        )?
        else {
            panic!("missing labels")
        };
        let label = items[0].as_ref().unwrap();
        assert_eq!(label.display().unwrap(), expected);
        assert_eq!(label.filter, 0..2);
    }
    let probe = |approved: bool, operation: Operation| -> Result<_> {
        let mut worker = Worker::start(
            Path::new(env!("CARGO_BIN_EXE_dotdir-component")),
            "component",
        )?
        .with_callback(move |root, value| {
            ensure!(root.is_none(), "unexpected root");
            match serde_json::from_value(value)? {
                HostRequest::Release {repository,tag} if approved && repository=="example/server" && tag.as_deref().is_none_or(|t|t=="v1.2.3")=>Ok(json!({"version":"v1.2.3","assets":[{"name":"server.cjs","download_url":"https://github.com/example/server/releases/download/v1.2.3/server.cjs"}]})),
                HostRequest::Npm {package,version} if approved && package=="@example/server" && version.as_deref().is_none_or(|v|v=="1.2.3")=>Ok(json!("1.2.3")),
                HostRequest::NodePath if approved=>Ok(json!("/approved/node")),
                HostRequest::NodeVersion{executable} if approved && executable=="/approved/node"=>Ok(json!("22.15.0")),
                HostRequest::ReadText { path } if path == "package.json" => Ok(json!("fixture")),
                HostRequest::Artifact { url, path }
                    if approved
                        && url == "https://github.com/example/server/releases/download/v1.2.3/server.cjs"
                        && path == "server.cjs" =>
                {
                    Ok(json!(null))
                }
                _ => anyhow::bail!("denied"),
            }
        });
        worker.request::<Result<Reply, String>>(
            &Request {
                world: World::Zed,
                module: module.clone(),
                operation,
            },
            Duration::from_secs(30),
            &Cancellation::default(),
        )
    };
    for initialization in [true, false] {
        let op = Operation::Additional {
            id: "probe".into(),
            target: "html".into(),
            initialization,
            settings: json!({"root":"a"}),
        };
        let Ok(Reply::Configuration {
            settings: Some(result),
        }) = probe(false, op)?
        else {
            panic!("missing peer settings")
        };
        if initialization {
            assert_eq!(result["target"], "html");
        } else {
            assert_eq!(result["html"]["project"], "fixture");
            assert_eq!(result["html"]["scope"]["root"], "a");
        }
    }
    let plan = || Operation::LanguageServer {
        id: "probe".into(),
        binary: "fixture".into(),
        settings: json!({}),
    };
    let Reply::Server { command, args, .. } = probe(true, plan())?.map_err(anyhow::Error::msg)?
    else {
        panic!("missing approved tool plan")
    };
    assert_eq!(command, "/approved/node");
    assert_eq!(args, ["node_modules/@example/server/cli.js", "--stdio"]);
    assert!(probe(false, plan())?.is_err());
    let own = || Operation::Configuration {
        id: "probe".into(),
        settings: json!({"scope":"local"}),
    };
    assert!(
        matches!(probe(true,own())?, Ok(Reply::Configuration { settings: Some(value) })
        if value == json!({"project":"fixture","settings":{"scope":"local"}}))
    );
    assert!(probe(false, own())?.is_err());
    Ok(())
}

#[test]
#[ignore = "set DOTDIR_TEST_ZED_DAP to the pinned zed_csharp component"]
fn upstream_debug_adapter_plans_and_rejections() -> Result<()> {
    let bytes = std::fs::read(std::env::var("DOTDIR_TEST_ZED_DAP")?)?;
    let plan = |config, stop: &Cancellation| {
        request(
            World::Zed,
            &bytes,
            Operation::Debug {
                adapter: "netcoredbg".into(),
                binary: "netcoredbg".into(),
                config,
            },
            stop,
        )
    };
    let stop = Cancellation::default();
    for config in [
        json!({"request":"launch","program":"Demo.dll","args":["debug"],"stopOnEntry":true}),
        json!({"request":"attach","processId":42}),
    ] {
        let Reply::Debug {
            command,
            args,
            request,
            configuration,
        } = plan(config.clone(), &stop)?
        else {
            anyhow::bail!("expected plan")
        };
        assert_eq!(command, "netcoredbg");
        assert_eq!(args, ["--interpreter=vscode"]);
        assert_eq!(request, config["request"]);
        assert_eq!(configuration["program"], config["program"]);
        assert_eq!(configuration["processId"], config["processId"]);
    }
    assert!(plan(json!({"request":"attach","processId":0}), &stop).is_err());
    assert!(plan(json!({"request":"locator","locator":"dotnet","task":{"label":"demo","command":"dotnet","args":["run"],"cwd":"/project"}}),&stop).is_err());
    stop.cancel();
    assert!(plan(json!({"request":"launch","program":"Demo.dll"}), &stop).is_err());
    Ok(())
}
