//! Routine alerts already have stable ids and an ordered event log. The
//! stream is a bell, not the queue: acknowledge only after the desktop takes it.
use super::quiet;
use crate::workspace::{Fault, Workspace, hub::Line};
use crate::{paths, setup};
use serde_json::Value;
use std::io::{BufRead, BufReader, ErrorKind};
use std::os::unix::net::UnixStream;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub fn start(ws: &Arc<Workspace>) {
    let Ok((to, from)) = UnixStream::pair() else { return };
    let line = Line::new(to);
    ws.hub.watch(&line, vec!["routines".into(), "desk".into()]);
    let ws = ws.clone();
    std::thread::spawn(move || {
        let mut reader = BufReader::new(from);
        let mut retry = 1;
        let mut pending = true;
        loop {
            let mut timeout = None;
            if pending && quiet().is_none() {
                if deliver(&ws).is_ok() {
                    pending = false;
                    retry = 1;
                } else {
                    timeout = Some(Duration::from_secs(retry));
                    retry = (retry * 4).min(60);
                }
            }
            let _ = reader.get_ref().set_read_timeout(timeout);
            let mut text = String::new();
            match reader.read_line(&mut text) {
                Ok(0) => break,
                Ok(_) => pending |= serde_json::from_str::<Value>(&text).is_ok_and(|v| v["kind"] == "alert"),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(_) => break,
            }
        }
        ws.hub.forget(&line);
    });
}

fn deliver(ws: &Workspace) -> Result<(), Fault> {
    let rows = {
        let db = ws.store.read();
        let mut q = db.prepare(
            "SELECT e.seq,a.kind,a.message,
            (SELECT task FROM routine_run WHERE routine=a.routine AND started<=a.at ORDER BY started DESC LIMIT 1),COUNT(*) OVER()
            FROM event e JOIN routine_alert a ON a.id=e.id
            WHERE e.scope='routines' AND e.kind='alert'
              AND e.seq>coalesce((SELECT value FROM desk WHERE name='alert-seq'),0)
            ORDER BY e.seq DESC LIMIT 3",
        )?;
        q.query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<String>>(3)?, r.get::<_, i64>(4)?))
        })?
        .collect::<Result<Vec<_>, _>>()?
    };
    let Some((seq, kind, _, task, count)) = rows.first() else { return Ok(()) };
    let title = if *count > 1 {
        format!("{count} routine alerts")
    } else {
        match kind.as_str() {
            "failure" => "Routine failed",
            "recovery" => "Routine is working again",
            "change" => "Page changed",
            "budget_warn" => "Routine near its limit",
            "paused" | "budget_paused" => "Routine paused",
            _ => "Routine update",
        }
        .to_string()
    };
    let body = rows
        .iter()
        .map(|(_, _, message, _, _)| {
            let text = if crate::hooks::sensitive(message) { "Check the routine for details." } else { message };
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            format!("• {}", text.chars().take(160).collect::<String>())
        })
        .collect::<Vec<_>>()
        .join("\n")
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let mut command = if let Some(send) = paths::which("omarchy-notification-send") {
        let mut c = Command::new(send);
        c.args(["--app-name", "bloodline", "-u", "normal", &title, &body]);
        if rows.len() == 1
            && let Some(id) = task
        {
            c.args(["--action", "Open task"]).arg(setup::program()).args(["open", &format!("task:{id}")]);
        }
        c
    } else {
        let mut c = Command::new("notify-send");
        c.args(["--app-name=bloodline", "--", &title, &body]);
        c
    };
    let since = Instant::now();
    if quiet().is_some() || !paths::output(&mut command, || since.elapsed() > Duration::from_secs(4)).is_ok_and(|o| o.status.success()) {
        return Err("The desktop did not take the alert.".into());
    }
    ws.change(|tx, _| {
        tx.execute("INSERT OR REPLACE INTO desk VALUES ('alert-seq',?)", [seq])?;
        Ok(())
    })
}
