//! The index database (SQLite through rusqlite, bundled). One file holds the per-file facts with their
//! content hashes (the basis of incremental indexing), the derived graphs and the git history.
//!
//! The index is a cache: when the schema version changes, the tables are dropped and rebuilt.

use std::collections::HashMap;
use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, params};

use crate::lang::Lang;
use crate::model::FileFacts;

/// Bumped whenever a table or the meaning of a column changes, and whenever extraction changes what
/// it records (the stored facts of unchanged files are reused, so they must come from the same rules).
pub const SCHEMA_VERSION: i32 = 5;

/// `PRAGMA application_id` of every index Atlas writes ("ATLS"). `Store::open` rebuilds an index of
/// another schema version by dropping its tables, so it must never do that to a database that some
/// other program wrote and that a user passed as `--db` by mistake.
pub const APPLICATION_ID: i32 = 0x4154_4C53;

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS files (
  id INTEGER PRIMARY KEY,
  path TEXT NOT NULL UNIQUE,
  lang TEXT NOT NULL,
  size INTEGER NOT NULL,
  mtime_ns INTEGER NOT NULL,
  hash TEXT NOT NULL,
  lines INTEGER NOT NULL,
  code_lines INTEGER NOT NULL,
  complexity INTEGER NOT NULL,
  max_nesting INTEGER NOT NULL,
  functions INTEGER NOT NULL,
  parse_errors INTEGER NOT NULL,
  is_test INTEGER NOT NULL,
  facts TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS symbols (
  file_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
  ord INTEGER NOT NULL,
  name TEXT NOT NULL,
  kind TEXT NOT NULL,
  container TEXT,
  parent_ord INTEGER,
  exported INTEGER NOT NULL,
  start_line INTEGER NOT NULL,
  end_line INTEGER NOT NULL,
  complexity INTEGER NOT NULL,
  max_nesting INTEGER NOT NULL,
  flags INTEGER NOT NULL,
  PRIMARY KEY (file_id, ord)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS symbols_name ON symbols(name);
CREATE TABLE IF NOT EXISTS imports (
  file_id INTEGER NOT NULL,
  ord INTEGER NOT NULL,
  line INTEGER NOT NULL,
  spec TEXT NOT NULL,
  kind TEXT NOT NULL,
  type_only INTEGER NOT NULL,
  elided INTEGER NOT NULL,
  deferred INTEGER NOT NULL,
  reexport INTEGER NOT NULL,
  status TEXT NOT NULL,
  detail TEXT,
  targets TEXT,
  PRIMARY KEY (file_id, ord)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS imports_status ON imports(status);
CREATE TABLE IF NOT EXISTS file_edges (
  src INTEGER NOT NULL,
  dst INTEGER NOT NULL,
  imports INTEGER NOT NULL,
  type_only INTEGER NOT NULL,
  deferred INTEGER NOT NULL,
  calls INTEGER NOT NULL,
  PRIMARY KEY (src, dst)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS file_edges_dst ON file_edges(dst);
CREATE TABLE IF NOT EXISTS symbol_edges (
  src_file INTEGER NOT NULL,
  src_ord INTEGER NOT NULL,
  dst_file INTEGER NOT NULL,
  dst_ord INTEGER NOT NULL,
  kind TEXT NOT NULL,
  confidence TEXT NOT NULL,
  count INTEGER NOT NULL,
  PRIMARY KEY (src_file, src_ord, dst_file, dst_ord, kind)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS symbol_edges_dst ON symbol_edges(dst_file, dst_ord);
CREATE TABLE IF NOT EXISTS file_metrics (
  file_id INTEGER PRIMARY KEY,
  fan_in INTEGER NOT NULL,
  fan_out INTEGER NOT NULL,
  cycle_runtime INTEGER,
  cycle_all INTEGER,
  dead_symbols INTEGER NOT NULL,
  orphan TEXT
);
CREATE TABLE IF NOT EXISTS cycles (
  id INTEGER PRIMARY KEY,
  runtime INTEGER NOT NULL,
  size INTEGER NOT NULL,
  edges INTEGER NOT NULL,
  files TEXT NOT NULL,
  sample TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS dead_symbols (
  file_id INTEGER NOT NULL,
  ord INTEGER NOT NULL,
  confidence TEXT NOT NULL,
  reason TEXT NOT NULL,
  PRIMARY KEY (file_id, ord)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS commits (
  id INTEGER PRIMARY KEY,
  hash TEXT NOT NULL UNIQUE,
  ts INTEGER NOT NULL,
  author TEXT NOT NULL,
  email TEXT NOT NULL,
  subject TEXT NOT NULL,
  files INTEGER NOT NULL,
  added INTEGER NOT NULL,
  deleted INTEGER NOT NULL,
  boundary INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS commits_ts ON commits(ts);
CREATE TABLE IF NOT EXISTS changes (
  commit_id INTEGER NOT NULL,
  path TEXT NOT NULL,
  added INTEGER NOT NULL,
  deleted INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS changes_path ON changes(path);
CREATE INDEX IF NOT EXISTS changes_commit ON changes(commit_id);
CREATE TABLE IF NOT EXISTS file_history (
  path TEXT PRIMARY KEY,
  commits INTEGER NOT NULL,
  added INTEGER NOT NULL,
  deleted INTEGER NOT NULL,
  authors INTEGER NOT NULL,
  first_ts INTEGER NOT NULL,
  last_ts INTEGER NOT NULL,
  top_author TEXT NOT NULL,
  top_author_share REAL NOT NULL
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS cochange (
  a TEXT NOT NULL,
  b TEXT NOT NULL,
  shared INTEGER NOT NULL,
  degree REAL NOT NULL,
  PRIMARY KEY (a, b)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS cochange_b ON cochange(b);
"#;

const TABLES: &[&str] = &[
    "meta",
    "files",
    "symbols",
    "imports",
    "file_edges",
    "symbol_edges",
    "file_metrics",
    "cycles",
    "dead_symbols",
    "commits",
    "changes",
    "file_history",
    "cochange",
];

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("stored facts could not be decoded: {0}")]
    Json(#[from] serde_json::Error),
    #[error("no index at {0}; run `atlas index` first")]
    Missing(String),
    #[error("{0} was written by a different version of Atlas (schema {1}, expected {2}); run `atlas index` again")]
    Version(String, i32, i32),
    #[error("could not create {0}: {1}")]
    Io(String, std::io::Error),
    #[error(
        "{0} is an SQLite database that Ronin Atlas did not write, so it was left untouched; pass another --db (or delete the file if it is an unfinished index)"
    )]
    Foreign(String),
}

/// What the index remembers about a file between runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileState {
    pub id: i64,
    pub size: i64,
    pub mtime_ns: i64,
    pub hash: String,
}

/// A file with its stored facts.
pub struct StoredFile {
    pub id: i64,
    pub path: String,
    pub lang: Lang,
    pub facts: FileFacts,
}

pub struct Store {
    conn: Connection,
    /// Opened by `Store::open`: the index goes back to rollback-journal mode when this is dropped.
    writer: bool,
}

impl Store {
    /// Opens (or creates) an index for writing. An index from another schema version is rebuilt.
    pub fn open(path: &Path) -> Result<Store, StoreError> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| StoreError::Io(dir.display().to_string(), e))?;
        }
        let conn = Connection::open(path)?;
        // Checked before anything is written, the journal mode included.
        if !is_atlas_or_empty(&conn)? {
            return Err(StoreError::Foreign(path.display().to_string()));
        }
        // From here on, an early return drops the store, which restores the journal mode.
        let store = Store { conn, writer: true };
        let conn = &store.conn;
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;")?;
        let version: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version != SCHEMA_VERSION {
            for t in TABLES {
                conn.execute_batch(&format!("DROP TABLE IF EXISTS {t};"))?;
            }
        }
        conn.execute_batch(SCHEMA)?;
        conn.execute_batch(&format!(
            "PRAGMA user_version = {SCHEMA_VERSION}; PRAGMA application_id = {APPLICATION_ID};"
        ))?;
        Ok(store)
    }

    /// Opens an existing index read-only (the server and `atlas query`).
    pub fn open_read_only(path: &Path) -> Result<Store, StoreError> {
        if !path.is_file() {
            return Err(StoreError::Missing(path.display().to_string()));
        }
        let conn =
            Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        let version: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version != SCHEMA_VERSION {
            return Err(StoreError::Version(path.display().to_string(), version, SCHEMA_VERSION));
        }
        Ok(Store { conn, writer: false })
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    pub fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    pub fn meta(&self, key: &str) -> Result<Option<String>, StoreError> {
        Ok(self.conn.query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0)).optional()?)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO meta(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    /// Stat data and content hash of every indexed file, by path.
    pub fn file_states(&self) -> Result<HashMap<String, FileState>, StoreError> {
        let mut stmt = self.conn.prepare("SELECT path, id, size, mtime_ns, hash FROM files")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                FileState { id: r.get(1)?, size: r.get(2)?, mtime_ns: r.get(3)?, hash: r.get(4)? },
            ))
        })?;
        Ok(rows.collect::<Result<HashMap<_, _>, _>>()?)
    }

    /// Every file with its facts, ordered by path. Decoding runs in parallel.
    pub fn load_files(&self) -> Result<Vec<StoredFile>, StoreError> {
        use rayon::prelude::*;
        let mut stmt = self.conn.prepare("SELECT id, path, lang, facts FROM files ORDER BY path")?;
        let raw: Vec<(i64, String, String, String)> =
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<Result<_, _>>()?;
        raw.into_par_iter()
            .map(|(id, path, lang, facts)| {
                let facts: FileFacts = serde_json::from_str(&facts)?;
                let lang = Lang::parse(&lang).unwrap_or(facts.lang);
                Ok(StoredFile { id, path, lang, facts })
            })
            .collect()
    }
}

/// An index is in WAL mode while it is written, so the server and `atlas query` can read it at the
/// same time. Left in WAL mode, every later read-only connection creates `-wal` and `-shm` files
/// that it cannot remove, and they stayed next to the index after `atlas index` (whose report reads
/// the index again), `atlas query` and `atlas serve` had exited. So the writer leaves the index in
/// rollback-journal mode, and the next writer switches to WAL again. Best effort, without waiting:
/// if another connection has the index open at this moment, it stays in WAL mode, which is harmless.
impl Drop for Store {
    fn drop(&mut self) {
        if self.writer {
            let _ = self.conn.busy_timeout(std::time::Duration::ZERO);
            let _ = self.conn.query_row("PRAGMA journal_mode = DELETE", [], |r| r.get::<_, String>(0));
        }
    }
}

/// True for a new or empty database and for an index that Atlas wrote: one with Atlas's application
/// id, or (indexes written before the id was set) a `meta` table that records an Atlas version.
fn is_atlas_or_empty(conn: &Connection) -> Result<bool, StoreError> {
    let objects: i64 = conn.query_row("SELECT COUNT(*) FROM sqlite_master", [], |r| r.get(0))?;
    if objects == 0 {
        return Ok(true);
    }
    let app: i32 = conn.query_row("PRAGMA application_id", [], |r| r.get(0))?;
    if app != 0 {
        return Ok(app == APPLICATION_ID);
    }
    // Another program's `meta` table may have other columns: a failing query means "not ours".
    let marked = conn
        .query_row("SELECT 1 FROM meta WHERE key IN ('atlas_version', 'repo_root') LIMIT 1", [], |_| Ok(()))
        .optional();
    Ok(matches!(marked, Ok(Some(()))))
}

/// Inserts or replaces a parsed file and its symbols. Returns the file id (kept stable on update).
pub fn upsert_file(
    tx: &Transaction<'_>,
    path: &str,
    size: u64,
    mtime_ns: i64,
    hash: &str,
    is_test: bool,
    facts: &FileFacts,
) -> Result<i64, StoreError> {
    let json = serde_json::to_string(facts)?;
    tx.execute(
        "INSERT INTO files(path, lang, size, mtime_ns, hash, lines, code_lines, complexity, max_nesting, functions, parse_errors, is_test, facts)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT(path) DO UPDATE SET lang = excluded.lang, size = excluded.size, mtime_ns = excluded.mtime_ns,
           hash = excluded.hash, lines = excluded.lines, code_lines = excluded.code_lines,
           complexity = excluded.complexity, max_nesting = excluded.max_nesting, functions = excluded.functions,
           parse_errors = excluded.parse_errors, is_test = excluded.is_test, facts = excluded.facts",
        params![
            path,
            facts.lang.as_str(),
            size as i64,
            mtime_ns,
            hash,
            facts.lines,
            facts.code_lines,
            facts.complexity,
            facts.max_nesting,
            facts.callables() as i64,
            facts.parse_errors,
            is_test,
            json
        ],
    )?;
    let id: i64 = tx.query_row("SELECT id FROM files WHERE path = ?1", [path], |r| r.get(0))?;
    tx.execute("DELETE FROM symbols WHERE file_id = ?1", [id])?;
    let mut stmt = tx.prepare_cached(
        "INSERT INTO symbols(file_id, ord, name, kind, container, parent_ord, exported, start_line, end_line, complexity, max_nesting, flags)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
    )?;
    for (i, s) in facts.symbols.iter().enumerate() {
        stmt.execute(params![
            id,
            i as i64,
            s.name,
            s.kind.as_str(),
            s.container,
            s.parent,
            s.exported,
            s.start_line,
            s.end_line,
            s.complexity,
            s.max_nesting,
            s.flags
        ])?;
    }
    Ok(id)
}

/// Records new stat data for a file whose content hash did not change.
pub fn touch_file(tx: &Transaction<'_>, id: i64, size: u64, mtime_ns: i64) -> Result<(), StoreError> {
    tx.execute("UPDATE files SET size = ?2, mtime_ns = ?3 WHERE id = ?1", params![id, size as i64, mtime_ns])?;
    Ok(())
}

pub fn delete_file(tx: &Transaction<'_>, id: i64) -> Result<(), StoreError> {
    tx.execute("DELETE FROM files WHERE id = ?1", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::FileFacts;

    #[test]
    fn round_trips_files_and_rebuilds_on_version_change() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("sub/atlas.db");
        let mut store = Store::open(&db).unwrap();
        let mut facts = FileFacts::empty(Lang::Python);
        facts.lines = 3;
        {
            let tx = store.conn_mut().transaction().unwrap();
            let id = upsert_file(&tx, "a.py", 10, 5, "h1", false, &facts).unwrap();
            let id2 = upsert_file(&tx, "a.py", 11, 6, "h2", false, &facts).unwrap();
            assert_eq!(id, id2, "ids stay stable on update");
            tx.commit().unwrap();
        }
        let states = store.file_states().unwrap();
        assert_eq!(states["a.py"].hash, "h2");
        assert_eq!(store.load_files().unwrap()[0].facts.lines, 3);
        drop(store);

        // An index written by another schema version is refused read-only and rebuilt read-write.
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch("PRAGMA user_version = 99;").unwrap();
        drop(conn);
        assert!(matches!(Store::open_read_only(&db), Err(StoreError::Version(_, 99, _))));
        let store = Store::open(&db).unwrap();
        assert!(store.file_states().unwrap().is_empty());
        assert!(matches!(Store::open_read_only(&dir.path().join("none.db")), Err(StoreError::Missing(_))));
    }

    #[test]
    fn leaves_other_programs_databases_alone() {
        let dir = tempfile::tempdir().unwrap();
        // Another program's database, with table names Atlas also uses.
        let db = dir.path().join("app.db");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE files (id INTEGER PRIMARY KEY, name TEXT); CREATE TABLE meta (k TEXT, v TEXT);
             INSERT INTO files(name) VALUES ('contract.pdf'); PRAGMA user_version = 3;",
        )
        .unwrap();
        drop(conn);
        assert!(matches!(Store::open(&db), Err(StoreError::Foreign(_))));
        let conn = Connection::open(&db).unwrap();
        let name: String = conn.query_row("SELECT name FROM files", [], |r| r.get(0)).unwrap();
        assert_eq!(name, "contract.pdf", "the table was not dropped");
        let mode: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
        assert_eq!(mode, "delete", "not even the journal mode was changed");
        drop(conn);

        // An index written before the application id existed is recognised by its meta table, rebuilt
        // and marked.
        let old = dir.path().join("old.db");
        let conn = Connection::open(&old).unwrap();
        conn.execute_batch(
            "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO meta VALUES ('atlas_version', '0.1.0'); PRAGMA user_version = 4;",
        )
        .unwrap();
        drop(conn);
        let store = Store::open(&old).unwrap();
        let app: i32 = store.conn().query_row("PRAGMA application_id", [], |r| r.get(0)).unwrap();
        assert_eq!(app, APPLICATION_ID);
        drop(store);
        assert!(Store::open(&old).is_ok(), "a marked index opens again");

        // An empty file is a new database.
        let empty = dir.path().join("empty.db");
        std::fs::write(&empty, b"").unwrap();
        assert!(Store::open(&empty).is_ok());
    }

    #[test]
    fn readers_leave_no_wal_files_behind() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("atlas.db");
        let side = |ext: &str| dir.path().join(format!("atlas.db-{ext}"));
        let mode = |s: &Store| -> String { s.conn().query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap() };

        let store = Store::open(&db).unwrap();
        store.set_meta("repo_name", "demo").unwrap();
        assert_eq!(mode(&store), "wal", "WAL while writing, so readers are not blocked");
        let reader = Store::open_read_only(&db).unwrap();
        assert_eq!(reader.meta("repo_name").unwrap().as_deref(), Some("demo"));
        drop(reader);
        drop(store);

        // The writer is gone: a reader (the report of `atlas index`, `atlas query`, the server)
        // creates nothing next to the index. With the index left in WAL mode it created both files.
        let reader = Store::open_read_only(&db).unwrap();
        assert_eq!(reader.meta("repo_name").unwrap().as_deref(), Some("demo"));
        assert_eq!(mode(&reader), "delete");
        drop(reader);
        assert!(!side("wal").exists(), "a reader left atlas.db-wal");
        assert!(!side("shm").exists(), "a reader left atlas.db-shm");

        // The next writer is in WAL mode again, and an index it cannot switch back (another
        // connection still open) stays readable.
        let store = Store::open(&db).unwrap();
        assert_eq!(mode(&store), "wal");
        let reader = Store::open_read_only(&db).unwrap();
        drop(store);
        assert_eq!(reader.meta("repo_name").unwrap().as_deref(), Some("demo"));
    }
}
