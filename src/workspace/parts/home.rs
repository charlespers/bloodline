//! What the first page of his browser shows: who waits for him, what was finished since he last looked, and his projects. One question
//! and one answer, so that a new tab costs one short read. The pages he left halfway are kept by the browser itself: ext/page/middle.js.
use super::{engines, tasks};
use crate::workspace::{Caller, Fault, Module, Op, Reply, Workspace, args};
use rusqlite::{Connection, Row, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

pub const MODULE: Module = Module {
    name: "home",
    // Tasks keep by themselves whether he has read them. Agents in a terminal or in T3 Code don't.
    migrations: &["CREATE TABLE home_seen (id TEXT PRIMARY KEY, at REAL NOT NULL) WITHOUT ROWID;"],
    ops: &[("home.get", Op::Read(get)), ("home.seen", Op::Write(seen))],
    start: |ws| {
        let _ = ws.store.read().execute("DELETE FROM home_seen WHERE id NOT IN (SELECT id FROM agent)", []);
    },
};

/// Older ones he finds in the list of tasks.
const DAYS: i64 = 7;
/// One row for each thing that waits. What holds an agent up comes first, the oldest on top, and then what went wrong.
const WAITS: &str = "SELECT * FROM (
    SELECT 'ask' kind, a.id, a.body->>'title' title, coalesce(t.title, g.title, '') line, a.made at, a.source,
        (a.body->>'$.default.at' IS NOT NULL) later
      FROM ask a LEFT JOIN task t ON t.id = a.task LEFT JOIN agent g ON g.id = (SELECT id FROM agent
        WHERE id = a.source OR a.source = 'thread:' || substr(id, instr(id, ':') + 1) LIMIT 1) WHERE a.state = 'open'
    UNION ALL
    SELECT 'task', id, title, line, changed, source, 2 FROM task WHERE NOT archived
      AND (state = 'stuck' OR state IN ('failed', 'stopped') AND changed > seen AND NOT (state = 'stopped' AND line = 'Stopped')
        AND line NOT LIKE '%you said no%')
      AND id NOT IN (SELECT task FROM ask WHERE state = 'open' AND task IS NOT NULL)
      AND NOT EXISTS (SELECT 1 FROM routine r WHERE task.source = 'routine:' || r.id AND r.consecutive_failures > 0 AND NOT r.deleted)
    UNION ALL
    SELECT 'agent', id, title, line, changed, id, 2 FROM agent WHERE state = 'stuck' AND changed > unixepoch() - 86400
      AND changed > coalesce((SELECT at FROM home_seen h WHERE h.id = agent.id), 0)
    UNION ALL
    SELECT 'routine', id, name, CASE WHEN paused_reason = 'budget' THEN 'Paused at its limit'
        ELSE (CASE WHEN enabled THEN 'Failed. ' ELSE 'Paused after three failures. ' END) || coalesce((SELECT error FROM routine_run
          WHERE routine = routine.id AND status = 'failed' ORDER BY started DESC LIMIT 1), '') END, coalesce(last_run, changed), id, 2
      FROM routine WHERE NOT deleted AND (enabled AND consecutive_failures > 0 OR NOT enabled AND paused_reason IN ('failures', 'budget'))
    ) ORDER BY later, CASE WHEN later < 2 THEN at ELSE -at END LIMIT 50";
/// What another agent had done is that agent's to read.
const DONE: &str = "
    SELECT 'task' kind, id, title, line, changed at, source FROM task WHERE NOT archived AND state = 'done' AND changed > seen
      AND changed > unixepoch() - ?1 AND source NOT LIKE 'agent%'
    UNION ALL
    SELECT 'agent', id, title, line, changed, id FROM agent WHERE state = 'done' AND changed > unixepoch() - ?1
      AND changed > coalesce((SELECT at FROM home_seen h WHERE h.id = agent.id), 0)
    ORDER BY at DESC LIMIT 50";
/// The ones he used last come first. An agent belongs to the project whose folder it runs in.
const PROJECTS: &str = "
    SELECT p.id, p.name,
      (SELECT count(*) FROM task t WHERE t.project = p.id AND NOT t.archived AND t.state IN ('working', 'queued')) +
      (SELECT count(*) FROM agent g WHERE g.state = 'working' AND (g.folder = p.folder OR substr(g.folder, 1, length(p.folder) + 1) = p.folder || '/'))
    FROM project p WHERE NOT p.archived
    ORDER BY max(p.made, coalesce((SELECT max(changed) FROM task t WHERE t.project = p.id), 0)) DESC LIMIT 50";

fn item(r: &Row) -> rusqlite::Result<Value> {
    let text = |i| r.get::<_, Option<String>>(i).map(|t| t.unwrap_or_default().chars().take(300).collect::<String>());
    Ok(
        json!({ "kind": r.get::<_, String>(0)?, "id": r.get::<_, String>(1)?, "title": text(2)?, "line": text(3)?, "at": r.get::<_, f64>(4)?,
        "source": r.get::<_, String>(5)? }),
    )
}
/// The plan a new task would go to now. Null when none takes work.
fn plan(db: &Connection) -> Option<String> {
    let (mut engine, mut model) = (None, None);
    engines::choose(db, &mut engine, &mut model).ok()?;
    db.query_row("SELECT coalesce(record->>'name', id) FROM engine WHERE id = ?", [engine?], |r| r.get(0)).ok()
}
fn get(ws: &Arc<Workspace>, _: Caller, _: Value) -> Reply {
    let db = ws.store.read();
    let waits = db.prepare_cached(WAITS)?.query_map([], item)?.collect::<Result<Vec<_>, _>>()?;
    let done = db.prepare_cached(DONE)?.query_map([DAYS * 86400], item)?.collect::<Result<Vec<_>, _>>()?;
    let project = |r: &Row| Ok(json!({ "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "working": r.get::<_, i64>(2)? }));
    let projects = db.prepare_cached(PROJECTS)?.query_map([], project)?.collect::<Result<Vec<_>, _>>()?;
    Ok(json!({ "waits": waits, "done": done, "projects": projects, "plan": plan(&db) }))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Seen {
    /// Of tasks and agents, as in `done`, each with its `at`: what it has done since stays new.
    items: Vec<(String, f64)>,
    /// He changed his mind.
    #[serde(default)]
    undo: bool,
}
fn seen(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user can say what they have read."));
    }
    let a: Seen = args(arg)?;
    ws.change(|tx, changes| {
        for (id, at) in &a.items {
            let to = if a.undo { 0. } else { *at };
            if tx.execute("UPDATE task SET seen = ? WHERE id = ?", params![to, id])? > 0 {
                tasks::tell(tx, changes, id)?
            } else {
                tx.execute("INSERT OR REPLACE INTO home_seen SELECT id, ? FROM agent WHERE id = ?", params![to, id])?;
                changes.add("home", "seen", id, json!({}))
            }
        }
        Ok(json!({}))
    })
}
