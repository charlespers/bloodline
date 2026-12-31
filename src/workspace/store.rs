//! One SQLite file that only this user can open.
use super::{Fault, Hub, Module, Reply};
use crate::paths::Result;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior::Immediate, functions::FunctionFlags, params};
use serde_json::Value;
use std::collections::HashSet;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::{fs, mem};

pub struct Store {
    db: Mutex<Connection>,
    search: Mutex<Connection>,
    /// The keys of requests under way.
    busy: Mutex<HashSet<String>>,
    done: Condvar,
}
/// What one change did, for those who watch.
#[derive(Default)]
pub struct Changes(Vec<(String, String, String, Value)>);
impl Changes {
    /// `now` is the record as it is after the change, or null when it is gone. Only what a list needs, not whole texts.
    pub fn add(&mut self, scope: impl Into<String>, kind: &str, id: &str, now: Value) {
        self.0.push((scope.into(), kind.into(), id.into(), now))
    }
}

impl Store {
    pub fn open(file: &Path, modules: &[&Module]) -> Result<Store> {
        let fail = |e: rusqlite::Error| format!("{}: {e}", file.display());
        fs::OpenOptions::new().append(true).create(true).mode(0o600).open(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let mut db = Connection::open(file).map_err(fail)?;
        // SQLite's own knows only A to Z, so what he searched or forgot by name missed "Émile".
        db.create_scalar_function("lower", 1, FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC, |c| {
            Ok(c.get::<Option<String>>(0)?.map(|s| s.to_lowercase()))
        })
        .map_err(fail)?;
        db.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL; PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;
             CREATE TABLE IF NOT EXISTS migration (module TEXT NOT NULL, number INTEGER NOT NULL, PRIMARY KEY (module, number));
             CREATE TABLE IF NOT EXISTS event (seq INTEGER PRIMARY KEY AUTOINCREMENT, at REAL NOT NULL, scope TEXT NOT NULL, kind TEXT NOT NULL,
               id TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS request (key TEXT PRIMARY KEY, what TEXT NOT NULL, answer TEXT NOT NULL, at REAL NOT NULL);",
        )
        .map_err(fail)?;
        let mut pending = Vec::new();
        for module in modules {
            let had = db
                .query_row("SELECT COUNT(*) FROM migration WHERE module = ?", [module.name], |r| r.get::<_, i64>(0))
                .map_err(fail)? as usize;
            if had > module.migrations.len() {
                let older = file.with_file_name("backups");
                return Err(format!(
                    "{} was written by a newer bloodline. Go back to that, or bring back what this one can read with: bloodline restore {}/NAME",
                    file.display(),
                    older.display()
                ));
            }
            if had < module.migrations.len() {
                pending.push((module, had));
            }
        }
        // The previous release knew logins with zero migrations; even its first table prevents rollback.
        if pending.iter().any(|(m, had)| *had > 0 || m.name == "logins")
            && db.query_row("SELECT EXISTS(SELECT 1 FROM migration)", [], |r| r.get::<_, bool>(0)).map_err(fail)?
        {
            super::parts::desk::backup::before_update()?;
        }
        // Install the whole version or none. One durable commit, not one disk sync per migration.
        let tx = db.transaction().map_err(fail)?;
        for (module, had) in pending {
            for (number, sql) in module.migrations.iter().enumerate().skip(had) {
                tx.execute_batch(sql).map_err(|e| format!("{} {number}: {e}", module.name))?;
                tx.execute("INSERT INTO migration VALUES (?, ?)", params![module.name, number as i64]).map_err(fail)?;
            }
        }
        tx.commit().map_err(fail)?;
        // Ranking a common word can read the entire index. One WAL reader, not one per keystroke.
        let search = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(fail)?;
        // Use the same mapped pages for restart checks as for normal work.
        for conn in [&db, &search] {
            conn.execute_batch("PRAGMA temp_store=MEMORY; PRAGMA mmap_size=268435456;").map_err(fail)?;
        }
        db.execute("DELETE FROM request WHERE at < unixepoch() - 86400", []).map_err(fail)?;
        db.execute("DELETE FROM event WHERE at < unixepoch() - 30 * 86400", []).map_err(fail)?;
        Ok(Store { db: Mutex::new(db), search: Mutex::new(search), busy: Mutex::default(), done: Condvar::new() })
    }
    /// For reading. Don't hold it while waiting for anything else.
    pub fn read(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap()
    }
    /// Only for read-only searches and as a barrier when forgetting. Always take it before the main lock.
    pub fn search(&self) -> MutexGuard<'_, Connection> {
        self.search.lock().unwrap()
    }
    /// Single SELECTs can borrow the WAL reader, but shouldn't queue behind a long search.
    pub fn list(&self) -> MutexGuard<'_, Connection> {
        self.search.try_lock().unwrap_or_else(|_| self.read())
    }
    pub fn seq(&self) -> std::result::Result<i64, Fault> {
        Ok(self.read().query_row("SELECT COALESCE(MAX(seq), 0) FROM event", [], |r| r.get(0))?)
    }
    pub fn change<T>(
        &self,
        hub: &Hub,
        work: impl FnOnce(&Transaction, &mut Changes) -> std::result::Result<T, Fault>,
    ) -> std::result::Result<T, Fault> {
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction_with_behavior(Immediate)?;
        let mut changes = Changes::default();
        let result = work(&tx, &mut changes)?;
        let mut told = Vec::new();
        for (scope, kind, id, now) in mem::take(&mut changes.0) {
            tx.execute("INSERT INTO event (at, scope, kind, id) VALUES (unixepoch('subsec'), ?, ?, ?)", params![scope, kind, id])?;
            told.push((tx.last_insert_rowid(), scope, kind, id, now));
        }
        tx.commit()?;
        // Still under the lock, so that everyone hears of changes in the order they happened.
        for (seq, scope, kind, id, now) in told {
            hub.changed(seq, &scope, &kind, &id, &now)
        }
        Ok(result)
    }
    /// The answer to a request that was sent before, or that of `work`, which is then kept for a day.
    pub fn once(&self, key: &str, what: &str, work: impl FnOnce() -> Reply) -> Reply {
        {
            let mut busy = self.busy.lock().unwrap();
            while busy.contains(key) {
                busy = self.done.wait(busy).unwrap()
            }
            busy.insert(key.into());
        }
        let before = self.before(key, what);
        let answer = match before {
            Ok(Some(answer)) => Ok(answer),
            Err(e) => Err(e),
            Ok(None) => work().and_then(|answer| {
                let row = params![key, what, answer.to_string()];
                self.read().execute("INSERT INTO request VALUES (?, ?, ?, unixepoch())", row)?;
                Ok(answer)
            }),
        };
        self.busy.lock().unwrap().remove(key);
        self.done.notify_all();
        answer
    }
    fn before(&self, key: &str, what: &str) -> std::result::Result<Option<Value>, Fault> {
        let row = self
            .read()
            .query_row("SELECT what, answer FROM request WHERE key = ?", [key], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)));
        match row.optional()? {
            None => Ok(None),
            Some((was, answer)) if was == what => Ok(Some(serde_json::from_str(&answer)?)),
            Some(_) => Err(Fault::new("conflict", "This key was used for another request.")),
        }
    }
}
