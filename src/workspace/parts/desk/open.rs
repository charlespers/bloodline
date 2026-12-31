//! `bloodline open`: the small window, a task in it, or a page from outside in a window of its own.
use super::dock::{self, Desktop, How};
use crate::paths::{self, Result};
use crate::setup::Place;
use std::env;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

/// Nothing, "questions", "agents", "agents:KEY", "task:ID", or an address.
pub fn open(what: Option<&str>) -> Result<()> {
    let place = Place::here();
    let page = match what {
        None => "task.html?last".into(),
        Some("questions") => "task.html?deck".into(),
        Some("agents") => "wall.html".into(),
        Some(w) if w.starts_with("agents:") => format!("wall.html?of={}", encoded(&w[7..])),
        Some(w) if w.starts_with("task:") => format!("task.html?id={}", encoded(&w[5..])),
        // What isn't a page, or has nowhere to go, is for his browser as always.
        Some(url) => match little(&place, url) {
            Some(page) => page,
            None => return browser(url),
        },
    };
    app(&place, &page)
}
fn little(place: &Place, url: &str) -> Option<String> {
    let web = ["http://", "https://"].iter().any(|s| url.get(..s.len()).is_some_and(|start| start.eq_ignore_ascii_case(s)));
    (web && place.has("little.html")).then(|| format!("little.html?u={}", encoded(url)))
}
/// The same for a link in the panel, which asks the daemon. So this only hands over to a Chrome that runs, and never becomes one.
pub fn link(url: &str) -> Result<()> {
    let place = Place::here();
    let (page, id) = little(&place, url).zip(place.id()).ok_or("There is no window for links here.")?;
    hand_over(&place.chrome(), &[&format!("--app=chrome-extension://{id}/{page}")]).ok_or("Chrome didn't take the link.".into())
}
pub fn picture(blob: &str) -> Result<()> {
    app(&Place::here(), &format!("task.html?capture={}", encoded(blob)))
}
fn app(place: &Place, page: &str) -> Result<()> {
    let id = place.id().ok_or("The panel isn't set up. Do it with: bloodline setup")?;
    let app = format!("--app=chrome-extension://{id}/{page}");
    // On some desktops a process puts it beside his windows. It waits for the window, so it starts first.
    if page.starts_with("task.html") && matches!(dock::desktop(), Desktop::Sway | Desktop::Niri | Desktop::Kde) {
        dock::bring(How::Wait)?
    }
    if hand_over(&place.chrome(), &[&app]).is_none() { launch(place, &app) } else { Ok(()) }
}
/// Chrome reads a changed policy after some seconds by itself, and at once when told.
pub fn read_policy(place: &Place) {
    for b in &place.browsers {
        hand_over(&b.dir(), &["--refresh-platform-policy", "--no-startup-window"]);
    }
}
/// Chrome ignores a chrome:// URL on the command line. The installed page
/// opens the settings tab instead. Neither program gets the CSV path.
pub fn passwords(place: &Place) -> Result<()> {
    if place.has("passwords.html") {
        app(place, "passwords.html")?;
    } else {
        println!("Open chrome://password-manager/settings in Chrome.");
    }
    Ok(())
}
fn encoded(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
/// What Chrome's own second process says to the one that runs. That process takes a fifth of a second to start, and does nothing
/// else. None when no Chrome took it.
pub fn hand_over(profiles: &Path, args: &[&str]) -> Option<()> {
    let socket = profiles.join("SingletonSocket");
    // It is somewhere in /tmp, where another user could have put theirs.
    if socket.metadata().ok()?.uid() != unsafe { libc::getuid() } {
        return None;
    }
    let mut link = UnixStream::connect(socket).ok()?;
    link.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let here = env::current_dir().unwrap_or_else(|_| "/".into());
    link.write_all(format!("START\0{}\0browser\0{}", here.display(), args.join("\0")).as_bytes()).ok()?;
    link.shutdown(std::net::Shutdown::Write).ok()?;
    let mut answer = [0; 3];
    link.read_exact(&mut answer).ok()?;
    (&answer == b"ACK").then_some(())
}
fn browser(url: &str) -> Result<()> {
    // Not xdg-open where links come to us: that would go round in a circle.
    if paths::which("omarchy-launch-browser").is_some() { start(&["omarchy-launch-browser", url]) } else { launch(&Place::here(), url) }
}
fn launch(place: &Place, arg: &str) -> Result<()> {
    start(&[&place.primary().required()?.to_string_lossy(), arg])
}
/// Becomes that program, as one of the desktop's own where it keeps track of them.
fn start(words: &[&str]) -> Result<()> {
    let through: &[&str] =
        if words[0] != "omarchy-launch-browser" && paths::which("uwsm-app").is_some() { &["uwsm-app", "--"] } else { &[] };
    let all = [through, words].concat();
    Err(format!("{} can't be started: {}", all[0], Command::new(all[0]).args(&all[1..]).exec()))
}
