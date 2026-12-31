//! What he can do to an agent that isn't a task of ours. T3 Code takes a stop and a message. An agent in a terminal takes neither
//! from outside, so there the window comes forward, or he gets the command that brings the conversation back.
use super::super::desk;
use super::t3;
use crate::workspace::{Caller, Fault, Reply, Workspace, args};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Act {
    /// A thread as in thread.list.
    id: String,
    /// "open", "stop" or "nudge".
    action: String,
    text: Option<String>,
}
pub fn act(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user can stop or nudge another agent."));
    }
    let a: Act = args(arg)?;
    let (vendor, key) = a.id.split_once(':').ok_or(Fault::missing("thread"))?;
    let row = ws.store.read().query_row("SELECT folder,pid FROM agent WHERE id=?", [&a.id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let (folder, pid): (String, Option<i32>) = row.ok_or(Fault::missing("thread"))?;
    let text = || a.text.as_deref().map(str::trim).filter(|t| !t.is_empty()).ok_or("Write what to tell it.");
    match (vendor, a.action.as_str()) {
        ("t3", "open") => Ok(json!({"url":t3::address(ws, key)?})),
        ("t3", "stop") => t3::order(ws, json!({"type":"thread.stop","threadId":key})),
        ("t3", "nudge") => t3::nudge(ws, key, text()?, None),
        ("claude" | "codex", "open") => {
            let chain = pid.filter(|p| is(*p, vendor)).map(above).unwrap_or_default();
            if chain.is_empty() {
                let again = if vendor == "claude" { "claude --resume" } else { "codex resume" };
                let quoted = folder.replace('\'', r"'\''");
                return Ok(
                    json!({"why":"Its terminal is closed. This goes on with it.","command":format!("cd '{quoted}' && {again} {key}")}),
                );
            }
            if desk::front_of(&chain) {
                return Ok(json!({"shown":true}));
            }
            Ok(json!({"why":format!("It runs in a terminal in {folder}, and that window can’t be brought forward from here.")}))
        }
        ("claude" | "codex", _) => Err(Fault::new("blocked", "It runs in a terminal, which takes this only from its own window.")),
        _ => Err(Fault::new("blocked", "This agent takes nothing from here. Its own app does.")),
    }
}

// Never identify the terminal by title: different windows can share it.
pub(super) fn window_title(hook: i32) -> Option<String> {
    let (dir, _) = desk::instance()?;
    let clients = desk::hypr(&dir, "j/clients")?;
    for pid in above(hook) {
        let mut found = clients.as_array()?.iter().filter(|w| w["pid"] == pid);
        if let Some(window) = found.next() {
            if found.next().is_some() {
                return None;
            }
            return Some(super::short(window["title"].as_str()?, 90));
        }
    }
    None
}

fn parent(pid: i32) -> Option<i32> {
    // The name is in brackets and may hold any character.
    fs::read_to_string(format!("/proc/{pid}/stat")).ok()?.rsplit_once(") ")?.1.split(' ').nth(1)?.parse().ok().filter(|p| *p > 1)
}
pub(super) fn is(pid: i32, vendor: &str) -> bool {
    named(&PathBuf::from(format!("/proc/{pid}")), vendor)
}
fn named(process: &Path, vendor: &str) -> bool {
    let line = fs::read(process.join("cmdline")).unwrap_or_default();
    line.split(|b| *b == 0)
        .take(2)
        .any(|word| String::from_utf8_lossy(word).rsplit('/').next().is_some_and(|name| name.starts_with(vendor)))
}
/// The process and everything it was started from, nearest first.
fn above(pid: i32) -> Vec<i32> {
    std::iter::successors(Some(pid), |p| parent(*p)).take(32).collect()
}
/// The agent that a hook was started from.
pub fn agent(hook: i32, vendor: &str) -> Option<i32> {
    above(hook).into_iter().find(|p| is(*p, vendor))
}
/// Remembers which process a hook came from, as long as the hook is there to ask.
pub fn seen(ws: &Workspace, id: &str, vendor: &str, hook: Option<i32>) {
    let Some(agent) = hook.and_then(|hook| agent(hook, vendor)) else { return };
    let had: Option<i32> = ws.store.read().query_row("SELECT pid FROM agent WHERE id=?", [id], |r| r.get(0)).unwrap_or_default();
    if had != Some(agent) {
        let _ = ws.change(|tx, _| Ok(tx.execute("UPDATE agent SET pid=? WHERE id=?", params![agent, id])?));
    }
}

/// Whether one of them runs in a terminal of his now, seen or not.
pub fn in_terminal(vendor: &str) -> bool {
    use std::os::unix::fs::MetadataExt;
    // A test has a root of its own, as for setup, and must not see what else runs here.
    let all = std::env::var_os("BLOODLINE_ROOT").map(PathBuf::from).unwrap_or_else(|| "/".into()).join("proc");
    let own = unsafe { libc::getuid() };
    fs::read_dir(all).into_iter().flatten().flatten().any(|d| {
        let number = d.file_name().to_str().is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()));
        let stat = || fs::read_to_string(d.path().join("stat")).unwrap_or_default();
        // The seventh number says which terminal a process has, and 0 is none.
        let has = |stat: String| {
            stat.rsplit_once(") ").and_then(|(_, rest)| rest.split(' ').nth(4)?.parse::<i32>().ok()).is_some_and(|tty| tty != 0)
        };
        number && d.metadata().is_ok_and(|m| m.uid() == own) && named(&d.path(), vendor) && has(stat())
    })
}
/// The hooks through which terminals tell of themselves: how they stand, and with `add` they are put in place.
pub fn hooks(_: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Hooks {
        #[serde(default)]
        add: bool,
    }
    let a: Hooks = args(arg)?;
    if a.add {
        if caller != Caller::Front {
            return Err(Fault::new("forbidden", "Only the user can change the settings of his agents."));
        }
        crate::hooks::write(crate::hooks::edits(true)?)?;
    }
    Ok(crate::hooks::stand()?)
}
