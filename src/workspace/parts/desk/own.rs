//! `bloodline browser`: a browser of its own, with the panel in it. It is his Chrome's program with other folders, so pages look and
//! work as they do there, and it can stay open beside it. The first time it starts with what he has in Chrome: sign-ins, bookmarks,
//! history and passwords. Chrome's files are copied as they are. What is encrypted stays so, with the key in his keyring.
use super::open::hand_over;
use crate::paths::{self, Result};
use crate::setup::{self, Place};
use crate::workspace::parts::history::chrome as history;
use crate::workspace::parts::logins::bring::copy;
use crate::workspace::{Caller, Fault, Reply, Workspace, bridge};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::{env, fs};

/// How the desktop knows its windows from Chrome's.
pub const CLASS: &str = "bloodline-browser";

pub fn dir() -> PathBuf {
    let data = env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| paths::home().join(".local/share"));
    data.join("bloodline/browser")
}
fn running() -> bool {
    UnixStream::connect(dir().join("SingletonSocket")).is_ok()
}

/// What came over, for him to read.
#[derive(Default)]
struct Came {
    sites: i64,
    bookmarks: usize,
    pages: i64,
    passwords: i64,
}
impl Came {
    fn say(&self) -> String {
        format!(
            "sign-ins of {} sites, {} bookmarks, {} pages of history, {} passwords",
            self.sites, self.bookmarks, self.pages, self.passwords
        )
    }
}
/// Copies one database next to its place and puts it there when it is whole.
fn take(from: &Path, to: &Path, name: &str, change: impl Fn(&Connection) -> rusqlite::Result<i64>) -> Result<i64> {
    if !from.join(name).is_file() {
        return Ok(0);
    }
    let text = |e: rusqlite::Error| format!("{name}: {e}");
    let next = to.join(format!("{name}.new"));
    let db = copy(&from.join(name), &next)?;
    db.pragma_update(None, "journal_mode", "DELETE").map_err(text)?;
    let count = change(&db).map_err(text)?;
    db.close().map_err(|(_, e)| text(e))?;
    for end in ["-journal", "-wal", "-shm"] {
        let _ = fs::remove_file(to.join(format!("{name}{end}")));
        let _ = fs::remove_file(to.join(format!("{name}.new{end}")));
    }
    fs::rename(&next, to.join(name)).map_err(|e| format!("{name}: {e}"))?;
    Ok(count)
}
fn links(v: &Value) -> usize {
    usize::from(v["type"] == "url") + v["children"].as_array().map_or(0, |c| c.iter().map(links).sum())
}
/// Those on this computer and those of his Google account, which Chrome keeps apart and shows as one.
fn together(here: Option<Value>, account: Option<Value>) -> Option<Value> {
    let (mut tree, more) = match (here, account) {
        (Some(here), more) => (here, more),
        (None, more) => (more?, None),
    };
    for root in ["bookmark_bar", "other", "synced"] {
        let more = more.as_ref().and_then(|m| m["roots"][root]["children"].as_array()).cloned().unwrap_or_default();
        if let Some(all) = tree["roots"][root]["children"].as_array_mut() {
            all.extend(more)
        }
    }
    // Without its sum Chrome numbers them anew, which two trees in one need.
    for old in ["checksum", "sync_metadata"] {
        tree.as_object_mut()?.shift_remove(old);
    }
    Some(tree)
}
fn import(from: &Path) -> Result<Came> {
    let to = dir().join("Default");
    paths::private_dir(&dir())?;
    paths::private_dir(&to)?;
    let one = |sql: &'static str| move |db: &Connection| db.query_row(sql, [], |r| r.get(0));
    let mut came = Came::default();
    let folder = if from.join("Network/Cookies").is_file() { "Network" } else { "" };
    paths::private_dir(&to.join(folder))?;
    came.sites =
        take(&from.join(folder), &to.join(folder), "Cookies", one("SELECT count(DISTINCT host_key) FROM cookies WHERE is_httponly"))?;
    came.pages = take(from, &to, "History", one("SELECT count(*) FROM urls WHERE hidden = 0"))?;
    take(from, &to, "Favicons", |_| Ok(0))?;
    // Those Chrome keeps in his Google account are in a file of their own, which only a signed-in Chrome reads.
    let account = from.join("Login Data For Account");
    let beside = paths::TempDir::new()?;
    let more = beside.0.join("more");
    let has = account.is_file() && copy(&account, &more).is_ok();
    came.passwords = take(from, &to, "Login Data", |db| {
        if has {
            let columns = db
                .prepare("SELECT name FROM pragma_table_info('logins') WHERE name <> 'id'")?
                .query_map([], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?
                .join(", ");
            db.execute("ATTACH ? AS more", [more.to_string_lossy()])?;
            db.execute(&format!("INSERT OR IGNORE INTO logins ({columns}) SELECT {columns} FROM more.logins"), [])?;
            db.execute("DETACH more", [])?;
        }
        db.query_row("SELECT count(*) FROM logins WHERE NOT blacklisted_by_user", [], |r| r.get(0))
    })?;
    let read = |name: &str| fs::read(from.join(name)).ok().and_then(|t| serde_json::from_slice::<Value>(&t).ok());
    if let Some(tree) = together(read("Bookmarks"), read("AccountBookmarks")) {
        came.bookmarks = tree["roots"].as_object().map_or(0, |r| r.values().map(links).sum());
        paths::write_private(&to.join("Bookmarks"), tree.to_string().as_bytes())?;
    }
    Ok(came)
}
/// What it needs before it starts: the panel's way to bloodline, and that it opens as he left it, which also keeps sign-ins that
/// last only as long as the browser.
fn prepare(place: &Place) -> Result<()> {
    paths::private_dir(&dir().join("Default"))?;
    setup::own_host(place, &dir())?;
    let prefs = dir().join("Default/Preferences");
    if !prefs.exists() {
        let start = json!({ "session": { "restore_on_startup": 1 }, "browser": { "has_seen_welcome_page": true } });
        paths::write_private(&prefs, start.to_string().as_bytes())?;
        paths::write_private(&dir().join("First Run"), b"")?;
    }
    Ok(())
}
/// The profile of his Chrome he used last.
fn last(ws: Option<&Arc<Workspace>>) -> Result<Option<PathBuf>> {
    let all = match ws {
        Some(ws) => history::profiles(ws, Caller::Front, json!({})).map_err(|e| e.message)?,
        None => bridge::once("history.chrome", json!({}))?,
    };
    let chrome = Place::here().chrome();
    Ok(all.as_array().into_iter().flatten().filter_map(|p| p["path"].as_str()).map(PathBuf::from).find(|p| p.starts_with(&chrome)))
}
/// Gets everything ready. Returns what came over when it was the first time.
fn ready(ws: Option<&Arc<Workspace>>, place: &Place) -> Result<Option<Came>> {
    // It says that all of it arrived. A copy that broke off is made again.
    let mark = dir().join("came-from");
    let came = match last(ws)? {
        Some(from) if !mark.exists() && !running() => {
            let came = import(&from)?;
            paths::write_private(&mark, from.display().to_string().as_bytes())?;
            Some(came)
        }
        _ => None,
    };
    prepare(place)?;
    Ok(came)
}
fn show(place: &Place, first: bool, url: Option<&str>) -> Result<Command> {
    let home = place.id().map(|id| format!("chrome-extension://{id}/task.html"));
    let page = url.map(String::from).or(home.filter(|_| first));
    // Through "env", because uwsm-app doesn't hand on what is only set for itself.
    let program = paths::which("uwsm-app").unwrap_or_else(|| "env".into());
    let mut command = Command::new(&program);
    if program.ends_with("uwsm-app") {
        command.args(["--", "env"]);
    }
    command.arg(format!("{}=1", bridge::OWN)).arg(paths::chrome()?);
    command
        .arg(format!("--user-data-dir={}", dir().display()))
        .args([&format!("--class={CLASS}"), "--no-first-run", "--no-default-browser-check"])
        .args(page);
    Ok(command)
}

/// `bloodline browser [URL | --import]`.
pub fn command(words: Vec<String>) -> Result<bool> {
    let place = Place::here();
    match words.first().map(String::as_str) {
        Some("--import") => {
            if running() {
                return Err("Close the Bloodline browser first.".into());
            }
            let from = last(None)?.ok_or("No Chrome profile was found.")?;
            if !words.iter().any(|w| w == "--yes") {
                println!(
                    "This replaces the sign-ins, bookmarks, history and passwords in the Bloodline browser with those of {}.",
                    from.display()
                );
                println!("Nothing was changed. Do it with: bloodline browser --import --yes");
                return Ok(true);
            }
            println!("Brought over {}.", import(&from)?.say());
            prepare(&place)?;
            paths::write_private(&dir().join("came-from"), from.display().to_string().as_bytes())?;
            Ok(true)
        }
        Some(w) if w.starts_with('-') => Err("Usage: bloodline browser [URL | --import]".into()),
        url => {
            let args: Vec<&str> = url.into_iter().collect();
            if running() && hand_over(&dir(), &args).is_some() {
                return Ok(true);
            }
            let came = ready(None, &place)?;
            if let Some(came) = &came {
                println!("Brought over {}.", came.say())
            }
            Err(format!("Chrome can't be started: {}", show(&place, came.is_some(), url)?.exec()))
        }
    }
}
/// The same from the panel.
pub fn open(ws: &Arc<Workspace>, caller: Caller, a: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can open it."));
    }
    if a.as_object().is_some_and(|a| !a.is_empty()) {
        return Err(Fault::new("arguments", "It takes nothing."));
    }
    let place = Place::here();
    if running() && hand_over(&dir(), &[]).is_some() {
        return Ok(json!({}));
    }
    let came = ready(Some(ws), &place)?;
    let mut command = show(&place, came.is_some(), None)?;
    command.process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = command.spawn().map_err(|e| format!("Chrome can't be started: {e}"))?;
    std::thread::spawn(move || child.wait());
    Ok(json!({ "came": came.map(|c| c.say()) }))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bookmarks_of_the_computer_and_the_account_come_as_one_tree() {
        let tree = |url: &str| json!({"checksum":"x","roots":{"bookmark_bar":{"type":"folder","children":[{"type":"url","url":url}]},"other":{"type":"folder","children":[]}},"version":1});
        let both = together(Some(tree("https://a.example")), Some(tree("https://b.example"))).unwrap();
        assert_eq!(links(&both["roots"]["bookmark_bar"]), 2);
        assert!(both["checksum"].is_null());
        assert_eq!(links(&together(None, Some(tree("https://b.example"))).unwrap()["roots"]["bookmark_bar"]), 1);
        assert!(together(None, None).is_none());
    }
}
