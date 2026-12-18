//! Opt-in text snapshots live outside the workspace. No database failure may
//! turn a successful disk write into a failed save.
use crate::{document::ContentHash, encoding::Codec, state_db::StateDb};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    io::Read,
    path::{Path, PathBuf},
    sync::Mutex,
};

const MAX_TEXT: usize = 1024 * 1024;
const MAX_TOTAL: i64 = 64 * 1024 * 1024;
const MAX_VERSIONS: i64 = 30;
static ORDER: Mutex<()> = Mutex::new(());

#[derive(Clone)]
pub(crate) struct Store(PathBuf);

#[derive(Clone)]
pub(crate) struct Entry {
    pub id: i64,
    pub path: PathBuf,
    pub time: i64,
}

fn allowed(path: &Path, excludes: &[String]) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let name = name.to_ascii_lowercase();
    if path.to_str().is_none()
        || name.starts_with(".env")
        || name.starts_with("id_")
        || name.contains("secret")
        || name.contains("credential")
        || name.contains("password")
        || matches!(
            name.as_str(),
            ".netrc" | ".npmrc" | ".pypirc" | "settings.json" | "config.json"
        )
        || [".pem", ".key", ".pfx", ".p12", ".kdbx", ".sqlite3"]
            .iter()
            .any(|ext| name.ends_with(ext))
        || path.iter().any(|c| {
            matches!(
                c.to_string_lossy().to_ascii_lowercase().as_str(),
                ".git" | ".ssh" | ".gnupg" | ".aws" | ".kube" | ".config"
            )
        })
    {
        return false;
    }
    !excludes.iter().any(|pattern| {
        globset::Glob::new(pattern).map_or(true, |g| {
            let matcher = g.compile_matcher();
            matcher.is_match(path) || matcher.is_match(path.file_name().unwrap())
        })
    })
}

impl Store {
    pub fn new(settings: &Path) -> Self {
        Self(settings.with_file_name("local-history.sqlite3"))
    }
    fn connect(&self) -> Result<Connection> {
        let db = StateDb::connection(&self.0)?;
        db.busy_timeout(std::time::Duration::from_millis(150))?;
        db.execute_batch("PRAGMA secure_delete=ON;
            CREATE TABLE IF NOT EXISTS snapshots(
                id INTEGER PRIMARY KEY AUTOINCREMENT, path TEXT NOT NULL,
                time INTEGER NOT NULL, body TEXT NOT NULL, size INTEGER NOT NULL, baseline INTEGER NOT NULL);
            CREATE INDEX IF NOT EXISTS by_path ON snapshots(path,id);")?;
        Ok(db)
    }

    pub fn save(
        &self,
        path: &Path,
        expected: Option<ContentHash>,
        bytes: &[u8],
        text: &str,
        codec: Codec,
        excludes: &[String],
    ) -> Result<Option<anyhow::Error>> {
        let save = || crate::operations::save_bytes(path, expected, bytes);
        if text.len() > MAX_TEXT
            || text.contains('\0')
            || !allowed(path, excludes)
            || path
                .canonicalize()
                .is_ok_and(|actual| actual != path && !allowed(&actual, excludes))
            || path.symlink_metadata().is_ok_and(|m| !m.is_file())
        {
            return save().map(|()| None);
        }
        let _guard = ORDER.lock().unwrap_or_else(|err| err.into_inner());
        let previous = expected.and_then(|hash| {
            let mut buf = Vec::new();
            std::fs::File::open(path)
                .ok()?
                .take(MAX_TEXT as u64 + 1)
                .read_to_end(&mut buf)
                .ok()?;
            if buf.len() > MAX_TEXT || ContentHash::new(&buf) != hash {
                return None;
            }
            Codec::detect(&buf, codec)
                .decode(&buf)
                .ok()
                .filter(|s| s.len() <= MAX_TEXT && !s.contains('\0'))
        });
        save()?;
        Ok(self
            .record(
                path,
                previous.as_deref(),
                text,
                chrono::Utc::now().timestamp_millis(),
            )
            .err())
    }

    fn record(&self, path: &Path, previous: Option<&str>, text: &str, now: i64) -> Result<()> {
        let path = path.to_str().context("Invalid history path")?;
        let mut db = self.connect()?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let last = tx
            .query_row(
                "SELECT id,time,body,baseline FROM snapshots WHERE path=? ORDER BY id DESC LIMIT 1",
                [path],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, i64>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, bool>(3)?,
                    ))
                },
            )
            .optional()?;
        let insert = |body: &str, baseline: bool| {
            tx.execute(
                "INSERT INTO snapshots(path,time,body,size,baseline) VALUES(?,?,?,?,?)",
                params![path, now, body, body.len() + path.len() + 64, baseline],
            )
        };
        let prior = last.as_ref().map(|row| row.2.as_str());
        let external = previous.is_some() && previous != prior;
        if let Some(body) = previous.filter(|_| external) {
            insert(body, true)?;
        }
        if previous.or(prior) != Some(text) {
            // Coalesce only a run of our own saves. Keep the pre-edit baseline.
            if let Some((id, time, _, false)) = last
                && !external
                && previous.is_some()
                && (0..10_000).contains(&(now - time))
            {
                tx.execute("DELETE FROM snapshots WHERE id=?", [id])?;
            }
            insert(text, prior.is_none() && previous.is_none())?;
        }
        tx.execute("DELETE FROM snapshots WHERE id IN (SELECT id FROM snapshots WHERE path=? ORDER BY id DESC LIMIT -1 OFFSET ?)",params![path,MAX_VERSIONS])?;
        tx.execute("DELETE FROM snapshots WHERE id IN (SELECT id FROM (SELECT id,sum(size) OVER(ORDER BY id DESC) AS total,row_number() OVER(ORDER BY id DESC) AS n FROM snapshots) WHERE total>? OR n>5000)",[MAX_TOTAL])?;
        tx.commit()?;
        Ok(())
    }

    pub fn list(&self, path: Option<&Path>) -> Result<Vec<Entry>> {
        if !self.0.exists() {
            return Ok(vec![]);
        }
        let db = self.connect()?;
        let mut stmt=db.prepare("SELECT id,path,time FROM snapshots WHERE ?1 IS NULL OR path=?1 ORDER BY id DESC LIMIT 5000")?;
        let rows = stmt.query_map([path.map(|p| p.to_string_lossy())], |r| {
            Ok(Entry {
                id: r.get(0)?,
                path: PathBuf::from(r.get::<_, String>(1)?),
                time: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
    pub fn read(&self, entry: &Entry) -> Result<String> {
        Ok(self.connect()?.query_row(
            "SELECT body FROM snapshots WHERE id=? AND path=?",
            params![entry.id, entry.path.to_str()],
            |r| r.get(0),
        )?)
    }
    pub fn clear(&self) -> Result<()> {
        let _guard = ORDER.lock().unwrap_or_else(|err| err.into_inner());
        let db = self.connect()?;
        db.execute_batch("DELETE FROM snapshots; PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_history_recovers_baseline_and_coalesces_after_restart() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("例.rs");
        let store = Store::new(&path);
        std::fs::write(&path, "old")?;
        let save = |old: &str, new: &str| {
            store.save(
                &path,
                Some(ContentHash::new(old.as_bytes())),
                new.as_bytes(),
                new,
                Codec::default(),
                &[],
            )
        };
        assert!(save("wrong", "failed").is_err());
        assert!(store.list(None)?.is_empty());
        save("old", "first")?;
        save("first", "last")?;
        save("last", "last")?;
        std::fs::remove_file(&path)?;
        let store = Store::new(&path);
        let rows = store.list(None)?;
        assert_eq!(rows.len(), 2);
        assert_eq!(store.read(&rows[0])?, "last");
        assert_eq!(store.read(&rows[1])?, "old");
        store.clear()?;
        assert!(store.list(None)?.is_empty());
        assert!(store.read(&rows[0]).is_err());
        Ok(())
    }
    #[test]
    fn local_history_store_failure_preserves_successful_save() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("new.txt");
        let store = Store::new(&path);
        std::fs::create_dir(&store.0)?;
        assert!(
            store
                .save(&path, None, b"new", "new", Codec::default(), &[])?
                .is_some()
        );
        assert_eq!(std::fs::read_to_string(path)?, "new");
        Ok(())
    }
    #[test]
    fn local_history_keeps_external_edits_and_skips_excluded_saves() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("project.rs");
        let store = Store::new(&path);
        store.record(&path, None, "original", 0)?;
        store.record(&path, Some("external"), "my save", 1)?;
        let versions = store
            .list(None)?
            .iter()
            .map(|e| store.read(e))
            .collect::<Result<Vec<_>>>()?;
        assert_eq!(versions, ["my save", "external", "original"]);
        store.save(
            &path,
            None,
            b"excluded",
            "excluded",
            Codec::default(),
            &["*.rs".into()],
        )?;
        assert_eq!(store.list(None)?.len(), 3);
        Ok(())
    }
    #[test]
    fn local_history_filters_and_limits() -> Result<()> {
        for path in [
            ".env.dev",
            "a/.ssh/config",
            "file.pem",
            "passwords.txt",
            "private.rs",
        ] {
            assert!(!allowed(Path::new(path), &["private.*".into()]));
        }
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("a");
        let store = Store::new(&path);
        for i in 0..35 {
            store.record(&path, None, &i.to_string(), i * 20000)?;
        }
        assert_eq!(store.list(Some(&path))?.len(), 30);
        Ok(())
    }
}
