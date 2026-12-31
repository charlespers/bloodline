//! His tabs, the pages from before, his tasks and a new one in Omarchy's own launcher. It reads a file of his for more entries, and
//! each of ours is a line of its own in there.
use super::{Is, Is::*, Place, Result, fail, gone, keep_copy, program, put, run, show};
use crate::paths;
use serde_json::json;
use std::fs;
use std::path::PathBuf;

/// A new file, where he had none.
const NONE: &str = "{\n}\n";
fn file(p: &Place) -> PathBuf {
    p.config.join("omarchy/extensions/omarchy-menu.jsonc")
}
fn lines() -> Vec<String> {
    let entry = |id: &str, icon: &str, label: &str, more: &str, what: &str| {
        let mut entry = json!({ "icon": icon, "label": label });
        if !what.is_empty() {
            entry["description"] = more.into();
            // It is a line for a shell.
            entry["action"] = format!("'{}' launcher {what}", program().replace('\'', "'\\''")).into();
        }
        format!("  \"bloodline{id}\": {entry},")
    };
    vec![
        entry("", "󰚩", "Bloodline", "", ""),
        entry(".new", "󰐕", "New task", "Give an agent work", "new"),
        entry(".tasks", "󰄬", "Tasks", "What your agents did and do", "tasks"),
        entry(".tabs", "󰓩", "Tabs", "What is open in Chrome", "tabs"),
        entry(".history", "󰋚", "History", "The pages you had open in Chrome", "history"),
    ]
}
fn is_ours(line: &str) -> bool {
    line.starts_with("  \"bloodline\": {") || line.starts_with("  \"bloodline.") && line.contains(" launcher ")
}
fn without(text: &str) -> String {
    text.split_inclusive('\n').filter(|line| !is_ours(line)).collect()
}
/// Ours go right after the first brace, so that his last entry needs no comma that it hasn't. None when there is no such line.
fn with(text: &str) -> Option<String> {
    let mut done = false;
    let mut out = String::new();
    for line in without(text).split_inclusive('\n') {
        out += line;
        if !done && line.trim() == "{" {
            done = true;
            for ours in lines() {
                out += &(ours + "\n")
            }
        }
    }
    done.then_some(out)
}
pub fn says(p: &Place) -> String {
    format!(
        "Puts your tabs, your history, your tasks and a new task into Omarchy's launcher, under Bloodline: five lines in {}.",
        show(&file(p))
    )
}
pub fn check(p: &Place) -> Is {
    if paths::which("omarchy-menu-select").is_none() || !p.config.join("omarchy").is_dir() {
        return Not("This isn't Omarchy.".into());
    }
    let text = fs::read_to_string(file(p)).unwrap_or_default();
    // He may have moved them, or taken some out. Only all of them missing, or old ones, are to do.
    match text.lines().filter(|l| is_ours(l)).collect::<Vec<_>>() {
        had if had.is_empty() => Todo("The launcher has none of it.".into()),
        had if had.iter().any(|l| !lines().iter().any(|ours| ours == l)) => Todo("The launcher has it from another version.".into()),
        _ => Done,
    }
}
pub fn apply(p: &Place) -> Result<()> {
    let path = file(p);
    let text = if path.exists() { fs::read_to_string(&path).map_err(fail(&path))? } else { NONE.into() };
    let next = with(&text).ok_or(format!("{} doesn't begin with a line of just {{, so nothing was changed.", show(&path)))?;
    keep_copy(&path)?;
    put(&path, next.as_bytes())?;
    // It watches the file. This is for one that began to exist just now.
    run("omarchy-menu", &["refresh"]);
    Ok(())
}
pub fn there(p: &Place) -> bool {
    fs::read_to_string(file(p)).is_ok_and(|text| text.lines().any(is_ours))
}
pub fn remove(p: &Place) -> Result<()> {
    let path = file(p);
    let text = without(&fs::read_to_string(&path).map_err(fail(&path))?);
    if text == NONE && !paths::state().join("copies/omarchy-menu.jsonc").exists() {
        gone(&path)?;
        let _ = fs::remove_dir(path.parent().unwrap());
    } else {
        put(&path, text.as_bytes())?
    }
    run("omarchy-menu", &["refresh"]);
    Ok(())
}
