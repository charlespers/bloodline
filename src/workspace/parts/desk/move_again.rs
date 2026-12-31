//! No second writer in the working profile. If Chrome owns it, remember
//! the choice and do it on the next cold start, before Chrome opens it.
use super::{dir, read, running, snapshot};
use crate::paths::{self, Result};
use crate::setup::Place;
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) fn stage() -> PathBuf {
    dir().with_file_name("browser.moving")
}

pub fn lock() -> Result<fs::File> {
    let parent = dir().parent().unwrap().to_owned();
    if !parent.exists() {
        paths::private_dir(&parent)?
    }
    let file = fs::File::open(parent).map_err(|e| e.to_string())?;
    file.try_lock().map_err(|_| "Another move is in progress. Try again.")?;
    // A kill releases this lock but leaves an unpublished profile on disk.
    let old = stage();
    if old.join("move-id").is_file() {
        fs::remove_dir_all(&old).map_err(|e| e.to_string())?;
    } else if old.exists() {
        fs::remove_dir(&old).map_err(|_| format!("Check {} before moving.", old.display()))?;
    }
    Ok(file)
}

fn pending() -> PathBuf {
    dir().join("move-next")
}
pub(super) fn last() -> PathBuf {
    dir().with_file_name("move-last.json")
}
fn busy() -> bool {
    dir().join("SingletonLock").is_symlink() || running()
}
pub(super) fn source() -> Option<PathBuf> {
    let from = PathBuf::from(fs::read_to_string(dir().join("came-from")).ok()?);
    let choice = super::kin::source::find(&from).ok()?;
    (choice.chromium()? == super::super::engine(&Place::here()).ok()?).then_some(from)
}
pub(super) fn status() -> Value {
    json!({"pending":read(&pending()),"last":read(&last()),"refresh":source().is_some(),"undo":dir().join("previous.db").is_file()})
}

pub(super) fn choose(action: &str) -> Result<Value> {
    if action == "cancel" {
        fs::remove_file(pending()).map_err(|_| "There is no move waiting.")?;
        return Ok(json!({}));
    }
    if pending().exists() {
        return Err("A move is already waiting. Cancel it first.".into());
    }
    if action == "again" && source().is_none() {
        return Err("There is no matching browser profile.".into());
    }
    if action == "undoAgain" && !dir().join("previous.db").exists() {
        return Err("No sign-in update to undo.".into());
    }
    if !dir().join("move.json").exists() && !dir().join("came-from").exists() {
        return Err("No move to undo.".into());
    }
    if busy() {
        paths::write_private(&pending(), json!(action).to_string().as_bytes())?;
        return Ok(json!({"pending":action}));
    }
    apply(action)
}

pub fn before_launch() -> Result<bool> {
    let Some(action) = read(&pending()) else { return Ok(false) };
    if busy() {
        return Ok(false);
    }
    // Never replay a decision after an interrupted launch.
    fs::remove_file(pending()).map_err(|e| e.to_string())?;
    if let Err(why) = apply(action.as_str().unwrap_or_default()) {
        paths::write_private(&last(), json!({"error":why}).to_string().as_bytes())?;
    }
    Ok(true)
}
fn apply(action: &str) -> Result<Value> {
    let result = match action {
        "undo" => {
            // Nothing is deleted, including his changes since moving in.
            let aside = dir().with_file_name(format!("browser-set-aside-{}", paths::random()));
            fs::rename(dir(), &aside).map_err(|e| e.to_string())?;
            json!({"aside":aside})
        }
        "again" | "undoAgain" => {
            let undo = action == "undoAgain";
            let changed = refresh(undo)?;
            json!({"undone":undo,"changed":changed})
        }
        _ => return Err("Unknown move.".into()),
    };
    paths::write_private(&last(), result.to_string().as_bytes())?;
    Ok(result)
}
fn cookies(profile: &Path) -> PathBuf {
    if profile.join("Network/Cookies").is_file() { profile.join("Network") } else { profile.to_owned() }
}
fn refresh(undo: bool) -> Result<i64> {
    let path = cookies(&dir().join("Default")).join("Cookies");
    let temp = crate::session::profile()?;
    if !undo {
        let from = source().ok_or("The old browser profile was not found.")?;
        let db = snapshot(&cookies(&from), &temp.0, "Cookies")?;
        super::filter_cookies(&db)?;
    }
    let previous = dir().join("previous.db");
    let had = previous.is_file();
    if !had {
        paths::write_private(&previous, b"")?;
    }
    let update = || -> rusqlite::Result<i64> {
        let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.pragma_update(None, "journal_mode", "DELETE")?;
        db.execute("ATTACH ? AS saved", [previous.to_string_lossy()])?;
        if !undo {
            db.execute("ATTACH ? AS incoming", [temp.0.join("Cookies").to_string_lossy()])?;
        }
        let tx = db.transaction()?;
        // Match Chrome's actual unique index, including partition, scheme
        // and port. Never replace a different cookie just because names match.
        let columns = |schema: &str, table: &str| {
            tx.query_row("SELECT group_concat(name) FROM pragma_table_info(?1,?2)", [table, schema], |r| r.get::<_, String>(0))
        };
        let other = if undo { columns("saved", "new")? } else { columns("incoming", "cookies")? };
        if columns("main", "cookies")? != other {
            return Err(rusqlite::Error::InvalidQuery);
        }
        let key: String = tx.query_row(
            "SELECT group_concat('c.'||name||'=n.'||name,' AND ') FROM pragma_index_info('cookies_unique_index','main')
             HAVING count(*)=sum(name NOT GLOB '*[^a-z_]*') AND count(*)>=3",
            [],
            |r| r.get(0),
        )?;
        let changed = if undo {
            tx.execute_batch(&format!(
                "
              CREATE TEMP TABLE unchanged AS SELECT n.* FROM saved.new n JOIN cookies c ON {key} AND c.last_update_utc=n.last_update_utc;
              DELETE FROM cookies WHERE rowid IN (SELECT c.rowid FROM unchanged n JOIN cookies c ON {key});
              INSERT INTO cookies SELECT c.* FROM saved.old c WHERE EXISTS (SELECT 1 FROM unchanged n WHERE {key});
              DROP TABLE saved.old; DROP TABLE saved.new;"
            ))?;
            tx.query_row("SELECT count(*) FROM unchanged", [], |r| r.get(0))?
        } else {
            // A cookie missing here may have been signed out. Don't bring
            // it back just because the old profile still has it.
            let cutoff = dir()
                .join("came-from")
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_micros() as i64 + 11644473600000000)
                .unwrap_or(i64::MAX);
            tx.execute(
                &format!(
                    "CREATE TEMP TABLE newer AS SELECT n.* FROM incoming.cookies n LEFT JOIN cookies c ON {key}
                 WHERE n.is_httponly AND n.last_update_utc>coalesce(c.last_update_utc,?1)"
                ),
                [cutoff],
            )?;
            let n = tx.query_row("SELECT count(*) FROM newer", [], |r| r.get(0))?;
            if n == 0 {
                return Ok(0);
            }
            tx.execute_batch(&format!(
                "DROP TABLE IF EXISTS saved.old; DROP TABLE IF EXISTS saved.new;
                CREATE TABLE saved.new AS SELECT * FROM newer;
                CREATE TABLE saved.old AS SELECT c.* FROM cookies c JOIN newer n ON {key};
                INSERT OR REPLACE INTO cookies SELECT * FROM newer;"
            ))?;
            n
        };
        tx.commit()?;
        Ok(changed)
    };
    let result = update();
    if !had && !matches!(result, Ok(n) if n > 0) {
        let _ = fs::remove_file(&previous);
    }
    let n = result.map_err(|_| "The cookie files were busy or their formats differ. Quit Bloodline browser and try again.")?;
    if undo {
        let _ = fs::remove_file(previous);
    } else if n > 0 {
        let _ = fs::File::options().write(true).open(dir().join("came-from")).and_then(|f| f.set_modified(std::time::SystemTime::now()));
    }
    Ok(n)
}
