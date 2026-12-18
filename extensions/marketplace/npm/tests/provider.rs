//! Exercise the real child process, protocol framing and HTTP client without
//! consulting the developer's credentials or contacting external registries.
use dotdir_language_protocol::{PROTOCOL, read_message, write_message};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};
use url::Url;

const TIMEOUT: Duration = Duration::from_secs(8);
struct Peer {
    child: Child,
    inbox: mpsc::Receiver<Value>,
    diagnostics: Vec<Value>,
}
impl Drop for Peer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Peer {
    fn new(root: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_dotdir-npm"))
            .args([PROTOCOL, "serve"])
            .env_remove("npm_config_registry")
            .env_remove("NPM_CONFIG_REGISTRY")
            .env("NPM_CONFIG_USERCONFIG", root.join("user.npmrc"))
            .env("TEST_TOKEN", "secret-token")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let (tx, inbox) = mpsc::channel();
        thread::spawn(move || {
            while let Ok(message) = read_message(&mut output) {
                if tx.send(message).is_err() {
                    break;
                }
            }
        });
        let mut peer = Self {
            child,
            inbox,
            diagnostics: vec![],
        };
        let capabilities = peer.request(
            "initialize",
            json!({"rootUri":Url::from_directory_path(root).unwrap().as_str()}),
        );
        assert_eq!(capabilities["capabilities"]["inlayHintProvider"], true);
        peer
    }
    fn send(&mut self, msg: Value) {
        write_message(self.child.stdin.as_mut().unwrap(), &msg).unwrap()
    }
    fn request(&mut self, method: &str, params: Value) -> Value {
        self.send(json!({"jsonrpc":"2.0","id":"request","method":method,"params":params}));
        loop {
            let reply = self
                .inbox
                .recv_timeout(TIMEOUT)
                .expect("reply from extension");
            if reply["method"] == "workspace/inlayHint/refresh" {
                self.send(json!({"jsonrpc":"2.0","id":reply["id"],"result":null}));
            } else if reply["method"] == "textDocument/publishDiagnostics" {
                self.diagnostics.push(reply["params"].clone());
            } else if reply["id"] == "request" {
                return reply["result"].clone();
            }
        }
    }
    fn open(&mut self, uri: &str, text: &str) {
        self.send(json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"text":text,"version":7}}}))
    }
}

fn registry(name: &'static str, private: bool) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        let mut seen = vec![];
        listener.set_nonblocking(true).unwrap();
        let deadline = std::time::Instant::now() + TIMEOUT;
        while seen.len() < 2 {
            assert!(
                std::time::Instant::now() < deadline,
                "missing requests for {name}"
            );
            let stream = match listener.accept() {
                Ok((s, _)) => s,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                    continue;
                }
                Err(e) => panic!("{e}"),
            };
            stream.set_nonblocking(false).unwrap();
            let mut stream = BufReader::new(stream);
            stream.get_mut().set_read_timeout(Some(TIMEOUT)).unwrap();
            let mut request = String::new();
            stream.read_line(&mut request).unwrap();
            let mut length = 0;
            let mut token = false;
            loop {
                let mut line = String::new();
                assert!(stream.read_line(&mut line).unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                let (header, value) = line.trim().split_once(':').unwrap();
                if header.eq_ignore_ascii_case("content-length") {
                    length = value.trim().parse().unwrap()
                }
                if header.eq_ignore_ascii_case("authorization") {
                    assert_eq!(value.trim(), "Bearer secret-token");
                    token = true;
                }
            }
            assert_eq!(private, token);
            let payload = if request.starts_with("GET ") {
                assert_eq!(
                    request.trim(),
                    format!("GET /repo/{} HTTP/1.1", name.replace('/', "%2F"))
                );
                seen.push("GET");
                json!({
                    "dist-tags":{"latest":"2.0.0","beta":"3.0.0-beta.1"},
                    "time":{"1.2.0":"2026-01-03T00:00:00Z"},
                    "versions":{
                        "1.0.0":{},"1.1.0":{"deprecated":"retired"},"1.2.0":{},
                        "1.3.0":{},"2.0.0":{},"3.0.0-beta.1":{}
                    }
                })
            } else {
                assert_eq!(
                    request.trim(),
                    "POST /repo/-/npm/v1/security/advisories/bulk HTTP/1.1"
                );
                let mut body = vec![0; length];
                stream.read_exact(&mut body).unwrap();
                let body: Value = serde_json::from_slice(&body).unwrap();
                seen.push("POST");
                if private {
                    assert_eq!(body, json!({(name):["1.2.0"]}));
                    json!({})
                } else {
                    assert_eq!(body, json!({(name):["1.0.0","1.2.0"]}));
                    json!({(name):[{
                        "title":"Test advisory","url":"https://example.test/1",
                        "severity":"high","vulnerable_versions":"<1.1.0"
                    }]})
                }
            }
            .to_string();
            write!(stream.get_mut(),"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",payload.len(),payload).unwrap();
        }
        seen.sort();
        assert_eq!(seen, ["GET", "POST"]);
    });
    (format!("{addr}/repo/"), handle)
}

#[test]
fn scoped_completion_audit_hints_and_versioned_fixes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let (a, public) = registry("demo", false);
    let (b, private) = registry("@team/core", true);
    fs::write(
        root.join(".npmrc"),
        format!("registry=http://{a}\n@team:registry=http://{b}\n"),
    )
    .unwrap();
    fs::write(
        root.join("user.npmrc"),
        format!("//{b}:_authToken=${{TEST_TOKEN}}\n"),
    )
    .unwrap();
    fs::create_dir_all(root.join("node_modules/demo")).unwrap();
    fs::write(
        root.join("node_modules/demo/package.json"),
        r#"{"version":"1.0.0"}"#,
    )
    .unwrap();
    fs::write(root.join("package-lock.json"),r#"{"packages":{"node_modules/demo":{"version":"1.2.0"},"node_modules/@team/core":{"version":"1.2.0"}}}"#).unwrap();
    let mut peer = Peer::new(root);
    let package = Url::from_file_path(root.join("package.json")).unwrap();
    let uri = package.as_str();
    let doc = json!({"uri":uri});
    let source = "{\"dependencies\":{\n\"demo\":\"^1.0.0\",\n\"@team/core\":\"~1.2.0\"\n}}";
    peer.open(uri, source);
    let cursor = json!({"line":1,"character":9});
    let target = json!({"textDocument":doc,"position":cursor});
    let completions = peer.request("textDocument/completion", target.clone());
    let list = completions.as_array().unwrap();
    assert!(
        list.iter()
            .any(|i| i["label"] == "^1.2.0" && i["detail"] == "2026-01-03")
    );
    assert!(list.iter().any(|i| i["label"] == "beta"));
    assert!(
        list.iter()
            .any(|i| i["label"] == "^1.1.0" && i["deprecated"] == true)
    );
    let private_options = peer.request(
        "textDocument/completion",
        json!({"textDocument":doc,"position":{"line":2,"character":15}}),
    );
    assert!(
        private_options
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["label"] == "~1.2.0")
    );
    let range = json!({"start":cursor,"end":cursor});
    let mut actions = Value::Null;
    for _ in 0..50 {
        actions = peer.request(
            "textDocument/codeAction",
            json!({"textDocument":doc,"range":range}),
        );
        if actions[0]["isPreferred"] == true {
            break;
        }
        thread::sleep(Duration::from_millis(40));
    }
    let fix = &actions[0]["edit"]["documentChanges"][0];
    assert_eq!(fix["textDocument"]["version"], 7, "{actions}");
    assert_eq!(fix["edits"][0]["newText"], "^1.2.0");
    assert_eq!(fix["edits"][0]["range"]["start"]["character"], 8);
    assert!(actions.as_array().unwrap().iter().any(|i| i["title"]
        == match dotdir_i18n::locale() {
            "ru" => "Обновить все совместимые зависимости",
            "zh-CN" => "更新所有兼容的依赖项",
            _ => "Update all compatible dependencies",
        }));
    let diag = &peer.diagnostics.last().unwrap()["diagnostics"];
    assert_eq!(diag.as_array().unwrap().len(), 1);
    assert_eq!(diag[0]["code"], "vulnerability");
    assert!(
        diag[0]["message"]
            .as_str()
            .unwrap()
            .contains(match dotdir_i18n::locale() {
                "ru" => "установлен",
                "zh-CN" => "已安装",
                _ => "installed",
            })
    );
    let hints = peer.request(
        "textDocument/inlayHint",
        json!({"textDocument":doc,"range":{"start":cursor,"end":{"line":3,"character":0}}}),
    );
    assert!(
        hints[0]["label"]
            .as_str()
            .unwrap()
            .contains(match dotdir_i18n::locale() {
                "ru" => "уязвимая версия → 1.2.0",
                "zh-CN" => "存在漏洞 → 1.2.0",
                _ => "vulnerable → 1.2.0",
            })
    );
    let hover = peer.request("textDocument/hover", target);
    assert!(
        hover["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("https://example.test/1")
    );

    let yaml = Url::from_file_path(root.join("pnpm-workspace.yaml")).unwrap();
    peer.open(
        yaml.as_str(),
        "catalog:\n  demo: '^1' # stay\ncatalogs:\n  next:\n    '@team/core': \"~1\"\n",
    );
    for (line, col, expected) in [(1, 9, "^1.2.0"), (4, 19, "~1.2.0")] {
        let result = peer.request(
            "textDocument/completion",
            json!({"textDocument":{"uri":yaml.as_str()},"position":{"line":line,"character":col}}),
        );
        let item = result
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["label"] == expected)
            .unwrap();
        assert_eq!(item["textEdit"]["range"]["start"]["character"], col);
        assert_eq!(item["textEdit"]["range"]["end"]["character"], col + 2);
    }
    public.join().unwrap();
    private.join().unwrap();
    assert!(!root.join("package.json").exists());
}

#[test]
fn offline_changes_use_current_snapshot_without_network_or_stale_edits() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    fs::write(
        root.join(".npmrc"),
        format!("registry=http://{}/", listener.local_addr().unwrap()),
    )
    .unwrap();
    fs::write(
        root.join("package-lock.json"),
        r#"{"dependencies":{"demo":{"version":"1.0.0"}}}"#,
    )
    .unwrap();
    let mut peer = Peer::new(root);
    peer.send(json!({"jsonrpc":"2.0","method":"workspace/didChangeConfiguration","params":{"settings":{"registry":false}}}));
    let package = Url::from_file_path(root.join("package.json")).unwrap();
    let uri = package.as_str();
    peer.open(uri, r#"{"dependencies":{"demo":"2.0.0"}}"#);
    peer.send(json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{"textDocument":{"uri":uri,"version":8},"contentChanges":[{"text":"{\"dependencies\":{\"demo\":\"^1.0.0\"}}"}]}}));
    let p = json!({"line":0,"character":26});
    let target = json!({"textDocument":{"uri":uri},"range":{"start":p,"end":p}});
    let mut actions = Value::Null;
    for _ in 0..50 {
        actions = peer.request("textDocument/codeAction", target.clone());
        if !actions[0].is_null() {
            break;
        }
        thread::sleep(Duration::from_millis(40));
    }
    assert_eq!(
        actions[0]["title"],
        match dotdir_i18n::locale() {
            "ru" => "Закрепить версию demo → 1.0.0",
            "zh-CN" => "固定版本 demo → 1.0.0",
            _ => "Pin demo → 1.0.0",
        }
    );
    assert_eq!(
        actions[0]["edit"]["documentChanges"][0]["textDocument"]["version"],
        8
    );
    assert_eq!(peer.diagnostics.last().unwrap()["diagnostics"], json!([]));
    peer.send(json!({"jsonrpc":"2.0","method":"textDocument/didClose","params":{"textDocument":{"uri":uri}}}));
    assert!(peer.request("textDocument/codeAction", target).is_null());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn catalog_aliases_remain_intact_and_offline_hints_are_configurable() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(
        tmp.path().join("pnpm-workspace.yaml"),
        "catalog:\n  demo: ^1.0.0\n",
    )
    .unwrap();
    fs::write(
        tmp.path().join("pnpm-lock.yaml"),
        "importers:\n  .:\n    dependencies:\n      demo: 1.5.0\n",
    )
    .unwrap();
    let uri = Url::from_file_path(tmp.path().join("package.json")).unwrap();
    let mut peer = Peer::new(tmp.path());
    peer.send(json!({"jsonrpc":"2.0","method":"workspace/didChangeConfiguration","params":{"settings":{"registry":false,"inlayHints":"off"}}}));
    peer.open(uri.as_str(), r#"{"dependencies":{"demo":"catalog:"}}"#);
    let params = json!({"textDocument":{"uri":uri.as_str()},"range":{"start":{"line":0,"character":0},"end":{"line":1,"character":0}},"position":{"line":0,"character":25}});
    let mut hover = Value::Null;
    for _ in 0..50 {
        hover = peer.request("textDocument/hover", params.clone());
        if !hover.is_null() {
            break;
        }
        thread::sleep(Duration::from_millis(40));
    }
    assert!(
        hover["contents"]["value"]
            .as_str()
            .unwrap()
            .contains(match dotdir_i18n::locale() {
                "ru" => "Зафиксировано: 1.5.0",
                "zh-CN" => "已锁定 1.5.0",
                _ => "Locked 1.5.0",
            })
    );
    assert_eq!(
        peer.request("textDocument/codeAction", params.clone()),
        json!([])
    );
    assert_eq!(peer.request("textDocument/inlayHint", params), json!([]));
}
