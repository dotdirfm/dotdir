// Serialize credential operations off the UI thread. Neither keys nor payloads
// belong in logs, workspace settings, or the ordinary extension state database.
use crate::extension_window::Peer;
use keyring::{Entry, Error};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::{LazyLock, mpsc};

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
fn account(extension: &str, key: &str) -> String {
    let mut hash = Sha256::new();
    hash.update((extension.len() as u64).to_be_bytes());
    hash.update(extension.as_bytes());
    hash.update(key.as_bytes());
    format!("{:x}", hash.finalize())
}
fn apply(entry: &Entry, action: &str, value: Option<&str>) -> Option<Value> {
    match action {
        "get" => match entry.get_password() {
            Ok(s) => Some(Value::String(s)),
            Err(Error::NoEntry) => Some(Value::Null),
            Err(_) => None,
        },
        "store" => entry.set_password(value?).ok().map(|_| Value::Null),
        "delete" => match entry.delete_credential() {
            Ok(()) => Some(json!(true)),
            Err(Error::NoEntry) => Some(json!(false)),
            Err(_) => None,
        },
        _ => None,
    }
}
pub fn access(extension: &str, key: &str, action: &str, value: Option<&str>) -> Option<Value> {
    let entry = Entry::new("dev.dotdir.native.extension", &account(extension, key)).ok()?;
    apply(&entry, action, value)
}
pub fn request(
    peer: Peer,
    id: u64,
    extension: String,
    key: String,
    action: String,
    value: Option<String>,
    allowed: bool,
) {
    let _=WORKER.send(Box::new(move||{
 if peer.strong_count()==0{return}
 let result=allowed.then(||access(&extension,&key,&action,value.as_deref())).flatten();
 if let Some(endpoint)=peer.upgrade(){
 let reply=match result{Some(value)=>json!({"kind":"documentResponse","id":id,"value":value}),None=>json!({"kind":"documentResponse","id":id,"error":"Extension credential storage is unavailable or access was denied"})};
 (endpoint.0)(reply);
 }
 }));
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn isolated_credentials() {
        assert_ne!(account("ab", "c"), account("a", "bc"));
        let entry = Entry::new_with_credential(Box::new(keyring::mock::MockCredential::default()));
        assert_eq!(apply(&entry, "get", None), Some(Value::Null));
        apply(&entry, "store", Some("fixture")).unwrap();
        assert_eq!(apply(&entry, "get", None), Some(json!("fixture")));
        assert_eq!(apply(&entry, "delete", None), Some(json!(true)));
        assert_eq!(apply(&entry, "get", None), Some(Value::Null));
    }
}
