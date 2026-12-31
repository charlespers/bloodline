//! The memory part rewrites routines/ID/MEMORY.md from indexed facts. Import
//! that file once; free-form notes need one writer and their own directory.
use super::*;
use std::{path::PathBuf, sync::Mutex};

const MAX: usize = 16384;
static WRITER: Mutex<()> = Mutex::new(());

pub fn read_current(id: &str, import: bool) -> Result<(PathBuf, String), Fault> {
    let _guard = WRITER.lock().unwrap();
    read(id, import)
}
fn read(id: &str, import: bool) -> Result<(PathBuf, String), Fault> {
    let root = paths::config_file().with_file_name("routine-notes");
    let dir = root.join(paths::safe_name(id)?);
    let path = dir.join("MEMORY.md");
    let legacy = paths::config_file().with_file_name("routines");
    if root.is_symlink() || dir.is_symlink() || path.is_symlink() {
        return Err("Use a regular file for routine notes.".into());
    }
    let mut text = String::new();
    if path.exists() {
        text = files::text(&path, MAX)?
    } else if !legacy.is_symlink() && !legacy.join(id).is_symlink() && legacy.join(id).join("MEMORY.md").is_file() {
        text = files::text(&legacy.join(id).join("MEMORY.md"), MAX)?;
        if import {
            paths::private_dir(&dir)?;
            paths::write_private(&path, text.as_bytes())?;
        }
    }
    Ok((path, text))
}
pub fn get(ws: &Arc<Workspace>, _: Caller, a: Value) -> Reply {
    let id = required(&a, "id")?;
    Routine::current(&ws.store.read(), id)?;
    let (path, content) = read_current(id, true)?;
    let versions = rows(
        &ws.store.read(),
        "SELECT json_object('id',id,'sha256',sha256,'note',note,'at',at,'bytes',length(CAST(content AS BLOB)))
        FROM routine_memory_version WHERE routine=? ORDER BY id DESC LIMIT 50",
        [id],
        |r| r.get::<_, Value>(0),
    )?;
    let mut out = json!({"routine":id,"path":path,"content":content,"versions":versions,"max_bytes":MAX,"bytes":content.len(),
        "sha256":watch::sha256_hex(content.as_bytes())});
    if let Some(v) = a["version"].as_i64() {
        let old: String =
            ws.store
                .read()
                .query_row("SELECT content FROM routine_memory_version WHERE routine=? AND id=?", params![id, v], |r| r.get(0))?;
        out["diff_to_current"] = json!(watch::unified_diff(&old, &content));
        out["version_content"] = json!(old)
    }
    Ok(out)
}
pub fn put(ws: &Arc<Workspace>, caller: Caller, a: Value) -> Reply {
    write(ws, caller, a, false)
}
pub fn rollback(ws: &Arc<Workspace>, caller: Caller, a: Value) -> Reply {
    write(ws, caller, a, true)
}

fn write(ws: &Workspace, caller: Caller, a: Value, rollback: bool) -> Reply {
    front(caller)?;
    let id = required(&a, "id")?;
    let _guard = WRITER.lock().unwrap();
    Routine::current(&ws.store.read(), id)?;
    let (path, old) = read(id, true)?;
    let (content, note, restored) = if rollback {
        let (v, s): (i64, String) = ws.store.read().query_row(
            "SELECT id,content FROM routine_memory_version WHERE routine=?1 AND
            (id=?2 OR (?2 IS NULL AND content!=?3)) ORDER BY id DESC LIMIT 1",
            params![id, a["version"].as_i64(), old],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        (s, format!("Restored version {v}"), Some(v))
    } else {
        let mut s = String::new();
        if a["append"] == true && !old.is_empty() {
            s.push_str(&old);
            if !old.ends_with('\n') {
                s.push('\n')
            }
        }
        s.push_str(required(&a, "content")?);
        (s, a["note"].as_str().unwrap_or("").to_string(), None)
    };
    if content.len() > MAX {
        return Err(Fault::new("large", "Routine notes can be up to 16 KB."));
    }
    let hash = watch::sha256_hex(content.as_bytes());
    let diff = watch::unified_diff(&old, &content);
    let now = now_secs();
    paths::private_dir(path.parent().unwrap())?;
    // Commit a snapshot before replacing the file. A full disk must not cost a manual edit.
    if !old.is_empty() {
        ws.change(|db,_|{
            db.execute("INSERT INTO routine_memory_version(routine,sha256,content,note,at)
                SELECT ?1,?2,?3,'Before edit',?4 WHERE ?2 IS NOT (SELECT sha256 FROM routine_memory_version WHERE routine=?1 ORDER BY id DESC LIMIT 1)",
                params![id,watch::sha256_hex(old.as_bytes()),old,now])?;
            Ok(())
        })?;
    }
    paths::write_private(&path, content.as_bytes())?;
    let version = ws.change(|db, c| {
        db.execute(
            "INSERT INTO routine_memory_version(routine,sha256,content,note,at) VALUES(?,?,?,?,?)",
            params![id, hash, content, note, now],
        )?;
        let v = db.last_insert_rowid();
        c.add("routines", "memory", id, json!({"routine":id,"version":v,"sha256":hash,"bytes":content.len(),"at":now}));
        Ok(v)
    })?;
    Ok(
        json!({"routine":id,"path":path,"version":version,"sha256":hash,"bytes":content.len(),"content":content,"diff":diff,"restored_from":restored}),
    )
}
