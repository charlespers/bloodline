//! `bloodline backup` and `restore`: tasks, questions, memory and settings in one file, which is a SQLite database like the store
//! itself. Sign-ins, cookies and answers that were secrets are never in it.
use crate::client;
use crate::jobs::now;
use crate::paths::{self, Result};
use crate::workspace::parts;
use rusqlite::{Connection, OpenFlags, params};
use serde_json::{Value, json};
use std::fs;
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

// BLOODLINE_HOME collapses these directories in tests. On the desktop
// only blobs live beside the database. Keep archive names portable.
const CONFIG: [&str; 4] = ["memory", "skills", "projects", "routine-notes"];

fn destination(name: &str) -> Result<PathBuf> {
    let mut base = match Path::new(name).components().next() {
        Some(Component::Normal(first)) if first == "blobs" => paths::state(),
        Some(Component::Normal(first)) if CONFIG.iter().any(|f| first == *f) => parts::memory::privacy::config_dir(),
        _ if matches!(name, "config.json" | "privacy.toml") => parts::memory::privacy::config_dir(),
        _ => return Err(format!("Strange backup path: {name:?}.")),
    };
    if !matches!(name, "config.json" | "privacy.toml") && Path::new(name).components().count() < 2 {
        return Err(format!("Strange backup path: {name:?}."));
    }
    for part in Path::new(name).components() {
        let Component::Normal(word) = part else { return Err(format!("Strange backup path: {name:?}.")) };
        base.push(word);
        if base.is_symlink() {
            return Err(format!("{} is a link. Nothing was restored.", base.display()));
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
    db.execute("VACUUM INTO ?", [to.to_string_lossy()]).map(|_| ()).map_err(said)
}
fn files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut all = Vec::new();
    if dir.is_symlink() || !dir.try_exists().map_err(said)? {
        return Ok(all);
    }
    for entry in fs::read_dir(dir).map_err(said)? {
        let entry = entry.map_err(said)?;
        let kind = entry.file_type().map_err(said)?;
        if kind.is_dir() {
            all.extend(files(&entry.path())?);
        } else if kind.is_file() {
            all.push(entry.path())
        }
    }
    Ok(all)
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
    let tables: Vec<String> = {
        let mut ask = tx.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'secret%'").map_err(said)?;
        ask.query_map([], |r| r.get(0)).and_then(Iterator::collect).map_err(said)?
    };
    for table in tables {
        tx.execute(&format!("DELETE FROM \"{table}\""), []).map_err(said)?;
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
    let add = |name: &str, data: &[u8]| tx.execute("INSERT INTO file VALUES (?, ?)", params![name, data]).map_err(said);
    let config = parts::memory::privacy::config_dir();
    let state = paths::state();
    for dir in CONFIG.into_iter().chain(["blobs"]) {
        let root = if dir == "blobs" { &state } else { &config };
        for path in files(&root.join(dir))? {
            if matches!(dir, "projects" | "routine-notes") && path.file_name().is_none_or(|n| n != "MEMORY.md") {
                continue;
            }
            let name = path.strip_prefix(root).unwrap().to_str().ok_or("Use UTF-8 filenames in the workspace.")?;
            add(name, &fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?)?;
        }
    }
    let rules = config.join("privacy.toml");
    if rules.is_file() && !rules.is_symlink() {
        add("privacy.toml", &fs::read(rules).map_err(said)?)?;
    }
    if let Some(mut config) = fs::read(paths::config_file()).ok().and_then(|t| serde_json::from_slice::<Value>(&t).ok()) {
        // They hold commands, not values, but a command can have a value in it.
        config.as_object_mut().map(|c| c.remove("secrets"));
        add("config.json", config.to_string().as_bytes())?;
    }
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
        p.parent() == Some(&dir)
            && p.extension().is_some_and(|s| s == "bloodline")
            && p.file_stem().and_then(|f| f.to_str()).is_some_and(|s| s.parse::<f64>().is_ok())
    });
    old.sort();
    old.iter().rev().skip(3).for_each(|f| drop(fs::remove_file(f)));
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
    let mut ask = db.prepare("SELECT name FROM file").map_err(say)?;
    let names: Vec<String> = ask.query_map([], |r| r.get(0)).and_then(Iterator::collect).map_err(say)?;
    for name in &names {
        destination(name)?;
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
    if store().exists() {
        println!("What was here before is in {}.", before_update()?.display())
    }
    let next = paths::state().join("workspace.next");
    let _ = fs::remove_file(&next);
    copy(from, &next)?;
    // Read one file at a time; backups can contain many large pictures.
    let mut read = db.prepare("SELECT data FROM file WHERE name=?").map_err(say)?;
    for name in names {
        let path = destination(&name)?;
        if matches!(name.as_str(), "config.json" | "privacy.toml") && path.exists() {
            println!("Your settings here were kept: {}.", path.display());
            continue;
        }
        let data: Vec<u8> = read.query_row([name], |r| r.get(0)).map_err(say)?;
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
