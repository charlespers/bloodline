//! Tasks, what was said in them, the projects they belong to, and half-written messages.
use super::engines;
use crate::paths;
use crate::workspace::{Caller, Changes, Fault, Module, Op, Reply, Workspace, args};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

/// What a task is doing. The engine sets it with `now`.
pub const STATES: [&str; 8] = ["idle", "queued", "working", "asking", "stuck", "done", "failed", "stopped"];

pub const MODULE: Module = Module {
    name: "tasks",
    migrations: &["
        CREATE TABLE project (id TEXT PRIMARY KEY, name TEXT NOT NULL, folder TEXT, made REAL NOT NULL, archived INTEGER NOT NULL DEFAULT 0);
        CREATE TABLE task (id TEXT PRIMARY KEY, project TEXT REFERENCES project, title TEXT NOT NULL, state TEXT NOT NULL DEFAULT 'idle',
          line TEXT NOT NULL DEFAULT '', engine TEXT, model TEXT, access TEXT NOT NULL DEFAULT 'guard', source TEXT NOT NULL DEFAULT 'user',
          made REAL NOT NULL, changed REAL NOT NULL, seen REAL NOT NULL DEFAULT 0, archived INTEGER NOT NULL DEFAULT 0);
        CREATE INDEX task_changed ON task (archived, changed DESC);
        CREATE TABLE message (id INTEGER PRIMARY KEY AUTOINCREMENT, task TEXT NOT NULL REFERENCES task ON DELETE CASCADE, at REAL NOT NULL,
          role TEXT NOT NULL, state TEXT NOT NULL, text TEXT NOT NULL, data TEXT NOT NULL DEFAULT '{}');
        CREATE INDEX message_task ON message (task, id);
        CREATE TABLE draft (place TEXT PRIMARY KEY, text TEXT NOT NULL, data TEXT NOT NULL DEFAULT '{}', at REAL NOT NULL);"],
    ops: &[
        ("task.list", Op::Read(list)),
        ("task.get", Op::Read(get)),
        ("task.new", Op::Write(new)),
        ("task.set", Op::Write(set)),
        ("task.send", Op::Write(send)),
        ("task.stop", Op::Write(stop)),
        ("project.list", Op::Read(projects)),
        ("project.put", Op::Write(put_project)),
        ("draft.get", Op::Read(draft)),
        ("draft.put", Op::Write(put_draft)),
    ],
    // Whatever was running when the daemon ended is not running now.
    start: |ws| {
        let _ = ws.change(|tx, changes| {
            let ids: Vec<String> = tx
                .prepare("SELECT id FROM task WHERE state IN ('queued', 'working', 'asking')")?
                .query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            tx.execute("UPDATE message SET state = 'cut' WHERE state = 'partial'", [])?;
            ids.iter().try_for_each(|id| now(tx, changes, id, "stopped", "The daemon was restarted"))
        });
    },
};

const FIELDS: &str = "id, project, title, state, line, engine, model, access, source, made, changed, seen, archived";
fn task(r: &Row) -> rusqlite::Result<Value> {
    Ok(json!({
        "id": r.get::<_, String>(0)?, "project": r.get::<_, Option<String>>(1)?, "title": r.get::<_, String>(2)?,
        "state": r.get::<_, String>(3)?, "line": r.get::<_, String>(4)?, "engine": r.get::<_, Option<String>>(5)?,
        "model": r.get::<_, Option<String>>(6)?, "access": r.get::<_, String>(7)?, "source": r.get::<_, String>(8)?,
        "made": r.get::<_, f64>(9)?, "changed": r.get::<_, f64>(10)?, "seen": r.get::<_, f64>(11)?, "archived": r.get::<_, bool>(12)?,
    }))
}
pub fn one(db: &Connection, id: &str) -> Reply {
    db.query_row(&format!("SELECT {FIELDS} FROM task WHERE id = ?"), [id], task).optional()?.ok_or_else(|| Fault::missing("task"))
}
fn message(r: &Row) -> rusqlite::Result<Value> {
    let data: Value = serde_json::from_str(&r.get::<_, String>(5)?).unwrap_or_default();
    Ok(json!({ "id": r.get::<_, i64>(0)?, "at": r.get::<_, f64>(1)?, "role": r.get::<_, String>(2)?, "state": r.get::<_, String>(3)?,
        "text": r.get::<_, String>(4)?, "data": data }))
}
/// Lists hear of it in "tasks", and whoever has it open in "task:ID".
pub fn tell(tx: &Connection, changes: &mut Changes, id: &str) -> Result<(), Fault> {
    let task = one(tx, id)?;
    changes.add("tasks", "task", id, task.clone());
    changes.add(format!("task:{id}"), "task", id, task);
    Ok(())
}

// ---- for engines and other modules
/// Sets what a task is doing, and says so in one line the user can read.
pub fn now(tx: &Connection, changes: &mut Changes, id: &str, state: &str, line: &str) -> Result<(), Fault> {
    if !STATES.contains(&state) {
        return Err(Fault::new("arguments", format!("There is no state \"{state}\".")));
    }
    tx.execute(
        "UPDATE task SET state = ?1, line = ?2, changed = unixepoch('subsec'),
        seen=CASE WHEN ?1='stopped' AND ?2='Stopped' THEN unixepoch('subsec') ELSE seen END WHERE id=?3",
        params![state, line, id],
    )?;
    if state == "working" && !line.is_empty() {
        super::wall::does(format!("task-{id}"), line.into());
    }
    tell(tx, changes, id)
}
/// Adds to a conversation. The role is "user", "agent", "tool" or "note". A "partial" one is completed with `write`.
pub fn say(tx: &Connection, changes: &mut Changes, id: &str, role: &str, state: &str, text: &str, data: &Value) -> Result<i64, Fault> {
    let row = params![id, role, state, text, data.to_string()];
    tx.execute("INSERT INTO message (task, at, role, state, text, data) VALUES (?, unixepoch('subsec'), ?, ?, ?, ?)", row)?;
    let number = tx.last_insert_rowid();
    tell_message(tx, changes, id, number)?;
    Ok(number)
}
/// Replaces a message's text. Do this every second or so while a model writes, and send the pieces in between with `Hub::live`.
#[allow(dead_code)]
pub fn write(tx: &Connection, changes: &mut Changes, id: &str, number: i64, state: &str, text: &str, data: &Value) -> Result<(), Fault> {
    tx.execute("UPDATE message SET state = ?, text = ?, data = ? WHERE id = ?", params![state, text, data.to_string(), number])?;
    tell_message(tx, changes, id, number)
}
fn tell_message(tx: &Connection, changes: &mut Changes, id: &str, number: i64) -> Result<(), Fault> {
    let now = tx.query_row("SELECT id, at, role, state, text, data FROM message WHERE id = ?", [number], message)?;
    changes.add(format!("task:{id}"), "message", &number.to_string(), now);
    Ok(())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct New {
    #[serde(default)]
    pub text: String,
    pub title: Option<String>,
    pub project: Option<String>,
    pub engine: Option<String>,
    pub model: Option<String>,
    /// "read", "guard" or "full".
    pub access: Option<String>,
    /// Who made it: "user", "routine:ID", "agent:THREAD".
    pub source: Option<String>,
    /// Attachments and what else goes with the first message.
    #[serde(default)]
    pub data: Option<Value>,
}
/// Makes a task and, when it has a text, starts on it.
pub fn make(ws: &Arc<Workspace>, mut a: New) -> Reply {
    let id = format!("t{}", &paths::random()[..10]);
    let line = a.text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("New task");
    let title = a.title.unwrap_or_else(|| line.chars().take(80).collect());
    let access = a.access.unwrap_or_else(|| "guard".into());
    if !["read", "guard", "full"].contains(&access.as_str()) {
        return Err(Fault::new("arguments", "The access is \"read\", \"guard\" or \"full\"."));
    }
    ws.change(|tx, changes| {
        if !a.source.as_deref().is_some_and(|s| s.starts_with("agent")) {
            engines::choose(tx, &mut a.engine, &mut a.model)?;
        }
        let row = params![id, a.project, title, a.engine, a.model, access, a.source.as_deref().unwrap_or("user")];
        tx.execute(
            "INSERT INTO task (id, project, title, engine, model, access, source, made, changed)
             VALUES (?, ?, ?, ?, ?, ?, ?, unixepoch('subsec'), unixepoch('subsec'))",
            row,
        )?;
        if !a.text.trim().is_empty() {
            say(tx, changes, &id, "user", "queued", &a.text, a.data.as_ref().unwrap_or(&json!({})))?;
        }
        tell(tx, changes, &id)
    })?;
    if !a.text.trim().is_empty() {
        begin(ws, &id, false)?
    }
    one(&ws.store.read(), &id)
}
/// The message is kept whatever happens. That nobody could take it shows in the task.
fn begin(ws: &Arc<Workspace>, id: &str, at_once: bool) -> Result<(), Fault> {
    if let Err(e) = engines::deliver(ws, id, at_once) {
        ws.change(|tx, changes| now(tx, changes, id, "failed", &e.message))?
    }
    Ok(())
}

// ---- operations
#[derive(Deserialize)]
#[serde(deny_unknown_fields, default)]
struct List {
    project: Option<String>,
    archived: bool,
    limit: u32,
}
impl Default for List {
    fn default() -> Self {
        List { project: None, archived: false, limit: 200 }
    }
}
fn list(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    let a: List = args(arg)?;
    let db = ws.store.list();
    let mut ask = db
        .prepare(&format!("SELECT {FIELDS} FROM task WHERE archived = ? AND (?2 IS NULL OR project = ?2) ORDER BY changed DESC LIMIT ?"))?;
    let rows = ask.query_map(params![a.archived, a.project, a.limit.min(1000)], task)?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?.into())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Get {
    id: String,
    /// Messages before this one.
    before: Option<i64>,
    #[serde(default = "fifty")]
    limit: u32,
}
fn fifty() -> u32 {
    50
}
fn get(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    let a: Get = args(arg)?;
    let db = ws.store.read();
    let mut ask = db.prepare(
        "SELECT id, at, role, state, text, data FROM message WHERE task = ? AND id < COALESCE(?, 9e18) ORDER BY id DESC LIMIT ?",
    )?;
    let mut messages = Vec::new();
    // One answer has to fit in one of Chrome's messages.
    let (mut size, mut more) = (0, false);
    for row in ask.query_map(params![a.id, a.before, a.limit.min(200) + 1], message)? {
        let row = row?;
        size += row.to_string().len();
        if messages.len() == a.limit.min(200) as usize || size > 600_000 && !messages.is_empty() {
            more = true;
            break;
        }
        messages.push(row);
    }
    messages.reverse();
    Ok(json!({ "task": one(&db, &a.id)?, "messages": messages, "more": more }))
}
// A selection, PDF or snapshot sent from Chrome can also be appended
// to a personal task. Its body is not the user's instructions.
pub(super) fn excerpt(data: &Value) -> bool {
    data.get("kind").is_some() || data.get("untrusted").is_some()
}
fn user_context(caller: Caller, arg: &Value) -> Result<(), Fault> {
    if caller == Caller::Agent && ["attach", "skills"].iter().any(|k| arg["data"].get(*k).is_some()) {
        return Err(Fault::new("forbidden", "Only the user can attach workspace items or start skills."));
    }
    Ok(())
}
fn new(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    user_context(caller, &arg)?;
    let mut a: New = args(arg)?;
    if caller == Caller::Agent && !a.source.as_ref().is_some_and(|s| s.starts_with("agent:")) {
        a.source = Some("agent".into())
    }
    make(ws, a)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    id: String,
    title: Option<String>,
    project: Option<String>,
    engine: Option<String>,
    model: Option<String>,
    access: Option<String>,
    archived: Option<bool>,
    /// The user has looked at it.
    #[serde(default)]
    seen: bool,
}
fn set(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    let a: Set = args(arg)?;
    if caller == Caller::Agent && (a.access.is_some() || a.project.is_some()) {
        return Err(Fault::new("forbidden", "Only the user can change what a task may do."));
    }
    if a.access.as_ref().is_some_and(|v| !["read", "guard", "full"].contains(&v.as_str())) {
        return Err(Fault::new("arguments", "The access is \"read\", \"guard\" or \"full\"."));
    }
    let _guard = (a.project.is_some() || a.archived.is_some() || a.access.is_some()).then(|| super::asks::DISPATCH.lock().unwrap());
    ws.change(|tx, changes| {
        // Naming title or project in SET fires search and conversation triggers even if neither changes.
        if let Set { id, seen, title: None, project: None, engine: None, model: None, access: None, archived: None } = &a {
            if !seen || tx.execute("UPDATE task SET seen=unixepoch('subsec') WHERE id=? AND seen<changed", [id])? == 0 {
                return Ok(());
            }
            return tell(tx, changes, id);
        }
        tx.execute(
            "UPDATE task SET title = COALESCE(?2, title), project = CASE WHEN ?3 = '' THEN NULL ELSE COALESCE(?3, project) END,
             engine = COALESCE(?4, engine), model = CASE WHEN ?5 = '' THEN NULL ELSE COALESCE(?5, model) END, access = COALESCE(?6, access),
             archived = COALESCE(?7, archived), seen = CASE WHEN ?8 THEN unixepoch('subsec') ELSE seen END WHERE id = ?1",
            params![a.id, a.title, a.project, a.engine, a.model, a.access, a.archived, a.seen],
        )?;
        // It counts at once, for the turn under way and for what waits behind it. What a routine or a wait may do is not set here.
        if let Some(access) = &a.access {
            tx.execute(
                "UPDATE route SET access=?2 WHERE message IN (SELECT id FROM message WHERE task=?1 AND role='user'
                 AND state IN ('queued','waiting','delivered') AND json_type(data,'$.routine') IS NULL
                 AND json_type(data,'$.run') IS NULL AND json_type(data,'$.wake') IS NULL)",
                params![a.id, access],
            )?;
        }
        tell(tx, changes, &a.id)
    })?;
    if a.access.is_some() {
        super::asks::moved();
        engines::narrowed(ws, &a.id);
    }
    one(&ws.store.read(), &a.id)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Send {
    id: String,
    text: String,
    #[serde(default)]
    data: Option<Value>,
    /// Hand it to the turn under way, not to the next one.
    #[serde(default)]
    now: bool,
}
fn send(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    user_context(caller, &arg)?;
    let mut a: Send = args(arg)?;
    if caller == Caller::Agent {
        let data = a.data.get_or_insert(json!({}));
        data.as_object_mut().ok_or("Give message data as an object.")?.entry("source").or_insert(json!("agent"));
    }
    let number = ws.change(|tx, changes| {
        let task = one(tx, &a.id)?;
        if caller == Caller::Front && task["engine"].as_str().is_none_or(str::is_empty) {
            let mut engine = None;
            let mut model = task["model"].as_str().map(String::from);
            engines::choose(tx, &mut engine, &mut model)?;
            tx.execute("UPDATE task SET engine=?,model=? WHERE id=?", params![engine, model, a.id])?;
            tell(tx, changes, &a.id)?;
        }
        say(tx, changes, &a.id, "user", "queued", &a.text, a.data.as_ref().unwrap_or(&json!({})))
    })?;
    begin(ws, &a.id, a.now)?;
    Ok(json!({ "message": number }))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Id {
    id: String,
}
fn stop(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    let a: Id = args(arg)?;
    engines::stop(ws, &a.id)?;
    one(&ws.store.read(), &a.id)
}
fn project(r: &Row) -> rusqlite::Result<Value> {
    Ok(json!({ "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "folder": r.get::<_, Option<String>>(2)?,
        "archived": r.get::<_, bool>(3)? }))
}
fn projects(ws: &Arc<Workspace>, _: Caller, _: Value) -> Reply {
    let db = ws.store.read();
    let mut ask = db.prepare("SELECT id, name, folder, archived FROM project ORDER BY archived, name COLLATE NOCASE")?;
    Ok(ask.query_map([], project)?.collect::<Result<Vec<_>, _>>()?.into())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Project {
    id: Option<String>,
    name: String,
    folder: Option<String>,
    #[serde(default)]
    archived: bool,
}
fn put_project(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    let mut a: Project = args(arg)?;
    a.folder = a.folder.map(|f| crate::paths::whole(&f).to_string_lossy().into_owned());
    if a.folder.as_ref().is_some_and(|f| !std::path::Path::new(f).is_absolute() || !std::path::Path::new(f).is_dir()) {
        return Err(Fault::new("arguments", "The folder must exist, with its whole path."));
    }
    let id = a.id.unwrap_or_else(|| format!("p{}", &paths::random()[..10]));
    ws.change(|tx, changes| {
        tx.execute(
            "INSERT INTO project (id, name, folder, made, archived) VALUES (?1, ?2, ?3, unixepoch(), ?4)
             ON CONFLICT (id) DO UPDATE SET name = ?2, folder = ?3, archived = ?4",
            params![id, a.name, a.folder, a.archived],
        )?;
        let now = tx.query_row("SELECT id, name, folder, archived FROM project WHERE id = ?", [&id], project)?;
        changes.add("tasks", "project", &id, now.clone());
        Ok(now)
    })
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Draft {
    /// A task's id, or "new".
    place: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    data: Option<Value>,
}
fn draft(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    let a: Draft = args(arg)?;
    let row = ws.store.read().query_row("SELECT text, data FROM draft WHERE place = ?", [&a.place], |r| {
        Ok(json!({ "text": r.get::<_, String>(0)?, "data": serde_json::from_str::<Value>(&r.get::<_, String>(1)?).unwrap_or_default() }))
    });
    Ok(row.optional()?.unwrap_or(json!({ "text": "", "data": {} })))
}
fn put_draft(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    let a: Draft = args(arg)?;
    let data = a.data.unwrap_or(json!({}));
    ws.change(|tx, changes| {
        let changed = if a.text.is_empty() && data == json!({}) {
            tx.execute("DELETE FROM draft WHERE place = ?", [&a.place])?
        } else {
            tx.execute(
                "INSERT INTO draft VALUES (?1, ?2, ?3, unixepoch()) ON CONFLICT(place)
                 DO UPDATE SET text=?2, data=?3, at=excluded.at WHERE text<>?2 OR data<>?3",
                params![a.place, a.text, data.to_string()],
            )?
        };
        if changed != 0 {
            changes.add("drafts", "draft", &a.place, json!({ "text": a.text, "data": data }));
        }
        Ok(json!({}))
    })
}
