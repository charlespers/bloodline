//! Keep the first page in a separate folder. Chrome takes exclusive locks at startup,
//! long before a panel can ask which files to bring.
#[path = "move.rs"]
mod moving;

use super::{kin, open::hand_over};
use crate::paths::{self, Result};
use crate::setup::{self, Place};
use crate::workspace::{Caller, Fault, Reply, Workspace, args, bridge};
pub use moving::move_in;
use serde::Deserialize;
use serde_json::{Value, json};
use std::env;
use std::fs;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;

pub const CLASS: &str = "bloodline-browser";

pub fn dir() -> PathBuf {
    let data = env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| paths::home().join(".local/share"));
    data.join("bloodline/browser")
}
pub fn engine(place: &Place) -> Result<kin::App> {
    match fs::read_to_string(dir().join("engine")) {
        Ok(id) => kin::named(&id),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // Before browser selection the only import was from Chrome.
            Ok(if dir().join("came-from").exists() { &kin::ALL[0] } else { place.primary() })
        }
        Err(e) => Err(e.to_string()),
    }
}

fn running() -> bool {
    UnixStream::connect(dir().join("SingletonSocket")).is_ok()
}
fn launch(url: Option<&str>, review: bool) -> Result<Option<Command>> {
    let place = Place::here();
    place.id().ok_or("The panel isn't set up. Run bloodline setup.")?;
    if let Some(url) = url
        && !url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.username().is_empty() && u.password().is_none())
    {
        return Err("Give a web address.".into());
    }
    let _guard = moving::again::lock()?;
    let review = moving::again::before_launch()? || review;
    let first = !dir().join("Default").exists();
    let folder = if first { dir().with_file_name("welcome") } else { dir() };
    paths::private_dir(&folder)?;
    setup::own_host(&place, &folder)?;
    let mut pages = vec![];
    if first || review {
        // A brand new Chrome has not yet installed the panel from policy. Its
        // worker replaces just this tab when ready, also on the next launch.
        let file = folder.join("bloodline-move.html");
        paths::write_private(&file, b"<!doctype html><meta charset=utf-8><title>Move to Bloodline</title><p>Waiting for the panel. If it doesn't open, run bloodline setup and try again.</p>")?;
        let mut page = url::Url::from_file_path(file).map_err(|_| "Use an absolute data folder.")?;
        let part = format!("welcome:{}", url.unwrap_or_default());
        page.set_fragment(Some(if first { &part } else { "review:" }));
        pages.push(page.to_string());
    }
    if !first && let Some(url) = url {
        pages.push(url.into());
    }
    if hand_over(&folder, &pages.iter().map(String::as_str).collect::<Vec<_>>()).is_some() {
        return Ok(None);
    }
    // Through "env", because uwsm-app doesn't hand on what is only set for itself.
    let program = paths::which("uwsm-app").unwrap_or_else(|| "env".into());
    let mut command = Command::new(&program);
    if program.ends_with("uwsm-app") {
        command.args(["--", "env"]);
    }
    let app = engine(&place)?;
    if !place.has_policy(app) {
        return Err(format!("Set up the panel for {} first: bloodline setup --browser {}", app.name, app.id));
    }
    command.arg(format!("{}=1", bridge::OWN)).arg(app.required()?);
    command
        .arg(format!("--user-data-dir={}", folder.display()))
        .args([&format!("--class={CLASS}"), "--no-first-run", "--no-default-browser-check"])
        .args(pages);
    Ok(Some(command))
}

pub fn command(words: Vec<String>) -> Result<bool> {
    match words.first().map(String::as_str) {
        Some("--import") => {
            let mut args = words[1..].to_vec();
            let yes = args.iter().any(|w| w == "--yes");
            args.retain(|w| w != "--yes");
            let state = bridge::once("desk.move", json!({}))?;
            let profile = if state["installed"] == true && args.is_empty() {
                state["result"]["source"]["path"].clone()
            } else {
                json!(kin::source::options(&mut args)?.path)
            };
            if !args.is_empty() {
                return Err("Usage: bloodline browser --import [--from BROWSER] [--profile NAME] [--yes]".into());
            }
            if state["installed"] == true {
                if profile != state["result"]["source"]["path"] || state["changes"]["refresh"] != true {
                    return Err("To choose another profile, use Move to Bloodline → Undo the whole move first.".into());
                }
                if yes {
                    println!("{}", bridge::once("desk.move", json!({"action":"again","profile":profile}))?);
                } else {
                    println!("Only newer sign-in cookies from {profile} will come over. Nothing changed. Repeat with --yes.");
                }
                return Ok(true);
            }
            let action = if yes { "bring" } else { "preview" };
            let result = bridge::once("desk.move", json!({"action":action,"profile":profile}))?;
            println!("{}", serde_json::to_string_pretty(&result).unwrap());
            if !yes {
                println!("Nothing was changed. Repeat the same command with --yes.");
            }
        }
        Some(w) if w.starts_with('-') => return Err("Usage: bloodline browser [URL | --import]".into()),
        url => {
            if let Some(mut cmd) = launch(url, false)? {
                return Err(format!("The browser can't be started: {}", cmd.exec()));
            }
        }
    }
    Ok(true)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Open {
    url: Option<String>,
    #[serde(default)]
    review: bool,
}

pub fn open(_: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can open it."));
    }
    let Open { url, review } = args(arg)?;
    let Some(mut command) = launch(url.as_deref(), review)? else { return Ok(json!({})) };
    command.process_group(0).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = command.spawn().map_err(|e| format!("The browser can't be started: {e}"))?;
    std::thread::spawn(move || child.wait());
    Ok(json!({}))
}
