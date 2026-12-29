//! After a crash he gets one question that says what broke and what was kept. If he wants, one of his agents looks into it. What it
//! gets is where the program was, never what it was working on.
use super::asks::{self, Ask, Choice};
use crate::jobs::now;
use crate::paths;
use crate::workspace::hub::Line;
use crate::workspace::parts::tasks;
use crate::workspace::{Fault, Workspace};
use rusqlite::OptionalExtension;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::{fs, thread};

/// There as long as the daemon runs. One that ends properly takes it away.
fn mark() -> PathBuf {
    paths::state().join("running")
}
fn log() -> PathBuf {
    paths::state().join("daemon.log")
}
pub fn ended() {
    let _ = fs::remove_file(mark());
}
fn boot() -> String {
    fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default().trim().into()
}
pub fn start(ws: &Arc<Workspace>) -> Result<(), Fault> {
    let before = fs::read(mark()).ok().and_then(|t| serde_json::from_slice::<Value>(&t).ok());
    let size = log().metadata().map_or(0, |m| m.len());
    let mark_now = json!({ "version": env!("CARGO_PKG_VERSION"), "since": now(), "boot": boot(), "log": size });
    paths::write_private(&mark(), mark_now.to_string().as_bytes())?;
    // A machine that lost its power says nothing about us.
    if let Some(before) = before.filter(|b| b["boot"] == *boot()) {
        tell(ws, &before)?
    }
    let open: Vec<String> = {
        let db = ws.store.read();
        let mut ask = db.prepare("SELECT id FROM ask WHERE state = 'open' AND source = 'crash'")?;
        ask.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
    };
    for id in open {
        let ws = ws.clone();
        thread::spawn(move || {
            let _ = follow(&ws, &id);
        });
    }
    Ok(())
}
/// Where it panicked, from the log since that daemon started. The message is left out, because it can quote a page.
fn places(from: u64) -> Vec<String> {
    let mut text = String::new();
    if let Ok(mut log) = fs::File::open(log()) {
        let end = log.metadata().map_or(0, |m| m.len());
        let _ = log.seek(SeekFrom::Start(from.max(end.saturating_sub(1 << 20)))).and_then(|_| log.read_to_string(&mut text));
    }
    let place = |line: &str| {
        // A log line may contain a private absolute path or even quoted user text.
        let at = line.strip_prefix("thread '")?.split_once(" panicked at ")?.1.strip_suffix(':')?;
        let (file, coords) = at.split_once(".rs:")?;
        let (row, col) = coords.split_once(':')?;
        row.parse::<u32>().ok()?;
        col.parse::<u32>().ok()?;
        (file.starts_with("src/") && file.len() < 180 && file.bytes().all(|b| b.is_ascii_alphanumeric() || b"/_-".contains(&b)))
            .then(|| at.to_string())
    };
    text.lines().filter_map(place).collect()
}
fn tell(ws: &Arc<Workspace>, before: &Value) -> Result<(), Fault> {
    let earlier: Vec<String> = {
        let db = ws.store.read();
        let mut ask = db.prepare("SELECT id FROM ask WHERE state = 'open' AND source = 'crash'")?;
        ask.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
    };
    for id in &earlier {
        asks::withdraw(ws, id, "It happened again.")?
    }
    let count = |sql: &str| ws.store.read().query_row(sql, [], |r| r.get::<_, i64>(0));
    let asks = count("SELECT COUNT(*) FROM ask WHERE state = 'open'")?;
    let cut = count(
        "SELECT COUNT(*) FROM task WHERE state='stopped' AND line IN ('The daemon was restarted','Interrupted. Check before sending again.') AND changed > unixepoch() - 60",
    )?;
    let places = places(before["log"].as_u64().unwrap_or(0));
    let ran = (now() - before["since"].as_f64().unwrap_or_else(now)) as u64;
    let ran = match ran {
        0..120 => "less than two minutes".into(),
        120..7200 => format!("{} minutes", ran / 60),
        _ => format!("{} hours", ran / 3600),
    };
    let choice = |key: &str, label: &str| Choice { key: key.into(), label: label.into(), danger: false };
    let mut facts = vec![
        ("Version".to_string(), before["version"].as_str().unwrap_or("unknown").to_string()),
        ("Ran for".into(), ran),
        ("Broke at".into(), places.last().cloned().unwrap_or("It left no word. Something else may have ended it.".into())),
        ("Kept".into(), format!("all tasks, and {asks} open {}", if asks == 1 { "question" } else { "questions" })),
    ];
    if cut > 0 {
        facts.push((
            "Interrupted".into(),
            if cut == 1 { "1 task. Send it a message to go on.".into() } else { format!("{cut} tasks. Send them a message to go on.") },
        ))
    }
    asks::open(
        ws,
        Ask {
            source: "crash".into(),
            title: if earlier.is_empty() { "bloodline broke, and is back" } else { "bloodline broke again, and is back" }.into(),
            words: "Nothing about it left this machine.".into(),
            facts,
            choices: vec![choice("ok", "All right"), choice("look", "Let an agent look into it")],
            ..Ask::default()
        },
    )?;
    Ok(())
}
/// Waits for his answer without a clock, as a front end would.
fn follow(ws: &Arc<Workspace>, id: &str) -> Result<(), Fault> {
    let (ours, theirs) = UnixStream::pair().map_err(|e| e.to_string())?;
    let line = Line::new(theirs);
    ws.hub.watch(&line, vec!["asks".into()]);
    let mut changes = BufReader::new(ours).lines();
    let answer = loop {
        let row = ws.store.read().query_row("SELECT state, choice, body FROM ask WHERE id = ?", [id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, String>(2)?))
        });
        match row.optional()? {
            Some((state, _, _)) if state == "open" => {}
            row => break row,
        }
        if changes.next().is_none_or(|l| l.is_err()) {
            break None;
        }
    };
    ws.hub.forget(&line);
    let Some((_, Some(choice), body)) = answer else { return Ok(()) };
    if choice == "look" {
        let ask: Ask = serde_json::from_str(&body)?;
        let facts: String = ask.facts.iter().map(|(name, value)| format!("{name}: {value}\n")).collect();
        let text = format!(
            "Find out why bloodline broke, and say how to repair it.\n\nbloodline is the program that keeps these tasks. Its daemon ended by itself. This is all that is known:\n\n{facts}\nThe source is at https://github.com/charlespers/bloodline. Change nothing on this machine."
        );
        tasks::make(ws, serde_json::from_value(json!({ "text": text, "access": "read" }))?)?;
    }
    Ok(())
}
