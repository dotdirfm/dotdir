//! The VS Code workspace layer for a local folder.
use crate::{
    configuration::{Values, merge},
    document::{ContentHash, DiskRevision, disk_revision},
};
use anyhow::{Context, Result, ensure};
use jsonc_parser::cst::{CstInputValue, CstRootNode};
use serde::Deserialize;
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

pub fn path(root: &Path) -> PathBuf {
    root.join(".vscode/settings.json")
}

pub fn checked_path(root: &Path) -> Result<PathBuf> {
    let dir = root.join(".vscode");
    for entry in [&dir, &path(root)] {
        match fs::symlink_metadata(entry) {
            Ok(_) => ensure!(
                entry.canonicalize()?.starts_with(root.canonicalize()?),
                "Workspace settings resolve outside {}",
                root.display()
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
            Err(e) => return Err(e.into()),
        }
    }
    Ok(path(root))
}

fn source(root: &Path) -> Result<Option<String>> {
    let path = checked_path(root)?;
    match fs::metadata(&path) {
        Ok(meta) => ensure!(
            meta.is_file(),
            "Expected a settings file at {}",
            path.display()
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    Ok(Some(fs::read_to_string(path)?))
}

pub fn parse(text: &str) -> Result<Values> {
    let value: Value = jsonc_parser::parse_to_serde_value(
        text.trim_start_matches('\u{feff}'),
        &Default::default(),
    )?;
    match value {
        Value::Object(map) => Ok(map),
        _ => anyhow::bail!("Expected a JSON settings object"),
    }
}

pub fn read(root: &Path) -> Result<Values> {
    source(root)?
        .map(|s| parse(&s))
        .transpose()
        .map(Option::unwrap_or_default)
}

pub fn layer(fallback: Option<&Values>, project: &Values) -> Values {
    let mut result = fallback.cloned().unwrap_or_default();
    for (key, value) in project {
        merge(result.entry(key).or_insert(Value::Null), value);
    }
    result
}

pub struct Change {
    pub root: PathBuf,
    pub previous: Option<DiskRevision>,
    pub revision: DiskRevision,
    pub values: Result<Values>,
}

pub fn poll(root: PathBuf, previous: Option<DiskRevision>) -> Option<Change> {
    let file = path(&root);
    let revision = disk_revision(&file);
    if Some(revision) == previous {
        return None;
    }
    let values = read(&root).with_context(|| file.display().to_string());
    (revision == disk_revision(&file)).then_some(Change {
        root,
        previous,
        revision,
        values,
    })
}

fn input(value: Value) -> CstInputValue {
    match value {
        Value::Null => CstInputValue::Null,
        Value::Bool(v) => v.into(),
        Value::String(v) => v.into(),
        Value::Number(v) => CstInputValue::Number(v.to_string()),
        Value::Array(v) => CstInputValue::Array(v.into_iter().map(input).collect()),
        Value::Object(v) => {
            CstInputValue::Object(v.into_iter().map(|(k, v)| (k, input(v))).collect())
        }
    }
}

#[derive(Deserialize)]
pub struct Update {
    pub key: String,
    pub language: Option<String>,
    #[serde(default)]
    pub remove: bool,
    #[serde(default)]
    pub value: Value,
}

// Enqueue from GPUI without waiting for another window's save lock.
// One consumer preserves submission order even when edits arrive in a burst.
type Completion = Box<dyn FnOnce(Result<Values>) + Send>;
type Write = (PathBuf, Update, Completion);

pub(crate) fn enqueue(
    root: PathBuf,
    update: Update,
    done: impl FnOnce(Result<Values>) + Send + 'static,
) -> Result<()> {
    static WRITER: std::sync::OnceLock<std::sync::mpsc::SyncSender<Write>> =
        std::sync::OnceLock::new();
    let writer = WRITER.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::sync_channel::<Write>(64);
        std::thread::spawn(move || {
            for (root, update, done) in rx {
                done(update.write(&root));
            }
        });
        tx
    });
    writer
        .try_send((root, update, Box::new(done)))
        .map_err(|_| {
            anyhow::anyhow!("Workspace settings writer unavailable or busy. Retry the change.")
        })
}

impl Update {
    pub fn reply(
        &self,
        root: Option<&Path>,
        fallback: Option<&Values>,
        excluded: &[String],
    ) -> Value {
        let result = (|| -> Result<Values> {
            ensure!(
                !self.key.is_empty() && !self.key.starts_with('['),
                "Expected a setting key"
            );
            ensure!(
                !excluded.iter().any(|id| self.key == *id
                    || self.key.starts_with(&format!("{id}."))
                    || id.starts_with(&format!("{}.", self.key))),
                "This setting cannot be updated in this workspace"
            );
            Ok(layer(
                fallback,
                &self.write(root.context("No local workspace folder")?)?,
            ))
        })();
        match result {
            Ok(values) => serde_json::json!({"values":values}),
            Err(error) => serde_json::json!({"error":format!("{error:#}")}),
        }
    }

    pub fn write(&self, root: &Path) -> Result<Values> {
        static WRITES: Mutex<()> = Mutex::new(());
        let _guard = WRITES.lock().unwrap();
        let original = source(root)?;
        let text = original.as_deref().unwrap_or("{\n}\n");
        let before = parse(text)?;
        let doc = CstRootNode::parse(text.trim_start_matches('\u{feff}'), &Default::default())?;
        let root_obj = doc.object_value().context("Expected a settings object")?;
        let obj = if let Some(lang) = &self.language {
            ensure!(
                !lang.is_empty() && !lang.contains(['[', ']']),
                "Invalid configuration language"
            );
            let selector = format!("[{lang}]");
            if self.remove && root_obj.get(&selector).is_none() {
                return Ok(before);
            }
            root_obj
                .object_value_or_create(&selector)
                .context("Expected a language override object")?
        } else {
            root_obj
        };
        match (obj.get(&self.key), self.remove) {
            (Some(prop), true) => prop.remove(),
            (None, true) => return Ok(before),
            (Some(prop), false) => prop.set_value(input(self.value.clone())),
            (None, false) => {
                obj.append(&self.key, input(self.value.clone()));
            }
        }
        let mut next = doc.to_string();
        if text.starts_with('\u{feff}') {
            next.insert(0, '\u{feff}');
        }
        let values = parse(&next)?;
        if values != before {
            let path = checked_path(root)?;
            fs::create_dir_all(path.parent().unwrap())?;
            crate::operations::save_document(
                &path,
                original.map(|s| ContentHash::new(s.as_bytes())),
                &next,
            )?;
        }
        Ok(values)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn queued_settings_do_not_wait_for_the_save_lock_on_the_caller() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (tx, rx) = std::sync::mpsc::channel();
        let lock = crate::operations::LOCAL_SAVE_LOCK.lock().unwrap();
        for n in [2, 4] {
            let tx = tx.clone();
            enqueue(
                temp.path().to_owned(),
                Update {
                    key: "editor.tabSize".into(),
                    language: None,
                    remove: false,
                    value: n.into(),
                },
                move |result| tx.send(result).unwrap(),
            )?;
        }
        let pending = rx.try_recv().is_err();
        drop(lock);
        assert!(pending);
        for n in [2, 4] {
            assert_eq!(
                rx.recv_timeout(std::time::Duration::from_secs(5))??["editor.tabSize"],
                n
            );
        }
        assert_eq!(read(temp.path())?["editor.tabSize"], 4);
        Ok(())
    }
    #[test]
    fn language_edits_preserve_comments_and_failed_edits_preserve_the_file() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let file = path(root);
        let mut update = Update {
            key: "editor.inlayHints.enabled".into(),
            language: Some("rust".into()),
            remove: true,
            value: json!("off"),
        };
        update.write(root)?;
        assert!(!file.exists());
        fs::create_dir(root.join(".vscode"))?;
        fs::write(
            &file,
            "{\n // Keep this comment\n \"other\": 1,\n \"[rust]\": { \"keep\": 2, },\n}\n",
        )?;
        update.remove = false;
        assert_eq!(
            update.write(root)?["[rust]"],
            json!({"keep":2,"editor.inlayHints.enabled":"off"})
        );
        update.remove = true;
        assert_eq!(update.write(root)?["[rust]"], json!({"keep":2}));
        assert!(fs::read_to_string(&file)?.contains("// Keep this comment"));
        fs::write(&file, "{broken")?;
        assert!(update.write(root).is_err());
        assert_eq!(fs::read_to_string(&file)?, "{broken");
        Ok(())
    }
}
