use super::accounts::{self, kind};
use crate::paths;
use crate::workspace::{Caller, Fault, Reply, Workspace};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::env;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

const TOOLS: [(&str, &str, &str); 7] = [
    ("codex", "Codex", "login"),
    ("claude", "Claude Code", "auth login"),
    ("agy", "Antigravity", "login"),
    ("ollama", "Ollama", ""),
    ("copilot", "GitHub Copilot", "login"),
    ("lmstudio", "LM Studio", ""),
    ("grok", "Grok", "login"),
];

fn empty(id: &str) -> Reply {
    if matches!(id, "openai" | "anthropic") {
        return Err(Fault::new("blocked", "API keys and metered runs are off. Choose a signed-in plan."));
    }
    let (tool, name, login) = TOOLS.iter().find(|t| t.0 == kind(id)).ok_or(Fault::missing("engine"))?;
    let mut record = json!({"id":id,"name":name,"state":"blocked","why":"Check the sign-in first.","enabled":false,
        "login":format!("{tool} {login}"),"models":[],"usage":null});
    let accounts = accounts::of(tool);
    if let Some(a) = accounts.iter().find(|a| a.id == id) {
        // The tool's own command signs in to the account that is in use, which may be another one.
        record["login"] = json!(format!("omarchy agent account add --reauth {} {tool}", a.key));
        record["name"] = json!(format!("{name} · {}", a.label));
    }
    Ok(record)
}
/// All that can be a plan. Of several accounts the one in use comes first.
fn ids() -> Vec<String> {
    let one = |tool: &str| {
        let ids: Vec<_> = accounts::of(tool).into_iter().map(|a| a.id).collect();
        if ids.is_empty() { vec![tool.to_owned()] } else { ids }
    };
    TOOLS.iter().flat_map(|t| one(t.0)).collect()
}
/// The first connected plan of a tool.
pub fn first(db: &Connection, tool: &str) -> Option<Value> {
    let mut plans = ids().into_iter().filter(|id| kind(id) == tool).filter_map(|id| get(db, &id).ok());
    plans.find(|p| p["enabled"] == true && p["state"] == "ready")
}

pub fn get(db: &Connection, id: &str) -> Reply {
    let text: Option<String> = db.query_row("SELECT record FROM engine WHERE id=?", [id], |r| r.get(0)).optional()?;
    match text {
        Some(s) => Ok(serde_json::from_str(&s)?),
        None => empty(id),
    }
}
pub fn list(ws: &Arc<Workspace>, _: Caller, _: Value) -> Reply {
    let db = ws.store.read();
    let mut list = ids().iter().map(|id| get(&db, id)).collect::<Result<Vec<_>, _>>()?;
    // Optional CLIs appear in the picker after a check finds them.
    list.retain(|p| !matches!(p["id"].as_str().map(kind), Some("copilot" | "grok" | "lmstudio")) || p["path"].is_string());
    list.extend(super::api::IDS.iter().filter_map(|id| get(&db, id).ok()));
    Ok(Value::Array(list))
}

// No caller keys, endpoints, shell setup, or project settings.
pub fn command(path: &str) -> Command {
    let (home, program) = path.split_once('\n').map_or((None, path), |(home, program)| (home.split_once('='), program));
    let mut c = Command::new(program);
    c.env_clear().env("PATH", "/usr/local/bin:/usr/bin:/bin").envs(home);
    for k in ["HOME", "LANG", "USER", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"] {
        if let Some(v) = env::var_os(k) {
            c.env(k, v);
        }
    }
    unsafe {
        c.pre_exec(|| {
            let mut none = std::mem::zeroed();
            libc::sigemptyset(&mut none);
            libc::sigprocmask(libc::SIG_SETMASK, &none, std::ptr::null_mut());
            Ok(())
        });
    }
    c
}

fn binary(id: &str) -> Option<PathBuf> {
    // In particular, don't run the terminal's ~/.ascii/claude shim, nor Omarchy's, which picks the account by itself.
    env::split_paths(&env::var_os("PATH")?)
        .filter(|p| p.is_absolute() && !p.ends_with(".ascii") && !p.ends_with("agent-accounts/bin"))
        .map(|p| p.join(id))
        .find(|p| p.is_file())?
        .canonicalize()
        .ok()
}

/// How a plan is started, as `command` takes it: the program, and on the line before it the folder of the account.
fn start(id: &str) -> Option<String> {
    let tool = kind(id);
    let program = binary(if tool == "lmstudio" { "lms" } else { tool })?.to_str()?.to_owned();
    match accounts::of(tool).into_iter().find(|a| a.id == id) {
        Some(a) => Some(a.home.map_or(program.clone(), |home| format!("{home}\n{program}"))),
        None => (tool == id).then_some(program),
    }
}
fn program(path: &Value) -> Option<&str> {
    path.as_str()?.lines().last()
}
/// The plan as it is now. When he switches accounts in Omarchy, Claude's sign-ins change places.
pub fn current(ws: &Arc<Workspace>, id: &str) -> Reply {
    let plan = get(&ws.store.read(), id)?;
    let now = json!(start(id));
    // Also when the account is gone: then there is no way to start it.
    let several = id != kind(id) || !accounts::of(id).is_empty();
    if plan["enabled"] == true && plan["path"] != now && several { update(ws, id, None) } else { Ok(plan) }
}

pub fn probe(id: &str) -> Reply {
    let mut record = empty(id)?;
    let (whole, id) = (id, kind(id));
    let Some(path) = start(whole) else {
        record["state"] = json!("missing");
        record["why"] = json!(if whole != id && binary(id).is_some() {
            "Omarchy no longer has this account.".into()
        } else {
            format!("Install {} ({id}), then check plans again.", record["name"].as_str().unwrap())
        });
        return Ok(record);
    };
    record["path"] = json!(path);
    if matches!(id, "ollama" | "lmstudio" | "copilot" | "grok") {
        let path = record["path"].as_str().unwrap();
        let (models, why, empty) = match id {
            "grok" => (super::grok::models(path), "One user-started personal task.", "No included Grok models were listed."),
            "copilot" => {
                (super::copilot::models(path), "One user-started project task. Uses Copilot credits.", "No eligible Copilot models.")
            }
            "lmstudio" => (super::studio::models(path), "Uses your local LM Studio server.", "Load a model in LM Studio first."),
            _ => (super::local::models(path), "", "Install a local model first."),
        };
        if !matches!(id, "copilot" | "grok") {
            record["login"] = Value::Null;
        }
        match models {
            Ok(models) if models.as_array().is_some_and(|m| !m.is_empty()) => {
                record["models"] = models;
                record["state"] = json!("ready");
                record["why"] = json!(why);
            }
            Ok(_) => record["why"] = json!(empty),
            Err(e) if e.code == "auth" => {
                record["state"] = json!("signed-out");
                record["why"] = json!(format!("Signed out. Run {} in a terminal.", record["login"].as_str().unwrap_or_default()));
            }
            Err(e) => record["why"] = json!(e.message),
        }
        return Ok(record);
    }
    let mut c = command(record["path"].as_str().unwrap());
    let dir = paths::TempDir::new()?;
    c.current_dir(&dir.0).args(match id {
        "claude" => &["auth", "status", "--json"][..],
        "codex" => &["login", "status"],
        _ => &["login", "--status"],
    });
    let start = Instant::now();
    let Ok(out) = paths::output(&mut c, || start.elapsed() > Duration::from_secs(6)) else {
        record["why"] = json!(startup(id).message);
        return Ok(record);
    };
    let success = out.status.success();
    let info = serde_json::from_slice::<Value>(&out.stdout).unwrap_or_default();
    let says = |line: &str| [&out.stdout, &out.stderr].iter().any(|s| String::from_utf8_lossy(s).lines().any(|l| l.trim() == line));
    let output = String::from_utf8_lossy(&out.stderr).to_ascii_lowercase();
    let startup = startup(id).message;
    let offline = offline().message;
    let out_of = format!("Signed out. Run {} in a terminal.", record["login"].as_str().unwrap_or_default());
    let (state, why) = match id {
        _ if out.status.code().is_none() => ("blocked", offline.as_str()),
        "codex" | "claude"
            if !success
                && ["unknown option", "unrecognized", "unexpected argument", "unknown command"].iter().any(|s| output.contains(s)) =>
        {
            ("blocked", startup.as_str())
        }
        "codex" | "claude" if !success && connection_error(&output) => ("blocked", offline.as_str()),
        "claude" if info["loggedIn"] == false => ("signed-out", out_of.as_str()),
        "claude"
            if success
                && info["loggedIn"] == true
                && info["authMethod"] == "claude.ai"
                && (info["apiProvider"].is_null() || info["apiProvider"] == "firstParty") =>
        {
            ("ready", "")
        }
        "codex" if says("Not logged in") => ("signed-out", out_of.as_str()),
        "codex" if success && says("Logged in using ChatGPT") => ("ready", ""),
        "agy" if success => {
            if let Some(limits) = super::agy::eligible(record["path"].as_str().unwrap()) {
                let text = String::from_utf8_lossy(&out.stdout);
                record["account"] = json!(identity(&json!({"email":text.split_whitespace().find(|w| w.contains('@'))})));
                record["usage"] = windows("agy", &limits);
                ("ready", "")
            } else {
                ("blocked", "Could not confirm a Google AI plan without paid credits. Turn AI credits off in Antigravity’s settings.")
            }
        }
        "agy" if out.status.code() == Some(1) => ("signed-out", "Sign in to Antigravity in a terminal."),
        _ => ("blocked", "Could not confirm a plan sign-in. Update the tool and sign in with your plan."),
    };
    record["state"] = json!(state);
    record["why"] = json!(why);
    if id == "claude" {
        record["account"] = json!(identity(&info));
    }
    record["checked"] = json!(crate::jobs::now());
    Ok(record)
}

fn update(ws: &Arc<Workspace>, id: &str, enable: Option<bool>) -> Reply {
    let mut record = probe(id)?;
    let tool = kind(id);
    if tool == "codex" {
        super::codex::sweep(true)
    }
    if record["state"] == "ready" && !matches!(tool, "ollama" | "copilot" | "lmstudio" | "grok") && enable != Some(false) {
        let path = record["path"].as_str().unwrap();
        let models = match tool {
            "codex" => super::codex::models(&mut record),
            "claude" => super::claude::models(path),
            "agy" => super::agy::models(path),
            _ => unreachable!(),
        };
        match models {
            Ok(list) => record["models"] = list,
            Err(e) => {
                record["state"] = json!(if e.code == "auth" { "signed-out" } else { "blocked" });
                record["why"] = json!(e.message);
            }
        }
    }
    ws.change(|tx, changes| {
        let old = get(tx, id)?;
        if record["state"] != "ready" {
            tx.execute("UPDATE conversation SET expired=1 WHERE engine=?", [id])?;
        }
        // The folder of an account may move. Who it is may not.
        let same = old["account"] == record["account"]
            && (old["path"] == record["path"] || !old["account"].is_null() && program(&old["path"]) == program(&record["path"]));
        if record["state"] == "ready" && same {
            if record["usage"].is_null() {
                record["usage"] = old["usage"].clone();
            }
            if old["retryAt"].as_f64().is_some_and(|t| t > crate::jobs::now()) {
                record["retryAt"] = old["retryAt"].clone();
            }
        }
        record["enabled"] = json!(record["state"] == "ready" && enable.unwrap_or(same && old["enabled"] == true));
        tx.execute("INSERT OR REPLACE INTO engine VALUES (?,?)", params![id, record.to_string()])?;
        changes.add("engines", "engine", id, record.clone());
        Ok(record)
    })
}
pub fn check(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user can check plans."));
    }
    if let Some(id) = arg["id"].as_str() {
        if super::api::IDS.contains(&id) {
            return get(&ws.store.read(), id);
        }
        return update(ws, id, None);
    }
    std::thread::scope(|s| {
        let checks: Vec<_> = ids().into_iter().map(|id| s.spawn(move || update(ws, &id, None))).collect();
        checks.into_iter().map(|c| c.join().unwrap()).collect::<Result<Vec<_>, _>>().map(Value::Array)
    })
}
pub fn enable(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user can connect a plan."));
    }
    let id = arg["id"].as_str().ok_or(Fault::missing("engine"))?;
    if super::api::IDS.contains(&id) {
        return super::api::enable(ws, arg);
    }
    let on = arg["enabled"] != false;
    let record = update(ws, id, Some(on))?;
    if on && record["enabled"] != true {
        return Err(Fault::new("blocked", record["why"].as_str().unwrap()));
    }
    Ok(record)
}

fn window(v: &Value) -> Value {
    let used = v["usedPercent"].as_f64().or_else(|| v["utilization"].as_f64().map(|x| x * 100.0));
    let reset = v["resetsAt"].as_u64();
    if used.is_none() && reset.is_none() {
        return Value::Null;
    }
    json!({"usedPercent":used,"resetsAt":reset,"minutes":v["windowDurationMins"].as_u64()})
}
pub fn windows(id: &str, v: &Value) -> Value {
    let id = kind(id);
    let mut primary = if id == "claude" { window(v) } else { window(&v["primary"]) };
    if id == "claude" && v["status"] == "rejected" && !primary.is_null() {
        primary["rejected"] = json!(true)
    }
    let secondary = window(&v["secondary"]);
    if primary.is_null() && secondary.is_null() {
        return Value::Null;
    }
    json!({"primary":primary,"secondary":secondary,"at":crate::jobs::now()})
}

impl super::Turn {
    pub fn usage(&self, v: &Value) -> Result<(), Fault> {
        let usage = windows(&self.engine, v);
        if usage.is_null() {
            return Ok(());
        }
        self.ws.change(|tx, c| {
            let mut record = get(tx, &self.engine)?;
            if record["usage"]["primary"] == usage["primary"] && record["usage"]["secondary"] == usage["secondary"] {
                return Ok(());
            }
            record["usage"] = usage;
            tx.execute("UPDATE engine SET record=? WHERE id=?", params![record.to_string(), self.engine])?;
            c.add("engines", "engine", &self.engine, record);
            Ok(())
        })
    }
    pub fn tokens(&mut self, input: &Value, output: &Value, cumulative: bool) -> Result<(), Fault> {
        if let (Some(i), Some(o)) = (input.as_u64(), output.as_u64()) {
            let (a, b): (i64, i64) = if cumulative {
                self.ws
                    .store
                    .read()
                    .query_row("SELECT input,output FROM engine_total WHERE task=?", [&self.task], |r| Ok((r.get(0)?, r.get(1)?)))
                    .optional()?
                    .unwrap_or_default()
            } else {
                (0, 0)
            };
            self.data["tokens"] = json!({"input":i.saturating_sub(a as u64),"output":o.saturating_sub(b as u64)});
            if cumulative {
                self.data["total"] = json!({"input":i,"output":o})
            }
            self.check()?;
        }
        Ok(())
    }
}

pub fn limited() -> Fault {
    until(&Value::Null)
}
pub fn until(reset: &Value) -> Fault {
    let time = reset
        .as_i64()
        .filter(|n| (*n as f64) > crate::jobs::now())
        .and_then(|n| jiff::Timestamp::from_second(n).ok())
        .map(|t| format!(" after {}", t.to_zoned(jiff::tz::TimeZone::system()).strftime("%a %d %b at %H:%M %Z")))
        .unwrap_or_else(|| " later".into());
    Fault::new("limit", format!("Plan limit reached. Try again{time}, or start a new task on another plan."))
}
impl super::Turn {
    pub fn pause(&mut self) -> Result<(), Fault> {
        self.ws.change(|tx, c| {
            let mut plan = get(tx, &self.engine)?;
            let reset = ["primary", "secondary"]
                .iter()
                .map(|k| &plan["usage"][*k])
                // Claude Code names the time and leaves the share out.
                .filter(|w| w["usedPercent"].as_f64().is_none_or(|x| x >= 100.0) || w["rejected"] == true)
                .filter_map(|w| w["resetsAt"].as_u64())
                .max();
            self.data["retryAt"] = json!(reset);
            plan["retryAt"] = json!(reset);
            tx.execute("UPDATE engine SET record=? WHERE id=?", params![plan.to_string(), self.engine])?;
            c.add("engines", "engine", &self.engine, plan);
            Ok(())
        })
    }
}

pub fn identity(info: &Value) -> Option<String> {
    let id = info["accountId"].as_str().or(info["email"].as_str())?.trim();
    if id.is_empty() {
        return None;
    }
    Some(paths::key(&json!([id, info["orgId"], info["workspaceName"]]).to_string()))
}
pub fn expired() -> Fault {
    Fault::new("auth", "Sign in again in a terminal. Then reconnect the plan.")
}
impl super::Turn {
    pub fn verify(&mut self, account: Option<String>) -> Result<(), Fault> {
        if self.previous.is_some() {
            let (original, expired): (Option<String>, bool) =
                self.ws
                    .store
                    .read()
                    .query_row("SELECT account,expired FROM conversation WHERE task=?", [&self.task], |r| Ok((r.get(0)?, r.get(1)?)))?;
            // Some installations don't identify the user. Never resume these
            // across a known sign-out, even if the tool is signed in again.
            if original != account || (expired && original.is_none()) {
                return Err("Could not confirm the original account. Use it or start a new task.".into());
            }
        }
        let plan = get(&self.ws.store.read(), &self.engine)?;
        if plan["enabled"] != true || plan["account"] != json!(account) {
            return Err("The connected account changed. Check the plan before sending.".into());
        }
        self.account = account;
        Ok(())
    }
    pub fn signed_out(&self) -> Result<(), Fault> {
        super::claude::sweep(true);
        self.ws.change(|tx, c| {
            let mut record = get(tx, &self.engine)?;
            record["state"] = json!("signed-out");
            record["why"] =
                json!(format!("Signed out. Run {} in a terminal, then reconnect.", record["login"].as_str().unwrap_or_default()));
            record["enabled"] = json!(false);
            record["usage"] = Value::Null;
            tx.execute("UPDATE conversation SET expired=1 WHERE engine=?", [&self.engine])?;
            tx.execute("UPDATE engine SET record=? WHERE id=?", params![record.to_string(), self.engine])?;
            c.add("engines", "engine", &self.engine, record);
            Ok(())
        })
    }
}

// Resolve only missing routes. A failed or disconnected explicit choice
// must never silently send the same data to a different provider.
pub(crate) fn choose(db: &Connection, engine: &mut Option<String>, model: &mut Option<String>) -> Result<(), Fault> {
    if engine.as_ref().is_some_and(|s| !s.is_empty()) {
        return Ok(());
    }
    let last: Option<String> = db.query_row("SELECT engine FROM engine_last", [], |r| r.get(0)).optional()?;
    for id in last.into_iter().chain(ids()) {
        let id = id.as_str();
        // A project-enabled agent is never an implicit fallback.
        if super::api::IDS.contains(&id) || matches!(kind(id), "agy" | "copilot" | "grok") {
            continue;
        }
        let p = get(db, id)?;
        if p["enabled"] != true || p["state"] != "ready" || p["retryAt"].as_f64().is_some_and(|t| t > crate::jobs::now()) {
            continue;
        }
        let models = p["models"].as_array();
        if model.as_ref().is_some_and(|m| !models.is_some_and(|v| v.iter().any(|s| s == m))) {
            continue;
        }
        if matches!(id, "ollama" | "lmstudio") && model.is_none() {
            let Some(first) = p["models"][0].as_str() else { continue };
            *model = Some(first.into())
        }
        *engine = Some(id.into());
        break;
    }
    Ok(())
}

pub fn offline() -> Fault {
    Fault::new("network", "Could not reach the plan. Check your network and try again.")
}

pub fn startup(id: &str) -> Fault {
    let name = TOOLS.iter().find(|t| t.0 == kind(id)).map_or(id, |t| t.1);
    Fault::new("blocked", format!("{name} could not start. Update {name} and check its settings, then reconnect."))
}

pub fn connection_error(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    ["network", "offline", "connect", "timed out", "timeout", "dns", "fetch failed", "enotfound", "error sending request"]
        .iter()
        .any(|key| text.contains(key))
}

// Only for setup, before handing over a message. Never wrap a turn, even
// when the tool did not acknowledge it: a lost reply is not a failed send.
pub fn connect<T>(turn: &mut super::Turn, mut open: impl FnMut(&mut super::Turn) -> super::Result<T>) -> super::Result<T> {
    let start = Instant::now();
    let mut delay = 1;
    let pages = super::super::desk::pages::now(&turn.ws)?;
    let account = get(&turn.ws.store.read(), &turn.engine)?["account"].take();
    loop {
        match open(turn) {
            Err(e) if e.code == "network" && turn.run.thread.starts_with("task-") && start.elapsed() < Duration::from_secs(3600) => (),
            result => return result,
        }
        let (wake, wait) = std::sync::mpsc::sync_channel(1);
        let wake = Arc::new(wake);
        *turn.control.wake.lock().unwrap() = Arc::downgrade(&wake);
        turn.check()?;
        if delay == 1 {
            turn.status("Check your network. Nothing sent yet. Will try automatically for an hour. Stop to cancel.")?;
        }
        let _ = wait.recv_timeout(Duration::from_secs(delay));
        delay = (delay * 2).min(60);
        turn.check()?;
        if super::super::desk::pages::now(&turn.ws)?.number != pages.number {
            return Err("Your page settings changed. Check the message before sending again.".into());
        }
        let db = turn.ws.store.read();
        let plan = get(&db, &turn.engine)?;
        if plan["enabled"] != true
            || plan["path"] != turn.path
            || plan["account"] != account
            || !db
                .prepare("SELECT 1 FROM message m JOIN task t ON t.id=m.task WHERE m.id=? AND m.state='waiting' AND NOT t.archived")?
                .exists([turn.number])?
        {
            return Err("The plan or message changed. Check it before sending again.".into());
        }
    }
}

// Resume the conversation, not any outstanding commands or queued messages.
// Claim it in the same commit, so two open panels cannot both continue it.
pub fn resume(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    use super::tasks;
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can continue this task."));
    }
    let task = arg["id"].as_str().ok_or(Fault::missing("task"))?;
    let number = ws.change(|db, c| {
        let t = tasks::one(db, task)?;
        if t["state"] != "stopped"
            || t["archived"] == true
            || super::super::asks::paused()
            || !db.prepare("SELECT 1 FROM message WHERE task=? AND role='user' AND state='cut'")?.exists([task])?
        {
            return Err(Fault::new("conflict", "This task is not stopped. Check it before continuing."));
        }
        if t["source"].as_str().is_some_and(|s| s.starts_with("routine:") || s.starts_with("agent"))
            || db
                .prepare("SELECT json_extract(data,'$.run') FROM message WHERE task=? AND role='user' ORDER BY id DESC LIMIT 1")?
                .query_row([task], |r| r.get::<_, Option<String>>(0))?
                .is_some()
        {
            return Err("Continue this run from Routines.".into());
        }
        if db.prepare("SELECT 1 FROM receipt WHERE task=? AND state IN ('unknown','pending')")?.exists([task])? {
            return Err("Check what was sent and settle the receipt before continuing.".into());
        }
        let engine = t["engine"].as_str().unwrap_or_default();
        if !matches!(kind(engine), "claude" | "codex")
            || !db.prepare("SELECT 1 FROM conversation WHERE task=? AND engine=?")?.exists([task, engine])?
        {
            return Err("No saved conversation on this plan. Check your last message and send it again.".into());
        }
        if get(db, engine)?["enabled"] != true {
            return Err("Reconnect the original plan before continuing.".into());
        }
        let n = tasks::say(
            db,
            c,
            task,
            "user",
            "queued",
            "Continue from where you stopped. Do not repeat any actions. Tell me what still needs doing.",
            &json!({}),
        )?;
        db.execute("UPDATE route SET access='read' WHERE message=?", [n])?;
        tasks::now(db, c, task, "queued", "Waiting for the plan")?;
        Ok(n)
    })?;
    super::deliver(ws, task, false)?;
    Ok(json!({"message":number}))
}
