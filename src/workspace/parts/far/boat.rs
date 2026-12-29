//! Dedicated sandboxes only. The alarm lives here: a stopped machine cannot
//! wake itself. Losing this controller delays the routine, never moves it.
use super::super::{engines, routines::now_secs};
use super::*;
use std::sync::Mutex;

pub(super) static POWER: Mutex<()> = Mutex::new(());
pub(super) fn command(name: &str, verb: &str) -> Result<String, Fault> {
    if !name.starts_with("bx_") || !name[3..].bytes().all(|b| b.is_ascii_alphanumeric()) || name.len() < 6 {
        return Err("Use a full boat ID.".into());
    }
    let t = Instant::now();
    let out = paths::output(Command::new("boat").args(["--no-update", verb, name]), || t.elapsed() > Duration::from_secs(90))
        .map_err(|_| "Install boat and run boat login.")?;
    if !out.status.success() {
        return Err(format!("Check boat {verb} {name}.").into());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().chars().take(400).collect())
}
pub(super) fn idle(ws: &Arc<Workspace>, who: Caller, _: Value) -> Reply {
    front(who)?;
    let blocked: bool = ws.store.read().query_row(
        "SELECT EXISTS(SELECT 1 FROM ask WHERE state='open')
        OR EXISTS(SELECT 1 FROM task WHERE state IN ('working','asking','queued'))
        OR EXISTS(SELECT 1 FROM routine_run WHERE status='running')
        OR EXISTS(SELECT 1 FROM routine WHERE enabled AND NOT deleted AND (next_due IS NULL OR next_due<?))",
        [now_secs() + 120.],
        |r| r.get(0),
    )?;
    Ok(json!(!blocked && !engines::busy() && ws.daemon()?.running() == 0))
}

pub(super) fn sleeping(ws: &Workspace, name: &str, wake: bool) -> Result<bool, Fault> {
    let asleep: bool = ws.store.read().query_row("SELECT asleep FROM far_boat WHERE name=?", [name], |r| r.get(0))?;
    if !asleep {
        return Ok(false);
    }
    let due: bool = ws.store.read().query_row(
        "SELECT EXISTS(SELECT 1 FROM far_job WHERE name=? AND active AND
        (pending IS NOT NULL OR view->>'next'<=?))",
        params![name, now_secs()],
        |r| r.get(0),
    )?;
    if asks::paused() || (!wake && !due) {
        return Ok(true);
    }
    command(name, "resume")?;
    save(ws, name, false)?;
    Ok(false)
}
fn save(ws: &Workspace, name: &str, off: bool) -> Result<(), Fault> {
    let usage = command(name, "usage").unwrap_or_else(|_| format!("Check boat usage {name}"));
    ws.change(|db, c| {
        db.execute("UPDATE far_boat SET asleep=?,usage=? WHERE name=?", params![off, usage, name])?;
        c.add("far", "power", name, json!({"asleep":off,"usage":usage}));
        Ok(())
    })
}
pub(super) fn park(ws: &Workspace, name: &str, link: &Wire) -> Result<bool, Fault> {
    let busy: bool = ws.store.read().query_row(
        "SELECT EXISTS(SELECT 1 FROM far_job WHERE name=? AND active AND
        (pending IS NOT NULL OR view->>'state' NOT IN ('idle','done','failed','stopped') OR view->>'next' IS NULL OR view->>'next'<?))",
        params![name, now_secs() + 120.],
        |r| r.get(0),
    )?;
    if busy || call(link, "far.idle", json!({}))? != true {
        return Ok(false);
    }
    command(name, "stop")?;
    save(ws, name, true)?;
    Ok(true)
}

// A reply isn't permission to schedule a paid wake-up.
pub(super) fn validate(ws: &Arc<Workspace>, timer: &Value, at: i64) -> Result<(), Fault> {
    let on_time = if let Some(period) = timer["every"].as_i64() {
        let first = timer["at"].as_f64().ok_or("Check the time.")? as i64;
        at >= first && at.checked_sub(first).is_some_and(|n| n % period == 0)
    } else {
        let p = ws.call(
            Caller::Front,
            "routine.preview",
            json!({"schedule":timer["schedule"],"tz":timer["tz"],"now":at.saturating_sub(1),"count":1}),
        )?;
        p["next"][0]["at"] == at
    };
    if !on_time {
        return Err("Check the time routine on the sandbox.".into());
    }
    Ok(())
}
