//! Per-profile state shared by DotDir windows. User-editable configuration lives separately.
use crate::{
    archive::SavedLocation, cursor_history::CursorPosition, model::TrustState,
    path_input::PathHistory, workspace::WindowSession,
};
use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    time::Duration,
};

pub(crate) const FILENAME: &str = "state.sqlite3";
const CURSOR_CAPACITY: i64 = 256;

pub(crate) struct StateDb(Connection);

impl dotdir_provider_api::panel::NamedRecords for StateDb {
    type Item = (SavedLocation, bool);
    fn names(&self) -> Result<Vec<(i64, String)>> {
        let mut stmt = self.0.prepare("SELECT id,name FROM collections")?;
        Ok(stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }
    fn insert(&self, name: &str, data: &[Self::Item]) -> Result<Option<i64>> {
        let changed = self.0.execute(
            "INSERT INTO collections(name,entries) VALUES (?,?) ON CONFLICT(name) DO NOTHING",
            params![name, serde_json::to_string(data)?],
        )?;
        Ok((changed == 1).then(|| self.0.last_insert_rowid()))
    }
    fn replace(&self, id: i64, data: &[Self::Item]) -> Result<bool> {
        Ok(self.0.execute(
            "UPDATE collections SET entries=? WHERE id=?",
            params![serde_json::to_string(data)?, id],
        )? == 1)
    }
    fn remove_named(&self, id: i64, name: &str) -> Result<bool> {
        Ok(self.0.execute(
            "DELETE FROM collections WHERE id=? AND name=?",
            params![id, name],
        )? == 1)
    }
    fn read_named(&self, id: i64) -> Result<(String, Vec<Self::Item>)> {
        let (name, json): (String, String) = self.0.query_row(
            "SELECT name,entries FROM collections WHERE id=?",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok((name, serde_json::from_str(&json)?))
    }
}

impl StateDb {
    pub fn connection(path: &Path) -> Result<Connection> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            fs::OpenOptions::new()
                .create(true)
                .append(true)
                .mode(0o600)
                .open(path)?;
        }
        let db = Connection::open(path).with_context(|| {
            crate::tr!(
                "state-db-connection-opening",
                path = path.display().to_string()
            )
        })?;
        db.busy_timeout(Duration::from_secs(5))?;
        db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")?;
        Ok(db)
    }
    pub fn open(path: &Path) -> Result<Self> {
        Self::initialize(Self::connection(path)?)
    }

    pub fn host_identity(&self) -> Result<String> {
        self.0.execute_batch("CREATE TABLE IF NOT EXISTS app_identity (id INTEGER PRIMARY KEY CHECK(id=1), token TEXT NOT NULL)")?;
        let first = self.0.execute(
            "INSERT OR IGNORE INTO app_identity VALUES(1,lower(hex(randomblob(32))))",
            [],
        )? == 1;
        let (machine, session): (String, String) = self.0.query_row(
            "SELECT token,lower(hex(randomblob(16))) FROM app_identity WHERE id=1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(
            serde_json::json!({"machineId":machine,"sessionId":session,"isNewAppInstall":first})
                .to_string(),
        )
    }
    pub fn writer_connection(&self) -> Result<Self> {
        let path = self
            .0
            .path()
            .filter(|s| !s.is_empty())
            .context("No profile database")?;
        let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.busy_timeout(Duration::from_millis(100))?;
        Ok(Self(db))
    }

    pub fn durable(&self) -> bool {
        self.0.path().is_some_and(|p| !p.is_empty())
    }
    pub fn temporary() -> Result<Self> {
        Self::initialize(Connection::open_in_memory()?)
    }

    fn initialize(db: Connection) -> Result<Self> {
        db.execute_batch("
            CREATE TABLE IF NOT EXISTS collections (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT UNIQUE NOT NULL, entries TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS panel_layouts (provider TEXT PRIMARY KEY, layout TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS git_fetch_prompt (id INTEGER PRIMARY KEY CHECK(id=1));
            CREATE TABLE IF NOT EXISTS extension_updates (id INTEGER PRIMARY KEY CHECK(id=1), cache TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS text_drafts (window INTEGER NOT NULL, document INTEGER NOT NULL, text TEXT NOT NULL, PRIMARY KEY(window,document));
            CREATE TABLE IF NOT EXISTS terminal_sessions (window INTEGER PRIMARY KEY, data BLOB NOT NULL);
            CREATE TABLE IF NOT EXISTS windows (id INTEGER PRIMARY KEY, session TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS file_languages (location TEXT PRIMARY KEY, language TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS cursors (
                location TEXT PRIMARY KEY, position TEXT NOT NULL, recent INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS cursors_recent ON cursors(recent);
            CREATE TABLE IF NOT EXISTS find_options (id INTEGER PRIMARY KEY CHECK(id=1), data TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS path_history (id INTEGER PRIMARY KEY CHECK(id=1), entries TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS workspace_trust (id INTEGER PRIMARY KEY CHECK(id=1), data TEXT NOT NULL);
        ")?;
        // Orphan cleanup is maintenance. An unconditional DELETE acquires a
        // write lock even when there are no orphans, making a concurrent
        // startup abandon a perfectly readable WAL profile for memory.
        if db.query_row(
            "SELECT EXISTS(SELECT 1 FROM terminal_sessions WHERE window NOT IN (SELECT id FROM windows))",
            [], |row| row.get::<_,bool>(0),
        )? && let Err(error) = db.execute(
            "DELETE FROM terminal_sessions WHERE window NOT IN (SELECT id FROM windows)", []
        ) && !matches!(error.sqlite_error_code(),Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)) {
            return Err(error.into());
        }
        Ok(Self(db))
    }

    pub fn layout(&self, key: &str) -> Result<Option<crate::virtual_panel::Layout>> {
        self.0
            .query_row(
                "SELECT layout FROM panel_layouts WHERE provider=?",
                [key],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .map(|s| serde_json::from_str(&s).map_err(Into::into))
            .transpose()
    }
    pub fn save_layout(&self, key: &str, value: &crate::virtual_panel::Layout) -> Result<()> {
        self.0.execute(
            "INSERT OR REPLACE INTO panel_layouts VALUES (?,?)",
            params![key, serde_json::to_string(value)?],
        )?;
        Ok(())
    }
    pub fn claim_fetch_prompt(&self) -> Result<bool> {
        Ok(self
            .0
            .execute("INSERT OR IGNORE INTO git_fetch_prompt VALUES (1)", [])?
            == 1)
    }
    pub fn defer_fetch_prompt(&self) -> Result<()> {
        self.0.execute("DELETE FROM git_fetch_prompt", [])?;
        Ok(())
    }

    pub fn find_options(&self) -> Result<Option<String>> {
        Ok(self
            .0
            .query_row("SELECT data FROM find_options WHERE id=1", [], |r| r.get(0))
            .optional()?)
    }
    pub fn save_find_options(&self, data: &str) -> Result<()> {
        self.0
            .execute("INSERT OR REPLACE INTO find_options VALUES (1,?1)", [data])?;
        Ok(())
    }
    pub fn updates(&self) -> anyhow::Result<crate::updates::Cache> {
        let raw: Option<String> = self
            .0
            .query_row("SELECT cache FROM extension_updates WHERE id=1", [], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(raw
            .map(|s| serde_json::from_str(&s))
            .transpose()?
            .unwrap_or_default())
    }
    pub fn save_updates(&self, c: &crate::updates::Cache) -> anyhow::Result<()> {
        self.0.execute(
            "INSERT OR REPLACE INTO extension_updates VALUES (1,?1)",
            [serde_json::to_string(c)?],
        )?;
        Ok(())
    }
    pub fn windows(&self) -> Result<BTreeMap<u64, WindowSession>> {
        let mut stmt = self.0.prepare("SELECT session FROM windows ORDER BY id")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut windows = BTreeMap::new();
        for row in rows {
            let mut session: WindowSession = serde_json::from_str(&row?)?;
            for tab in session.panes.iter_mut().flat_map(|p| &mut p.tabs) {
                if let crate::workspace::SavedTab::Draft(d) = tab {
                    d.text = self
                        .0
                        .query_row(
                            "SELECT text FROM text_drafts WHERE window=? AND document=?",
                            params![session.id, d.id],
                            |r| r.get::<_, String>(0),
                        )
                        .context("Missing text draft")?
                        .into();
                }
            }
            windows.insert(session.id, session);
        }
        Ok(windows)
    }

    pub fn save_session(
        &mut self,
        session: &WindowSession,
        cursors: impl Iterator<Item = (SavedLocation, CursorPosition)>,
        previous: Option<&WindowSession>,
        terminals: Option<&crate::terminal::session::Sessions>,
    ) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut old: BTreeSet<u64> = {
            let mut stmt = tx.prepare("SELECT document FROM text_drafts WHERE window=?")?;
            stmt.query_map([session.id], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?
        };
        for draft in session.drafts() {
            let exists = old.remove(&draft.id);
            if exists
                && previous.is_some_and(|s| {
                    s.drafts()
                        .any(|d| d.id == draft.id && std::sync::Arc::ptr_eq(&d.text, &draft.text))
                })
            {
                continue;
            }
            tx.execute(
                "INSERT OR REPLACE INTO text_drafts VALUES (?,?,?)",
                params![session.id, draft.id, draft.text.as_ref()],
            )?;
        }
        for id in old {
            tx.execute(
                "DELETE FROM text_drafts WHERE window=? AND document=?",
                params![session.id, id],
            )?;
        }
        tx.execute("INSERT INTO windows (id, session) VALUES (?1, ?2)
                    ON CONFLICT(id) DO UPDATE SET session=excluded.session WHERE session<>excluded.session",
                   params![session.id, serde_json::to_string(session)?])?;
        Self::record_cursors(&tx, cursors)?;
        if let Some(tabs) = terminals {
            Self::write_terminals(&tx, session.id, tabs)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn save_terminals(&self, id: u64, tabs: &crate::terminal::session::Sessions) -> Result<()> {
        Self::write_terminals(&self.0, id, tabs)
    }
    fn write_terminals(
        connection: &Connection,
        id: u64,
        tabs: &crate::terminal::session::Sessions,
    ) -> Result<()> {
        if tabs.tabs.is_empty() {
            connection.execute("DELETE FROM terminal_sessions WHERE window=?", [id])?;
        } else {
            connection.execute(
                "INSERT OR REPLACE INTO terminal_sessions VALUES (?,?)",
                params![id, serde_json::to_vec(tabs)?],
            )?;
        }
        Ok(())
    }

    pub fn load_terminals(&self, id: u64) -> Result<crate::terminal::session::Sessions> {
        let data: Option<Vec<u8>> = self
            .0
            .query_row(
                "SELECT data FROM terminal_sessions WHERE window=?",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(data
            .map(|bytes| serde_json::from_slice(&bytes))
            .transpose()?
            .unwrap_or_default())
    }

    pub fn remove_window(&self, id: u64) -> Result<()> {
        let tx = self.0.unchecked_transaction()?;
        tx.execute("DELETE FROM text_drafts WHERE window=?1", [id])?;
        tx.execute("DELETE FROM terminal_sessions WHERE window=?", [id])?;
        tx.execute("DELETE FROM windows WHERE id=?1", [id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn remember_cursor(&mut self, path: SavedLocation, position: CursorPosition) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        Self::record_cursors(&tx, std::iter::once((path, position)))?;
        tx.commit()?;
        Ok(())
    }

    fn record_cursors(
        tx: &Transaction<'_>,
        cursors: impl Iterator<Item = (SavedLocation, CursorPosition)>,
    ) -> Result<()> {
        let mut stmt = tx.prepare_cached(
            "INSERT INTO cursors (location, position, recent)
            VALUES (?1, ?2, (SELECT COALESCE(MAX(recent), 0)+1 FROM cursors))
            ON CONFLICT(location) DO UPDATE SET position=excluded.position, recent=excluded.recent
            WHERE position<>excluded.position",
        )?;
        let mut changed = false;
        for (location, position) in cursors {
            changed |= stmt.execute(params![
                serde_json::to_string(&location)?,
                serde_json::to_string(&position)?
            ])? != 0;
        }
        if changed {
            tx.execute(
                "DELETE FROM cursors WHERE location IN
                (SELECT location FROM cursors ORDER BY recent DESC LIMIT -1 OFFSET ?1)",
                [CURSOR_CAPACITY],
            )?;
        }
        Ok(())
    }

    pub fn file_language(&self, path: &SavedLocation) -> Result<Option<String>> {
        Ok(self
            .0
            .query_row(
                "SELECT language FROM file_languages WHERE location=?1",
                [serde_json::to_string(path)?],
                |r| r.get(0),
            )
            .optional()?)
    }
    pub fn set_file_language(&self, path: &SavedLocation, language: Option<&str>) -> Result<()> {
        let key = serde_json::to_string(path)?;
        if let Some(id) = language {
            self.0.execute(
                "INSERT OR REPLACE INTO file_languages VALUES(?1,?2)",
                params![key, id],
            )?;
        } else {
            self.0
                .execute("DELETE FROM file_languages WHERE location=?1", [key])?;
        }
        Ok(())
    }

    pub fn restore_cursor(&self, location: &SavedLocation) -> Result<Option<CursorPosition>> {
        let position: Option<String> = self.0.query_row(
            "UPDATE cursors SET recent=(SELECT MAX(recent)+1 FROM cursors) WHERE location=?1 RETURNING position",
            [serde_json::to_string(location)?], |row| row.get(0)).optional()?;
        Ok(position.as_deref().map(serde_json::from_str).transpose()?)
    }

    fn read_paths(db: &Connection) -> Result<PathHistory> {
        let json: Option<String> = db
            .query_row("SELECT entries FROM path_history WHERE id=1", [], |row| {
                row.get(0)
            })
            .optional()?;
        Ok(json
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?
            .unwrap_or_default())
    }

    pub fn path_history(&self) -> Result<PathHistory> {
        Self::read_paths(&self.0)
    }

    pub fn update_path_history(&mut self, change: impl FnOnce(&mut PathHistory)) -> Result<()> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut history = Self::read_paths(&tx)?;
        change(&mut history);
        tx.execute(
            "INSERT INTO path_history (id,entries) VALUES (1,?1)
                    ON CONFLICT(id) DO UPDATE SET entries=excluded.entries",
            [serde_json::to_string(&history)?],
        )?;
        tx.commit()?;
        Ok(())
    }

    fn read_trust(db: &Connection) -> Result<Option<TrustState>> {
        let json: Option<String> = db
            .query_row("SELECT data FROM workspace_trust WHERE id=1", [], |row| {
                row.get(0)
            })
            .optional()?;
        Ok(json.as_deref().map(serde_json::from_str).transpose()?)
    }

    pub fn trust(&self) -> Result<Option<TrustState>> {
        Self::read_trust(&self.0)
    }

    pub fn save_trust(&self, trust: &TrustState) -> Result<()> {
        self.0.execute(
            "INSERT OR REPLACE INTO workspace_trust (id,data) VALUES (1,?1)",
            [serde_json::to_string(trust)?],
        )?;
        Ok(())
    }

    /// Applies a read-modify-write update so separate profile windows keep one grant list.
    pub fn update_trust(&mut self, update: impl FnOnce(&mut TrustState)) -> Result<TrustState> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut trust = Self::read_trust(&tx)?.unwrap_or_default();
        let before = trust.clone();
        update(&mut trust);
        if trust != before {
            tx.execute(
                "INSERT OR REPLACE INTO workspace_trust (id,data) VALUES (1,?1)",
                [serde_json::to_string(&trust)?],
            )?;
        }
        tx.commit()?;
        Ok(trust)
    }
}

#[test]
fn profile_identity_survives_restart_but_session_changes() {
    let root = tempfile::tempdir().unwrap();
    let read = || {
        serde_json::from_str::<serde_json::Value>(
            &StateDb::open(&root.path().join(FILENAME))
                .unwrap()
                .host_identity()
                .unwrap(),
        )
        .unwrap()
    };
    let first = read();
    let next = read();
    assert_eq!(first["machineId"], next["machineId"]);
    assert_ne!(first["sessionId"], next["sessionId"]);
    assert_eq!(first["isNewAppInstall"], true);
    assert_eq!(next["isNewAppInstall"], false);
}

#[test]
fn trust_is_shared_by_connections_and_survives_restart() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join(FILENAME);
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    let mut first = StateDb::open(&path)?;
    let mut second = StateDb::open(&path)?;
    assert!(first.trust()?.is_none());
    first.update_trust(|trust| {
        trust.trusted_folders.push(a.clone());
        trust.maintain_trust(10, &[]);
    })?;
    let stored = second.trust()?.unwrap();
    assert_eq!(stored.trusted_folders, vec![a.clone()]);
    assert_eq!(stored.trust_usage[&a].last_used, 10);
    second.update_trust(|trust| {
        trust.trusted_folders.push(b.clone());
        trust.maintain_trust(20, &[]);
    })?;
    let stored = first.trust()?.unwrap();
    assert_eq!(stored.trusted_folders, vec![a, b]);
    assert_eq!(stored.trust_usage.len(), 2);
    drop((first, second));
    assert_eq!(
        StateDb::open(&path)?
            .trust()?
            .unwrap()
            .trusted_folders
            .len(),
        2
    );
    Ok(())
}

#[test]
fn empty_trust_update_does_not_create_a_row() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut db = StateDb::open(&dir.path().join(FILENAME))?;
    db.update_trust(|_| {})?;
    assert!(db.trust()?.is_none());
    Ok(())
}

#[test]
fn language_is_per_location_and_resettable() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("state.sqlite3");
    let a = SavedLocation::Local("a/data".into());
    let b = SavedLocation::Local("b/data".into());
    StateDb::open(&path)?.set_file_language(&a, Some("xml"))?;
    let db = StateDb::open(&path)?;
    assert_eq!(db.file_language(&a)?.as_deref(), Some("xml"));
    assert_eq!(db.file_language(&b)?, None);
    db.set_file_language(&a, None)?;
    assert_eq!(db.file_language(&a)?, None);
    Ok(())
}

#[test]
fn last_terminal_and_orphaned_windows_leave_no_history_rows() -> Result<()> {
    use crate::terminal::{Terminal, session::Sessions};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join(FILENAME);
    let db = StateDb::open(&path)?;
    let t = Terminal::virtual_tab(1, dir.path(), "test");
    let mut saved = Sessions {
        active: 1,
        tabs: vec![t.save_shell(), t.save_shell()],
    };
    saved.tabs[0].draft = "removed".into();
    saved.tabs[1].draft = "retained".into();
    db.save_terminals(12, &saved)?;
    saved.tabs.remove(0);
    saved.active = 0;
    db.save_terminals(12, &saved)?;
    let tabs = db.load_terminals(12)?.tabs;
    assert_eq!(tabs.len(), 1);
    assert_eq!(tabs[0].draft, "retained");
    db.save_terminals(12, &Sessions::default())?;
    let count = |db: &StateDb| {
        db.0.query_row("SELECT COUNT(*) FROM terminal_sessions", [], |row| {
            row.get::<_, i64>(0)
        })
    };
    assert_eq!(count(&db)?, 0);
    db.save_terminals(99, &saved)?;
    drop(db);
    assert_eq!(count(&StateDb::open(&path)?)?, 0);
    Ok(())
}
