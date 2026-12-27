//! Shared private extension state. Serialize snapshots, commits and notifications
//! so a newly activated host cannot miss a concurrent write.
use crate::{
    extension_window::{Endpoint, Peer},
    state_db::StateDb,
};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
};

struct Subscription {
    path: PathBuf,
    owner: String,
    peer: Peer,
}
static CLIENTS: LazyLock<Mutex<Vec<Subscription>>> = LazyLock::new(Default::default);

fn rows(db: &rusqlite::Connection, owner: &str) -> Result<Value> {
    let mut stmt = db.prepare(
        "SELECT scope,key,value FROM extension_state WHERE extension=? ORDER BY scope,key",
    )?;
    let mut result = Vec::new();
    let mut rows = stmt.query([owner])?;
    while let Some(row) = rows.next()? {
        result.push(json!([
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            serde_json::from_str::<Value>(&row.get::<_, String>(2)?)?
        ]));
    }
    Ok(Value::Array(result))
}

fn update(
    db: &rusqlite::Connection,
    owner: &str,
    scope: &str,
    key: &str,
    value: Option<&Value>,
) -> Result<()> {
    ensure!(
        scope == "global" || scope.starts_with("workspace:"),
        "Invalid storage scope"
    );
    if let Some(value) = value {
        db.execute("INSERT INTO extension_state(extension,scope,key,value) VALUES(?,?,?,?) ON CONFLICT(extension,scope,key) DO UPDATE SET value=excluded.value",rusqlite::params![owner,scope,key,value.to_string()])?;
    } else {
        db.execute(
            "DELETE FROM extension_state WHERE extension=? AND scope=? AND key=?",
            [owner, scope, key],
        )?;
    }
    Ok(())
}

fn request(path: &Path, owner: &str, peer: Option<&Arc<Endpoint>>, data: &Value) -> Result<Value> {
    if let Some(p) = peer {
        ensure!(p.owns(owner), "Extension storage access denied");
    }
    let mut clients = CLIENTS.lock().unwrap();
    clients.retain(|c| c.peer.strong_count() > 0);
    let db = connection(path)?;
    if data["action"] == "snapshot" {
        let entries = rows(&db, owner)?;
        if let Some(p) = peer {
            let weak = Arc::downgrade(p);
            if !clients
                .iter()
                .any(|c| c.owner == owner && c.path == path && c.peer.ptr_eq(&weak))
            {
                clients.push(Subscription {
                    path: path.into(),
                    owner: owner.into(),
                    peer: weak,
                });
            }
            (p.0)(json!({"kind":"extensionState","extension":owner,"entries":entries}));
            return Ok(Value::Null);
        }
        return Ok(entries);
    }
    ensure!(data["action"] == "update", "Unknown storage action");
    let scope = data["scope"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("Missing scope"))?;
    let key = data["key"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("Missing key"))?;
    update(&db, owner, scope, key, data.get("value"))?;
    for c in clients
        .iter()
        .filter(|c| c.path == path && c.owner == owner)
    {
        if let Some(p) = c.peer.upgrade() {
            (p.0)(json!({"kind":"extensionState","extension":owner,"change":data}));
        }
    }
    Ok(Value::Null)
}

pub fn serve(peer: &Arc<Endpoint>, id: u64, owner: &str, data: &Value) {
    use crate::extension_window::Reply;
    use std::sync::mpsc;
    // Keep database lock waits off both transport readers. FIFO order matters
    // when an extension issues several updates without awaiting each one.
    type Job = Box<dyn FnOnce() + Send>;
    static WORKER: LazyLock<mpsc::Sender<Job>> = LazyLock::new(|| {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::spawn(move || {
            for job in rx {
                job()
            }
        });
        tx
    });
    let reply = Reply {
        peer: Arc::downgrade(peer),
        id,
    };
    let owner = owner.to_owned();
    let data = data.clone();
    let _ = WORKER.send(Box::new(move || {
        let Some(peer) = reply.peer.upgrade() else {
            return;
        };
        let result = peer
            .storage_database()
            .ok_or_else(|| anyhow::anyhow!("Storage unavailable"))
            .and_then(|path| request(path, &owner, Some(&peer), &data));
        match result {
            Ok(value) => reply.send(value),
            Err(error) => reply.error(error),
        }
    }));
}

pub fn native(owner: &str, workspace: Option<&str>, data: Value) -> Result<Value> {
    native_in(&crate::profile::config(), owner, workspace, data)
}
fn native_in(
    profile: &Path,
    owner: &str,
    workspace: Option<&str>,
    mut data: Value,
) -> Result<Value> {
    use sha2::{Digest, Sha256};
    let path = profile.join(crate::state_db::FILENAME);
    let key = || {
        data["key"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("Missing key"))
    };
    match data["action"].as_str() {
        Some("paths") => {
            let hash = |s: &str| format!("{:x}", Sha256::digest(s.as_bytes()));
            let global = profile.join("vscode-storage").join(hash(owner));
            let folder = workspace.map(|w| global.join("workspace").join(hash(w)));
            std::fs::create_dir_all(folder.as_ref().unwrap_or(&global))?;
            return Ok(json!({"global":global,"workspace":folder}));
        }
        Some("secret") => {
            return crate::extension_secrets::access(
                owner,
                key()?,
                data["operation"].as_str().unwrap_or_default(),
                data["value"].as_str(),
            )
            .ok_or_else(|| anyhow::anyhow!("Credential storage unavailable"));
        }
        _ => (),
    }
    let scope = match data["scope"].as_str() {
        Some("global") => "global".to_owned(),
        Some("workspace") => format!("workspace:{}", workspace.unwrap_or_default()),
        _ => anyhow::bail!("Unknown scope"),
    };
    match data["action"].as_str() {
        Some("get") => {
            use rusqlite::OptionalExtension;
            let value: Option<String> = connection(&path)?
                .query_row(
                    "SELECT value FROM extension_state WHERE extension=? AND scope=? AND key=?",
                    rusqlite::params![owner, scope, key()?],
                    |r| r.get(0),
                )
                .optional()?;
            Ok(match value {
                Some(v) => json!([serde_json::from_str::<Value>(&v)?]),
                None => json!([]),
            })
        }
        Some("keys") => {
            let db = connection(&path)?;
            let mut stmt = db.prepare(
                "SELECT key FROM extension_state WHERE extension=? AND scope=? ORDER BY key",
            )?;
            Ok(json!(
                stmt.query_map([owner, &scope], |r| r.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()?
            ))
        }
        Some("update") => {
            data["scope"] = scope.into();
            request(&path, owner, None, &data)
        }
        _ => anyhow::bail!("Unknown storage action"),
    }
}

fn connection(path: &Path) -> Result<rusqlite::Connection> {
    let db = StateDb::connection(path)?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS extension_state(extension TEXT NOT NULL, scope TEXT NOT NULL, key TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY(extension,scope,key)) WITHOUT ROWID")?;
    Ok(db)
}
pub fn worker(root: &Path, owner: &str, role: &str) -> Result<dotdir_provider_api::Worker> {
    let owner = owner.to_owned();
    let capability = serde_json::from_value(role.into())?;
    let crate::native_package::ProviderLaunch {
        binary,
        permissions,
        ..
    } = crate::native_package::provider_launch(root, &owner, capability)?;
    let worker = dotdir_provider_api::Worker::start(&binary, role)?;
    if !permissions.contains(&dotdir_extension_api::access::Permission::Storage) {
        return Ok(worker);
    }
    let policy = crate::policy::current();
    Ok(worker.with_callback(move |workspace, data| {
        ensure!(
            Arc::ptr_eq(&policy, &crate::policy::current()),
            "Extension policy changed"
        );
        native(&owner, workspace, data)
    }))
}

#[test]
fn legacy_rows_survive_and_commits_reach_only_authorized_subscribers() -> Result<()> {
    use crate::extension_window::endpoint;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("state.sqlite3");
    rusqlite::Connection::open(&path)?.execute_batch("CREATE TABLE extension_state(extension TEXT NOT NULL,scope TEXT NOT NULL,key TEXT NOT NULL,value TEXT NOT NULL,PRIMARY KEY(extension,scope,key)) WITHOUT ROWID;INSERT INTO extension_state VALUES('a','workspace:/one','k','42');")?;
    let subscribe = |language, path: &Path| -> Result<_> {
        let (tx, rx) = std::sync::mpsc::channel();
        let p = endpoint(move |v| tx.send(v).unwrap());
        p.authorize(language, true, Some(path.into()), ["a".into()]);
        request(path, "a", Some(&p), &json!({"action":"snapshot"}))?;
        Ok((p, rx))
    };
    let (a, rx) = subscribe(false, &path)?;
    let (_b, other) = subscribe(true, &path)?;
    let (_c, isolated) = subscribe(false, &dir.path().join("other"))?;
    assert_eq!(
        rx.try_recv()?["entries"],
        json!([["workspace:/one", "k", 42]])
    );
    other.try_recv()?;
    assert_eq!(isolated.try_recv()?["entries"], json!([]));
    let change = json!({"action":"update","scope":"global","key":"k","value":null});
    assert!(request(&path, "b", Some(&a), &change).is_err());
    request(&path, "a", Some(&a), &change)?;
    assert_eq!(rx.try_recv()?["change"], change);
    assert_eq!(other.try_recv()?["change"], change);
    assert!(isolated.try_recv().is_err());
    let snapshot = || request(&path, "a", None, &json!({"action":"snapshot"}));
    assert_eq!(
        snapshot()?,
        json!([["global", "k", null], ["workspace:/one", "k", 42]])
    );
    request(
        &path,
        "a",
        None,
        &json!({"action":"update","scope":"global","key":"k"}),
    )?;
    assert_eq!(snapshot()?, json!([["workspace:/one", "k", 42]]));
    Ok(())
}

#[test]
fn native_and_adapter_share_rows_and_keep_workspace_directories_separate() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let call = |root: &str, data| native_in(dir.path(), "example", Some(root), data);
    let get = json!({"action":"get","scope":"workspace","key":"k"});
    call(
        "/a",
        json!({"action":"update","scope":"workspace","key":"k","value":null}),
    )?;
    assert_eq!(call("/a", get.clone())?, json!([null]));
    assert_eq!(call("/b", get.clone())?, json!([]));
    let path = dir.path().join(crate::state_db::FILENAME);
    request(
        &path,
        "example",
        None,
        &json!({"action":"update","scope":"workspace:/a","key":"k","value":9}),
    )?;
    assert_eq!(call("/a", get)?, json!([9]));
    let paths = |root| call(root, json!({"action":"paths"}));
    let a = paths("/a")?;
    let b = paths("/b")?;
    assert_eq!(a["global"], b["global"]);
    assert_ne!(a["workspace"], b["workspace"]);
    assert!(Path::new(a["workspace"].as_str().unwrap()).is_dir());
    Ok(())
}
