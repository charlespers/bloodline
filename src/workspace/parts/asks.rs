//! Questions for the user, from every agent, for every front end. They are kept, so a restart or a closed panel loses none.
pub mod file;
pub mod named;
#[cfg(test)]
mod tests;
mod warn;
use crate::jobs::now;
use crate::paths;
use crate::workspace::{Caller, Changes, Fault, Module, Op, Reply, Workspace, args};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

pub const MODULE: Module = Module {
    name: "asks",
    migrations: &[
        "
        CREATE TABLE ask (id TEXT PRIMARY KEY, state TEXT NOT NULL DEFAULT 'open', source TEXT NOT NULL, task TEXT, made REAL NOT NULL,
          hash TEXT NOT NULL, body TEXT NOT NULL, choice TEXT, text TEXT, closed REAL);
        CREATE INDEX ask_open ON ask (state, made);",
        "CREATE TABLE site_block(origin TEXT PRIMARY KEY);
         CREATE TABLE reviewed(id TEXT PRIMARY KEY,task TEXT NOT NULL REFERENCES task,origin TEXT NOT NULL,
             account TEXT NOT NULL,worker TEXT NOT NULL,once_only INTEGER NOT NULL,words TEXT NOT NULL);
         CREATE TRIGGER end_reviews AFTER UPDATE OF state,archived ON task
             WHEN new.archived OR new.state IN ('done','stopped')
             BEGIN DELETE FROM reviewed WHERE task=new.id; END;",
        "ALTER TABLE ask ADD COLUMN edited TEXT; ALTER TABLE ask ADD COLUMN automatic INTEGER NOT NULL DEFAULT 0;",
        "CREATE TABLE agent_pause(paused INTEGER NOT NULL);INSERT INTO agent_pause VALUES (0);",
        "CREATE TABLE allowance(id TEXT PRIMARY KEY REFERENCES ask,task TEXT NOT NULL,fixed TEXT NOT NULL,
            total INTEGER NOT NULL,remaining INTEGER NOT NULL,revoked INTEGER NOT NULL DEFAULT 0);",
        "ALTER TABLE ask ADD COLUMN took REAL;",
    ],
    ops: &[
        ("ask.question", Op::Write(question)),
        ("ask.list", Op::Read(list)),
        ("ask.get", Op::Read(get)),
        ("ask.answer", Op::Write(answer)),
        ("site.block", Op::Write(block)),
        ("site.list", Op::Read(|ws, _, _| Ok(json!(sites(&ws.store.read())?)))),
        ("snapshot.allow", Op::Write(allow_copy)),
        ("snapshot.read", Op::Slow(read_copy)),
        ("agents.pause", Op::Slow(|ws, caller, _| pause(ws, caller, true))),
        ("agents.go", Op::Slow(|ws, caller, _| pause(ws, caller, false))),
        ("agents.state", Op::Read(|_, _, _| Ok(json!({"paused":paused()})))),
        ("grant.list", Op::Read(grants)),
        ("grant.revoke", Op::Write(revoke)),
    ],
    start: |ws| {
        PAUSED.store(ws.store.read().query_row("SELECT paused FROM agent_pause", [], |r| r.get(0)).unwrap_or(true), SeqCst);
        *BLOCKS.lock().unwrap() = sites(&ws.store.read()).ok();
        let _ = ws.change(|db, _| Ok(db.execute("DELETE FROM reviewed", [])?));
        let _ = ws.change(|db, _| Ok(db.execute("UPDATE allowance SET revoked=1 WHERE NOT revoked", [])?));
        // Only our own jobs lost their pages. Other modules may still collect their answers.
        if let Ok(open) = list(ws, Caller::Front, Value::Null) {
            for q in open.as_array().into_iter().flatten().filter(|q| q["job"].is_string()) {
                let _ = withdraw(ws, q["id"].as_str().unwrap(), "The daemon restarted and the page closed.");
            }
        }
        let on = ws.clone();
        let clock = std::thread::spawn(move || defaults(on));
        let _ = CLOCK.set(clock.thread().clone());
        changed(ws);
    },
};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    #[default]
    Question,
    /// Something is about to happen in the user's name.
    Act,
    SignIn,
    Secret,
    Takeover,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Choice {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub danger: bool,
}
/// A fact the user should look at twice, and why.
#[derive(Serialize, Deserialize, Clone)]
pub struct Mark {
    pub fact: usize,
    pub why: String,
}
/// What is taken for an answer when none has come by `at`.
#[derive(Serialize, Deserialize, Clone)]
pub struct Fallback {
    pub choice: String,
    pub at: f64,
}
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Ask {
    pub kind: Kind,
    pub job: Option<String>,
    pub grant: Option<Value>,
    pub editable: bool,
    /// "task:ID", "thread:KEY", "t3:ID", "claude:ID" or "codex:ID".
    pub source: String,
    pub task: Option<String>,
    pub title: String,
    /// What the agent says about it.
    pub words: String,
    /// What we saw ourselves: name and value.
    pub facts: Vec<(String, String)>,
    pub marks: Vec<Mark>,
    pub choices: Vec<Choice>,
    /// Whether the answer may be the user's own words.
    pub free: bool,
    /// A blob.
    pub picture: Option<String>,
    pub default: Option<Fallback>,
    /// What the agent entered on the page, when that is known. The rest is the page's own.
    #[serde(skip)]
    pub typed: Option<Vec<String>>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub automatic: bool,
    pub choice: String,
    pub text: Option<String>,
}

/// Those who wait look again when it moves.
static MOVED: (Mutex<u64>, Condvar) = (Mutex::new(0), Condvar::new());
static CLOCK: std::sync::OnceLock<std::thread::Thread> = std::sync::OnceLock::new();
fn changed(ws: &Arc<Workspace>) {
    if let Some(clock) = CLOCK.get() {
        clock.unpark();
    }
    if let Ok(d) = ws.daemon() {
        d.asks.changed()
    }
}
pub fn moved() {
    *MOVED.0.lock().unwrap() += 1;
    MOVED.1.notify_all()
}

pub(super) fn mentioned(words: &str, value: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || "@_+-".contains(c);
    words.match_indices(value).any(|(at, _)| {
        let before = &words[..at];
        let after = &words[at + value.len()..];
        !before.ends_with(part)
            && !after.starts_with(part)
            && !(before.ends_with('.') || after.strip_prefix('.').is_some_and(|s| s.starts_with(part)))
    })
}

/// Puts a question to the user.
pub fn open(ws: &Arc<Workspace>, ask: Ask) -> Result<String, Fault> {
    if ask.job.is_some() && (ask.source.starts_with("thread:task-") || ask.source.starts_with("thread:routine:")) {
        return super::engines::held(ws, ask);
    }
    insert(ws, ask)
}
pub(super) fn insert(ws: &Arc<Workspace>, mut ask: Ask) -> Result<String, Fault> {
    let made = now();
    if paused() {
        return Err(Fault::new("paused", "Agents are paused."));
    }
    if ask.default.is_some() && !safe_default(&ask) {
        return Err(Fault::new("arguments", "Only a question with a safe choice can have a default."));
    }
    let mut keys = std::collections::HashSet::new();
    if ask.choices.iter().any(|c| c.key.is_empty() || !keys.insert(&c.key)) {
        return Err(Fault::new("arguments", "Each choice needs a different key."));
    }
    if ask.choices.is_empty() && !ask.free {
        return Err(Fault::new("arguments", "A question needs choices, or \"free\"."));
    }
    if let Some(thread) = ask.source.strip_prefix("thread:")
        && ask.task.is_none()
    {
        let id = thread.strip_prefix("task:").unwrap_or(thread);
        ask.task = ws.store.read().query_row("SELECT id FROM task WHERE id=? AND NOT archived", [id], |r| r.get(0)).optional()?;
    }
    if ask.task.is_none() {
        ask.grant = None;
    }
    if ask.kind == Kind::Act {
        warn::mark(ws, &mut ask)?;
    }
    let id = format!("q{}", &paths::random()[..12]);
    let body = json!(ask).to_string();
    if body.len() > 400_000 {
        return Err(Fault::new("large", "The question is too large to review."));
    }
    let hash = paths::key(&format!("{id} {body}"));
    ws.change(|tx, changes| {
        if (ask.source.starts_with("task:") || ask.source.starts_with("login:"))
            && let Some(task) = &ask.task
        {
            super::tasks::now(tx, changes, task, "asking", "Waiting for your answer")?;
        }
        let row = params![id, ask.source, ask.task, made, hash, body];
        tx.execute("INSERT INTO ask (id, source, task, made, hash, body) VALUES (?, ?, ?, ?, ?, ?)", row)?;
        say(tx, changes, &id)
    })?;
    changed(ws);
    Ok(id)
}
/// Caller cancellation should signal moved(). The timeout also covers callers without a signal.
pub fn wait(ws: &Arc<Workspace>, id: &str, over: impl Fn() -> bool) -> Option<Answer> {
    let _hold = ws.hold("question");
    let end = std::time::Instant::now() + crate::ask::LONGEST;
    loop {
        let before = *MOVED.0.lock().unwrap();
        let sql = "SELECT state, choice, text,automatic FROM ask WHERE id = ?";
        let row = ws.store.read().query_row(sql, [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)));
        let (state, choice, text, automatic): (String, Option<String>, Option<String>, bool) = row.ok()?;
        if state != "open" {
            return choice.filter(|_| state == "answered").map(|choice| Answer { choice, text, automatic });
        }
        if over() || std::time::Instant::now() >= end {
            withdraw(ws, id, "The job ended, the page closed or the wait expired.").ok()?;
            continue;
        }
        let seen = MOVED.0.lock().unwrap();
        if *seen == before {
            drop(MOVED.1.wait_timeout(seen, Duration::from_secs(30).min(end.saturating_duration_since(std::time::Instant::now()))))
        }
    }
}
/// What we saw has changed while it is open. He sees the new facts, and an answer to the old ones is refused as stale.
pub fn amend(ws: &Arc<Workspace>, id: &str, facts: Vec<(String, String)>) -> Result<(), Fault> {
    let (old, hash): (String, String) =
        ws.store.read().query_row("SELECT body,hash FROM ask WHERE id=? AND state='open' AND source GLOB 'login:*'", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    let mut ask: Ask = serde_json::from_str(&old)?;
    if ask.facts == facts {
        return Ok(());
    }
    ask.facts = facts;
    let body = json!(ask).to_string();
    if body.len() > 400_000 {
        return Err(Fault::new("large", "The question is too large to review."));
    }
    // Even if the list changes back, an earlier answer must stay stale.
    ws.change(|tx, changes| {
        if tx.execute(
            "UPDATE ask SET body=?,hash=? WHERE id=? AND hash=? AND state='open'",
            params![body, paths::random() + &paths::random(), id, hash],
        )? == 1
        {
            say(tx, changes, id)?;
        }
        Ok(())
    })?;
    changed(ws);
    Ok(())
}
/// Takes a question back. One that has its answer stays answered.
pub fn withdraw(ws: &Arc<Workspace>, id: &str, why: &str) -> Result<(), Fault> {
    close(ws, id, None, |tx, _| {
        Ok(tx
            .execute("UPDATE ask SET state = 'withdrawn', text = ?, closed = ? WHERE id = ? AND state = 'open'", params![why, now(), id])?)
    })?;
    Ok(())
}
fn close(
    ws: &Arc<Workspace>,
    id: &str,
    hash: Option<&str>,
    work: impl FnOnce(&Connection, &mut Changes) -> Result<usize, Fault>,
) -> Result<bool, Fault> {
    let done = ws.change(|tx, changes| {
        if let Some(hash) = hash {
            let is: String =
                tx.query_row("SELECT hash FROM ask WHERE id = ?", [id], |r| r.get(0)).optional()?.ok_or(Fault::missing("question"))?;
            if is != hash {
                return Err(Fault::new("stale", "The question changed. Look at it again."));
            }
        }
        let done = work(tx, changes)? == 1;
        if done {
            say(tx, changes, id)?;
            // What it waited for is here. A slow site may take a while before the task itself has news.
            let sql = "SELECT t.id FROM ask a JOIN task t ON t.id=a.task WHERE a.id=? AND a.state='answered' AND a.source GLOB 'task:*' AND t.state='asking'
                AND NOT EXISTS (SELECT 1 FROM ask o WHERE o.task=t.id AND o.state='open')";
            let task: Option<String> = tx.query_row(sql, [id], |r| r.get(0)).optional()?;
            if let Some(task) = task {
                super::tasks::now(tx, changes, &task, "working", "Going on")?;
            }
        }
        Ok(done)
    })?;
    if done {
        moved();
        changed(ws);
    }
    Ok(done)
}

/// A front end hears of an open question in full, and of a closed one that it is gone from the list.
fn say(db: &Connection, changes: &mut Changes, id: &str) -> Result<(), Fault> {
    let now = one(db, id)?;
    changes.add("asks", "ask", id, if now["state"] == "open" { now } else { Value::Null });
    Ok(())
}
const COLUMNS: &str = "id, state, made, hash, body, choice, text, closed,automatic";
fn row(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    let mut all: Value = serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or_default();
    let more = json!({ "id": r.get::<_, String>(0)?, "state": r.get::<_, String>(1)?, "made": r.get::<_, f64>(2)?, "hash": r.get::<_, String>(3)?,
        "choice": r.get::<_, Option<String>>(5)?, "text": r.get::<_, Option<String>>(6)?, "closed": r.get::<_, Option<f64>>(7)?,"automatic":r.get::<_,bool>(8)? });
    if let (Some(all), Value::Object(more)) = (all.as_object_mut(), more) {
        all.extend(more)
    }
    Ok(all)
}
fn one(db: &Connection, id: &str) -> Reply {
    db.query_row(&format!("SELECT {COLUMNS} FROM ask WHERE id = ?"), [id], row).optional()?.ok_or(Fault::missing("question"))
}
fn list(ws: &Arc<Workspace>, _: Caller, _: Value) -> Reply {
    let db = ws.store.read();
    let mut all = db.prepare_cached(&format!("SELECT {COLUMNS} FROM ask WHERE state = 'open' ORDER BY made"))?;
    Ok(Value::Array(all.query_map([], row)?.collect::<Result<_, _>>()?))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Id {
    id: String,
}
fn get(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    let a: Id = args(arg)?;
    one(&ws.store.read(), &a.id)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Said {
    id: String,
    /// Of the question as the user saw it.
    hash: String,
    choice: String,
    text: Option<String>,
    grant: Option<Value>,
    /// Seconds the question was before the user's eyes.
    took: Option<f64>,
}
fn answer(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user can answer."));
    }
    answer_if(ws, arg, |_| Ok(()))
}
pub(super) fn answer_if(ws: &Arc<Workspace>, arg: Value, check: impl FnOnce(&Connection) -> Result<(), Fault>) -> Reply {
    let a: Said = args(arg)?;
    if paused() && a.choice != "no" {
        return Err(Fault::new("paused", "Agents are paused."));
    }
    let current = one(&ws.store.read(), &a.id)?;
    if current["state"] != "open" {
        return Err(Fault::new("stale", "That question is no longer open."));
    }
    if current["hash"] != a.hash {
        return Err(Fault::new("stale", "The question changed. Look at it again."));
    }
    let ask: Ask = serde_json::from_value(current)?;
    let edited = if !ask.free
        && let Some(text) = &a.text
    {
        if !ask.editable || a.choice != "yes" || text.is_empty() || text.len() > 4000 {
            return Err(Fault::new("arguments", "Only a message draft can be edited. Use up to 4000 bytes."));
        }
        Some(json!(edit(ask.facts.clone(), text)?).to_string())
    } else {
        None
    };
    let valid = if ask.free
        && let Some(text) = &a.text
    {
        a.choice == "text" && !text.trim().is_empty()
    } else {
        ask.choices.iter().any(|c| c.key == a.choice)
    };
    if !valid {
        return Err(Fault::new("arguments", "That isn't one of the choices."));
    }
    let count = match a.grant {
        Some(Value::Bool(true)) => 10,
        Some(Value::Bool(false)) | None => 0,
        Some(n) if n.as_u64().is_some_and(|n| (1..=10).contains(&n)) => n.as_u64().unwrap(),
        _ => return Err(Fault::new("arguments", "Allow one to ten more messages.")),
    };
    let done = close(ws, &a.id, Some(&a.hash), |tx, c| {
        check(tx)?;
        let row = params![a.choice, a.text, edited, now(), a.took, a.id];
        let n = tx.execute(
            "UPDATE ask SET state = 'answered', choice = ?, text = ?, edited = ?, closed = ?, took = ? WHERE id = ? AND state = 'open'",
            row,
        )?;
        if n == 1 && count > 0 {
            let offer = ask
                .grant
                .clone()
                .filter(|_| a.choice == "yes" && a.text.is_none() && ask.task.is_some())
                .ok_or(Fault::new("forbidden", "This action needs a separate answer each time."))?;
            tx.execute(
                "INSERT INTO allowance(id,task,fixed,total,remaining) VALUES (?,?,?,?,?)",
                params![a.id, ask.task, offer["fixed"].to_string(), count as i64, count as i64],
            )?;
            grant_change(tx, c, &a.id)?;
        }
        // From now on it is the agent's turn, also while the site takes its time to answer.
        let waits =
            "SELECT id FROM task WHERE id=? AND state='asking' AND NOT EXISTS(SELECT 1 FROM ask WHERE task=task.id AND state='open')";
        if n == 1
            && ask.source.starts_with("task:")
            && let Some(task) = tx.query_row(waits, [&ask.task], |r| r.get::<_, String>(0)).optional()?
        {
            super::tasks::now(tx, c, &task, "working", "Going on with your answer")?;
        }
        Ok(n)
    })?;
    if done && ask.source.starts_with("far:") {
        super::far::wake();
    }
    if done && ask.kind == Kind::Act && a.choice == "yes" {
        warn_others(ws, &ask)?;
    }
    if done { Ok(json!({})) } else { Err(Fault::new("stale", "That question is no longer open.")) }
}

/// Another card that goes to the same place was made before this yes. It has to say so before he says yes to it too.
fn warn_others(ws: &Arc<Workspace>, done: &Ask) -> Result<(), Fault> {
    for q in list(ws, Caller::Front, Value::Null)?.as_array().into_iter().flatten() {
        let mut ask: Ask = serde_json::from_value(q.clone())?;
        let Some(mark) = (ask.kind == Kind::Act && ask.facts.get(1) == done.facts.get(1))
            .then(|| warn::again(&ws.store.read(), &ask))
            .transpose()?
            .flatten()
        else {
            continue;
        };
        ask.marks.retain(|m| m.fact != mark.fact);
        ask.marks.push(mark);
        let id = q["id"].as_str().unwrap_or_default();
        ws.change(|tx, changes| {
            let new = params![json!(ask).to_string(), paths::random() + &paths::random(), id, q["hash"].as_str()];
            if tx.execute("UPDATE ask SET body=?,hash=? WHERE id=? AND hash=? AND state='open'", new)? == 1 {
                say(tx, changes, id)?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

fn grant_row(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    Ok(json!({"id":r.get::<_,String>(0)?,"task":r.get::<_,String>(1)?,"total":r.get::<_,i64>(2)?,
        "remaining":r.get::<_,i64>(3)?,"revoked":r.get::<_,bool>(4)?,"to":r.get::<_,String>(5)?}))
}
const GRANTS: &str = "SELECT a.id,a.task,total,remaining,revoked,json_extract(body,'$.grant.to') FROM allowance a JOIN ask ON ask.id=a.id";
fn grants(ws: &Arc<Workspace>, _: Caller, a: Value) -> Reply {
    let db = ws.store.read();
    let mut q = db.prepare(&format!("{GRANTS} WHERE NOT revoked AND remaining>0 AND (?1 IS NULL OR a.task=?1)"))?;
    Ok(Value::Array(q.query_map([a["task"].as_str()], grant_row)?.collect::<Result<_, _>>()?))
}
fn grant_change(db: &Connection, c: &mut Changes, id: &str) -> Result<(), Fault> {
    let g = db.query_row(&format!("{GRANTS} WHERE a.id=?"), [id], grant_row)?;
    c.add("asks", "grant", id, if g["revoked"] == true || g["remaining"] == 0 { Value::Null } else { g });
    Ok(())
}
fn revoke(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user can revoke a grant."));
    }
    let a: Id = args(arg)?;
    ws.change(|tx, c| {
        tx.execute("UPDATE allowance SET revoked=1 WHERE id=?", [&a.id])?;
        grant_change(tx, c, &a.id)?;
        Ok(json!({}))
    })
}
const VALID: &str = "NOT revoked AND remaining>0 AND task IN
    (SELECT id FROM task WHERE NOT archived AND state NOT IN ('done','stopped'))
    AND EXISTS(SELECT 1 FROM receipt WHERE answer=allowance.id AND state='sent')
    AND NOT EXISTS(SELECT 1 FROM receipt WHERE answer=allowance.id AND state!='sent')";
pub fn permitted(ws: &Workspace, fixed: &Value) -> Option<String> {
    ws.store
        .read()
        .query_row(
            &format!(
                "SELECT id FROM allowance WHERE
        (json_extract(fixed,'$[0]')=json_extract(?1,'$[0]') OR json_extract(fixed,'$[1]')=json_extract(?1,'$[1]')) AND {VALID}"
            ),
            [fixed.to_string()],
            |r| r.get(0),
        )
        .ok()
}
pub fn consume(db: &Connection, c: &mut Changes, id: &str) -> Result<(), Fault> {
    if db.execute(&format!("UPDATE allowance SET remaining=remaining-1 WHERE id=? AND {VALID}"), [id])? != 1 {
        return Err(Fault::new("stale", "The grant ended. Ask again."));
    }
    grant_change(db, c, id)
}

use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
static PAUSED: AtomicBool = AtomicBool::new(false);
static SWITCH: Mutex<()> = Mutex::new(());
pub static DISPATCH: Mutex<()> = Mutex::new(());
pub fn paused() -> bool {
    PAUSED.load(SeqCst)
}
fn pause(ws: &Arc<Workspace>, caller: Caller, stop: bool) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user can pause or resume agents."));
    }
    let _switch = SWITCH.lock().unwrap();
    if stop {
        {
            let _dispatch = DISPATCH.lock().unwrap();
            PAUSED.store(true, SeqCst);
        }
        ws.daemon()?.pause();
        super::show::pause(ws)?;
        moved();
    }
    let state = json!({"paused":stop});
    ws.change(|tx, c| {
        tx.execute("UPDATE agent_pause SET paused=?", [stop])?;
        if stop {
            super::agents::cancel_pages(tx, c)?;
        }
        c.add("asks", "agents", "all", state.clone());
        Ok(())
    })?;
    super::far::wake();
    if stop {
        let ids = {
            let db = ws.store.read();
            let mut q = db.prepare("SELECT id FROM task WHERE state IN ('queued','working','asking','stuck')")?;
            q.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?
        };
        for id in ids {
            super::engines::stop(ws, &id)?;
        }
        for q in list(ws, Caller::Front, Value::Null)?.as_array().into_iter().flatten().filter(|q| q["job"].is_string()) {
            withdraw(ws, q["id"].as_str().unwrap(), "Agents were paused.")?;
        }
    } else {
        PAUSED.store(false, SeqCst);
        changed(ws);
    }
    Ok(state)
}

// Read access is to an immutable copy supplied by a front end, never to
// a tab. A block discards earlier copies; unblocking cannot revive them.
static BLOCKS: Mutex<Option<Vec<String>>> = Mutex::new(None);
fn sites(db: &Connection) -> Result<Vec<String>, Fault> {
    Ok(db.prepare("SELECT origin FROM site_block ORDER BY origin")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
}
pub fn blocked(url: &str) -> bool {
    crate::session::origin(url).is_some_and(|origin| BLOCKS.lock().unwrap().as_ref().is_none_or(|v| v.iter().any(|o| o == origin)))
}
fn site(caller: Caller, a: &Value) -> Result<&str, Fault> {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user can change site access."));
    }
    let origin = a["origin"].as_str().unwrap_or_default();
    let host = origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://").filter(|h| matches!(h.split(':').next(), Some("localhost" | "127.0.0.1"))))
        .unwrap_or_default();
    let (host, port) = host.split_once(':').map_or((host, None), |(h, p)| (h, Some(p)));
    if host.is_empty()
        || host.split('.').any(|s| s.is_empty() || !s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
        || port.is_some_and(|p| p.starts_with('0') || p.parse::<u16>().is_err() || p == "443" && origin.starts_with("https:"))
    {
        return Err(Fault::new("arguments", "Use an exact HTTPS origin, without a path."));
    }
    Ok(origin)
}
fn block(ws: &Arc<Workspace>, caller: Caller, a: Value) -> Reply {
    let origin = site(caller, &a)?;
    let _dispatch = DISPATCH.lock().unwrap();
    let all = ws.change(|tx, c| {
        if a["blocked"] == false {
            tx.execute("DELETE FROM site_block WHERE origin=?", [origin])?;
        } else {
            tx.execute("INSERT OR IGNORE INTO site_block VALUES (?)", [origin])?;
            tx.execute("DELETE FROM reviewed WHERE origin=?", [origin])?;
        }
        let all = sites(tx)?;
        c.add("asks", "sites", "blocked", json!(all));
        Ok(all)
    })?;
    *BLOCKS.lock().unwrap() = Some(all);
    if let Ok(d) = ws.daemon() {
        d.pages.clear();
    }
    moved();
    Ok(json!({}))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CopyScope {
    task: String,
    origin: String,
    worker: String,
    account: String,
    text: Option<String>,
    scope: Option<String>,
    id: Option<String>,
}
fn allow_copy(ws: &Arc<Workspace>, caller: Caller, a: Value) -> Reply {
    site(caller, &a)?;
    let a: CopyScope = args(a)?;
    let Some(scope @ ("once" | "task")) = a.scope.as_deref() else { return Err(Fault::new("arguments", "Choose once or task.")) };
    let text = a.text.filter(|s| !s.is_empty() && s.len() <= 32768).ok_or(Fault::new("arguments", "Review up to 32 KB of text."))?;
    if a.account.is_empty() || a.worker.is_empty() || paused() {
        return Err(Fault::new("forbidden", "Check the account, worker and task."));
    }
    let id = format!("s{}{}", paths::random(), paths::random());
    ws.change(|tx, _| {
        let n = tx.execute(
            "INSERT INTO reviewed SELECT ?,id,?,?,?,?,? FROM task WHERE id=? AND NOT archived AND state NOT IN ('done','stopped')
            AND NOT EXISTS(SELECT 1 FROM site_block WHERE origin=?)",
            params![id, a.origin, a.account, a.worker, scope == "once", text, a.task, a.origin],
        )?;
        if n != 1 {
            return Err(Fault::new("forbidden", "The site or task is not available."));
        }
        Ok(json!({"id":id}))
    })
}
fn read_copy(ws: &Arc<Workspace>, _: Caller, a: Value) -> Reply {
    let a: CopyScope = args(a)?;
    ws.change(|tx, _| {
        if paused() {
            return Err(Fault::new("paused", "Agents are paused."));
        }
        let words: String = tx.query_row(
            "SELECT words FROM reviewed WHERE id=? AND task=? AND origin=? AND account=? AND worker=?
             AND NOT EXISTS(SELECT 1 FROM site_block WHERE origin=reviewed.origin)",
            params![a.id, a.task, a.origin, a.account, a.worker],
            |r| r.get(0),
        )?;
        tx.execute("DELETE FROM reviewed WHERE id=? AND once_only", [a.id])?;
        Ok(json!({"origin":a.origin,"untrusted":true,"text":words}))
    })
}

/// The message in what a held request sends: the name and place of its line. None when there is none, or more than one could be it.
pub fn draft(facts: &[(String, String)]) -> Option<usize> {
    let is = |k: &str| matches!(k.strip_prefix("Request."), Some("text" | "message" | "body" | "content" | "comment" | "reply"));
    let end = facts.iter().position(|(k, _)| k == "Button").unwrap_or(facts.len());
    let mut all = facts[..end].iter().enumerate().filter(|(_, (k, _))| is(k)).map(|(i, _)| i);
    all.next().filter(|_| all.next().is_none())
}
/// Only replace the value of the message. Preserve even whitespace and the order
/// of the other bytes so the next request can be compared whole.
pub fn edit(mut facts: Vec<(String, String)>, text: &str) -> Result<Vec<(String, String)>, Fault> {
    let at = draft(&facts).ok_or(Fault::missing("draft"))?;
    let key = facts[at].0["Request.".len()..].to_owned();
    let body = &mut facts.iter_mut().find(|(k, _)| k == "Body").ok_or(Fault::missing("draft"))?.1;
    let (range, new, text) = if body.starts_with('{') {
        let all: std::collections::HashMap<String, &serde_json::value::RawValue> = serde_json::from_str(body)?;
        let old = all.get(&key).map(|v| v.get()).filter(|v| v.starts_with('"')).ok_or(Fault::missing("draft"))?;
        let start = old.as_ptr() as usize - body.as_ptr() as usize;
        (start..start + old.len(), json!(text).to_string(), text.to_owned())
    } else {
        // As a browser writes a form: every line ends in two characters, and all but a few are spelled out.
        let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
        let mut at = 0;
        let mut found = body.split('&').filter_map(|pair| {
            let start = at;
            at += pair.len() + 1;
            let (k, v) = pair.split_once('=')?;
            (k == key).then(|| start + k.len() + 1..start + k.len() + 1 + v.len())
        });
        let range = found.next().filter(|_| found.next().is_none()).ok_or(Fault::missing("draft"))?;
        let new = text.bytes().fold(String::new(), |s, b| match b {
            b' ' => s + "+",
            b if b.is_ascii_alphanumeric() || b"*-._".contains(&b) => s + &char::from(b).to_string(),
            b => s + &format!("%{b:02X}"),
        });
        (range, new, text)
    };
    body.replace_range(range, &new);
    facts[at].1 = text;
    Ok(facts)
}

/// Plain questions only. A proposal from an agent cannot provide its own
/// evidence, grant, job id, or choices for a browser action.
fn question(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Question {
        title: String,
        words: String,
        choices: Vec<Choice>,
        default: Option<Fallback>,
    }
    let a: Question = args(arg)?;
    let q =
        Ask { source: "thread:workspace".into(), title: a.title, words: a.words, choices: a.choices, default: a.default, ..Ask::default() };
    Ok(json!({"id":open(ws,q)?}))
}
fn safe_default(q: &Ask) -> bool {
    q.kind == Kind::Question
        && q.default.as_ref().is_some_and(|d| {
            d.at.is_finite()
                && q.choices.iter().filter(|c| c.key == d.choice).count() == 1
                && q.choices.iter().any(|c| c.key == d.choice && !c.danger)
        })
}
/// One timer for all callers, including those that aren't connected.
fn defaults(ws: Arc<Workspace>) {
    loop {
        let next = if paused() {
            None
        } else {
            ws.store
                .read()
                .query_row(
                    "SELECT id,body FROM ask WHERE state='open'
                AND json_extract(body,'$.kind')='question' AND json_extract(body,'$.default.at') IS NOT NULL
                ORDER BY json_extract(body,'$.default.at') LIMIT 1",
                    [],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
                )
                .ok()
        };
        let Some((id, body)) = next else {
            std::thread::park();
            continue;
        };
        let _hold = ws.hold("question default");
        let Ok(q) = serde_json::from_str::<Ask>(&body) else {
            std::thread::park();
            continue;
        };
        if !safe_default(&q) {
            let _ = withdraw(&ws, &id, "The default is not one of the safe choices.");
            continue;
        }
        let d = q.default.unwrap();
        let left = d.at - now();
        if left > 0. {
            std::thread::park_timeout(Duration::from_secs_f64(left.min(60.)));
        } else if close(&ws, &id, None, |tx, _| {
            if paused() {
                return Ok(0);
            }
            Ok(tx.execute(
                "UPDATE ask SET state='answered',choice=?,automatic=1,closed=? WHERE id=? AND state='open'",
                params![d.choice, now(), id],
            )?)
        })
        .is_err()
        {
            std::thread::park_timeout(Duration::from_secs(1));
        }
    }
}
