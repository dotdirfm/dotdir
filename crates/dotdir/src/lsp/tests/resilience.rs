//! Deterministic stdio peer tests for request routing, server requests,
//! delayed replies, disconnects, document sync and save/open/close
//! negotiation.
//!
//! These tests need Node.js and are opt-in:
//! `cargo test -p dotdir lsp::tests::resilience -- --ignored`.
use super::*;

const TIMEOUT: Duration = Duration::from_secs(5);

fn start(mode: &'static str) -> (tempfile::TempDir, LanguageServers, Rc<Buffer>) {
    start_with(mode, "line 0\nline 1\n")
}

fn start_with(mode: &'static str, text: &str) -> (tempfile::TempDir, LanguageServers, Rc<Buffer>) {
    let (temp, root, node, script) = fixture();
    let mut servers = servers_for(&root);
    let path = root.join("main.fixture");
    fs::write(&path, text).unwrap();
    let buffer = attach(&mut servers, &root, &node, &script, mode, 1, &path, text);
    (temp, servers, buffer)
}

fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf, PathBuf) {
    let node = crate::node_runtime::resolve(None, &[]).expect("Node.js 22.15 or newer is required");
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let script = root.join("lsp-peer.cjs");
    fs::write(
        &script,
        include_str!("../../../tests/fixtures/lsp-peer.cjs"),
    )
    .unwrap();
    (temp, root, node, script)
}

fn servers_for(root: &Path) -> LanguageServers {
    LanguageServers::new(root.join("profile"), ExtensionLogs::default(), |_| {})
}

fn attach(
    servers: &mut LanguageServers,
    root: &Path,
    node: &Path,
    script: &Path,
    mode: &'static str,
    id: u64,
    path: &Path,
    text: &str,
) -> Rc<Buffer> {
    attach_as(
        servers,
        root,
        node,
        script,
        "fixture-peer",
        mode,
        id,
        path,
        text,
    )
}

fn attach_as(
    servers: &mut LanguageServers,
    root: &Path,
    node: &Path,
    script: &Path,
    registration: &str,
    mode: &'static str,
    id: u64,
    path: &Path,
    text: &str,
) -> Rc<Buffer> {
    let project = Project {
        trusted: true,
        root: root.to_owned(),
        detached: None,
    };
    let node = node.to_owned();
    let script = script.to_owned();
    let marker = root.join("peer-exit");
    let launch = move || Launch {
        protocol: Protocol::Standard,
        name: "fake-peer".into(),
        script: None,
        command: Box::new(move |_| {
            let mut command = Command::new(&node);
            command.arg(&script).arg(mode).arg(&marker);
            Ok(command)
        }),
        options: json!({}),
        uri_aliases: Default::default(),
    };
    servers
        .attach_bundled(
            Registration {
                id: registration,
                restricted_mode: true,
                projected: false,
            },
            None,
            project,
            id,
            path,
            Rope::from(text),
            "fixture",
            launch,
        )
        .expect("fake peer buffer")
}

fn report(buffer: &Rc<Buffer>) -> anyhow::Result<async_channel::Receiver<Result<Value>>> {
    buffer.request("fake/report", json!({}))
}

fn reported(receiver: async_channel::Receiver<Result<Value>>) -> Vec<Value> {
    receive(receiver).expect("peer report")["events"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn hover(buffer: &Rc<Buffer>, line: u32) -> anyhow::Result<async_channel::Receiver<Result<Value>>> {
    buffer.request(
        "textDocument/hover",
        json!({
            "textDocument": {"uri": buffer.uri()},
            "position": {"line": line, "character": 0}
        }),
    )
}

fn receive(receiver: async_channel::Receiver<Result<Value>>) -> Result<Value, ()> {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        match receiver.try_recv() {
            Ok(value) => return value.map_err(|_| ()),
            Err(async_channel::TryRecvError::Empty) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return Err(()),
        }
    }
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn fake_peer_routes_reordered_responses_by_request_id() {
    let (_temp, _servers, buffer) = start("reorder");
    // The peer answers the second request first; each reply must still reach
    // the request that produced it.
    let first = hover(&buffer, 0).unwrap();
    let second = hover(&buffer, 1).unwrap();
    let first = receive(first).expect("first reply");
    let second = receive(second).expect("second reply");
    assert_eq!(first["contents"]["value"], "line-0");
    assert_eq!(second["contents"]["value"], "line-1");
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn fake_peer_receives_answers_to_server_requests() {
    let (_temp, _servers, buffer) = start("server-request");
    // The peer asks for configuration after `initialized` and only answers
    // hovers once the client has replied.
    let reply = receive(hover(&buffer, 0).unwrap()).expect("hover reply");
    let value = reply["contents"]["value"].as_str().expect("hover text");
    let config = value.strip_prefix("config-").expect("configuration reply");
    let values: Value = serde_json::from_str(config).unwrap();
    assert_eq!(values.as_array().map(Vec::len), Some(1));
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn fake_peer_delayed_replies_are_not_dropped() {
    let (_temp, _servers, buffer) = start("delay");
    let started = Instant::now();
    let reply = receive(hover(&buffer, 0).unwrap()).expect("delayed reply");
    assert_eq!(reply["contents"]["value"], "line-0");
    assert!(started.elapsed() >= Duration::from_millis(200));
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn fake_peer_disconnect_closes_pending_replies() {
    let (_temp, _servers, buffer) = start("disconnect");
    let pending = hover(&buffer, 0);
    let failed = pending
        .map(|receiver| receive(receiver).is_err())
        .unwrap_or(true);
    assert!(failed, "disconnect must close the pending reply");
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn fake_peer_incremental_sync_preserves_utf16_and_crlf() {
    let (_temp, _servers, buffer) = start_with("incremental", "a\r\n😀b");
    buffer.change(Rope::from("a\r\n😀c"));
    let events = reported(report(&buffer).unwrap());
    let open = events
        .iter()
        .find(|event| event["method"] == "textDocument/didOpen")
        .expect("didOpen");
    assert_eq!(open["params"]["textDocument"]["text"], "a\r\n😀b");
    let change = events
        .iter()
        .find(|event| event["method"] == "textDocument/didChange")
        .expect("didChange");
    let edits = change["params"]["contentChanges"].as_array().unwrap();
    assert_eq!(edits.len(), 1);
    assert_eq!(
        edits[0]["range"]["start"],
        json!({"line": 1, "character": 2})
    );
    assert_eq!(edits[0]["range"]["end"], json!({"line": 1, "character": 3}));
    assert_eq!(edits[0]["text"], "c");
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn fake_peer_full_sync_sends_the_whole_document() {
    let (_temp, _servers, buffer) = start_with("full", "a");
    buffer.change(Rope::from("b😀"));
    let events = reported(report(&buffer).unwrap());
    let change = events
        .iter()
        .find(|event| event["method"] == "textDocument/didChange")
        .expect("didChange");
    let edits = change["params"]["contentChanges"].as_array().unwrap();
    assert_eq!(edits.len(), 1);
    assert!(edits[0].get("range").is_none());
    assert_eq!(edits[0]["text"], "b😀");
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn fake_peer_close_reports_did_close() {
    let (_temp, root, node, script) = fixture();
    let mut servers = servers_for(&root);
    let path = root.join("main.fixture");
    fs::write(&path, "text").unwrap();
    let buffer = attach(
        &mut servers,
        &root,
        &node,
        &script,
        "close",
        1,
        &path,
        "text",
    );
    // Report through another document: closing `buffer` cancels its own
    // pending queries, and this peer releases reports on any didClose.
    let other = root.join("other.fixture");
    fs::write(&other, "other").unwrap();
    let reporter = attach(
        &mut servers,
        &root,
        &node,
        &script,
        "close",
        2,
        &other,
        "other",
    );
    let report = report(&reporter).unwrap();
    buffer.close();
    let events = reported(report);
    assert!(
        events
            .iter()
            .any(|event| event["method"] == "textDocument/didClose")
    );
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn fake_peer_respects_disabled_save_notifications() {
    let (_temp, _servers, buffer) = start("no-save");
    buffer.save();
    let events = reported(report(&buffer).unwrap());
    assert!(
        !events
            .iter()
            .any(|event| event["method"] == "textDocument/didSave")
    );
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn fake_peer_save_includes_text_when_requested() {
    let (_temp, _servers, buffer) = start_with("save-text", "saved text");
    buffer.save();
    let events = reported(report(&buffer).unwrap());
    let save = events
        .iter()
        .find(|event| event["method"] == "textDocument/didSave")
        .expect("didSave");
    assert_eq!(save["params"]["text"], "saved text");
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn fake_peer_without_open_close_skips_did_open() {
    let (_temp, _servers, buffer) = start("no-open-close");
    buffer.save();
    let events = reported(report(&buffer).unwrap());
    assert!(
        !events
            .iter()
            .any(|event| event["method"] == "textDocument/didOpen")
    );
    assert!(
        events
            .iter()
            .any(|event| event["method"] == "textDocument/didSave")
    );
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn fake_peer_replaces_an_older_view_of_the_same_uri() {
    let (_temp, root, node, script) = fixture();
    let mut servers = servers_for(&root);
    let path = root.join("main.fixture");
    fs::write(&path, "first").unwrap();
    let first = attach(
        &mut servers,
        &root,
        &node,
        &script,
        "incremental",
        1,
        &path,
        "first",
    );
    let second = attach(
        &mut servers,
        &root,
        &node,
        &script,
        "incremental",
        2,
        &path,
        "second",
    );
    let events = reported(report(&second).unwrap());
    let opens = events
        .iter()
        .filter(|event| event["method"] == "textDocument/didOpen")
        .collect::<Vec<_>>();
    assert_eq!(opens.len(), 2);
    assert_eq!(opens[0]["params"]["textDocument"]["text"], "first");
    assert_eq!(opens[1]["params"]["textDocument"]["text"], "second");
    let close = events
        .iter()
        .position(|event| event["method"] == "textDocument/didClose")
        .expect("didClose");
    let second_open = events
        .iter()
        .position(|event| {
            event["method"] == "textDocument/didOpen"
                && event["params"]["textDocument"]["text"] == "second"
        })
        .expect("second didOpen");
    assert!(close < second_open);
    drop(first);
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn fake_peer_cancels_requests_for_a_closed_document() {
    let (_temp, root, node, script) = fixture();
    let mut servers = servers_for(&root);
    let path = root.join("main.fixture");
    fs::write(&path, "text").unwrap();
    let first = attach(
        &mut servers,
        &root,
        &node,
        &script,
        "cancel",
        1,
        &path,
        "text",
    );
    let other = root.join("other.fixture");
    fs::write(&other, "other").unwrap();
    let second = attach(
        &mut servers,
        &root,
        &node,
        &script,
        "cancel",
        2,
        &other,
        "other",
    );
    // The peer holds this reply until it is cancelled or the request times out.
    let pending = hover(&first, 0).unwrap();
    first.close();
    // The report is processed after the close; by then the server must have
    // cancelled the query and dropped its reply channel.
    let events = reported(report(&second).unwrap());
    assert!(
        events
            .iter()
            .any(|event| event["method"] == "$/cancelRequest")
    );
    assert!(matches!(
        pending.try_recv(),
        Err(async_channel::TryRecvError::Closed)
    ));
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn fake_peer_reconnects_after_the_server_exits() {
    let (_temp, root, node, script) = fixture();
    let mut servers = servers_for(&root);
    let path = root.join("main.fixture");
    fs::write(&path, "text").unwrap();
    let first = attach(
        &mut servers,
        &root,
        &node,
        &script,
        "disconnect",
        1,
        &path,
        "text",
    );
    let connection = first.connection.clone();
    let deadline = Instant::now() + TIMEOUT;
    while connection.running() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!connection.running(), "fixture peer should exit");
    let other = root.join("other.fixture");
    fs::write(&other, "other").unwrap();
    let second = attach(
        &mut servers,
        &root,
        &node,
        &script,
        "echo",
        2,
        &other,
        "other",
    );
    let reply = receive(hover(&second, 0).unwrap()).expect("reconnected reply");
    assert_eq!(reply["contents"]["value"], "line-0");
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn fake_peer_exits_when_the_session_is_stopped() {
    let (_temp, root, node, script) = fixture();
    let mut servers = servers_for(&root);
    let path = root.join("main.fixture");
    fs::write(&path, "text").unwrap();
    let buffer = attach(
        &mut servers,
        &root,
        &node,
        &script,
        "echo",
        1,
        &path,
        "text",
    );
    receive(hover(&buffer, 0).unwrap()).expect("initialized reply");
    let connection = buffer.connection.clone();
    buffer.close();
    connection.stop();
    let marker = root.join("peer-exit");
    let deadline = Instant::now() + TIMEOUT;
    while !marker.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(marker.exists(), "peer should exit after shutdown");
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn fake_peer_ignores_unknown_response_ids() {
    let (_temp, _servers, buffer) = start("stray");
    // The peer sends an unsolicited response before each real reply. The
    // unknown ID must not disturb the request that is actually pending.
    for line in [0, 1] {
        let reply = receive(hover(&buffer, line).unwrap()).expect("hover reply");
        assert_eq!(reply["contents"]["value"], format!("line-{line}"));
    }
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn fake_peer_late_reply_after_close_is_ignored() {
    let (_temp, root, node, script) = fixture();
    let mut servers = servers_for(&root);
    let path = root.join("main.fixture");
    fs::write(&path, "text").unwrap();
    let first = attach(
        &mut servers,
        &root,
        &node,
        &script,
        "delay",
        1,
        &path,
        "text",
    );
    let other = root.join("other.fixture");
    fs::write(&other, "other").unwrap();
    let second = attach(
        &mut servers,
        &root,
        &node,
        &script,
        "delay",
        2,
        &other,
        "other",
    );
    let pending = hover(&first, 0).unwrap();
    first.close();
    // Closing cancels the pending reply immediately.
    assert!(receive(pending).is_err());
    // Let the delayed response arrive for the now-unknown request ID.
    std::thread::sleep(Duration::from_millis(350));
    let reply = receive(hover(&second, 1).unwrap()).expect("session still works");
    assert_eq!(reply["contents"]["value"], "line-1");
}

#[test]
#[ignore = "requires Node.js 22.15 or newer"]
fn orderly_shutdown_rejects_pending_requests() {
    let (_temp, root, node, script) = fixture();
    let mut servers = servers_for(&root);
    let path = root.join("main.fixture");
    fs::write(&path, "text").unwrap();
    let buffer = attach(
        &mut servers,
        &root,
        &node,
        &script,
        "cancel",
        1,
        &path,
        "text",
    );
    receive(report(&buffer).unwrap()).expect("initialized");
    let pending = hover(&buffer, 0).unwrap();
    let connection = buffer.connection.clone();
    connection.stop();
    assert!(receive(pending).is_err(), "shutdown drops pending replies");
    let marker = root.join("peer-exit");
    let deadline = Instant::now() + TIMEOUT;
    while !marker.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(marker.exists(), "peer exits after shutdown");
}
