//! No lease based on a laptop clock. Give up the right to spend a slot
//! in the very transaction that makes the transfer visible to the sender.
use super::super::routines;
use super::*;
use crate::workspace::Changes;
use rusqlite::Connection;

pub(super) fn pin(ws: &Arc<Workspace>, who: Caller, a: Value) -> Reply {
    front(who)?;
    let id = field(&a, "id")?;
    let name = field(&a, "name")?;
    let r = ws.call(who, "routine.get", json!({"id":id}))?;
    if r["kind"] != "time"
        || r["trigger"] != json!({})
        || r["project"].is_string()
        || r["proposal_ask"].is_string()
        || !matches!(r["delivery"].as_str(), Some("task" | "own"))
        || r["access"] == "full"
        || !r["next_due"].is_number()
    {
        return Err("Choose a time routine without a project, trigger, full access or shared task.".into());
    }
    let engine = plan(&r)?;
    let preview = ws.call(who, "routine.preview", json!({"schedule":r["schedule"],"tz":r["tz"]}))?;
    let transfer = json!({"due":r["next_due"],"access":r["access"],"catch_up":r["catch_up"]});
    let spec = json!({"key":format!("pin:{id}"),"name":name,"engine":engine,"model":r["model"],"text":r["instructions"],
        "schedule":r["schedule"],"tz":preview["tz"],"budget":r["budget"],"plan_ok":true});
    let review = jobs::digest(&json!([node(ws)?, spec, transfer, r["changed"]]));
    if a["review"].is_null() {
        return Ok(json!({"review":review,"routine":r}));
    }
    if a["review"] != review || a["plan_ok"] != true {
        return Err("Review the routine and plan again.".into());
    }
    jobs::enqueue(ws, spec, transfer, r)
}
pub(super) fn cede(db: &Connection, c: &mut Changes, mut r: Value, name: &str) -> Result<(), Fault> {
    let id = field(&r, "id")?.to_owned();
    let now = routines::now_secs();
    // Never reset a rolling counter by moving a routine.
    let days = r["budget"]
        .as_object()
        .into_iter()
        .flat_map(|b| b.keys())
        .map(|k| {
            if k.ends_with("_week") {
                8
            } else if k.ends_with("_day") {
                2
            } else if k.ends_with("_hour") {
                1
            } else {
                0
            }
        })
        .max()
        .unwrap_or(0);
    if db
        .prepare("SELECT 1 FROM routine_run WHERE routine=? AND (status='running' OR (task IS NOT NULL AND started>?))")?
        .exists(params![id, now - f64::from(days) * 86400.])?
    {
        return Err("Wait for the current run and budget window to end.".into());
    }
    let reason = format!("Runs only on {name}");
    if db.execute(
        "UPDATE routine SET enabled=0,budget_until=NULL,paused_reason=?,changed=? WHERE id=? AND changed=? AND next_due=? AND NOT deleted
        AND NOT EXISTS(SELECT 1 FROM far_in WHERE routine=?)",
        params![reason, now, id, r["changed"].as_f64(), r["next_due"].as_f64(), id],
    )? != 1
    {
        return Err("The routine changed or already runs here for another machine.".into());
    }
    r["enabled"] = json!(false);
    r["budget_until"] = Value::Null;
    r["changed"] = json!(now);
    r["paused_reason"] = json!(reason);
    c.add("routines", "routine", &id, r);
    Ok(())
}
