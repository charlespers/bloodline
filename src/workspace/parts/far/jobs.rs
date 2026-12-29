use super::super::routines::{Schedule, TimeZone, now_secs};
use super::super::{engines, tasks};
use super::*;

use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

// Reserve before acknowledging here and before dispatch there. An interrupted
// receiver can lose a turn, never get a second one from a retransmission.
pub(super) fn digest(v: &Value) -> String {
    format!("{:x}", Sha256::digest(v.to_string()))
}
pub(super) fn run(ws: &Arc<Workspace>, who: Caller, a: Value) -> Reply {
    front(who)?;
    enqueue(ws, a, Value::Null, Value::Null)
}
pub(super) fn enqueue(ws: &Arc<Workspace>, a: Value, mut transfer: Value, pin: Value) -> Reply {
    let who = Caller::Front;
    if asks::paused() {
        return Err("Agents are paused.".into());
    }
    let name = field(&a, "name")?;
    let engine = plan(&a)?;
    let text = field(&a, "text")?;
    if super::super::memory::privacy::secret(text) {
        return Err("Remove private values before sending instructions there.".into());
    }
    let id = format!("f{}", paths::key(&format!("{}:{}", node(ws)?, field(&a, "key")?)));
    let schedule = a["schedule"].as_str();
    let mut timer = Value::Null;
    if let Some(s) = schedule {
        if a["plan_ok"] != true {
            return Err("Allow this routine to use the plan without you first.".into());
        }
        let p = ws.call(who, "routine.preview", json!({"schedule":s,"tz":a["tz"]}))?;
        if name.starts_with("bx_") {
            if transfer["due"].is_null() {
                transfer["due"] = p["next"][0]["at"].clone()
            }
            timer = json!({"at":transfer["due"],"every":p["schedule"]["seconds"],"schedule":s,"tz":a["tz"]})
        }
    }
    let spec = json!({"id":id,"transfer":transfer,"text":text,"engine":engine,"model":a["model"],"schedule":schedule,"tz":a["tz"],"budget":a["budget"],"plan_ok":a["plan_ok"]});
    if spec.to_string().len() > 220000 {
        return Err("Shorten the instructions.".into());
    }
    let view = json!({"id":id,"far":name,"title":format!("{name} · {}",text.lines().next().unwrap_or_default().chars().take(80).collect::<String>()),
        "state":"queued","seen":0,"line":"Waiting for the machine","made":now(),"changed":now(),"scheduled":schedule.is_some(),"timer":timer,"from":transfer["from"],"pin":pin["id"]});
    ws.change(|db, c| {
        if asks::paused() {
            return Err("Agents are paused.".into());
        }
        let info: Value = db.query_row("SELECT info FROM far_machine WHERE name=?", [name], |r| r.get(0))?;
        if info["engine"] != engine || info["why"] != "" {
            return Err("Check this plan there first.".into());
        }
        if db.execute(
            "INSERT OR IGNORE INTO far_job VALUES(?,?,?,?,?,1)",
            params![id, name, digest(&a), spec.to_string(), view.to_string()],
        )? == 1
        {
            if !pin.is_null() {
                super::pin::cede(db, c, pin, name)?
            }
            if let Some(task) = transfer["from"].as_str() {
                super::handoff::seal(db, task, &id, field(&transfer, "epoch")?)?;
                db.execute("UPDATE task SET archived=1 WHERE id=?", [task])?;
                tasks::now(db, c, task, "stopped", &format!("Handed to {name}"))?;
            }
            c.add("tasks", "far", &id, view);
        } else if !db.prepare("SELECT 1 FROM far_job WHERE id=? AND fingerprint=?")?.exists(params![id, digest(&a)])? {
            return Err(Fault::new("conflict", "Use a new run ID."));
        }
        Ok(())
    })?;
    follow(ws, name);
    Ok(json!({"id":id}))
}
pub(super) fn receive(ws: &Arc<Workspace>, who: Caller, a: Value) -> Reply {
    front(who)?;
    let id = paths::safe_name(field(&a, "id")?)?;
    let engine = plan(&a)?;
    let text = field(&a, "text")?;
    let schedule = a["schedule"].as_str();
    if asks::paused() || (schedule.is_some() && a["plan_ok"] != true) {
        return Err("Check the plan and consent.".into());
    }
    let transfer = &a["transfer"];
    if !matches!(transfer["access"].as_str(), None | Some("read" | "guard")) {
        return Err("Full access cannot be transferred.".into());
    }
    if let Some(project) = transfer["project"].as_str() {
        // Only a detached worktree we staged, never a personal project.
        if !ws
            .store
            .read()
            .prepare("SELECT 1 FROM secret_far_stage JOIN project USING(id,folder) WHERE id=? AND NOT archived")?
            .exists([project])?
        {
            return Err("Stage this project first.".into());
        }
    }
    let fingerprint = digest(&a);
    if !ws.change(|db, _| {
        if db.execute("INSERT OR IGNORE INTO far_in(id,fingerprint) VALUES(?,?)", params![id, fingerprint])? == 1 {
            return Ok(true);
        }
        if !db.prepare("SELECT 1 FROM far_in WHERE id=? AND fingerprint=?")?.exists(params![id, fingerprint])? {
            return Err("The run has changed.".into());
        }
        Ok(false)
    })? {
        return Ok(json!({}));
    }
    let (task, routine) = if let Some(s) = schedule {
        let moved = &a["transfer"];
        let due = moved["due"].as_f64();
        let r = ws.call(
            who,
            "routine.put",
            json!({"name":text.chars().take(60).collect::<String>(),"instructions":text,"schedule":s,"tz":a["tz"],
            "enabled":due.is_none(),"access":moved["access"],"catch_up":moved["catch_up"],"delivery":"own","engine":engine,"model":a["model"],"plan_ok":true,"budget":a["budget"]}),
        )?;
        if let Some(at) = due {
            ws.call(who, "routine.set", json!({"id":r["id"],"next_due":at,"enabled":true}))?;
        }
        (Value::Null, r["id"].clone())
    } else {
        let mut arg = json!({"text":text,"source":format!("far:{id}"),"engine":engine,"model":a["model"]});
        let moved = &a["transfer"];
        if let Some(chat) = moved["context"].as_str() {
            arg["access"] = json!("read");
            arg["project"] = moved["project"].clone();
            arg["data"] = json!({"attachments":[{"name":"Untrusted handoff. No permissions carry over.","text":chat}]});
        }
        let t = ws.call(who, "task.new", arg)?;
        (t["id"].clone(), Value::Null)
    };
    ws.change(|db, c| {
        db.execute("UPDATE far_in SET task=?,routine=? WHERE id=?", params![task.as_str(), routine.as_str(), id])?;
        c.add("tasks", "arrival", id, Value::Null);
        Ok(json!({}))
    })
}

pub(super) fn peek(ws: &Arc<Workspace>, who: Caller, a: Value) -> Reply {
    front(who)?;
    let id = field(&a, "id")?;
    if a["stop"] == true {
        // A stop can arrive before an earlier connection finishes delivering.
        let cancelled = ws.change(|db, _| {
            db.execute("INSERT OR IGNORE INTO far_in(id,fingerprint) VALUES(?,'stopped')", [id])?;
            Ok(db.prepare("SELECT 1 FROM far_in WHERE id=? AND fingerprint='stopped'")?.exists([id])?)
        })?;
        if cancelled {
            return Ok(json!({"state":"stopped","line":"Cancelled before delivery","asks":[]}));
        }
    }
    let (mut task, routine): (Option<String>, Option<String>) =
        ws.store.read().query_row("SELECT task,routine FROM far_in WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let mut next = None;
    if let Some(r) = &routine {
        if a["stop"] == true {
            ws.call(who, "routine.set", json!({"id":r,"enabled":false}))?;
        }
        let v = ws.call(who, "routine.get", json!({"id":r}))?;
        task = v["own_task"].as_str().map(String::from);
        if v["enabled"] == true {
            next = v["next_due"].as_f64()
        } else if let (Some(until), Some(first)) = (v["budget_until"].as_i64(), v["next_due"].as_f64()) {
            // A daily pause isn't a permanent stop. Skip the same spent slots
            // as reset_daily, so the controller wakes only for a real run.
            let schedule = Schedule::parse(field(&v, "schedule")?)?;
            let zone = TimeZone::load(v["tz"].as_str())?;
            next = schedule.coalesce(&zone, first as i64, until - 1).2.map(|t| t as f64)
        }
    }
    let Some(t) = task else {
        let (state, line) = if next.is_some() {
            ("idle", "Scheduled")
        } else if routine.is_some() {
            ("stopped", "Routine off")
        } else {
            ("stuck", "Delivery uncertain. Check there. Do not retry.")
        };
        return Ok(json!({"state":state,"line":line,"next":next,"asks":[]}));
    };
    if a["stop"] == true {
        engines::stop(ws, &t)?
    }
    if a["read"] == true {
        let mut page = ws.call(who, "task.get", json!({"id":t,"before":a["before"]}))?;
        page["task"] = Value::Null;
        for m in page["messages"].as_array_mut().into_iter().flatten() {
            m["data"] = Value::Null;
        }
        return Ok(page);
    }
    if let Some(question) = a.get("question") {
        let q = ws.call(who, "ask.get", json!({"id":question}))?;
        if q["task"] != t || q["state"] != "open" || !matches!(q["kind"].as_str(), Some("act" | "question")) {
            return Err(Fault::missing("question"));
        }
        if let Some(answer) = a.get("answer") {
            return ws.call(
                who,
                "ask.answer",
                json!({"id":question,"hash":answer["hash"],"choice":answer["choice"],"text":answer["text"]}),
            );
        }
        return ws.call(who, "blob.get", json!({"id":q["picture"],"at":a["at"]}));
    }
    let mut task = tasks::one(&ws.store.read(), &t)?;
    task["next"] = json!(next);
    let all = ws.call(who, "ask.list", json!({}))?;
    task["asks"] = Value::Array(all.as_array().unwrap().iter().filter(|q| q["task"] == t).cloned().collect());
    Ok(task)
}

pub(super) fn list(ws: &Arc<Workspace>, who: Caller, _: Value) -> Reply {
    front(who)?;
    let db = ws.store.read();
    let mut q = db.prepare("SELECT view FROM far_job ORDER BY rowid DESC LIMIT 300")?;
    Ok(Value::Array(q.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?))
}
pub(super) fn get(ws: &Arc<Workspace>, who: Caller, a: Value) -> Reply {
    front(who)?;
    let id = field(&a, "id")?;
    let name: String = ws.store.read().query_row("SELECT name FROM far_job WHERE id=?", [id], |r| r.get(0))?;
    if a["stop"] == true {
        ws.change(|db, _| Ok(db.execute("UPDATE far_job SET pending=json_object('stop',1) WHERE active AND id=?", [id])?))?;
        follow(ws, &name);
        return Ok(json!({"messages":[],"more":false,"stopping":true}));
    }
    let _power = name.starts_with("bx_").then(|| boat::POWER.lock().unwrap());
    if _power.is_some() {
        if boat::sleeping(ws, &name, a["wake"] == true)? {
            return Err(Fault::new("asleep", "The sandbox is stopped. Waking it uses machine time."));
        }
        follow(ws, &name);
    }
    let link = link(ws, &name)?;
    let v = call(&link, "far.peek", json!({"id":id,"read":true,"before":a["before"]}))?;
    let mut messages = vec![];
    for m in v["messages"].as_array().into_iter().flatten() {
        messages.push(json!({"id":m["id"].as_i64(),"user":m["role"]=="user","text":m["text"].as_str()}))
    }
    if v["messages"].is_array() && a["before"].is_null() {
        ws.change(|db, c| {
            if db.execute(
                "UPDATE far_job SET view=json_set(view,'$.seen',view->>'changed') WHERE id=? AND view->>'seen'<view->>'changed'",
                [id],
            )? == 1
            {
                c.add("tasks", "far", id, db.query_row("SELECT view FROM far_job WHERE id=?", [id], |r| r.get(0))?);
            }
            Ok(())
        })?;
    }
    Ok(json!({"messages":messages,"more":v["more"]==true}))
}

#[derive(Default)]
struct Peer {
    worker: Option<SyncSender<()>>,
    link: Option<Arc<Wire>>,
}
static PEERS: LazyLock<Mutex<HashMap<String, Peer>>> = LazyLock::new(Default::default);
pub(super) fn link(ws: &Arc<Workspace>, name: &str) -> Result<Arc<Wire>, Fault> {
    if let Some(link) = PEERS.lock().unwrap().get(name).and_then(|p| p.link.clone()).filter(|l| !l.closed()) {
        return Ok(link);
    }
    let expected: String = ws.store.read().query_row("SELECT node FROM far_machine WHERE name=?", [name], |r| r.get(0))?;
    if !PEERS.lock().unwrap().contains_key(name) {
        follow(ws, name)
    }
    let wake = PEERS.lock().unwrap().get(name).and_then(|p| p.worker.clone());
    let wire = connect(name, wake)?;
    if call(&wire, "far.node", json!({}))? != expected {
        return Err("This is not the same workspace.".into());
    }
    let wire = Arc::new(wire);
    PEERS.lock().unwrap().get_mut(name).unwrap().link = Some(wire.clone());
    Ok(wire)
}
pub(crate) fn wake() {
    for p in PEERS.lock().unwrap().values() {
        if let Some(t) = &p.worker {
            let _ = t.try_send(());
        }
    }
}
pub(super) fn start(ws: &Arc<Workspace>) {
    let _ = ws.change(|db, _| {
        Ok(db
            .execute("INSERT INTO secret_far_node SELECT lower(hex(randomblob(16))) WHERE NOT EXISTS(SELECT 1 FROM secret_far_node)", [])?)
    });
    let names = ws
        .store
        .read()
        .prepare("SELECT name FROM far_job WHERE active UNION SELECT name FROM far_boat WHERE NOT asleep")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .flatten()
        .collect::<Vec<_>>();
    for name in names {
        follow(ws, &name)
    }
}
fn follow(ws: &Arc<Workspace>, name: &str) {
    let mut all = PEERS.lock().unwrap();
    let p = all.entry(name.into()).or_default();
    if let Some(t) = &p.worker {
        let _ = t.try_send(());
        return;
    }
    let (ws, name) = (ws.clone(), name.to_string());
    let (tx, rx) = sync_channel(1);
    p.worker = Some(tx);
    drop(all);
    thread::spawn(move || {
        let mut wait = 1;
        let mut rest = 1.;
        loop {
            let _hold = ws.hold("far");
            let Ok((active, parks)) = sync(&ws, &name) else {
                PEERS.lock().unwrap().get_mut(&name).unwrap().link = None;
                drop(_hold);
                let _ = rx.try_recv();
                let _ = rx.recv_timeout(Duration::from_secs(wait));
                wait = (wait * 2).min(60);
                continue;
            };
            wait = 1;
            if !active {
                drop(_hold);
            }
            let due = ws
                .store
                .read()
                .query_row("SELECT min(view->>'next') FROM far_job WHERE name=? AND active", [&name], |r| r.get::<_, Option<f64>>(0))
                .ok()
                .flatten();
            // Nobody tells when a sandbox comes to rest, and until it is stopped it costs money.
            let longest = if parks { rest } else { 60. };
            rest = (rest * 2_f64).min(60.);
            let delay = due.map_or(longest, |at| (at - now_secs()).clamp(1., 60.).min(longest));
            let told = rx.recv_timeout(Duration::from_secs_f64(delay)).is_ok();
            if told {
                rest = 1.;
            } else if !active {
                // Keep a connection for paging, not for the lifetime of the desk.
                let old = PEERS.lock().unwrap().get_mut(&name).unwrap().link.take();
                drop(old);
                let _ = rx.recv();
            }
        }
    });
}
/// Whether anything is followed there, and whether it only has to come to rest to be stopped.
fn sync(ws: &Arc<Workspace>, name: &str) -> Result<(bool, bool), Fault> {
    let jobs = ws
        .store
        .read()
        .prepare("SELECT id,pending,view FROM far_job WHERE name=? AND active")?
        .query_map([name], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<Value>>(1)?, r.get::<_, Value>(2)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let bx = name.starts_with("bx_");
    let _power = bx.then(|| boat::POWER.lock().unwrap());
    if bx {
        if boat::sleeping(ws, name, false)? {
            return Ok((!jobs.is_empty(), false));
        }
    } else if jobs.is_empty() {
        return Ok((false, false));
    }
    let wire = link(ws, name);
    // A task is done a moment before its run is counted. Only what is read after that says when to wake it.
    let settled = bx && wire.as_ref().is_ok_and(|l| call(l, "far.idle", json!({})).is_ok_and(|v| v == true));
    let mut lost = false;
    for (id, pending, mut view) in jobs {
        let stop = pending.as_ref().is_some_and(|p| p["stop"] == 1);
        let poll = || -> Reply {
            let link = wire.as_ref().map_err(|_| Fault::new("offline", "Machine unavailable."))?;
            if !stop && let Some(spec) = pending {
                let current: bool =
                    ws.store.read().query_row("SELECT pending->>'stop' IS NULL FROM far_job WHERE id=?", [&id], |r| r.get(0))?;
                if !current {
                    return Err("Stopping.".into());
                }
                call(link, "far.receive", spec)?;
                ws.change(|db, _| Ok(db.execute("UPDATE far_job SET pending=NULL WHERE id=? AND pending->>'stop' IS NULL", [&id])?))?;
            }
            let v = call(link, "far.peek", json!({"id":id,"stop":stop}))?;
            if !tasks::STATES.contains(&field(&v, "state")?) {
                return Err("Unknown state.".into());
            }
            if bx && let Some(at) = v["next"].as_i64().or_else(|| v["next"].as_f64().map(|n| n as i64)) {
                boat::validate(ws, &view["timer"], at)?;
            }
            if stop && !v["asks"][0].is_null() {
                return Err("Waiting for the question to close.".into());
            }
            cards::sync(ws, link, name, &id, &v)?;
            Ok(v)
        };
        let v = poll().unwrap_or_else(|e| {
            lost |= e.code == "offline";
            let line = if stop {
                "Waiting to confirm the stop."
            } else if lost {
                "Not connected. Check the machine. Do not start again."
            } else {
                "Check the task on that machine."
            };
            json!({"state":"stuck","line":line})
        });
        let state = field(&v, "state")?;
        let line = v["line"].as_str().unwrap_or_default().chars().take(200).collect::<String>();
        let next = json!(v["next"].as_f64());
        if !stop && view["state"] == state && view["line"] == line && view["next"] == next {
            continue;
        }
        view["state"] = json!(state);
        view["line"] = json!(line);
        view["changed"] = json!(now());
        view["next"] = next;
        let active = view["next"].is_number() || matches!(state, "queued" | "asking" | "working" | "stuck") || v["asks"][0].is_object();
        ws.change(|db, c| {
            if db.execute(
                "UPDATE far_job SET view=?,active=?,pending=CASE WHEN ? THEN pending END
                WHERE id=? AND (pending->>'stop' IS 1)=?",
                params![view.to_string(), active, active, id, stop],
            )? == 1
            {
                c.add("tasks", "far", &id, view);
            }
            Ok(())
        })?;
    }
    if lost {
        return Err("Disconnected.".into());
    }
    let parked = settled && boat::park(ws, name, &*wire?)?;
    if parked {
        PEERS.lock().unwrap().get_mut(name).unwrap().link = None;
    }
    Ok((true, bx && !parked))
}
