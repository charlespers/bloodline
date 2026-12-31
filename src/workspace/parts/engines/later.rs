//! A turn that a plan's limit ended, sent once more when the plan takes work again. It is a routine that runs once, so it is on the
//! disk, wakes the daemon, and can be seen and taken back with the others.
use super::*;
use crate::workspace::{Caller, Reply, args};
use jiff::{Timestamp, tz::TimeZone};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Later {
    id: String,
    #[serde(default)]
    cancel: bool,
}
pub fn later(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user can let a plan go on by itself."));
    }
    let a: Later = args(arg)?;
    let task = tasks::one(&ws.store.read(), &a.id)?;
    let waiting = ws.call(Caller::Front, "routine.list", json!({"task":a.id,"enabled":true}))?;
    let had = waiting.as_array().and_then(|all| all.iter().find(|r| r["trigger"]["again"].is_i64())).cloned();
    if a.cancel {
        if let Some(r) = had {
            ws.call(Caller::Front, "routine.set", json!({"id":r["id"],"deleted":true}))?;
            ws.change(|tx, c| tasks::now(tx, c, &a.id, "stopped", "It doesn’t go on by itself"))?;
        }
        return Ok(json!({}));
    }
    if let Some(r) = had {
        return Ok(json!({"at":r["next_due"]}));
    }
    let engine =
        task["engine"].as_str().filter(|_| task["state"] == "stuck").ok_or(Fault::new("stale", "This task isn’t held up by a limit."))?;
    let at = plans::get(&ws.store.read(), engine)?["retryAt"].as_f64().filter(|at| *at > crate::jobs::now());
    let at = at.ok_or(Fault::new("stale", "The plan takes work again. Send it now."))?;
    // Two minutes late rather than a second early: a turn that comes too soon is refused, and then it is over.
    let when = Timestamp::from_second(at as i64 + 120).map_err(|_| "The plan gave no usable time.")?.to_zoned(TimeZone::system());
    let (message, text): (i64, String) = ws.store.read().query_row(
        "SELECT id,text FROM message WHERE task=? AND role='user' AND state='cut' ORDER BY id DESC LIMIT 1",
        [&a.id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let routine = ws.call(
        Caller::Front,
        "routine.put",
        json!({"name":format!("Go on with: {}", task["title"].as_str().unwrap_or_default()),"instructions":text,"kind":"time",
            "schedule":when.strftime("%-M %-H %-d %-m *").to_string(),"engine":engine,"model":task["model"],"access":task["access"],
            "project":task["project"],"delivery":"append","target_task":a.id,"plan_ok":true,"trigger":{"once":true,"again":message}}),
    )?;
    ws.change(|tx, c| tasks::now(tx, c, &a.id, "idle", "Goes on by itself when the plan is free again"))?;
    Ok(json!({"at":routine["next_due"]}))
}
