//! Every browser session of an agent, also those that are asleep, and what became of a job.
use crate::workspace::parts::engines::owner;
use crate::workspace::{Caller, Fault, Module, Op, Reply, Workspace};
use serde_json::{Value, json};
use std::sync::Arc;

pub const MODULE: Module =
    Module { name: "look", migrations: &[], ops: &[("look.list", Op::Slow(list)), ("look.job", Op::Slow(job))], start: |_| {} };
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
