//! `bloodline bar`: what the desktop's bar shows, one line of JSON whenever that changes. The bar's plugin only draws it, and says
//! when the screen is locked. It sleeps until something happens.
use crate::paths::Result;
use crate::workspace::bridge;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{env, process, thread};

fn send(to: &mut UnixStream, id: &str, op: &str, arg: Value) -> io::Result<()> {
    to.write_all((json!({ "id": id, "op": op, "arg": arg }).to_string() + "\n").as_bytes())
}
pub fn run() -> Result<()> {
    let link: Arc<Mutex<Option<UnixStream>>> = Arc::default();
    let locked = Arc::new(Mutex::new(env::var_os("BLOODLINE_BAR_LOCKED").map(|s| s == "1")));
    let (to, is) = (link.clone(), locked.clone());
    thread::spawn(move || {
        for line in io::stdin().lines().map_while(|l| l.ok()) {
            let Ok(said) = serde_json::from_str::<Value>(&line) else { continue };
            let Some(value) = said["locked"].as_bool() else { continue };
            let mut socket = to.lock().unwrap();
            *is.lock().unwrap() = Some(value);
            if let Some(to) = &mut *socket {
                let _ = send(to, "locked", "desk.locked", json!({ "locked": value }));
            }
        }
        process::exit(0) // the bar is gone
    });
    let mut shown = Value::Null;
    let mut wait = Duration::ZERO;
    loop {
        thread::sleep(wait);
        let since = Instant::now();
        // Starts the daemon when it isn't there, so that one that crashed is back at once.
        if let Ok(new) = bridge::connect() {
            let mut to = new.try_clone().map_err(|e| e.to_string())?;
            {
                // Initial and subsequent lock reports must stay in order.
                let mut socket = link.lock().unwrap();
                if let Some(is) = *locked.lock().unwrap() {
                    let _ = send(&mut to, "locked", "desk.locked", json!({"locked":is}));
                }
                *socket = to.try_clone().ok();
            }
            let _ = follow(new, to, &mut shown);
            *link.lock().unwrap() = None;
        }
        // One that can't stay up is tried less and less often.
        wait = if since.elapsed() > Duration::from_secs(30) {
            Duration::from_millis(200)
        } else {
            (wait * 2).clamp(Duration::from_millis(200), Duration::from_secs(60))
        };
        renew(*locked.lock().unwrap())
    }
}
/// After an update this process is the old program. It goes on as the new one, with the same way to the bar.
fn renew(locked: Option<bool>) {
    let me = env::current_exe().unwrap_or_default();
    if let Some(new) = me.to_str().and_then(|m| m.strip_suffix(" (deleted)")) {
        // Exec keeps the pipe, but the shell will not send its current state again.
        let mut next = process::Command::new(new);
        next.env_remove("BLOODLINE_BAR_LOCKED");
        if let Some(value) = locked {
            next.env("BLOODLINE_BAR_LOCKED", if value { "1" } else { "0" });
        }
        let _ = next.arg("bar").exec();
    }
}
fn follow(link: UnixStream, mut to: UnixStream, shown: &mut Value) -> io::Result<()> {
    send(&mut to, "watch", "watch", json!({ "scopes": ["tasks", "asks", "desk"] }))?;
    send(&mut to, "state", "desk.state", json!({}))?;
    // One question at a time: what changes meanwhile is asked about once, afterwards.
    let (mut asking, mut again) = (true, false);
    let mut states: HashMap<String, Value> = HashMap::new();
    for line in BufReader::new(link).lines() {
        let line: Value = serde_json::from_str(&line?)?;
        if line["scope"].is_null() && line["id"] == "state" {
            let state = &line["ok"];
            let now = json!({ "working": state["working"], "waiting": state["waiting"], "quiet": state["quiet"] });
            if now != *shown && !state.is_null() {
                let mut out = io::stdout().lock();
                writeln!(out, "{now}").and_then(|_| out.flush())?;
                *shown = now
            }
            asking = false;
        } else if line["kind"] == "task" {
            // A task says often what it does, and seldom whether it works.
            let id = line["id"].as_str().unwrap_or_default().to_string();
            let now = json!([line["now"]["state"], line["now"]["archived"]]);
            again |= states.insert(id, now.clone()) != Some(now)
        } else {
            again |= !line["scope"].is_null()
        }
        if again && !asking {
            (asking, again) = (true, false);
            send(&mut to, "state", "desk.state", json!({}))?
        }
    }
    Ok(())
}
