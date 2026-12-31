//! What the user sees of the agents: tasks, questions, routines, memory. It lives in the daemon, so that the Chrome panel, the bar,
//! the command line and MCP are all views of the same thing, and work goes on when none of them is open.
//!
//! A part of it is a `Module` in a file or folder of its own: its tables, its operations and what it runs. See docs/WORKSPACE.md.
pub mod bridge;
mod hub;
pub mod parts;
mod store;

use crate::daemon::Daemon;
use crate::paths::{self, Result};
pub use hub::Hub;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};
use std::{fs, thread};
pub use store::{Changes, Store};

/// Spoken with every front end. Raise it when an old one could misread a new daemon.
pub const PROTOCOL: u64 = 1;
/// Of one request. Larger things go through a file the daemon keeps.
const LARGEST: u64 = 256 * 1024;

/// Why a request failed. `code` is for programs, `message` for the user.
#[derive(Debug)]
pub struct Fault {
    pub code: &'static str,
    pub message: String,
}
impl Fault {
    pub fn new(code: &'static str, message: impl Into<String>) -> Fault {
        Fault { code, message: parts::desk::explain(message.into()) }
    }
    pub fn missing(what: &str) -> Fault {
        Fault::new("missing", format!("There is no such {what}."))
    }
}
impl From<String> for Fault {
    fn from(message: String) -> Fault {
        Fault::new("failed", message)
    }
}
impl From<&str> for Fault {
    fn from(message: &str) -> Fault {
        Fault::new("failed", message)
    }
}
impl From<rusqlite::Error> for Fault {
    fn from(e: rusqlite::Error) -> Fault {
        match e {
            rusqlite::Error::QueryReturnedNoRows => Fault::missing("record"),
            e => Fault::new("storage", e.to_string()),
        }
    }
}
impl From<serde_json::Error> for Fault {
    fn from(e: serde_json::Error) -> Fault {
        Fault::new("arguments", e.to_string())
    }
}
pub type Reply = std::result::Result<Value, Fault>;

/// Who sent a request. A front end is where the user is. An agent is not, and may not answer for them.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Caller {
    Front,
    Agent,
}
pub enum Op {
    /// Answers from the store, at once.
    Read(fn(&Arc<Workspace>, Caller, Value) -> Reply),
    /// Changes something. With a "key" in the request, sending it again gives the first answer and does nothing.
    Write(fn(&Arc<Workspace>, Caller, Value) -> Reply),
    /// May take a while, so it gets a thread of its own.
    Slow(fn(&Arc<Workspace>, Caller, Value) -> Reply),
}
pub struct Module {
    pub name: &'static str,
    /// Each is run once, in order. Never edit one that was released: add another.
    pub migrations: &'static [&'static str],
    /// Named "module.verb".
    pub ops: &'static [(&'static str, Op)],
    /// Called once, when everything is open. Start threads here.
    pub start: fn(&Arc<Workspace>),
}

pub struct Workspace {
    pub store: Store,
    pub hub: Hub,
    daemon: OnceLock<Weak<Daemon>>,
    ops: HashMap<&'static str, &'static Op>,
    fronts: AtomicUsize,
    holds: Mutex<HashMap<&'static str, usize>>,
    /// True once the daemon is leaving. Operations keep it from changing while they run.
    closed: RwLock<bool>,
}
/// While it lives, the daemon doesn't end for want of work.
pub struct Hold(Arc<Workspace>, &'static str);
impl Drop for Hold {
    fn drop(&mut self) {
        *self.0.holds.lock().unwrap().get_mut(self.1).unwrap() -= 1
    }
}

impl Workspace {
    pub fn open() -> Result<Arc<Workspace>> {
        let store = Store::open(&paths::state().join("workspace.db"), parts::ALL)?;
        let ops = parts::ALL.iter().flat_map(|m| m.ops.iter().map(|(name, op)| (*name, op))).collect();
        Ok(Arc::new(Workspace {
            store,
            hub: Hub::default(),
            daemon: OnceLock::new(),
            ops,
            fronts: AtomicUsize::new(0),
            holds: Mutex::default(),
            closed: RwLock::new(false),
        }))
    }
    pub fn daemon(&self) -> Result<Arc<Daemon>> {
        self.daemon.get().and_then(Weak::upgrade).ok_or_else(|| "The daemon is ending.".into())
    }
    pub fn hold(self: &Arc<Self>, why: &'static str) -> Hold {
        *self.holds.lock().unwrap().entry(why).or_default() += 1;
        Hold(self.clone(), why)
    }
    pub fn busy(&self) -> bool {
        self.fronts.load(Relaxed) > 0 || self.holds.lock().unwrap().values().any(|n| *n > 0)
    }
    /// False while an operation runs or something is held: that would be lost. Otherwise takes no more requests, so that none is lost
    /// between this and the daemon's end.
    pub fn close(&self) -> bool {
        let Ok(mut closed) = self.closed.try_write() else { return false };
        *closed |= self.holds.lock().unwrap().values().all(|n| *n == 0);
        *closed
    }
    /// Changes the store and tells everyone who watches, in that order. What `work` returns goes back to the caller.
    pub fn change<T>(
        &self,
        work: impl FnOnce(&rusqlite::Transaction, &mut Changes) -> std::result::Result<T, Fault>,
    ) -> std::result::Result<T, Fault> {
        self.store.change(&self.hub, work)
    }
    pub fn call(self: &Arc<Self>, caller: Caller, op: &str, mut arg: Value) -> Reply {
        if parts::asks::paused() && matches!(op, "task.new" | "task.send" | "task.resume" | "routine.run" | "engine.enable") {
            return Err(Fault::new("paused", "Agents are paused. Choose Let all go on first."));
        }
        let closed = self.closed.read().unwrap();
        if *closed {
            return Err(Fault::new("leaving", "bloodline is starting again. Try once more."));
        }
        match self.ops.get(op) {
            None => Err(Fault::new("unknown", format!("Unknown operation: {op}"))),
            Some(Op::Read(run) | Op::Slow(run)) => run(self, caller, arg),
            Some(Op::Write(run)) => {
                let key = arg.as_object_mut().and_then(|a| a.remove("key")).and_then(|k| k.as_str().map(String::from));
                let Some(key) = key else { return run(self, caller, arg) };
                let what = paths::key(&format!("{op} {arg}"));
                self.store.once(&key, &what, || run(self, caller, arg))
            }
        }
    }

    pub fn serve(self: Arc<Self>, daemon: &Arc<Daemon>) -> Result<()> {
        let _ = self.daemon.set(Arc::downgrade(daemon));
        for module in parts::ALL {
            (module.start)(&self)
        }
        let path = socket()?;
        let _ = fs::remove_file(&path);
        let listener = UnixListener::bind(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        thread::spawn(move || {
            for link in listener.incoming().flatten() {
                let on = self.clone();
                thread::spawn(move || {
                    on.fronts.fetch_add(1, Relaxed);
                    on.front(link);
                    on.fronts.fetch_sub(1, Relaxed);
                });
            }
        });
        Ok(())
    }
    /// One front end: a request per line, an answer per line, and changes in between.
    fn front(self: &Arc<Self>, link: UnixStream) {
        let Ok(write) = link.try_clone() else { return };
        let out = hub::Line::new(write);
        let mut lines = BufReader::new(link);
        // The profile, when it comes from Chrome.
        let mut chrome = None;
        loop {
            let mut line = String::new();
            match (&mut lines).take(LARGEST + 1).read_line(&mut line) {
                Ok(n) if n > 0 && line.ends_with('\n') => {}
                Ok(n) if n as u64 > LARGEST => {
                    out.send(json!({ "id": null, "error": { "code": "large", "message": "A request can be 256 KB." } }));
                    break;
                }
                _ => break,
            }
            let Ok(Value::Object(mut ask)) = serde_json::from_str(&line) else {
                out.send(json!({ "id": null, "error": { "code": "arguments", "message": "Send one JSON object per line." } }));
                continue;
            };
            let id = ask.remove("id").unwrap_or_default();
            let op = ask.remove("op").and_then(|o| o.as_str().map(String::from)).unwrap_or_default();
            let arg = ask.remove("arg").unwrap_or_else(|| json!({}));
            if op == "hello" {
                let heard = parts::desk::profiles::hello(self, &out, &arg).and_then(|id| {
                    parts::desk::profiles::may(self, chrome.insert(id))?;
                    Ok(json!({ "protocol": PROTOCOL, "own": arg["own"] == true }))
                });
                // The native host says it for a panel that doesn't, which would wonder about an answer.
                if !id.is_null() {
                    out.answer(id, heard)
                }
                continue;
            }
            if let Some(Err(e)) = chrome.as_ref().map(|profile| parts::desk::profiles::may(self, profile)) {
                out.send(error(id, e));
                continue;
            }
            // It carries something read from a page of his.
            if let Some(Err(e)) = ask.remove("pages").map(|number| parts::desk::pages::check(self, &number)) {
                out.send(error(id, e));
                continue;
            }
            if op == "watch" {
                match self.watch(&out, arg) {
                    Ok(first) => out.send(json!({ "id": id, "ok": first })),
                    Err(e) => out.send(error(id, e)),
                }
                continue;
            }
            if matches!(self.ops.get(op.as_str()), Some(Op::Slow(_))) {
                let (on, out) = (self.clone(), out.clone());
                thread::spawn(move || out.answer(id, on.call(Caller::Front, &op, arg)));
            } else {
                out.answer(id, self.call(Caller::Front, &op, arg))
            }
        }
        self.hub.forget(&out);
    }
    /// From here on this front end is told of changes in these scopes. It asks for what is there now with the usual operations
    /// *after* this, and so misses nothing. A second `watch` replaces the first.
    fn watch(&self, out: &Arc<hub::Line>, arg: Value) -> Reply {
        let scopes = arg["scopes"].as_array().map(|s| s.iter().filter_map(|s| s.as_str().map(String::from)).collect::<Vec<_>>());
        let scopes = scopes.filter(|s| !s.is_empty()).ok_or(Fault::new("arguments", "\"scopes\" is needed."))?;
        self.hub.watch(out, scopes);
        let forgot: Option<f64> = self.store.read().query_row("SELECT max(at) FROM history_forgot", [], |r| r.get(0))?;
        Ok(json!({ "protocol": PROTOCOL, "version": env!("CARGO_PKG_VERSION"), "seq": self.store.seq()?, "forgot": forgot }))
    }
}
fn error(id: Value, e: Fault) -> Value {
    json!({ "id": id, "error": { "code": e.code, "message": e.message } })
}
impl hub::Line {
    fn answer(&self, id: Value, reply: Reply) {
        self.send(match reply {
            // Move the answer. json! would copy the whole task list.
            Ok(value) => Value::Object([("id".into(), id), ("ok".into(), value)].into_iter().collect()),
            Err(e) => error(id, e),
        })
    }
}
/// Beside the agents' socket. Agents have no use for this one: it is where the user's answers come in.
pub fn socket() -> Result<std::path::PathBuf> {
    Ok(paths::socket()?.with_extension("front"))
}
/// For the operations: `let a: Args = args(arg)?`.
pub fn args<T: serde::de::DeserializeOwned>(arg: Value) -> std::result::Result<T, Fault> {
    Ok(serde_json::from_value(arg)?)
}
