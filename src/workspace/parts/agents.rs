//! Agents outside the workspace. The id is also the source on each question, e.g. codex:123.
mod act;
mod claims;
pub(super) mod diagnose;
mod page;
mod ports;
mod questions;
mod t3;
mod terminal;
use crate::workspace::{Caller, Changes, Fault, Module, Op, Reply, Workspace};
pub use act::{agent as above, in_terminal};
use rusqlite::{Connection, Row, params};
use serde_json::{Value, json};
use std::{
    sync::{Arc, OnceLock},
    thread,
    time::Duration,
};

pub const MODULE: Module = Module {
    name: "agents",
    migrations: &[
        "CREATE TABLE agent (id TEXT PRIMARY KEY,title TEXT NOT NULL,folder TEXT NOT NULL,state TEXT NOT NULL,
        line TEXT NOT NULL,since REAL NOT NULL,changed REAL NOT NULL,step TEXT NOT NULL DEFAULT '',repeats INTEGER NOT NULL DEFAULT 0);
        CREATE INDEX agent_recent ON agent(changed DESC);
        CREATE INDEX agent_thread ON agent(substr(id,instr(id,':')+1));
        CREATE TABLE t3_link (port INTEGER, env TEXT, state TEXT, why TEXT);
        INSERT INTO t3_link VALUES (0,'','off','');
        CREATE TABLE agent_claim (resource TEXT PRIMARY KEY,owner TEXT NOT NULL,expires REAL NOT NULL,waiting TEXT NOT NULL DEFAULT '[]');",
        "ALTER TABLE agent ADD COLUMN pid INTEGER;",
    ],
    ops: &[
        ("thread.hook", Op::Slow(terminal::event)),
        ("thread.ask", Op::Write(questions::ask)),
        ("thread.check", Op::Read(questions::check)),
        ("thread.list", Op::Read(list)),
        ("thread.page", Op::Slow(page::send)),
        ("thread.act", Op::Slow(act::act)),
        ("thread.hooks", Op::Slow(act::hooks)),
        ("thread.diagnose", Op::Slow(diagnose::start)),
        ("claim.list", Op::Read(claims::list)),
        ("claim.take", Op::Slow(claims::change)),
        ("port.list", Op::Slow(ports::list)),
        ("t3.connect", Op::Slow(t3::connect)),
        ("t3.status", Op::Read(t3::status)),
    ],
    start: |ws| {
        page::start(ws);
        terminal::restart(ws);
        questions::watch(ws);
        t3::start(ws);
        let ws = ws.clone();
        thread::spawn(move || watch(&ws));
    },
};

const ROW: &str = "SELECT id,title,folder,state,line,since,
    (SELECT json_group_array(id) FROM ask WHERE state='open' AND (source=agent.id OR source='thread:'||substr(agent.id,instr(agent.id,':')+1))) AS pending,changed,
    (SELECT json_object('receipt',receipt,'status',status) FROM hand WHERE hand.id=agent.id) FROM agent";
fn row(r: &Row) -> rusqlite::Result<Value> {
    let id: String = r.get(0)?;
    let source = id.split(':').next().unwrap_or_default();
    let asks: Vec<String> = serde_json::from_str(&r.get::<_, String>(6)?).unwrap_or_default();
    let state = if asks.is_empty() { r.get::<_, String>(3)? } else { "asking".into() };
    let delivery: Value = r.get::<_, Option<String>>(8)?.and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default();
    Ok(json!({"delivery":delivery,"id":id,"source":source,"title":r.get::<_,String>(1)?,"folder":r.get::<_,String>(2)?,
        "state":state,"line":r.get::<_,String>(4)?,"since":r.get::<_,f64>(5)?,"asks":asks,"changed":r.get::<_,f64>(7)?}))
}
fn list(ws: &Arc<Workspace>, _: Caller, _: Value) -> Reply {
    let db = ws.store.read();
    let mut q =
        db.prepare(&format!("{ROW} ORDER BY pending!='[]' DESC,state IN ('working','asking','stuck') DESC,changed DESC LIMIT 300"))?;
    // One that was never written to and is gone, without a word, tells him nothing.
    let gone = |id: &str| {
        let pid: Option<i32> = db.query_row("SELECT pid FROM agent WHERE id=? AND title=id", [id], |r| r.get(0)).unwrap_or_default();
        pid.is_some_and(|pid| !act::is(pid, id.split(':').next().unwrap_or_default()))
    };
    let all = q.query_map([], row)?.collect::<Result<Vec<_>, _>>()?;
    Ok(all.into_iter().filter(|t| t["title"] != t["id"] || !gone(t["id"].as_str().unwrap_or_default())).collect())
}
fn tell(db: &Connection, changes: &mut Changes, id: &str) -> Result<(), Fault> {
    let now = db.query_row(&format!("{ROW} WHERE id=?"), [id], row)?;
    changes.add("threads", "thread", id, now);
    Ok(())
}
fn short(s: &str, n: usize) -> String {
    let first = s.lines().map(str::trim).find(|s| !s.is_empty()).unwrap_or_default();
    if crate::hooks::sensitive(first) {
        return String::new();
    }
    first.chars().filter(|c| !c.is_control() && !matches!(*c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')).take(n).collect()
}
fn update(ws: &Arc<Workspace>, id: &str, title: &str, folder: &str, state: &str, line: &str, repeat: Option<&str>) -> Result<(), Fault> {
    ws.change(|tx, changes| {
        tx.execute(
            "INSERT INTO agent(id,title,folder,state,line,since,changed,step,repeats)
            VALUES(?1,coalesce(nullif(?2,''),?1),?3,?4,?5,unixepoch('subsec'),unixepoch('subsec'),coalesce(?6,''),1)
            ON CONFLICT(id) DO UPDATE SET title=coalesce(nullif(?2,''),agent.title),
            folder=coalesce(nullif(?3,''),agent.folder),state=?4,line=?5,changed=excluded.changed,
            step=coalesce(?6,agent.step),repeats=CASE WHEN ?6 IS NULL THEN agent.repeats WHEN ?6=agent.step THEN agent.repeats+1 ELSE 1 END,
            since=CASE WHEN agent.state=?4 AND agent.line=?5 THEN agent.since ELSE excluded.since END",
            params![id, short(title, 90), folder, state, short(line, if state == "asking" { 1000 } else { 180 }), repeat],
        )?;
        if repeat.is_some_and(|s| !s.is_empty()) {
            tx.execute(
                "UPDATE agent SET state='stuck',line='No progress after '||repeats||' tries: '||line WHERE id=? AND repeats>=3",
                [id],
            )?;
        }
        tell(tx, changes, id)
    })?;
    wake();
    Ok(())
}

// One deadline for every agent and lease. With no work there are no wake-ups.
static CLOCK: OnceLock<thread::Thread> = OnceLock::new();
fn wake() {
    if let Some(clock) = CLOCK.get() {
        clock.unpark();
    }
}
fn watch(ws: &Arc<Workspace>) {
    let _ = CLOCK.set(thread::current());
    loop {
        let at = ws.store.read().query_row(
            "SELECT min(due) FROM (
            SELECT min(changed)+300 AS due FROM agent WHERE state='working'
            UNION ALL SELECT min(expires) FROM hand WHERE body IS NOT NULL
            UNION ALL SELECT min(expires) FROM diagnosis
            UNION ALL SELECT min(expires) FROM agent_claim)",
            [],
            |r| r.get::<_, Option<f64>>(0),
        );
        match at {
            Ok(None) => thread::park(),
            Ok(Some(due)) if due > crate::jobs::now() => {
                thread::park_timeout(Duration::from_secs_f64((due - crate::jobs::now()).clamp(0.01, 600.)))
            }
            Ok(Some(_)) => {
                let done = ws.change(|tx, changes| {
                    claims::expire(tx, changes)?;
                    tx.execute("DELETE FROM diagnosis WHERE expires<=unixepoch()", [])?;
                    let mut expired = tx.prepare(
                        "UPDATE hand SET status='expired',body=NULL WHERE expires<=unixepoch() AND body IS NOT NULL RETURNING id"
                    )?;
                    for id in expired.query_map([], |r| r.get::<_, String>(0))? {
                        tell(tx, changes, &id?)?;
                    }
                    let mut q = tx.prepare(
                        "UPDATE agent SET state='stuck',line='No update for five minutes: '||line,since=unixepoch('subsec'),changed=unixepoch('subsec')
                        WHERE state='working' AND changed<=unixepoch('subsec')-300 RETURNING id",
                    )?;
                    for id in q.query_map([], |r| r.get::<_, String>(0))? {
                        tell(tx, changes, &id?)?;
                    }
                    Ok(())
                });
                if done.is_err() {
                    thread::sleep(Duration::from_secs(1));
                }
            }
            Err(_) => thread::sleep(Duration::from_secs(1)),
        }
    }
}

pub(super) fn cancel_pages(tx: &Connection, changes: &mut Changes) -> Result<(), Fault> {
    let mut q = tx.prepare(
        "UPDATE hand SET status=CASE WHEN body IS NULL THEN 'unknown' ELSE 'cancelled' END,
         body=NULL WHERE body IS NOT NULL OR status='sending' RETURNING id",
    )?;
    for id in q.query_map([], |r| r.get::<_, String>(0))? {
        tell(tx, changes, &id?)?;
    }
    Ok(())
}
