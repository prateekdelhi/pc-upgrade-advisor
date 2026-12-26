//! SQLite storage. The tables are the same as in the Python version, so its data/advisor.db can be reused.
use crate::models::{Res, now};
use rusqlite::{Connection, Params, Row};
use serde_json::Value;
use std::{cell::RefCell, collections::HashMap, path::{Path, PathBuf}, rc::Rc, time::Duration};

/// Append a new entry to change the tables; each runs once, in order.
const MIGRATIONS: &[&str] = &["
CREATE TABLE parts (
  id INTEGER PRIMARY KEY, category TEXT NOT NULL, name TEXT NOT NULL, brand TEXT NOT NULL DEFAULT '', key TEXT NOT NULL,
  specs TEXT NOT NULL DEFAULT '{}', extra TEXT NOT NULL DEFAULT '{}', score REAL, score_source TEXT, price REAL, url TEXT NOT NULL DEFAULT '',
  recommend INTEGER NOT NULL DEFAULT 0, status TEXT NOT NULL DEFAULT 'active', locked INTEGER NOT NULL DEFAULT 0,
  source TEXT NOT NULL, source_id TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE INDEX parts_key ON parts(category, key);
CREATE UNIQUE INDEX parts_source ON parts(source, source_id) WHERE source_id IS NOT NULL;
CREATE INDEX parts_status ON parts(status);
CREATE TABLE scans (id INTEGER PRIMARY KEY, data TEXT NOT NULL, overrides TEXT NOT NULL DEFAULT '{}', created_at TEXT NOT NULL);
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE sessions (token_hash TEXT PRIMARY KEY, expires_at INTEGER NOT NULL);
CREATE TABLE import_runs (id INTEGER PRIMARY KEY, importer TEXT NOT NULL, started_at TEXT NOT NULL, finished_at TEXT, state TEXT NOT NULL, message TEXT NOT NULL DEFAULT '',
  added INTEGER NOT NULL DEFAULT 0, updated INTEGER NOT NULL DEFAULT 0, skipped INTEGER NOT NULL DEFAULT 0, version TEXT);",
"CREATE TABLE benchmarks (id INTEGER PRIMARY KEY, created_at TEXT NOT NULL, data TEXT NOT NULL);",
"CREATE TABLE checks (id INTEGER PRIMARY KEY, created_at TEXT NOT NULL, kind TEXT NOT NULL, data TEXT NOT NULL);
DELETE FROM settings WHERE key='adminPassword'; DELETE FROM sessions;"];

thread_local! { static OPEN: RefCell<HashMap<PathBuf, Rc<Connection>>> = RefCell::new(HashMap::new()); }
/// One connection per thread, so a long import does not block the pages.
#[derive(Clone)]
pub struct Db { path: PathBuf }
impl Db {
    pub fn open(path: &Path) -> Res<Db> {
        if let Some(d) = path.parent() { std::fs::create_dir_all(d)?; }
        let db = Db { path: path.into() };
        let c = db.conn()?;
        c.query_row("PRAGMA journal_mode=WAL", [], |_| Ok(()))?;
        let v: usize = c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? as usize;
        for (i, m) in MIGRATIONS.iter().enumerate().skip(v) { c.execute_batch(&format!("BEGIN;{m}PRAGMA user_version={};COMMIT;", i + 1))?; }
        db.run("UPDATE import_runs SET state='failed', message='Stopped when the app closed', finished_at=? WHERE state='running'", [now()])?;
        Ok(db)
    }
    fn conn(&self) -> Res<Rc<Connection>> {
        OPEN.with(|o| {
            if let Some(c) = o.borrow().get(&self.path) { return Ok(c.clone()); }
            let c = Connection::open(&self.path)?;
            c.busy_timeout(Duration::from_secs(30))?;
            c.set_prepared_statement_cache_capacity(64);
            let c = Rc::new(c);
            o.borrow_mut().insert(self.path.clone(), c.clone());
            Ok(c)
        })
    }
    pub fn run(&self, sql: &str, p: impl Params) -> Res<usize> { Ok(self.conn()?.prepare_cached(sql)?.execute(p)?) }
    pub fn insert(&self, sql: &str, p: impl Params) -> Res<i64> { let c = self.conn()?; c.prepare_cached(sql)?.execute(p)?; Ok(c.last_insert_rowid()) }
    pub fn all<T>(&self, sql: &str, p: impl Params, f: impl FnMut(&Row) -> rusqlite::Result<T>) -> Res<Vec<T>> { let c = self.conn()?; let mut s = c.prepare_cached(sql)?; Ok(s.query_map(p, f)?.collect::<Result<_, _>>()?) }
    pub fn one<T>(&self, sql: &str, p: impl Params, f: impl FnMut(&Row) -> rusqlite::Result<T>) -> Res<Option<T>> { Ok(self.all(sql, p, f)?.into_iter().next()) }
    pub fn transaction<T>(&self, f: impl FnOnce() -> Res<T>) -> Res<T> {
        let c = self.conn()?;
        c.execute_batch("BEGIN IMMEDIATE")?;
        let r = f();
        c.execute_batch(if r.is_ok() { "COMMIT" } else { "ROLLBACK" })?;
        r
    }
    pub fn setting(&self, key: &str) -> Value { self.one("SELECT value FROM settings WHERE key=?", [key], |r| r.get::<_, String>(0)).ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null) }
    pub fn set(&self, key: &str, v: &Value) -> Res<()> { self.run("INSERT INTO settings VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value", (key, v.to_string()))?; Ok(()) }
}
