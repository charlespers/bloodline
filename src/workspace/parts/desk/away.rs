//! One card when he comes back: what ended, what is stuck, and how many questions wait. It is made from the store, without a model.
use crate::jobs::now;
use crate::paths;
use crate::setup;
use crate::workspace::{Fault, Workspace};
use rusqlite::{OptionalExtension, params};
use std::process::{Command, Stdio};
use std::sync::Arc;

/// Since when he is away is kept, so that a daemon that starts meanwhile still tells him all of it.
pub fn went(ws: &Arc<Workspace>) -> Result<(), Fault> {
    ws.store.read().execute("INSERT OR IGNORE INTO desk VALUES ('away', ?)", [now()])?;
    Ok(())
}
pub fn came_back(ws: &Arc<Workspace>) -> Result<(), Fault> {
    let (tasks, asks) = {
        let db = ws.store.read();
        let since: Option<f64> = db.query_row("SELECT value FROM desk WHERE name = 'away'", [], |r| r.get(0)).optional()?;
        let Some(since) = since else { return Ok(()) };
        db.execute("DELETE FROM desk WHERE name = 'away'", [])?;
        let mut ask = db.prepare(
            "SELECT id, title, state FROM task WHERE changed > ? AND seen < changed AND NOT archived AND state IN ('done', 'failed', 'stuck')
             ORDER BY state = 'done', changed DESC LIMIT 50",
        )?;
        let tasks: Vec<(String, String, String)> =
            ask.query_map(params![since], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
        (tasks, db.query_row("SELECT COUNT(*) FROM ask WHERE state = 'open'", [], |r| r.get::<_, i64>(0))?)
    };
    let of = |state: &str| tasks.iter().filter(|t| t.2 == state).map(|t| short(&t.1, 40)).collect::<Vec<_>>();
    let mut lines = Vec::new();
    for (state, word) in [("failed", "Failed"), ("stuck", "Stuck"), ("done", "Done")] {
        let all = of(state);
        let more = if all.len() > 3 { format!(", and {} more", all.len() - 3) } else { String::new() };
        if !all.is_empty() {
            lines.push(format!("{word}: {}{more}", all[..all.len().min(3)].join(", ")))
        }
    }
    match asks {
        0 => {}
        1 => lines.push("1 question waits for you.".into()),
        n => lines.push(format!("{n} questions wait for you.")),
    }
    if !lines.is_empty() {
        show(&lines.join("\n"), &tasks)
    }
    Ok(())
}
fn short(text: &str, most: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= most { line } else { line.chars().take(most - 1).collect::<String>() + "…" }
}
/// Omarchy keeps the buttons' commands with the card, so they work also when the daemon or the shell has started again since.
fn show(text: &str, tasks: &[(String, String, String)]) {
    let text = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let title = "While you were away";
    let mut command = if let Some(send) = paths::which("omarchy-notification-send") {
        let mut command = Command::new(send);
        command.args(["--app-name", "bloodline", "-g", "󰚩", "--sticky", title, &text]);
        for (id, name, _) in tasks.iter().take(3) {
            command.arg("--action").arg(short(name, 24)).arg(setup::program()).args(["open", &format!("task:{id}")]);
        }
        if tasks.is_empty() {
            command.arg("--action").arg("Show").arg(setup::program()).arg("open");
        }
        command
    } else if let Some(send) = paths::which("notify-send") {
        let mut command = Command::new(send);
        command.args(["--app-name=bloodline", "--", title, &text]);
        command
    } else {
        return;
    };
    if let Ok(mut child) = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        std::thread::spawn(move || child.wait());
    }
}
