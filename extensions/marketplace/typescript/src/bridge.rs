// Multiplex read-only filesystem requests on the existing private LSP pipes.
// The reader must keep delivering filesystem replies even while tsrs is busy.
use dotdir_language_protocol::{read_message, write_message};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{self, Read},
    path::{Component, Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, SystemTime},
};
use tsrs_vfs::{Entries, FS, FileInfo, FileMode};

struct Input(mpsc::Receiver<Vec<u8>>, io::Cursor<Vec<u8>>);
impl Read for Input {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            let n = self.1.read(buf)?;
            if n != 0 {
                return Ok(n);
            }
            let Ok(frame) = self.0.recv() else {
                return Ok(0);
            };
            self.1 = io::Cursor::new(frame);
        }
    }
}
#[derive(Clone)]
struct Output(Arc<Mutex<Box<dyn tsrs_lsp::Writer>>>);
impl tsrs_lsp::Writer for Output {
    fn write(&mut self, msg: &tsrs_lsproto::Message) -> Result<(), tsrs_lsproto::Error> {
        self.0.lock().unwrap().write(msg)
    }
}
struct Bridge {
    root: PathBuf,
    output: Output,
    next: AtomicU64,
    pending: Mutex<HashMap<String, mpsc::Sender<Value>>>,
}
pub(super) fn connect(
    root: PathBuf,
) -> (
    Box<dyn tsrs_lsp::Reader>,
    Box<dyn tsrs_lsp::Writer>,
    Arc<dyn FS>,
) {
    let output = Output(Arc::new(Mutex::new(tsrs_lsp::to_writer(io::stdout()))));
    let fs = Arc::new(Bridge {
        root,
        output: output.clone(),
        next: AtomicU64::new(0),
        pending: Mutex::default(),
    });
    let reader = fs.clone();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut input = io::stdin().lock();
        while let Ok(mut message) = read_message(&mut input) {
            if let Some(id) = message["id"].as_str().filter(|id| id.starts_with("vfs/")) {
                if let Some(reply) = reader.pending.lock().unwrap().remove(id) {
                    let _ = reply.send(message["result"].take());
                }
                continue;
            }
            let mut frame = Vec::new();
            if write_message(&mut frame, &message).is_err() || tx.send(frame).is_err() {
                break;
            }
        }
        reader.pending.lock().unwrap().clear();
    });
    (
        tsrs_lsp::to_reader(Input(rx, io::Cursor::default())),
        Box::new(output),
        fs,
    )
}
impl Bridge {
    fn ask(&self, operation: &str, path: &str) -> Value {
        let Ok(relative) = Path::new(path).strip_prefix(&self.root) else {
            return Value::Null;
        };
        if relative
            .components()
            .any(|c| !matches!(c, Component::Normal(_)))
        {
            return Value::Null;
        }
        let path = relative
            .iter()
            .map(|p| p.to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        let id = format!("vfs/{}", self.next.fetch_add(1, Ordering::Relaxed));
        let (tx, rx) = mpsc::channel();
        self.pending.lock().unwrap().insert(id.clone(), tx);
        let sent = {
            let _frame = self.output.0.lock().unwrap();
            write_message(
                &mut io::stdout().lock(),
                &json!({"jsonrpc":"2.0","id":id,"method":"dotdir/archiveFile","params":{"path":path,"operation":operation}}),
            )
        };
        let result = sent
            .ok()
            .and_then(|_| rx.recv_timeout(Duration::from_secs(15)).ok());
        self.pending.lock().unwrap().remove(&id);
        result.unwrap_or_default()
    }
}
impl FS for Bridge {
    fn use_case_sensitive_file_names(&self) -> bool {
        true
    }
    fn file_exists(&self, p: &str) -> bool {
        self.ask("fileExists", p) == true
    }
    fn directory_exists(&self, p: &str) -> bool {
        self.ask("directoryExists", p) == true
    }
    fn read_file(&self, p: &str) -> Option<String> {
        self.ask("readFile", p).as_str().map(str::to_owned)
    }
    fn realpath(&self, p: &str) -> String {
        p.into()
    }
    fn stat(&self, p: &str) -> Option<FileInfo> {
        let mode = if self.directory_exists(p) {
            FileMode::Dir
        } else if self.file_exists(p) {
            FileMode::None
        } else {
            return None;
        };
        Some(FileInfo {
            name: Path::new(p).file_name()?.to_str()?.into(),
            size: 0,
            mode,
            mod_time: None,
        })
    }
    fn get_accessible_entries(&self, p: &str) -> Entries {
        let mut v = self.ask("getAccessibleEntries", p);
        Entries {
            files: serde_json::from_value(v["files"].take()).unwrap_or_default(),
            directories: serde_json::from_value(v["directories"].take()).unwrap_or_default(),
            symlinks: None,
        }
    }
    fn write_file(&self, _: &str, _: &str) -> Result<(), String> {
        Err(tr_static!("bridge-write-file-read-only-workspace").into())
    }
    fn append_file(&self, _: &str, _: &str) -> Result<(), String> {
        Err(tr_static!("bridge-append-file-read-only-workspace").into())
    }
    fn remove(&self, _: &str) -> Result<(), String> {
        Err(tr_static!("bridge-remove-read-only-workspace").into())
    }
    fn chtimes(&self, _: &str, _: SystemTime, _: SystemTime) -> Result<(), String> {
        Err(tr_static!("bridge-chtimes-read-only-workspace").into())
    }
}
