//! Which file goes to a page is his choice alone. The model can't name one, and what it says about a file is not looked at.
use super::{Ask, Choice, open, wait, warn, withdraw};
use crate::paths;
use crate::workspace::parts::{owner, tasks};
use crate::workspace::{Fault, Workspace};
use regex::Regex;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The files whose whole path he wrote in his task. One of them is as good as picked: he typed it.
pub(super) fn named(words: &str) -> Vec<PathBuf> {
    let paths = Regex::new(r#"["“'`]((?:~|/)[^"”'`\n]+)["”'`]|(?:^|[\s(])((?:~/|/)\S*[^\s.,;:!?)"”'])"#).unwrap();
    let home = std::env::var("HOME").unwrap_or_default();
    let mut all = Vec::new();
    for c in paths.captures_iter(words) {
        let text = c.get(1).or(c.get(2)).map_or("", |m| m.as_str());
        let path = PathBuf::from(text.strip_prefix('~').map_or(text.to_string(), |rest| format!("{home}{rest}")));
        if path.is_file() && !all.contains(&path) {
            all.push(path)
        }
    }
    all
}

/// Asks him for a file. None when he gives none. `over` ends the wait.
pub fn choose(ws: &Arc<Workspace>, thread: &str, site: &str, over: impl Fn() -> bool + Sync) -> Result<Option<PathBuf>, Fault> {
    let task = owner(thread).strip_prefix("task-");
    let words = task.map(|t| warn::words(&ws.store.read(), t)).transpose()?.unwrap_or_default().0;
    let said = named(&words);
    if let [only] = said.as_slice() {
        return Ok(Some(only.clone()));
    }
    let near = said.first().and_then(|p| p.parent()).map(|p| format!("--filename={}/", p.display()));
    let mut note = "A window to choose it is open. It may be behind another one.".to_string();
    loop {
        // The window and the card are two ways to say the same. Whichever he uses first ends the other.
        let (picked, done) = (Mutex::new(None), AtomicBool::new(false));
        let answer = std::thread::scope(|s| {
            s.spawn(|| {
                let mut window = Command::new("zenity");
                window.args(["--file-selection", "--title=Choose a file to review"]).args(&near);
                *picked.lock().unwrap() = Some(paths::output(&mut window, || done.load(SeqCst) || over()));
                done.store(true, SeqCst);
                super::moved();
            });
            // Who picks one at once needs no card.
            let shown = Instant::now();
            while !done.load(SeqCst) && !over() && shown.elapsed() < Duration::from_secs(2) {
                std::thread::sleep(Duration::from_millis(20))
            }
            let end = || done.load(SeqCst) || over();
            let answer =
                if end() { Ok(None) } else { ask(ws, thread, task, site, &note).map(|id| (wait(ws, &id, end), withdraw(ws, &id, "")).0) };
            done.store(true, SeqCst);
            answer
        })?;
        if let Some(task) = task {
            ws.change(|tx, c| tasks::now(tx, c, task, "working", &format!("Attaching a file on {site}")))?;
        }
        if over() {
            return Ok(None);
        }
        match answer {
            Some(a) if a.choice == "again" => continue,
            Some(a) if a.choice == "text" => match named(&format!("\"{}\"", a.text.unwrap_or_default().trim())).pop() {
                Some(path) => return Ok(Some(path)),
                None => note = "There is no file with that path. Write the whole path, or choose it in the window.".into(),
            },
            Some(_) => return Ok(None),
            None => {
                let out = picked
                    .into_inner()
                    .unwrap()
                    .ok_or("The window closed.")?
                    .map_err(|_| "Could not open the file picker. Install zenity.")?;
                let path = String::from_utf8(out.stdout).map_err(|_| "Invalid file name.")?;
                return Ok(out.status.success().then(|| Path::new(path.trim_end_matches('\n')).into()));
            }
        }
    }
}
fn ask(ws: &Arc<Workspace>, thread: &str, task: Option<&str>, site: &str, note: &str) -> Result<String, Fault> {
    let choices = [("again", "Open the window again"), ("none", "No file")]
        .map(|(key, label)| Choice { key: key.into(), label: label.into(), danger: false })
        .into();
    let source = task.map_or_else(|| format!("thread:{thread}"), |t| format!("task:{t}"));
    let task = task.map(String::from);
    open(ws, Ask { source, task, title: format!("Which file goes to {site}?"), words: note.into(), choices, free: true, ..Ask::default() })
}

#[test]
fn only_whole_paths_of_real_files_count() {
    let dir = paths::TempDir::new().unwrap();
    let (a, b) = (dir.0.join("a.pdf"), dir.0.join("two words.pdf"));
    for f in [&a, &b] {
        std::fs::write(f, "x").unwrap()
    }
    let (a_, b_) = (a.display(), b.display());
    assert_eq!(named(&format!("Send {a_}, please")), std::slice::from_ref(&a));
    assert_eq!(named(&format!("Send “{b_}” and {a_}. Again: {a_}")), [b.clone(), a.clone()]);
    for none in
        [format!("see https://x.example{a_}"), format!("{}", dir.0.display()), "a.pdf".into(), "/no/such.pdf".into(), format!("x{a_}")]
    {
        assert_eq!(named(&none), [] as [PathBuf; 0], "{none}");
    }
}
