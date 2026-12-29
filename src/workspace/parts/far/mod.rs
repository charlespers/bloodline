//! An SSH connection to another workspace. It owns the work. Only plain text
//! and questions come back; never play its changes on our hub.
mod boat;
mod cards;
mod handoff;
mod jobs;
mod pin;
mod setup;
use super::{asks, engines::Wire};
use crate::jobs::now;
use crate::paths;
use crate::workspace::{Caller, Fault, Module, Op, Reply, Workspace, bridge};
pub(super) use jobs::wake;
use rusqlite::params;
use serde_json::{Value, json};
use std::io::{self, BufRead, BufReader, Write};
use std::process::Command;
use std::sync::{
    Arc,
    mpsc::{SyncSender, sync_channel},
};
use std::thread;
use std::time::{Duration, Instant};

pub const MODULE: Module = Module {
    name: "far",
    migrations: &[
        "
        CREATE TABLE secret_far_node(id TEXT PRIMARY KEY);
        INSERT INTO secret_far_node VALUES(lower(hex(randomblob(16))));
        CREATE TABLE far_machine(name TEXT PRIMARY KEY, node TEXT UNIQUE, info TEXT);
        CREATE TABLE far_boat(name TEXT PRIMARY KEY, asleep INTEGER,usage TEXT);
        CREATE TABLE far_job(id TEXT PRIMARY KEY, name TEXT, fingerprint TEXT, pending TEXT, view TEXT, active INTEGER);
        CREATE TRIGGER far_pause AFTER UPDATE ON agent_pause WHEN new.paused BEGIN
            UPDATE far_job SET pending=json_object('stop',1) WHERE active AND
                (pending IS NOT NULL OR view->>'state' IN ('working','asking','queued','stuck'));
        END;
        CREATE TABLE far_in(id TEXT PRIMARY KEY, fingerprint TEXT, task TEXT, routine TEXT);
        CREATE TABLE far_fence(task TEXT PRIMARY KEY, waiting TEXT, sent TEXT, epoch TEXT DEFAULT (lower(hex(randomblob(16)))));
        CREATE TRIGGER far_freeze BEFORE INSERT ON message WHEN new.state='queued' AND EXISTS(SELECT 1 FROM far_fence WHERE task=new.task)
          BEGIN SELECT RAISE(ABORT,'This task stopped for handoff. Use Cancel handoff to write here again.'); END;
        CREATE UNIQUE INDEX far_owner ON far_job(view->>'pin');
        CREATE TRIGGER far_no_run BEFORE INSERT ON routine_run WHEN EXISTS(SELECT 1 FROM far_job WHERE view->>'pin'=new.routine)
          BEGIN SELECT RAISE(ABORT,'This routine belongs to another machine.'); END;
        CREATE TRIGGER far_no_enable BEFORE UPDATE ON routine WHEN new.enabled AND EXISTS(SELECT 1 FROM far_job WHERE view->>'pin'=new.id)
          BEGIN SELECT RAISE(ABORT,'This routine belongs to another machine.'); END;
        -- The backup code deletes secret_* rows in the copy. A restored peer
        -- has a new identity and no authority to retry a delivery or wake Boat.
        CREATE TRIGGER far_backup AFTER DELETE ON secret_far_node BEGIN
          UPDATE routine SET enabled=0,budget_until=NULL WHERE id IN (SELECT routine FROM far_in);
          UPDATE far_job SET pending=NULL,active=0,view=json_set(view,'$.state','stopped','$.line','Check the original machine.');
          DELETE FROM far_boat;
          DELETE FROM far_machine;
          UPDATE ask SET state='withdrawn' WHERE source GLOB 'far:*' AND state='open';
        END;
        CREATE INDEX far_card ON ask(source) WHERE source GLOB 'far:*';",
        "CREATE TABLE secret_far_stage(id TEXT PRIMARY KEY, folder TEXT);
        UPDATE far_job SET name=NULL WHERE name NOT IN (SELECT name FROM far_machine);
        CREATE TRIGGER far_detach AFTER DELETE ON secret_far_node BEGIN
          UPDATE far_job SET name=NULL;
        END;",
    ],
    ops: &[
        ("far.probe", Op::Slow(probe)),
        ("far.check", Op::Slow(check)),
        ("far.list", Op::Read(list)),
        ("far.node", Op::Read(identity)),
        ("far.move", Op::Slow(|w, c, a| reviewed(w, c, a, handoff::transfer))),
        ("far.take", Op::Slow(handoff::take)),
        ("far.stage", Op::Slow(handoff::stage)),
        ("far.run", Op::Slow(jobs::run)),
        ("far.pin", Op::Slow(|w, c, a| reviewed(w, c, a, pin::pin))),
        ("far.idle", Op::Read(boat::idle)),
        ("far.jobs", Op::Read(jobs::list)),
        ("far.get", Op::Slow(jobs::get)),
        ("far.receive", Op::Slow(jobs::receive)),
        ("far.peek", Op::Slow(jobs::peek)),
    ],
    start: jobs::start,
};

// A second confirmation should return the first result without contacting
// the peer. The permanent fences below it also cover a lost cache entry.
fn reviewed(ws: &Arc<Workspace>, who: Caller, a: Value, work: fn(&Arc<Workspace>, Caller, Value) -> Reply) -> Reply {
    front(who)?;
    if let Some(review) = a["review"].as_str() {
        return ws.store.once(&format!("far:{review}"), &jobs::digest(&a), || work(ws, who, a));
    }
    work(ws, who, a)
}
fn front(who: Caller) -> Result<(), Fault> {
    if who != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can use another machine."));
    }
    Ok(())
}
fn field<'a>(a: &'a Value, k: &str) -> Result<&'a str, Fault> {
    a[k].as_str().filter(|s| !s.trim().is_empty()).ok_or_else(|| Fault::missing(k))
}
fn plan(a: &Value) -> Result<&str, Fault> {
    // The other machine has its own sign-in.
    match super::engines::accounts::kind(field(a, "engine")?) {
        id @ ("claude" | "codex") => Ok(id),
        _ => Err("Choose Claude Code or Codex.".into()),
    }
}
fn identity(ws: &Arc<Workspace>, who: Caller, _: Value) -> Reply {
    front(who)?;
    Ok(json!(node(ws)?))
}
fn node(ws: &Workspace) -> Result<String, Fault> {
    Ok(ws.store.read().query_row("SELECT id FROM secret_far_node", [], |r| r.get(0))?)
}

// SSH command is constant. Arguments and results travel on the pipe, not in ps.
pub fn pipe() -> paths::Result<()> {
    let mut socket = bridge::connect()?;
    let out = socket.try_clone().map_err(|e| e.to_string())?;
    writeln!(socket, "{}", json!({"op":"watch","arg":{"scopes":["tasks","asks","routines"]}})).map_err(|e| e.to_string())?;
    thread::spawn(move || {
        use std::io::Read;
        let mut input = io::stdin().lock();
        loop {
            let mut line = String::new();
            if (&mut input).take(256 * 1024).read_line(&mut line).is_err() || !line.ends_with('\n') {
                break;
            }
            let Ok(v) = serde_json::from_str::<Value>(&line) else { break };
            // Only the receiver protocol. A picture or answer travels through
            // far.peek, which checks that it belongs to the received task.
            if !matches!(
                v["method"].as_str(),
                Some("far.probe" | "far.node" | "far.receive" | "far.peek" | "far.take" | "far.stage" | "far.idle")
            ) {
                println!("{}", json!({"id":v["id"],"result":{"failed":true}}));
                continue;
            }
            if writeln!(socket, "{}", json!({"op":v["method"],"id":v["id"],"arg":v["params"]})).is_err() {
                break;
            }
        }
        let _ = socket.shutdown(std::net::Shutdown::Both);
    });
    for line in BufReader::new(out).lines().map_while(Result::ok) {
        let v: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        if v["id"].is_string() && v["scope"].is_null() {
            println!("{}", json!({"id":v["id"],"result":{"ok":v.get("ok"),"failed":v.get("error").is_some()}}));
        } else {
            println!(r#"{{"method":"changed"}}"#)
        }
    }
    Ok(())
}

fn connect(name: &str, bell: Option<SyncSender<()>>) -> Result<Wire, Fault> {
    paths::safe_name(name)?;
    if !name.starts_with(|c: char| c.is_ascii_alphanumeric()) {
        return Err("Use an SSH host name or a boat ID.".into());
    }
    let mut c = if name.starts_with("bx_") {
        let mut c = Command::new("boat");
        c.args(["--no-update", "ssh", name, "bloodline", "far"]);
        c
    } else {
        let mut c = setup::ssh(name);
        c.arg(format!("{} far", setup::THERE));
        c
    };
    c.current_dir(paths::state());
    Wire::watching(c, bell).map_err(|_| "Install ssh or run boat login first.".into())
}
fn call(link: &Wire, op: &str, a: Value) -> Reply {
    let authorized = || !asks::paused();
    let guard = op == "far.receive" || (op == "far.peek" && a.get("answer").is_some() && a["answer"]["choice"] != "no");
    let mut v = link.call(op, a, false, guard.then_some(&authorized)).map_err(|_| {
        link.terminate();
        Fault::new("offline", "Connection lost. Check the machine before starting anything else.")
    })?;
    if v["failed"] == true || v.get("ok").is_none() {
        return Err(Fault::new("refused", "The machine refused. Check its plan and version."));
    }
    Ok(v["ok"].take())
}
fn read(c: &mut Command) -> Option<String> {
    let t = Instant::now();
    let out = paths::output(c, || t.elapsed() > Duration::from_secs(3)).ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}
fn probe(ws: &Arc<Workspace>, who: Caller, a: Value) -> Reply {
    front(who)?;
    let id = plan(&a)?;
    let p = ws.call(who, "engine.check", json!({"id":id}))?;
    let mb = read(Command::new("df").arg("-Pm").arg(paths::state()))
        .and_then(|s| s.lines().last()?.split_whitespace().nth(3)?.parse::<u64>().ok());
    let system = std::env::var_os("BLOODLINE_HOME").is_none();
    // Asked of the file: loginctl knows nothing of a session that came by ssh without logind.
    let linger = system && std::env::var("USER").is_ok_and(|u| std::path::Path::new("/var/lib/systemd/linger").join(u).exists());
    let awake =
        system && read(Command::new("systemctl").args(["show", "sleep.target", "-p", "LoadState", "--value"])).as_deref() == Some("masked");
    Ok(
        json!({"node":node(ws)?,"version":env!("CARGO_PKG_VERSION"),"state":p["state"],"enabled":p["enabled"],"mb":mb,"linger":linger,"awake":awake}),
    )
}
fn check(ws: &Arc<Workspace>, who: Caller, a: Value) -> Reply {
    front(who)?;
    let (name, id) = (field(&a, "name")?, plan(&a)?);
    paths::safe_name(name)?;
    let bx = name.starts_with("bx_");
    if a["setup"] == true && !bx {
        setup::run(&a)?;
    }
    let _power = bx.then(|| boat::POWER.lock().unwrap());
    let usage = if bx {
        if a["dedicated"] != true {
            return Err("Use a dedicated sandbox. It will stop and resume automatically and may use paid hours.".into());
        }
        Some(boat::command(name, "usage")?)
    } else {
        None
    };
    let probe = || call(&connect(name, None)?, "far.probe", json!({"engine":id}));
    let v = probe()
        .or_else(|e| {
            if bx && e.code == "offline" {
                boat::command(name, "resume")?;
                probe()
            } else {
                Err(e)
            }
        })
        .or_else(|_| {
            if bx {
                return Err(
                    format!("Check boat ssh {name} bloodline doctor, and install this build there with cargo install --path .").into()
                );
            }
            if setup::missing(name)? {
                return Err(Fault::new("setup", format!("Bloodline isn’t on {name} yet, or it is another version.")));
            }
            probe()
        })?;
    let remote = field(&v, "node")?;
    if remote.len() != 32 || !remote.bytes().all(|b| b.is_ascii_hexdigit()) || node(ws)? == remote {
        return Err("Choose a different workspace.".into());
    }
    if v["version"] != env!("CARGO_PKG_VERSION") {
        return Err(Fault::new("setup", format!("Bloodline on {name} is another version.")));
    }
    let why = match v["state"].as_str() {
        Some("ready") if v["enabled"] == true => String::new(),
        Some("ready") => "Not set up yet. It is signed in there, and tasks may not use it.".into(),
        Some("missing") => {
            format!("Install it there: npm install -g {}", if id == "claude" { "@anthropic-ai/claude-code" } else { "@openai/codex" })
        }
        _ => format!("Sign in there: ssh -t {name} {}", if id == "claude" { "claude auth login" } else { "codex login" }),
    };
    let info = json!({"name":name,"engine":id,"version":env!("CARGO_PKG_VERSION"),"why":why,"mb":v["mb"].as_u64(),
        "awake":v["awake"]==true,"linger":v["linger"]==true});
    ws.change(|db, c| {
        if db.execute(
            "INSERT INTO far_machine VALUES(?,?,?) ON CONFLICT(name) DO UPDATE SET info=excluded.info WHERE node=excluded.node",
            params![name, remote, info.to_string()],
        )? == 0
        {
            return Err("That name reaches a different workspace. Check the address.".into());
        }
        if bx {
            db.execute("INSERT OR REPLACE INTO far_boat VALUES(?,0,?)", params![name, usage])?;
        }
        c.add("far", "machine", name, info.clone());
        Ok(info)
    })
}
fn list(ws: &Arc<Workspace>, who: Caller, _: Value) -> Reply {
    front(who)?;
    let db = ws.store.read();
    let mut q = db
        .prepare("SELECT json_set(info,'$.usage',usage,'$.asleep',asleep) FROM far_machine LEFT JOIN far_boat USING(name) ORDER BY name")?;
    Ok(Value::Array(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?))
}
