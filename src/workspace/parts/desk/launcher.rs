//! `bloodline launcher tabs | history | tasks | new`: his tabs, the pages from before, his tasks and a new one, in the launcher of the
//! desktop. Omarchy's menu draws the list and gives back what he picked. Chrome's part comes from the open pages of the panel. It
//! passes through here and is kept nowhere.
use super::dock::{self, Desktop, How};
use super::open;
use crate::paths::{self, Result};
use crate::workspace::{Caller, Fault, Reply, Workspace, args, bridge};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// What pages have answered, with the number of the question.
static ANSWERS: Mutex<Vec<(String, Value)>> = Mutex::new(vec![]);
static CAME: Condvar = Condvar::new();

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ask {
    /// "who", "tabs", "past", or to do: "tab", "page", "task", "start".
    want: String,
    #[serde(default)]
    arg: Value,
    /// Only this page. Without it, all of them.
    to: Option<String>,
}
/// Asks the open pages of the panel. Their answers, none when none is open.
pub fn ask(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    let a: Ask = args(arg)?;
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user's launcher can ask for tabs and pages."));
    }
    let id = paths::random();
    // One that has something to do gets the time for it. Of the others each answers at once, or hangs.
    let (most, wait) = if a.to.is_some() { (1, 10_000) } else { (ws.hub.watching("launcher"), 500) };
    ws.hub.live("launcher", json!({ "id": id, "want": a.want, "arg": a.arg, "to": a.to }));
    let held = ANSWERS.lock().unwrap();
    let more = |held: &mut Vec<(String, Value)>| held.iter().filter(|(of, _)| *of == id).count() < most;
    let (mut held, _) = CAME.wait_timeout_while(held, Duration::from_millis(wait), more).unwrap();
    let (mine, others) = held.drain(..).partition(|(of, _)| *of == id);
    *held = others;
    let mine: Vec<(String, Value)> = mine;
    if a.to.is_some() && mine.is_empty() {
        return Err(Fault::new("off", "The panel didn't answer. Press the key for it, then try again."));
    }
    Ok(mine.into_iter().map(|(_, said)| said).collect())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Here {
    id: String,
    from: String,
    #[serde(default)]
    got: Value,
    error: Option<String>,
}
pub fn here(_: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    let a: Here = args(arg)?;
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the panel can answer."));
    }
    let mut held = ANSWERS.lock().unwrap();
    // One that came too late is asked for by nobody.
    let many = held.len().saturating_sub(20);
    held.drain(..many);
    held.push((a.id, json!({ "from": a.from, "got": a.got, "error": a.error })));
    CAME.notify_all();
    Ok(json!({}))
}

// ---- the command, which the launcher runs
fn pages(want: &str) -> Result<Vec<Value>> {
    let start = Instant::now();
    loop {
        let said = bridge::once("launcher.ask", json!({ "want": want }))?;
        let all = said.as_array().cloned().unwrap_or_default();
        if !all.is_empty() {
            return Ok(all);
        }
        // The panel isn't open, or Chrome isn't. It answers once it is.
        if start.elapsed() < Duration::from_secs(1) {
            show()?
        } else if start.elapsed() > Duration::from_secs(20) {
            return Err("Chrome didn't answer. Is it open?".into());
        }
        thread::sleep(Duration::from_millis(400));
    }
}
fn show() -> Result<()> {
    dock::bring(How::Show)
}
/// Does one thing in one page.
fn tell(to: &str, want: &str, arg: Value) -> Result<()> {
    let said = bridge::once("launcher.ask", json!({ "want": want, "arg": arg, "to": to }))?;
    match said[0]["error"].as_str() {
        Some(e) => Err(e.into()),
        None => Ok(()),
    }
}
/// The page he sees the panel in, or any.
fn column() -> Result<String> {
    let all = pages("who")?;
    let page = all.iter().find(|p| p["got"]["column"] == true).unwrap_or(&all[0]);
    Ok(page["from"].as_str().unwrap_or_default().into())
}
/// Omarchy's menu, with something on its input. None when he closed it.
fn menu(program: &str, words: &[&str], rows: &str) -> Result<Option<String>> {
    let mut menu = Command::new(program)
        .args(words)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| "This needs Omarchy's menu. In the panel, press Alt+K instead.")?;
    let _ = menu.stdin.take().unwrap().write_all(rows.as_bytes());
    let out = menu.wait_with_output().map_err(|e| e.to_string())?;
    let said = String::from_utf8_lossy(&out.stdout).trim_end_matches('\n').to_string();
    Ok(Some(said).filter(|s| !s.is_empty() && out.status.success()))
}
fn plain(text: &str, most: usize) -> String {
    let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(most).collect();
    text.trim().into()
}
/// Shows rows of a mark, a name and what stands below it, and gives the number of the one he picked.
fn pick(prompt: &str, rows: &[(&str, String, String)]) -> Result<Option<usize>> {
    let text = rows.iter().map(|(mark, name, below)| format!("{mark}\t{name}\t{below}")).collect::<Vec<_>>().join("\n");
    let picked = menu("omarchy-menu-select", &[prompt, "--", "--width", "720"], &text)?;
    Ok(picked.and_then(|said| rows.iter().position(|(_, name, below)| said == format!("{name}\t{below}"))))
}
/// Something to read, where a list would be.
fn say(prompt: &str, text: &str) -> Result<()> {
    menu("omarchy-menu-select", &[prompt, "--", "--width", "720"], text).map(|_| ())
}
fn from_chrome(prompt: &str, want: &str, act: &str, none: &str) -> Result<()> {
    let all = pages(want)?;
    let mut seen = HashSet::new();
    let mut found = vec![];
    for page in &all {
        for item in page["got"].as_array().into_iter().flatten() {
            let (title, url) =
                (plain(item["title"].as_str().unwrap_or_default(), 120), plain(item["url"].as_str().unwrap_or_default(), 200));
            let url = url.trim_start_matches("https://").trim_end_matches('/').to_string();
            // Several pages of one Chrome say the same.
            if seen.insert((title.clone(), url.clone())) {
                found.push((page["from"].as_str().unwrap_or_default(), &item["key"], ("󰖟", title, url)))
            }
        }
    }
    if found.is_empty() {
        return say(prompt, all.iter().find_map(|p| p["error"].as_str()).unwrap_or(none));
    }
    let rows: Vec<_> = found.iter().map(|(_, _, row)| row.clone()).collect();
    match pick(prompt, &rows)? {
        Some(i) => tell(found[i].0, act, found[i].1.clone()),
        None => Ok(()),
    }
}
fn tasks() -> Result<()> {
    let all = bridge::once("task.list", json!({ "limit": 200 }))?;
    let all = all.as_array().cloned().unwrap_or_default();
    let rows: Vec<_> = all
        .iter()
        .map(|t| {
            let (mark, state) = match t["state"].as_str().unwrap_or_default() {
                "asking" => ("󰋗", "Waits for your answer"),
                "queued" | "working" => ("󰑮", "Working"),
                "failed" | "stuck" => ("󰅖", "Failed"),
                "stopped" => ("󰓛", "Stopped"),
                _ => ("󰄬", "Done"),
            };
            let line = plain(t["line"].as_str().unwrap_or_default(), 100);
            (
                mark,
                plain(t["title"].as_str().unwrap_or_default(), 120),
                if line.is_empty() { state.into() } else { format!("{state}. {line}") },
            )
        })
        .collect();
    if rows.is_empty() {
        return say("Tasks", "No tasks yet.");
    }
    let Some(i) = pick("Tasks", &rows)? else { return Ok(()) };
    let id = all[i]["id"].as_str().unwrap_or_default();
    // The panel may be open somewhere. Then it goes there, and no second one opens.
    let open =
        bridge::once("launcher.ask", json!({ "want": "who" }))?.as_array().is_some_and(|a| a.iter().any(|p| p["got"]["column"] == true));
    if !open || dock::desktop() == Desktop::Other {
        return open::open(Some(&format!("task:{id}")));
    }
    tell(&column()?, "task", id.into())?;
    show()
}
pub fn command(args: &[String]) -> Result<bool> {
    let done = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["tabs"] => from_chrome("Tabs", "tabs", "tab", "No page is open in Chrome."),
        ["history"] => from_chrome("History", "past", "page", "Chrome has no pages from before."),
        ["tasks"] => tasks(),
        ["new"] => match menu("omarchy-menu-input", &["What should it do", "--width", "720"], "")? {
            Some(words) => column().and_then(|to| tell(&to, "start", words.into())).and_then(|_| show()),
            None => Ok(()),
        },
        _ => return Err("Usage: bloodline launcher tabs | history | tasks | new".into()),
    };
    // Nobody reads what a launcher's programs print.
    if let Err(e) = &done {
        say("That didn't work", &plain(e, 200))?
    }
    done.map(|_| true)
}
