//! The desktop around the browser: its colours, whether the user can be disturbed, and what the bar shows.
mod alerts;
mod away;
pub mod backup;
pub mod bar;
pub mod crash;
pub mod dock;
pub mod fox;
pub mod kin;
pub mod launcher;
mod moment;
pub mod open;
pub mod own;
pub mod pages;
pub mod profiles;
mod theme;
pub mod update;

use super::asks::{self, Ask, Choice};
use crate::setup::Place;
use crate::workspace::{Caller, Fault, Module, Op, Reply, Workspace, args};
use moment::Moment;
pub use moment::lock_id;
pub(crate) use moment::{ask as hypr, instance};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// The CLI and the front socket get both SQLite errors and formatted
/// I/O errors. Keep the error code, but say what the user can do.
pub fn explain(message: String) -> String {
    if message.ends_with("(os error 28)") || message.ends_with("database or disk is full") {
        return "The disk is full. Free some space, then try again.".into();
    }
    if message == "The plan refused account/read." {
        // The tool does not distinguish an offline check from other refusals.
        return "Codex could not check your account. Check your connection and sign-in, then try again.".into();
    }
    message
}

pub const MODULE: Module = Module {
    name: "desk",
    migrations: &["CREATE TABLE desk (name TEXT PRIMARY KEY, value) WITHOUT ROWID;", profiles::TABLE],
    ops: &[
        ("desk.state", Op::Read(|ws, _, _| state(ws))),
        ("desk.front", Op::Slow(front)),
        ("desk.link", Op::Slow(link)),
        ("desk.look", Op::Slow(look)),
        ("desk.locked", Op::Write(locked)),
        ("desk.pages", Op::Write(pages)),
        ("desk.profiles", Op::Read(|ws, _, _| profiles::list(ws))),
        ("desk.profile", Op::Write(profile)),
        ("desk.test", Op::Write(test)),
        ("desk.doctor", Op::Slow(|_, _, _| Ok(crate::doctor::seen()))),
        ("history.import_firefox", Op::Slow(fox::import)),
        ("desk.browser", Op::Slow(own::open)),
        ("desk.move", Op::Slow(own::move_in)),
        ("desk.mend", Op::Slow(mend)),
        ("launcher.ask", Op::Slow(launcher::ask)),
        ("launcher.here", Op::Write(launcher::here)),
    ],
    start: |ws| {
        moment::start(ws.clone());
        alerts::start(ws);
        let _ = profiles::same_panel(ws, Place::here().id());
        if let Err(e) = crash::start(ws) {
            eprintln!("The last crash could not be told: {}", e.message)
        }
    },
};

/// What is known of the desktop. None of it is stored: it is read again when the daemon starts.
#[derive(Default, Clone, PartialEq)]
struct Now {
    moment: Moment,
    theme: Value,
    /// How round Hyprland draws the corners of windows.
    corners: i64,
    panel: Option<String>,
}
static NOW: Mutex<Option<Now>> = Mutex::new(None);

/// Changes what is known, and tells those who watch "desk" when it is something else than before.
fn change(ws: &Arc<Workspace>, work: impl FnOnce(&mut Now)) {
    let mut held = NOW.lock().unwrap();
    let quiet = held.as_ref().is_none_or(|now| now.moment.why().is_some());
    let now = held.get_or_insert_default();
    let before = now.clone();
    work(now);
    let changed = quiet != now.moment.why().is_some();
    let same = before == *now;
    drop(held);
    if changed && let Ok(daemon) = ws.daemon() {
        daemon.asks.changed()
    }
    if !same && let Ok(state) = state(ws) {
        ws.hub.live("desk", state)
    }
}
/// Why a question should wait, if it should. The scope "desk" says when that changes.
#[allow(dead_code)]
pub fn quiet() -> Option<&'static str> {
    NOW.lock().unwrap().as_ref().and_then(|now| now.moment.why())
}
/// Whether it is still finding out if he is here, just after the start.
pub fn unsure() -> bool {
    NOW.lock().unwrap().as_ref().is_some_and(|now| now.moment.checking)
}
fn state(ws: &Arc<Workspace>) -> Reply {
    // The question service starts earlier and immediately checks restored
    // questions. Do not send one before the first lock and DND check.
    let now =
        NOW.lock().unwrap().clone().unwrap_or_else(|| Now { moment: Moment { away: true, ..Default::default() }, ..Default::default() });
    let pages = pages::now(ws)?.show();
    let db = ws.store.read();
    let count = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0));
    let why = now.moment.why();
    Ok(json!({
        "quiet": why.is_some(), "why": why, "theme": now.theme, "corners": now.corners, "panel": now.panel, "pages": pages,
        "working": count("SELECT COUNT(*) FROM task WHERE NOT archived AND state IN ('queued', 'working')")?,
        "waiting": count("SELECT COUNT(*) FROM ask WHERE state = 'open'")? + super::eye::waiting(&db)?,
    }))
}
/// After setup: the panel on the disk may be a new one.
fn look(ws: &Arc<Workspace>, _: Caller, _: Value) -> Reply {
    profiles::same_panel(ws, Place::here().id())?;
    change(ws, |now| {
        now.panel = Place::here().panel();
        now.theme = theme::read()
    });
    state(ws)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Front {
    /// Of the page that is in front in that window.
    title: String,
}
pub use moment::front_of;
/// Brings a window of Chrome forward. On Wayland Chrome may not do that itself.
fn mend(_: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can change what is set up."));
    }
    crate::doctor::mend(arg["name"].as_str().ok_or(Fault::new("arguments", "\"name\" is needed."))?)?;
    Ok(crate::doctor::seen())
}
fn front(_: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    let a: Front = args(arg)?;
    Ok(json!(moment::front(&a.title)))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Link {
    url: String,
}
/// A link he clicked in the panel's own window.
fn link(_: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can open a window."));
    }
    let a: Link = args(arg)?;
    open::link(&a.url)?;
    Ok(json!(true))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pages {
    off: bool,
    /// From the panel, which counts by itself.
    number: Option<i64>,
}
fn pages(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    let a: Pages = args(arg)?;
    if caller != Caller::Front && !a.off {
        return Err(Fault::new("forbidden", "Only the user can connect the pages again."));
    }
    let now = pages::set(ws, a.off, a.number)?;
    ws.hub.live("desk", state(ws)?);
    Ok(now)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Profile {
    id: String,
    allowed: bool,
}
fn profile(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    let a: Profile = args(arg)?;
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user can choose who sees the workspace."));
    }
    profiles::set(ws, &a.id, a.allowed)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Locked {
    locked: bool,
}
/// The bar knows it from Omarchy's shell. Hyprland has no event for it.
fn locked(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    let a: Locked = args(arg)?;
    super::logins::vault::screen(ws, a.locked);
    change(ws, |now| now.moment.lock(a.locked));
    if a.locked {
        away::went(ws)?
    } else {
        away::came_back(ws)?;
        super::logins::vault::again(ws)
    }
    Ok(json!({}))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Test {
    /// Ends the test instead.
    end: Option<String>,
}
/// The question that ends setup. Only one is open at a time.
fn test(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    let a: Test = args(arg)?;
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user can start the test."));
    }
    let open: Vec<String> = {
        let db = ws.store.read();
        let mut ask = db.prepare("SELECT id FROM ask WHERE state = 'open' AND source = 'setup'")?;
        ask.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
    };
    for id in open {
        asks::withdraw(ws, &id, "The test ended.")?
    }
    if a.end.is_some() {
        return Ok(json!({}));
    }
    let choice = |key: &str, label: &str| Choice { key: key.into(), label: label.into(), danger: false };
    let id = asks::open(
        ws,
        Ask {
            source: "setup".into(),
            title: "Can you read this?".into(),
            words: "This is the test at the end of \"bloodline setup\". Questions from your agents look like it.".into(),
            choices: vec![choice("yes", "Yes"), choice("no", "Something is wrong")],
            ..Ask::default()
        },
    )?;
    Ok(json!({ "id": id }))
}

#[test]
fn a_daemon_with_a_task_under_way_does_not_leave() {
    let (_turn, home) = crate::paths::own_home();
    let ws = Workspace::open().unwrap();
    let daemon = crate::daemon::Daemon::of(ws.clone());
    let turn = ws.hold("a turn");
    assert!(!daemon.leave_if_idle(), "an agent is at work");
    drop(turn);
    ws.call(Caller::Front, "task.new", json!({ "title": "Before" })).unwrap();
    assert!(daemon.leave_if_idle());
    let late = ws.call(Caller::Front, "task.new", json!({ "title": "After" }));
    assert_eq!(late.unwrap_err().code, "leaving", "what comes now is for the next daemon, not lost with this one");

    // And when a new version changes a table that is in use, there is a copy from before.
    static ONE: Module = Module { name: "x", migrations: &["CREATE TABLE x (a)"], ops: &[], start: |_| {} };
    static TWO: Module = Module { name: "x", migrations: &["CREATE TABLE x (a)", "DROP TABLE x"], ops: &[], start: |_| {} };
    let (file, copies) = (home.0.join("workspace.db"), home.0.join("backups"));
    crate::workspace::Store::open(&file, &[&ONE]).unwrap();
    assert!(!copies.exists());
    crate::workspace::Store::open(&file, &[&TWO]).unwrap();
    let copy = std::fs::read_dir(copies).unwrap().next().unwrap().unwrap().path();
    let has = |file| rusqlite::Connection::open(file).unwrap().prepare("SELECT a FROM x").is_ok();
    assert!(has(copy) && !has(file));
}
