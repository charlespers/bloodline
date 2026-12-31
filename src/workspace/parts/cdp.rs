//! A local address for a browser script. No discovery endpoint.
use crate::workspace::{Caller, Fault, Module, Op, Reply, Workspace, args};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

pub const MODULE: Module = Module { name: "cdp", migrations: &[], ops: &[("cdp.open", Op::Slow(open))], start: |_| {} };

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Open {
    thread: String,
    engine: Option<String>,
    login: Option<String>,
}

fn open(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Open a browser address from the command line."));
    }
    let Open { thread, engine, login } = args(arg)?;
    if thread.trim().is_empty() || thread.starts_with("task-") || thread.starts_with("routine:") {
        return Err("Choose a browser thread, not a task or routine.".into());
    }
    if engine.as_deref().is_some_and(|name| name != "chrome") {
        return Err("CDP needs Chrome. Use --engine chrome.".into());
    }
    Ok(json!({"url":ws.daemon()?.cdp(thread, login)?}))
}
