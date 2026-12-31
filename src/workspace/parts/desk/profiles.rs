//! Which of his Chrome profiles may show the workspace. The policy puts the panel into all of them, also one he uses for work or
//! shows to others, and Chrome doesn't say which one is calling. So the panel says it, with a name it made up once and keeps.
use crate::jobs::now;
use crate::workspace::hub::Line;
use crate::workspace::{Fault, Reply, Workspace};
use rusqlite::params;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex, Weak};

pub const TABLE: &str = "CREATE TABLE profile (id TEXT PRIMARY KEY, allowed INTEGER NOT NULL, first REAL NOT NULL, seen REAL NOT NULL);";
/// Connections from Chrome, by profile.
static OPEN: Mutex<Vec<(String, Weak<Line>)>> = Mutex::new(Vec::new());

/// A panel that was installed anew has forgotten its names. So has one on a machine this store was brought to.
pub fn same_panel(ws: &Workspace, id: Option<String>) -> Result<(), Fault> {
    let Some(id) = id else { return Ok(()) };
    let db = ws.store.read();
    if db.execute("INSERT INTO desk VALUES ('panel', ?1) ON CONFLICT DO UPDATE SET value = ?1 WHERE value <> ?1", [&id])? == 1 {
        db.execute("DELETE FROM profile", [])?;
    }
    Ok(())
}
/// The first words of a connection from Chrome. The first profile ever is his, and so is that of the browser
/// `bloodline browser` starts. Any later one waits until he allows it.
pub fn hello(ws: &Workspace, line: &Arc<Line>, arg: &Value) -> Result<String, Fault> {
    let id = arg["profile"].as_str().filter(|id| id.len() <= 64).unwrap_or_default().to_string();
    if !id.is_empty() {
        ws.store.read().execute(
            "INSERT INTO profile VALUES (?1, ?3 OR NOT EXISTS (SELECT 1 FROM profile WHERE allowed), ?2, ?2) ON CONFLICT DO UPDATE SET seen = ?2",
            params![id, now(), arg["own"] == true],
        )?;
    }
    let mut open = OPEN.lock().unwrap();
    open.retain(|(_, l)| l.strong_count() > 0);
    open.push((id.clone(), Arc::downgrade(line)));
    Ok(id)
}
/// Asked before every request from Chrome. A panel that doesn't say who it is may do all while there is nobody to tell it from.
pub fn may(ws: &Workspace, id: &str) -> Result<(), Fault> {
    let sql = "SELECT EXISTS (SELECT 1 FROM profile WHERE id = ? AND allowed) OR (?1 = '' AND NOT EXISTS (SELECT 1 FROM profile))";
    if ws.store.read().query_row(sql, [id], |r| r.get(0))? {
        return Ok(());
    }
    Err(Fault::new("unpaired", "This Chrome profile doesn't show your tasks. To allow it, run: bloodline profiles allow"))
}
fn connected(id: &str) -> usize {
    OPEN.lock().unwrap().iter().filter(|(i, l)| i == id && l.strong_count() > 0).count()
}
pub fn list(ws: &Arc<Workspace>) -> Reply {
    let db = ws.store.read();
    let mut ask = db.prepare("SELECT id, allowed, first, seen FROM profile ORDER BY seen DESC")?;
    let row = |r: &rusqlite::Row| {
        let id: String = r.get(0)?;
        let open = connected(&id);
        Ok(json!({ "id": id, "allowed": r.get::<_, bool>(1)?, "first": r.get::<_, f64>(2)?, "seen": r.get::<_, f64>(3)?, "open": open }))
    };
    Ok(ask.query_map([], row)?.collect::<Result<Vec<_>, _>>()?.into())
}
/// What it has open ends at once when it is no longer allowed, and starts again when it is.
pub fn set(ws: &Arc<Workspace>, id: &str, allowed: bool) -> Reply {
    if ws.store.read().execute("UPDATE profile SET allowed = ? WHERE id = ?", params![allowed, id])? == 0 {
        return Err(Fault::missing("profile"));
    }
    OPEN.lock().unwrap().iter().filter(|(i, _)| i == id).filter_map(|(_, l)| l.upgrade()).for_each(|l| l.cut());
    list(ws)
}

/// `bloodline profiles [allow | stop] [ID]`. Without an id, it is the one that called last.
pub fn command(words: Vec<String>) -> crate::paths::Result<bool> {
    use crate::workspace::bridge;
    let all = bridge::once("desk.profiles", json!({}))?;
    let all = all.as_array().cloned().unwrap_or_default();
    if let Some(word) = words.first() {
        let allow = match word.as_str() {
            "allow" => true,
            "stop" => false,
            _ => return Err("Usage: bloodline profiles [allow | stop] [ID]".into()),
        };
        let one =
            all.iter().find(|p| p["allowed"] != allow && words.get(1).is_none_or(|id| p["id"].as_str().is_some_and(|p| p.starts_with(id))));
        let one = one.ok_or(if allow { "No other Chrome profile has asked." } else { "No Chrome profile shows your tasks." })?;
        bridge::once("desk.profile", json!({ "id": one["id"], "allowed": allow }))?;
        println!("{}", if allow { "It shows your tasks now." } else { "It no longer shows your tasks." });
        return Ok(true);
    }
    for p in &all {
        let ago = (now() - p["seen"].as_f64().unwrap_or(0.0)) as u64;
        let ago = if p["open"] != 0 { "open now".into() } else { format!("last here {} minutes ago", ago / 60) };
        println!(
            "{} {}, {ago}",
            p["id"].as_str().and_then(|id| id.get(..8)).unwrap_or("unnamed"),
            if p["allowed"] == true { "shows your tasks" } else { "sees nothing" }
        )
    }
    if all.is_empty() {
        println!("The panel hasn't called yet. Open Chrome.")
    }
    Ok(true)
}
