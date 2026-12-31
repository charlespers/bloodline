//! One look at the same route in sibling Git worktrees. Never reuse a session or a sign-in.
use crate::browser::Browser;
use crate::workspace::{Caller, Fault, Module, Op, Reply, Workspace, args};
use crate::{paths, session};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

pub const MODULE: Module = Module { name: "branches", migrations: &[], ops: &[("branch.compare", Op::Slow(compare))], start: |_| {} };

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Compare {
    id: String,
    pid: u32,
    port: u16,
    path: String,
}

fn compare(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    let a: Compare = args(arg)?;
    let scope = format!("branch:{}", a.id);
    let watching = || ws.hub.watched(&scope) && !super::asks::paused();
    if caller != Caller::Front || !watching() {
        return Err(Fault::new("forbidden", "Open the branch comparison first."));
    }
    if a.path.len() > 2048
        || !a.path.starts_with('/')
        || a.path.starts_with("//")
        || a.path.contains(['\\', '?', '#'])
        || a.path.chars().any(char::is_control)
    {
        return Err(Fault::new("arguments", "Give a path like /orders, without a query or fragment."));
    }
    let ports = ws.call(caller, "port.list", json!({}))?;
    let ports = ports.as_array().unwrap();
    let picked = ports.iter().find(|p| p["pid"] == a.pid && p["port"] == a.port).ok_or("That server stopped. Pick again.")?;
    let root = picked["root"].as_str().ok_or("Pick a server in a Git worktree.")?;
    let sub = Path::new(picked["folder"].as_str().unwrap_or_default()).strip_prefix(root).map_err(|_| "The server moved.")?;
    let start = Instant::now();
    let git = paths::output(Command::new("git").current_dir(root).args(["worktree", "list", "--porcelain", "-z"]), || {
        !watching() || start.elapsed() > Duration::from_secs(2)
    })
    .map_err(|_| "Could not list worktrees.")?;
    let mut rows = vec![];
    for entry in String::from_utf8_lossy(&git.stdout).split("\0\0") {
        let Some(folder) = entry.split('\0').next().and_then(|p| p.strip_prefix("worktree ")) else { continue };
        let branch = entry.split('\0').find_map(|p| p.strip_prefix("branch refs/heads/")).unwrap_or("Detached");
        let here = Path::new(folder).join(sub);
        let mut matches = ports.iter().filter(|p| p["root"] == folder && p["folder"].as_str().map(Path::new) == Some(here.as_path()));
        let p = if root == folder { Some(picked) } else { matches.next() };
        let mut row = json!({"branch":branch,"folder":folder});
        if let Some(p) = p {
            let host = match p["address"].as_str() {
                Some("[::1]") => "[::1]",
                Some(ip) if ip.starts_with("127.") => ip,
                _ => "127.0.0.1",
            };
            let url = url::Url::parse(&format!("http://{host}:{}{}", p["port"], a.path)).map_err(|_| "Check that path.")?;
            row["agent"] = p["agent"].clone();
            if root != folder && matches.any(|q| q["port"] != p["port"]) {
                row["why"] = json!("Several ports. Pick this branch first.");
            } else {
                row["url"] = json!(url.as_str());
            }
        } else {
            row["why"] = json!("No server");
        }
        rows.push(row);
    }
    if rows.is_empty() || rows.len() > 1000 {
        return Err("Could not list up to 1,000 worktrees.".into());
    }
    rows.sort_by_key(|r| (r["branch"] != "main", r["url"].is_null()));
    ws.hub.live(&scope, json!({"rows":rows}));
    if !watching() {
        return Ok(json!({}));
    }
    let _hold = ws.hold("comparing branches");
    let profile = session::profile()?;
    let b = Browser::chrome(&profile.0, None, "")?;
    let jobs: Vec<_> = rows.iter().enumerate().filter_map(|(i, r)| Some((i, r["url"].as_str()?))).collect();
    for batch in jobs.chunks(6) {
        if !watching() {
            break;
        }
        thread::scope(|s| {
            // Give the reference a head start. A slow build must not hold up the rest.
            let (first, ready) = std::sync::mpsc::channel();
            for (n, &(index, url)) in batch.iter().enumerate() {
                if n == 1 {
                    let _ = ready.recv_timeout(Duration::from_millis(350));
                }
                if !watching() {
                    break;
                }
                let first = first.clone();
                let (b, scope) = (&b, &scope);
                s.spawn(move || {
                    let mut result = snap(b, url, || !watching()).unwrap_or_else(|why| json!({"why":why}));
                    if watching() {
                        result["index"] = json!(index);
                        ws.hub.live(scope, result);
                        let _ = first.send(());
                    }
                });
            }
        });
    }
    b.stop();
    Ok(json!({}))
}

fn snap(b: &Browser, url: &str, over: impl Fn() -> bool) -> paths::Result<Value> {
    let wait = Duration::from_secs(5);
    let id = b.call(None, "Target.createBrowserContext", json!({}), wait)?["browserContextId"].clone();
    let result = (|| {
        b.call(None, "Browser.setDownloadBehavior", json!({"behavior":"deny","browserContextId":id}), wait)?;
        let t = b.call(None, "Target.createTarget", json!({"url":"about:blank","browserContextId":id,"newWindow":true}), wait)?;
        let tab = session::attach(b, t["targetId"].as_str().ok_or("Could not open a page.")?)?;
        b.page_access(&tab.target, url, true, true)?;
        let call = |method, params| -> paths::Result<Value> {
            let raw = b.call_until(Some(&tab.session), method, params, wait, &over).map_err(|_| "Still waiting. Try again.")?;
            serde_json::from_str(raw.get()).map_err(|e| e.to_string())
        };
        call("Emulation.setDeviceMetricsOverride", json!({"width":704,"height":480,"deviceScaleFactor":1,"mobile":false}))?;
        let nav = call("Page.navigate", json!({"url":url}))?;
        if nav["errorText"].is_string() {
            return Err("Could not open this page.".into());
        }
        let world = call("Page.createIsolatedWorld", json!({"frameId":nav["frameId"]}))?;
        let state = call(
            "Runtime.evaluate",
            json!({"contextId":world["executionContextId"],"expression":include_str!("branches.js"),
            "awaitPromise":true,"returnByValue":true}),
        )?;
        let mut row = state["result"]["value"].clone();
        if !row.is_object() {
            return Err("The page changed. Try again.".into());
        }
        row["picture"] = call("Page.captureScreenshot", json!({"format":"jpeg","quality":86}))?["data"].take();
        Ok(row)
    })();
    let _ = b.call(None, "Target.disposeBrowserContext", json!({"browserContextId":id}), wait);
    result
}
