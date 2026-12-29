//! A region chosen by the user. Only the key runs slurp and grim, never a socket call.
use super::{blobs, desk::open, tasks};
use crate::paths;
use crate::workspace::{Caller, Fault, Module, Op, Reply, Workspace, args, bridge};
use serde::Deserialize;
use serde_json::{Value, json};
use std::process::Command;
use std::sync::Arc;

pub const MODULE: Module = Module { name: "screen", migrations: &[], start: |_| {}, ops: &[("screen.attach", Op::Write(attach))] };

pub fn capture() -> paths::Result<bool> {
    let region = Command::new("slurp").output().map_err(|e| format!("Cannot select an area. Check slurp: {e}"))?;
    if !region.status.success() {
        return Ok(true);
    } // Escape
    let area = String::from_utf8_lossy(&region.stdout);
    let png =
        Command::new("grim").args(["-g", area.trim(), "-"]).output().map_err(|e| format!("Cannot take the picture. Check grim: {e}"))?;
    if !png.status.success() || !png.stdout.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("Could not take the picture. Select a smaller area.".into());
    }
    let mut blob = Value::Null;
    let size = png.stdout.len();
    let mut at = 0;
    for part in png.stdout.chunks(128 * 1024) {
        let data = json!({"id":blob,"type":"image/png","name":"Screen","at":at,"data":blobs::encode(part),"last":at+part.len()==size});
        blob = bridge::once("blob.put", data)?["id"].take();
        at += part.len();
    }
    open::picture(blob.as_str().ok_or("Could not store the picture.")?)?;
    Ok(true)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pick {
    task: Option<String>,
    #[serde(default)]
    discard: bool,
    blob: String,
}

fn attach(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can choose where a picture goes."));
    }
    let Pick { task, blob, discard } = args(arg)?;
    if discard && task.is_none() {
        let deleted =
            ws.change(|tx, _| Ok(tx.execute("DELETE FROM blob WHERE id=? AND NOT kept AND type='image/png' AND name='Screen'", [&blob])?))?;
        if deleted > 0 {
            let _ = std::fs::remove_file(blobs::path(&blob)?);
        }
        return Ok(json!({}));
    }
    let task = task.filter(|_| !discard).ok_or(Fault::new("arguments", "Choose a task or discard the picture."))?;
    ws.change(|tx, c| {
        if tasks::one(tx, &task)?["archived"] == true {
            return Err(Fault::missing("open task"));
        }
        if tx.execute("UPDATE blob SET kept=1 WHERE id=? AND whole AND NOT kept AND type='image/png' AND name='Screen'", [&blob])? != 1 {
            return Err(Fault::new("stale", "The picture was already placed or is no longer available."));
        }
        let n = tasks::say(
            tx,
            c,
            &task,
            "note",
            "done",
            "Screen capture. Not sent to the agent.",
            &json!({"pictures":[{"label":"Screen capture","blob":blob}]}),
        )?;
        Ok(json!({"message":n}))
    })
}
