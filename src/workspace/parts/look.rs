//! What an agent's own browser shows, small, while he looks, and the page itself when he wants it in his hands. A picture is made
//! when the page changes and sent to those who watch "look:KEY". With nobody there no thread runs and Chrome is asked for nothing.
use crate::workspace::parts::engines::{browser_of, owner};
use crate::workspace::{Caller, Fault, Module, Op, Reply, Workspace, args};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::{Arc, Mutex, mpsc::RecvTimeoutError};
use std::thread;
use std::time::Duration;

pub const MODULE: Module = Module {
    name: "look",
    migrations: &[],
    ops: &[("look.start", Op::Slow(start)), ("look.take", Op::Slow(take)), ("look.list", Op::Slow(list)), ("look.job", Op::Slow(job))],
    start: |_| {},
};
/// Two pictures a second are enough to follow, and a page that never stands still costs no more than that.
const PAUSE: Duration = Duration::from_millis(500);
const LATER: Duration = Duration::from_secs(1);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Whose {
    task: Option<String>,
    /// Another agent, as in thread.list.
    thread: Option<String>,
}
/// The name its browser session goes by.
fn key(ws: &Workspace, caller: Caller, arg: Value) -> Result<String, Fault> {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user looks at another agent's page."));
    }
    let a: Whose = args(arg)?;
    let Some(task) = a.task else {
        let thread = a.thread.ok_or(Fault::new("arguments", "Give a task or a thread."))?;
        return Ok(thread.split_once(':').map_or(thread.as_str(), |(_, key)| key).into());
    };
    // A routine keeps one browser over all its runs.
    let sql = "SELECT routine FROM routine_run WHERE task=? AND status='running' ORDER BY rowid DESC LIMIT 1";
    let routine: Option<String> = ws.store.read().query_row(sql, params![task], |r| r.get(0)).optional()?;
    Ok(routine.map_or_else(|| format!("task-{task}"), |r| format!("routine:{r}")))
}

static LOOKS: Mutex<Option<HashSet<String>>> = Mutex::new(None);
/// Watch "look:KEY" first, with the key this gives, and call it again after that: pictures come for as long as someone watches.
fn start(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    let key = key(ws, caller, arg)?;
    let scope = format!("look:{key}");
    if ws.hub.watched(&scope) && LOOKS.lock().unwrap().get_or_insert_default().insert(key.clone()) {
        let (ws, key) = (ws.clone(), key.clone());
        thread::spawn(move || {
            follow(&ws, &key, &scope);
            LOOKS.lock().unwrap().get_or_insert_default().remove(&key);
        });
    }
    Ok(json!({"key":key}))
}
fn follow(ws: &Arc<Workspace>, key: &str, scope: &str) {
    let mut said = "";
    while ws.hub.watched(scope) {
        let Ok(daemon) = ws.daemon() else { return };
        let own = browser_of(key);
        let page = daemon.page_of(&own);
        let frames = page.as_ref().map(|(browser, tab)| browser.frames(tab));
        let (Some((browser, tab)), Some(Ok(frames))) = (page, frames) else {
            let why = if daemon.taken(&own) { "yours" } else { "none" };
            if said != why {
                ws.hub.live(scope, json!({"why":why}));
                said = why
            }
            thread::sleep(LATER);
            continue;
        };
        said = "";
        let mine = loop {
            match frames.recv_timeout(LATER * 2) {
                Ok(frame) => {
                    if !ws.hub.watched(scope) {
                        break true;
                    }
                    let url = crate::session::url_of(&browser, &tab.target);
                    ws.hub.live(scope, json!({"picture":frame["data"],"url":url.split(['?', '#']).next()}));
                    // Chrome makes the next one only after this, and only if something changed.
                    thread::sleep(PAUSE);
                    browser.shown(&tab, &frame);
                }
                Err(RecvTimeoutError::Timeout) if ws.hub.watched(scope) && browser.alive() => {}
                // The page went, or he has it in his own hands, and then the pictures are for that window.
                Err(RecvTimeoutError::Disconnected) => break false,
                Err(RecvTimeoutError::Timeout) => break true,
            }
        };
        if mine {
            browser.still(&tab)
        }
    }
}
/// Answers once he has handed it back.
fn take(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    let key = key(ws, caller, arg)?;
    let _hold = ws.hold("page in his hands");
    let handed = ws.daemon()?.take(&browser_of(&key))?;
    Ok(json!({"handed":handed}))
}
fn list(ws: &Arc<Workspace>, caller: Caller, _: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user sees every session."));
    }
    let mut all = ws.daemon()?.sessions();
    all.iter_mut().for_each(named);
    Ok(Value::Array(all))
}
/// He knows the task, not its browser of this turn.
fn named(v: &mut Value) {
    v["thread"] = json!(owner(v["thread"].as_str().unwrap_or_default()))
}
/// A job by the number an agent wrote down. Its agent still gets the result: looking doesn't count as being told.
fn job(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user looks up any job."));
    }
    let id = arg["id"].as_str().unwrap_or_default();
    let mut job = ws.daemon()?.job_seen(id).ok_or(Fault::missing("job"))?;
    named(&mut job);
    Ok(job)
}
