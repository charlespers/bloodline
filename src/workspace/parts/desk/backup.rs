//! `bloodline backup` and `restore`: tasks, questions, memory and settings in one file, which is a SQLite database like the store
//! itself. Sign-ins, cookies and answers that were secrets are never in it.
use crate::client;
use crate::jobs::now;
use crate::paths::{self, Result};
use crate::workspace::parts;
use rusqlite::{Connection, OpenFlags, params};
use serde_json::json;
use std::fs;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

// BLOODLINE_HOME collapses these directories in tests. On the desktop
// only blobs live beside the database. Keep archive names portable.
const CONFIG: [&str; 4] = ["memory", "skills", "projects", "routine-notes"];

fn destination(name: &str) -> Result<PathBuf> {
    let mut base = match name.split_once('/') {
        Some(("blobs", _)) => paths::state(),
        Some((dir, _)) if CONFIG.contains(&dir) => parts::memory::privacy::config_dir(),
        None if matches!(name, "config.json" | "privacy.toml") => parts::memory::privacy::config_dir(),
        _ => return Err(format!("Strange backup path: {name:?}.")),
    };
    let mut words = name.split('/').peekable();
    while let Some(word) = words.next() {
        if matches!(word, "" | "." | "..") {
            return Err(format!("Strange backup path: {name:?}."));
        }
        base.push(word);
        if base.is_symlink() {
            return Err(format!("{} is a link. Nothing was restored.", base.display()));
        }
        if base.try_exists().map_err(said)? && base.is_dir() != words.peek().is_some() {
            return Err(format!("{} is in the way. Nothing was restored.", base.display()));
        }
    }
    Ok(base)
}

fn store() -> PathBuf {
    paths::state().join("workspace.db")
}
fn said(e: impl ToString) -> String {
    e.to_string()
}
/// A whole copy, of what is in it now. It may be in use.
fn copy(from: &Path, to: &Path) -> Result<()> {
    let db = Connection::open_with_flags(from, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e| format!("{}: {e}", from.display()))?;
    db.busy_timeout(Duration::from_secs(10)).map_err(said)?;
    // Made by us first, so that nobody else can read it for a moment.
    fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(to).map_err(|e| format!("{}: {e}", to.display()))?;
    db.execute("VACUUM INTO ?", [to.to_string_lossy()]).map(|_| ()).inspect_err(|_| drop(fs::remove_file(to))).map_err(said)
}
fn files(dir: &Path) -> Result<Vec<PathBuf>> {
    if dir.is_symlink() || !dir.try_exists().map_err(said)? {
        return Ok(vec![]);
    }
    let entries = ignore::WalkBuilder::new(dir).standard_filters(false).build();
    entries
        .filter(|e| e.as_ref().map_or(true, |e| e.file_type().is_some_and(|t| t.is_file())))
        .map(|e| e.map(|e| e.into_path()).map_err(said))
        .collect()
}
pub fn backup(to: &Path) -> Result<()> {
    if to.exists() {
        return Err(format!("{} is there already. Choose another name.", to.display()));
    }
    if !store().exists() {
        return Err("There is nothing to back up yet.".into());
    }
    let work = paths::TempDir::new()?;
    let part = work.0.join("part.db");
    copy(&store(), &part)?;
    let mut db = Connection::open(&part).map_err(said)?;
    let tx = db.transaction().map_err(said)?;
    let secrets = "SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'secret%'";
    for table in tx.prepare(secrets).map_err(said)?.query_map([], |r| r.get::<_, String>(0)).map_err(said)? {
        tx.execute(&format!("DELETE FROM \"{}\"", table.map_err(said)?), []).map_err(said)?;
    }
    // Requests are kept for a day with their answers, whatever is in them.
    tx.execute_batch(
        "DELETE FROM request;
         UPDATE ask SET text = NULL WHERE json_extract(body, '$.kind') = 'secret';
         CREATE TABLE backup (version TEXT NOT NULL, at REAL NOT NULL);
         CREATE TABLE file (name TEXT PRIMARY KEY, data BLOB NOT NULL);",
    )
    .map_err(said)?;
    tx.execute("INSERT INTO backup VALUES (?, ?)", params![env!("CARGO_PKG_VERSION"), now()]).map_err(said)?;
    let config = parts::memory::privacy::config_dir();
    let state = paths::state();
    // Take only files in this snapshot that still exist. A missing upload must not prevent restoring it.
    for dir in CONFIG.into_iter().chain(["privacy.toml", "config.json", "blobs"]) {
        let root = if dir == "blobs" { &state } else { &config };
        for path in files(&root.join(dir))? {
            if matches!(dir, "projects" | "routine-notes") && path.file_name().is_none_or(|n| n != "MEMORY.md") {
                continue;
            }
            let name = path.strip_prefix(root).unwrap().to_str().ok_or("Use UTF-8 filenames in the workspace.")?;
            if let Some(id) = name.strip_prefix("blobs/")
                && !tx.prepare_cached("SELECT 1 FROM blob WHERE id=? AND whole").map_err(said)?.exists([id]).map_err(said)?
            {
                continue;
            }
            let mut data = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            if name == "config.json" {
                let mut settings: serde_json::Map<_, _> = serde_json::from_slice(&data).map_err(|e| format!("{}: {e}", path.display()))?;
                settings.remove("secrets");
                data = serde_json::to_vec(&settings).map_err(said)?;
            }
            tx.execute("INSERT INTO file VALUES (?, ?)", params![name, data]).map_err(said)?;
        }
    }
    tx.execute("DELETE FROM blob WHERE 'blobs/' || id NOT IN (SELECT name FROM file)", []).map_err(said)?;
    tx.commit().map_err(said)?;
    drop(db);
    // What was deleted is still in the pages of that file. A new copy has only what is left.
    copy(&part, to)
}
/// Before a new version changes how things are stored, so that he can go back to the one before. The last three are kept.
pub fn before_update() -> Result<PathBuf> {
    let dir = paths::state().join("backups");
    paths::private_dir(&dir)?;
    let to = dir.join(format!("{:.6}.bloodline", now()));
    backup(&to)?;
    let mut old = files(&dir)?;
    old.retain(|p| {
        p != &to
            && p.parent() == Some(&dir)
            && p.extension().is_some_and(|s| s == "bloodline")
            && p.file_stem().and_then(|f| f.to_str()).is_some_and(|s| s.parse::<f64>().is_ok())
    });
    old.sort();
    old.iter().rev().skip(2).for_each(|f| drop(fs::remove_file(f)));
    Ok(to)
}

pub fn restore(from: &Path) -> Result<()> {
    let say = |e: rusqlite::Error| format!("{} is not a backup of bloodline: {e}", from.display());
    let db = Connection::open_with_flags(from, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(say)?;
    db.query_row("SELECT version FROM backup", [], |_| Ok(())).map_err(say)?;
    let newer = {
        let mut ask = db.prepare("SELECT module, COUNT(*) FROM migration GROUP BY module").map_err(say)?;
        let had: Vec<(String, i64)> = ask.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).and_then(Iterator::collect).map_err(say)?;
        had.iter().any(|(name, had)| parts::ALL.iter().find(|m| m.name == name).is_none_or(|m| *had as usize > m.migrations.len()))
    };
    if newer {
        return Err("This backup is from a newer bloodline. Update this one first.".into());
    }
    let mut files = db.prepare("SELECT name, data FROM file").map_err(say)?;
    for name in files.query_map([], |r| r.get::<_, String>(0)).map_err(say)? {
        destination(&name.map_err(say)?)?;
    }
    if let Ok(link) = client::connect(None, false) {
        client::call(link, "bloodline/stop", json!({}))?;
    }
    paths::private_dir(&paths::state())?;
    // Whoever has this lock is the daemon. While we do, none can start.
    let lock = fs::File::create(paths::state().join("daemon.lock")).map_err(said)?;
    for i in 0.. {
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            break;
        }
        if i > 250 {
            return Err("The daemon didn't end. Nothing was changed.".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let next = paths::state().join("workspace.next");
    let _ = fs::remove_file(&next);
    copy(from, &next)?;
    if store().exists() {
        println!("What was here before is in {}.", before_update()?.display())
    }
    // Read one file at a time; backups can contain many large pictures.
    let mut rows = files.query([]).map_err(say)?;
    while let Some(row) = rows.next().map_err(say)? {
        let name: String = row.get(0).map_err(say)?;
        let path = destination(&name)?;
        if matches!(name.as_str(), "config.json" | "privacy.toml") && path.exists() {
            println!("Your settings here were kept: {}.", path.display());
            continue;
        }
        let data: Vec<u8> = row.get(1).map_err(say)?;
        paths::private_dir(path.parent().unwrap())?;
        paths::write_private(&path, &data)?;
    }
    let db = Connection::open(&next).map_err(said)?;
    db.execute_batch("DROP TABLE file; DROP TABLE backup; VACUUM;").map_err(said)?;
    drop(db);
    // The old one's journal must not be read into the new one.
    for end in ["-wal", "-shm"] {
        let _ = fs::remove_file(paths::state().join(format!("workspace.db{end}")));
    }
    fs::rename(&next, store()).map_err(said)
}
