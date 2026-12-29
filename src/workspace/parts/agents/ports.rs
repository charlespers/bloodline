//! A fresh snapshot, not a daemon sweeping every process on a timer.
use crate::{
    paths,
    workspace::{Caller, Reply, Workspace},
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn agent(pid: u32) -> Option<String> {
    // Only decode the thread markers of a listener. Never collect the process environment.
    let mut input = BufReader::new(fs::File::open(format!("/proc/{pid}/environ")).ok()?);
    let mut found = None;
    let mut key = vec![];
    while !input.fill_buf().ok()?.is_empty() {
        key.clear();
        while key.len() < 32 {
            let b = input.fill_buf().ok()?.first().copied()?;
            input.consume(1);
            key.push(b);
            if b == b'=' || b == 0 {
                break;
            }
        }
        let source = match key.as_slice() {
            b"T3CODE_THREAD_ID=" => "t3",
            b"CODEX_THREAD_ID=" => "codex",
            b"CLAUDE_CODE_SESSION_ID=" => "claude",
            b"BLOODLINE_THREAD=" => "thread",
            _ => {
                if key.last() != Some(&0) {
                    input.skip_until(0).ok()?;
                }
                continue;
            }
        };
        let mut id = vec![];
        input.read_until(0, &mut id).ok()?;
        if id.pop() != Some(0) || id.is_empty() || id.len() > 256 {
            continue;
        }
        let id = String::from_utf8(id).ok()?;
        if id.chars().any(char::is_control) {
            continue;
        }
        if source == "t3" {
            return Some(format!("t3:{id}"));
        }
        found.get_or_insert(format!("{source}:{id}"));
    }
    found
}
fn branch(root: &Path) -> Option<String> {
    let start = Instant::now();
    let out = paths::output(Command::new("git").current_dir(root).args(["symbolic-ref", "-q", "--short", "HEAD"]), || {
        start.elapsed() > Duration::from_secs(1)
    })
    .ok()?;
    out.status.success().then(|| super::short(&String::from_utf8_lossy(&out.stdout), 128))
}
pub fn list(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    let start = Instant::now();
    let sockets = paths::output(Command::new("ss").arg("-Hltnp"), || start.elapsed() > Duration::from_secs(3))
        .ok()
        .filter(|o| o.status.success())
        .ok_or("Install ss from iproute2 to see local ports.")?;
    let projects = ws.call(caller, "project.list", json!({}))?;
    let mut branches = HashMap::new();
    let mut ports = vec![];
    for line in String::from_utf8_lossy(&sockets.stdout).lines() {
        let Some((addr, port)) = line.split_whitespace().nth(3).and_then(|s| s.rsplit_once(':')) else { continue };
        let Ok(port) = port.parse::<u16>() else { continue };
        if arg.get("port").is_some_and(|p| *p != port) {
            continue;
        }
        if !matches!(addr, "0.0.0.0" | "*" | "[::]" | "[::1]") && !addr.starts_with("127.") {
            continue;
        }
        let pid = line.rsplit_once("pid=").and_then(|(_, p)| p.split(',').next()?.parse::<u32>().ok());
        let folder = pid.and_then(|pid| fs::read_link(format!("/proc/{pid}/cwd")).ok());
        let root = folder.as_ref().and_then(|f| f.ancestors().find(|p| p.join(".git").exists()));
        let branch = root.and_then(|p| branches.entry(p.to_owned()).or_insert_with(|| branch(p)).clone());
        let project = projects
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| {
                let path = p["folder"].as_str()?;
                (p["archived"] != true && folder.as_ref()?.starts_with(path)).then_some((path.len(), p))
            })
            .max_by_key(|(n, _)| *n)
            .map(|(_, p)| p);
        ports.push(json!({"port":port,"address":addr,"pid":pid,"folder":folder.as_deref().and_then(Path::to_str),
            "root":root.and_then(Path::to_str),"branch":branch,"agent":pid.and_then(agent),
            "project":project.map(|p|&p["id"]),"name":project.map(|p|&p["name"])}));
    }
    if caller == Caller::Front
        && arg["port"].is_u64()
        && arg["logs"] == true
        && ports.len() == 1
        && ports[0]["folder"].is_string()
        && let Some(pid) = ports[0]["pid"].as_u64()
    {
        ports[0]["errors"] = json!(errors(pid));
    }
    ports.sort_by_key(|p| p["port"].as_u64());
    Ok(ports.into())
}

// Reading a pipe steals bytes from the real reader. Only look at plain
// output logs, by open descriptor, never a path supplied by a caller.
fn errors(pid: u64) -> Vec<String> {
    use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt};
    let mut lines = Vec::new();
    for fd in [2, 1] {
        let path = format!("/proc/{pid}/fd/{fd}");
        let Ok(dest) = fs::read_link(&path) else { continue };
        if !matches!(dest.extension().and_then(|e| e.to_str()), Some("log" | "out" | "err")) {
            continue;
        }
        let Ok(meta) = fs::metadata(&path) else { continue };
        if !meta.is_file() {
            continue;
        }
        let Ok(log) = fs::OpenOptions::new().read(true).custom_flags(libc::O_NONBLOCK).open(path) else { continue };
        if !log.metadata().is_ok_and(|m| m.ino() == meta.ino() && m.dev() == meta.dev()) {
            continue;
        }
        let mut buf = [0; 8192];
        let Ok(n) = log.read_at(&mut buf, meta.len().saturating_sub(8192)) else { continue };
        for line in String::from_utf8_lossy(&buf[..n]).lines().rev() {
            if line.contains(['?', '#', '@']) || line.contains("://") || line.contains("headers") {
                continue;
            }
            let lower = line.to_ascii_lowercase();
            if !["error", "failed", "exception", "panic", " at "].iter().any(|k| lower.contains(k)) {
                continue;
            }
            let row = super::short(line, 260);
            if !row.is_empty() && !lines.contains(&row) {
                lines.push(row);
            }
            if lines.len() == 8 {
                break;
            }
        }
        if lines.len() == 8 {
            break;
        }
    }
    lines.reverse();
    lines
}
/// The account folder a Codex session was started with. Nothing else of its environment is looked at.
pub(super) fn codex_home(pid: i32) -> Option<String> {
    let environ = fs::read(format!("/proc/{pid}/environ")).ok()?;
    let home = environ.split(|b| *b == 0).find_map(|v| v.strip_prefix(b"CODEX_HOME="))?;
    String::from_utf8(home.to_vec()).ok().filter(|h| h.starts_with('/'))
}
