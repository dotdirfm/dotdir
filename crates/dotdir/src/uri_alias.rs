// Some language servers select project membership by file suffix even when
// didOpen supplies a language ID. Only the server sees the alias; DotDir never
// creates or renames a file on disk.
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

pub(super) struct Aliases {
    suffixes: BTreeMap<String, String>,
    active: HashMap<String, String>,
    originals: HashMap<String, String>,
    serial: u64,
}

impl Aliases {
    pub fn new(suffixes: BTreeMap<String, String>) -> Self {
        Self {
            suffixes,
            active: HashMap::new(),
            originals: HashMap::new(),
            serial: 0,
        }
    }

    pub fn outgoing(&mut self, message: &mut Value) {
        let doc = &message["params"]["textDocument"];
        let uri = doc["uri"].as_str().unwrap_or_default().to_owned();
        let close = message["method"] == "textDocument/didClose";
        if message["method"] == "textDocument/didOpen" {
            let language = doc["languageId"].as_str().unwrap_or_default();
            let Some(suffix) = self.suffixes.get(language) else {
                return;
            };
            if let Ok(url) = url::Url::parse(&uri)
                && let Ok(path) = url.to_file_path()
                && crate::extension_adapter::language_id(&path) != language
            {
                self.serial += 1;
                let alias = format!(
                    "{uri}.dotdir-{}-{}.{suffix}",
                    std::process::id(),
                    self.serial
                );
                self.originals.insert(alias.clone(), uri.clone());
                self.active.insert(uri.clone(), alias);
            }
        }
        rewrite(message, &self.active);
        if close {
            self.active.remove(&uri);
        }
    }

    pub fn incoming(&self, message: &mut Value) {
        rewrite(message, &self.originals)
    }
}

// Rewrite protocol resource fields and WorkspaceEdit keys only. Text, including
// string literals equal to a URI, must survive the round trip unchanged.
fn rewrite(value: &mut Value, map: &HashMap<String, String>) {
    if map.is_empty() {
        return;
    }
    match value {
        Value::Array(items) => {
            for item in items {
                rewrite(item, map)
            }
        }
        Value::Object(fields) => {
            for (key, item) in fields {
                if matches!(
                    key.as_str(),
                    "uri" | "targetUri" | "oldUri" | "newUri" | "documentUri" | "scopeUri"
                ) {
                    if let Some(mapped) = item.as_str().and_then(|s| map.get(s)) {
                        *item = Value::String(mapped.clone())
                    }
                } else {
                    if matches!(key.as_str(), "changes" | "relatedDocuments")
                        && let Some(entries) = item.as_object_mut()
                    {
                        for (from, to) in map {
                            if let Some(v) = entries.remove(from) {
                                entries.insert(to.clone(), v);
                            }
                        }
                    }
                    rewrite(item, map);
                }
            }
        }
        _ => (),
    }
}

#[test]
fn language_alias_round_trip() {
    use serde_json::json;
    let uri = url::Url::from_file_path(std::env::temp_dir().join("example.txt"))
        .unwrap()
        .to_string();
    let mut aliases = Aliases::new(BTreeMap::from([("typescript".into(), "ts".into())]));
    let mut open = json!({"method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"languageId":"typescript","text":uri}}});
    aliases.outgoing(&mut open);
    let alias = open["params"]["textDocument"]["uri"].as_str().unwrap();
    assert!(alias.ends_with(".ts"));
    assert_eq!(open["params"]["textDocument"]["text"], uri);
    let mut response = json!({"targetUri":alias,"changes":{(alias):[]}});
    aliases.incoming(&mut response);
    assert_eq!(response, json!({"targetUri":uri,"changes":{(uri):[]}}));
}
