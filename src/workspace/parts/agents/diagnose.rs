//! An error report goes with one turn. Neither the database nor the panel's
//! durable send queue should ever hold the console or the server log.
use super::super::desk;
use crate::workspace::{Caller, Fault, Reply, Workspace};
use serde_json::{Value, json};
use std::sync::Arc;

pub(super) fn start(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front
        || !matches!(arg["engine"].as_str().map(super::super::engines::accounts::kind), Some("claude" | "codex" | "ollama" | "lmstudio"))
    {
        return Err("Choose a connected plan or a local model.".into());
    }
    desk::pages::check(ws, &arg["pages"])?;
    let report = arg["report"].as_str().ok_or("Check the page again.")?;
    let text = arg["text"].as_str().filter(|s| !s.trim().is_empty()).ok_or("Ask a question.")?;
    // Freeze the destination and read-only route with the message. There
    // must not be a blank task that a second writer could reroute.
    let id = crate::paths::random();
    ws.change(|tx, _| Ok(tx.execute("INSERT INTO diagnosis VALUES(?,?,unixepoch()+10)", [id.as_str(), report])?))?;
    super::wake();
    ws.call(
        caller,
        "task.new",
        json!({"engine":arg["engine"],"model":arg["model"],"title":"Page diagnosis","access":"read","source":"page:diagnosis",
               "text":text,"data":{"kind":"diagnosis","pages":arg["pages"],"report":id}}),
    )
}

pub(in crate::workspace::parts) fn take(ws: &Workspace, task: &str, data: &mut Value) -> Result<(), Fault> {
    desk::pages::check(ws, &data["pages"])?;
    let report: String = ws.change(|tx, _| {
        tx.query_row(
            "DELETE FROM diagnosis WHERE id=? AND expires>unixepoch()
             AND EXISTS (SELECT 1 FROM task WHERE id=? AND source='page:diagnosis') RETURNING report",
            rusqlite::params![data["report"].as_str(), task],
            |r| r.get(0),
        )
        .map_err(|_| "The report expired. Check the page again.".into())
    })?;
    data["page"] = json!({"url":"Page and server diagnostics","text":report});
    Ok(())
}
