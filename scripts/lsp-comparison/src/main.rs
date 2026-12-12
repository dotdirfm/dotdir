use serde_json::{Value, json};
use std::time::Instant;

const URI: &str = "file:///tmp/dotdir-completion-probe.cpp";
fn server() -> (&'static str, &'static [&'static str]) {
    if std::env::args().nth(1).as_deref() == Some("clangd") {
        (
            "clangd",
            &[
                "--log=error",
                "--background-index=false",
                "--enable-config=false",
                "-j=1",
            ],
        )
    } else {
        ("python3", &["-S", "peer.py"])
    }
}
fn validate(result: Value) {
    if let Some(items) = result.as_array() {
        assert_eq!(items.len(), 32);
    } else {
        let items = result["items"].as_array().unwrap();
        assert!(
            items
                .iter()
                .any(|i| i["label"].as_str().unwrap().contains("number")),
            "{result}"
        );
    }
}
fn open() -> Value {
    json!({"textDocument":{"uri":URI,"version":1,"languageId":"cpp","text":"struct Foo { int number; };"}})
}
fn edit(version: u64) -> Value {
    json!({"textDocument":{"uri":URI,"version":version},"contentChanges":[{"text":format!("struct Foo {{ int number; }};\nvoid f(Foo f) {{ f.num; }} // {version}")}]})
}
fn completion() -> Value {
    json!({"textDocument":{"uri":URI},"position":{"line":1,"character":21}})
}

fn report(startup: u128, mut samples: Vec<u128>) {
    samples.sort_unstable();
    println!("{startup} {} {}", samples[249], samples[474]);
}

#[cfg(feature = "current")]
fn main() {
    use dotdir_lsp_client::{Session, Setup, notification, request, response};
    use std::{process::Command, sync::mpsc::channel, time::Duration};
    let start = Instant::now();
    let (program, args) = server();
    let mut command = Command::new(program);
    command.args(args);
    let (tx, rx) = channel();
    let (events, input) = channel();
    let setup = Setup::new(events, Ok, Err);
    let mut session = Session::start(command, None, tx, rx, setup).unwrap();
    let send = |msg| session.send(msg).unwrap();
    let receive = |id| loop {
        let mut msg = input.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        if msg["method"] == "dotdir/probe" {
            send(response(&msg["id"], msg["params"].clone()).unwrap());
        } else if msg.get("id").is_some() {
            assert_eq!(msg["id"], id);
            break msg["result"].take();
        }
    };
    send(request(1, "initialize", json!({"capabilities":{}})));
    assert!(receive(1)["capabilities"].is_object());
    let startup = start.elapsed().as_micros();
    send(notification("initialized", json!({})));
    send(notification("textDocument/didOpen", open()));
    let mut samples = Vec::new();
    for version in 2..502 {
        let now = Instant::now();
        send(notification("textDocument/didChange", edit(version)));
        send(request(version, "textDocument/completion", completion()));
        validate(receive(version));
        samples.push(now.elapsed().as_micros());
    }
    send(request(502, "shutdown", Value::Null));
    assert!(receive(502).is_null());
    session.exit().unwrap();
    assert!(
        session
            .wait_timeout(Duration::from_secs(3))
            .unwrap()
            .unwrap()
            .success()
    );
    report(startup, samples);
}

#[cfg(feature = "candidate")]
fn main() {
    use async_lsp::{
        MainLoop,
        lsp_types::{notification::Notification, request::Request},
        router::Router,
    };
    use async_process::{Command, Stdio};
    use futures_lite::future;
    macro_rules! request {
        ($name:ident,$method:literal) => {
            enum $name {}
            impl Request for $name {
                type Params = Value;
                type Result = Value;
                const METHOD: &'static str = $method;
            }
        };
    }
    macro_rules! notification {
        ($name:ident,$method:literal) => {
            enum $name {}
            impl Notification for $name {
                type Params = Value;
                const METHOD: &'static str = $method;
            }
        };
    }
    request!(Init, "initialize");
    request!(Probe, "dotdir/probe");
    request!(Complete, "textDocument/completion");
    request!(Shutdown, "shutdown");
    notification!(Ready, "initialized");
    notification!(Open, "textDocument/didOpen");
    notification!(Change, "textDocument/didChange");
    notification!(Exit, "exit");
    let start = Instant::now();
    future::block_on(async {
        let (driver, client) = MainLoop::new_client(|_| {
            let mut router: Router<()> = Router::new(());
            router.request::<Probe, _>(|_, params| async move { Ok(params) });
            router.unhandled_notification(|_, _| std::ops::ControlFlow::Continue(()));
            router
        });
        let (program, args) = server();
        let mut child = Command::new(program)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let io = driver.run_buffered(child.stdout.take().unwrap(), child.stdin.take().unwrap());
        let workload = async {
            let init = client
                .request::<Init>(json!({"capabilities":{}}))
                .await
                .unwrap();
            assert!(init["capabilities"].is_object());
            let startup = start.elapsed().as_micros();
            client.notify::<Ready>(json!({})).unwrap();
            client.notify::<Open>(open()).unwrap();
            let mut samples = Vec::new();
            for version in 2..502 {
                let now = Instant::now();
                client.notify::<Change>(edit(version)).unwrap();
                let result = client.request::<Complete>(completion()).await.unwrap();
                validate(result);
                samples.push(now.elapsed().as_micros());
            }
            assert!(
                client
                    .request::<Shutdown>(Value::Null)
                    .await
                    .unwrap()
                    .is_null()
            );
            client.notify::<Exit>(Value::Null).unwrap();
            assert!(child.status().await.unwrap().success());
            report(startup, samples);
        };
        // The peer checks the exit notification and closes stdout.
        let _ = future::zip(io, workload).await;
    });
}
