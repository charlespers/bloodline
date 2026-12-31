//! Whether now is a moment to ask: he may have silenced notifications, share his screen, look at something fullscreen, or be away.
//! Nothing here runs on a clock, except that the end of a shared screen has to be looked for.
use super::{change, theme};
use crate::paths;
use crate::setup::Place;
use crate::workspace::Workspace;
use serde_json::Value;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::time::Duration;
use std::{env, fs, thread};

#[derive(Default, Clone, PartialEq)]
pub struct Moment {
    pub(super) checking: bool,
    pub silenced: bool,
    pub fullscreen: bool,
    pub sharing: bool,
    pub away: bool,
}
// Identify the particular absence, not just whether the screen is locked.
// A phone answer can arrive after an unlock and a second lock.
static LOCK: AtomicU64 = AtomicU64::new(0);
pub fn lock_id() -> u64 {
    LOCK.load(SeqCst)
}
impl Moment {
    pub fn lock(&mut self, locked: bool) {
        if self.away != locked {
            LOCK.store(if locked { crate::jobs::now().to_bits() } else { 0 }, SeqCst);
            self.away = locked;
        }
    }

    pub fn why(&self) -> Option<&'static str> {
        let all =
            [(self.away || self.checking, "away"), (self.sharing, "sharing"), (self.silenced, "silenced"), (self.fullscreen, "fullscreen")];
        all.into_iter().find(|(is, _)| *is).map(|(_, why)| why)
    }
}

fn quiet_file() -> PathBuf {
    paths::home().join(".local/state/omarchy/notifications/quiet.json")
}
fn silenced() -> bool {
    fs::read(quiet_file()).ok().and_then(|t| serde_json::from_slice::<Value>(&t).ok()).is_some_and(|v| v["dnd"] == true)
}
fn hypr() -> PathBuf {
    let dir = env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    dir.unwrap_or_else(|| format!("/run/user/{}", unsafe { libc::getuid() }).into()).join("hypr")
}

pub fn start(ws: Arc<Workspace>) {
    // Before anything is changed, so that nothing falls between.
    let watch = Watch::new();
    let dirs = [theme::dir(), quiet_file().parent().unwrap().into(), theme::dir().parent().unwrap().into(), hypr()];
    dirs.iter().for_each(|dir| watch.add(dir));
    // After a crash the bar may reconnect after the first notification.
    let away = ws.store.read().query_row("SELECT EXISTS(SELECT 1 FROM desk WHERE name='away')", [], |r| r.get(0)).unwrap_or(false);
    change(&ws, |now| {
        now.moment.away = away;
        // Don't release restored questions while the initial Hyprland and
        // PipeWire checks are still in flight.
        now.moment.checking = hypr().is_dir();
        now.theme = theme::read();
        now.panel = Place::here().panel();
        now.moment.silenced = silenced()
    });
    follow_hyprland(&ws);
    thread::spawn(move || {
        while watch.wait() {
            // Folders that weren't there before may be now. Adding one again does nothing.
            dirs.iter().for_each(|dir| watch.add(dir));
            let theme = theme::read();
            change(&ws, |now| {
                // While one theme takes the place of another, there is none for a moment.
                if !theme.is_null() {
                    now.theme = theme
                }
                now.moment.silenced = silenced()
            });
            follow_hyprland(&ws);
        }
    });
}

/// Files that change, told by the kernel.
#[cfg(target_os = "linux")]
struct Watch(Option<fs::File>);
#[cfg(target_os = "linux")]
impl Watch {
    fn new() -> Watch {
        use std::os::fd::FromRawFd;
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
        // All programs of one user share 128 of these, and editors and agents take many. Without one it looks twice a minute.
        Watch((fd >= 0).then(|| unsafe { fs::File::from_raw_fd(fd) }))
    }
    fn add(&self, dir: &Path) {
        use std::os::{fd::AsRawFd, unix::ffi::OsStrExt};
        let Some(file) = &self.0 else { return };
        let Ok(path) = std::ffi::CString::new(dir.as_os_str().as_bytes()) else { return };
        let what = libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_CREATE | libc::IN_ONLYDIR;
        unsafe { libc::inotify_add_watch(file.as_raw_fd(), path.as_ptr(), what) };
    }
    /// Until something changed.
    fn wait(&self) -> bool {
        let Some(mut file) = self.0.as_ref() else {
            thread::sleep(Duration::from_secs(30));
            return true;
        };
        file.read(&mut [0; 4096]).is_ok_and(|n| n > 0)
    }
}

/// There is no Omarchy elsewhere.
#[cfg(not(target_os = "linux"))]
struct Watch;
#[cfg(not(target_os = "linux"))]
impl Watch {
    fn new() -> Watch {
        Watch
    }
    fn add(&self, _: &Path) {}
    fn wait(&self) -> bool {
        false
    }
}

static FOLLOWING: AtomicBool = AtomicBool::new(false);
/// Reads Hyprland's events until it ends. Does nothing when that is under way.
fn follow_hyprland(ws: &Arc<Workspace>) {
    if !hypr().is_dir() || FOLLOWING.swap(true, SeqCst) {
        return;
    }
    let ws = ws.clone();
    thread::spawn(move || {
        // It makes its folder a moment before its sockets.
        let found = (0..20).find_map(|i| {
            thread::sleep(Duration::from_millis(if i == 0 { 0 } else { 250 }));
            instance()
        });
        if let Some((dir, events)) = found {
            read_events(&ws, &dir, events)
        }
        change(&ws, |now| (now.moment.fullscreen, now.moment.sharing, now.moment.checking) = (false, false, false));
        FOLLOWING.store(false, SeqCst);
    });
}
/// The one he sits at. Folders of those that ended stay, and agents may run one of their own inside his, so it is the oldest alive.
pub(crate) fn instance() -> Option<(PathBuf, UnixStream)> {
    let mut all: Vec<_> = fs::read_dir(hypr()).ok()?.flatten().map(|d| d.path()).collect();
    all.sort_by_key(|dir| dir.join("hyprland.lock").metadata().and_then(|m| m.modified()).ok());
    all.into_iter().find_map(|dir| UnixStream::connect(dir.join(".socket2.sock")).ok().map(|s| (dir, s)))
}
/// False when there is no such window, or no Hyprland.
pub fn front(title: &str) -> bool {
    focus(|w| w["class"].as_str().is_some_and(super::kin::window) && w["title"].as_str().is_some_and(|t| t.starts_with(title)))
}
/// The window of the first of these processes that has one.
pub fn front_of(pids: &[i32]) -> bool {
    pids.iter().any(|pid| focus(|w| w["pid"] == *pid))
}
fn focus(is: impl Fn(&Value) -> bool) -> bool {
    let Some((dir, _)) = instance() else { return false };
    let windows = ask(&dir, "j/clients").unwrap_or_default();
    let is = |w: &&Value| is(w);
    let Some(at) = windows.as_array().into_iter().flatten().find(is).and_then(|w| w["address"].as_str()) else { return false };
    // The address is Hyprland's. The title, which is the page's, goes nowhere.
    ask(&dir, &format!("dispatch hl.dsp.focus({{ window = \"address:{at}\" }})"));
    true
}
pub(crate) fn ask(dir: &Path, what: &str) -> Option<Value> {
    let mut link = UnixStream::connect(dir.join(".socket.sock")).ok()?;
    link.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    link.write_all(what.as_bytes()).ok()?;
    let mut text = Vec::new();
    link.read_to_end(&mut text).ok()?;
    serde_json::from_slice(&text).ok()
}
fn read_events(ws: &Arc<Workspace>, dir: &Path, events: UnixStream) {
    let fullscreen = || {
        // A maximized window counts as fullscreen to Hyprland. Only the second bit covers the bar.
        let is = ask(dir, "j/activewindow").is_some_and(|w| w["fullscreen"].as_i64().unwrap_or(0) & 2 != 0);
        change(ws, |now| now.moment.fullscreen = is)
    };
    let corners = || {
        let is = ask(dir, "j/getoption decoration:rounding").and_then(|o| o["int"].as_i64()).unwrap_or(0);
        change(ws, |now| now.corners = is)
    };
    fullscreen();
    // He may have been sharing since before the daemon was started.
    if shared() {
        share_ended_later(ws)
    }
    change(ws, |now| now.moment.checking = false);
    corners();
    for line in BufReader::new(events).lines().map_while(|l| l.ok()) {
        let (name, data) = line.split_once(">>").unwrap_or((&line, ""));
        match name {
            "fullscreen" | "activewindowv2" | "workspacev2" | "closewindow" | "focusedmonv2" => fullscreen(),
            "configreloaded" => corners(),
            "screencast" if data.starts_with('1') => {
                SHARES.fetch_add(1, SeqCst);
                change(ws, |now| now.moment.sharing = true)
            }
            "screencast" => share_ended_later(ws),
            _ => {}
        }
    }
}
/// Counts the starts, so that a wait for the end of one share doesn't end the next.
static SHARES: AtomicU64 = AtomicU64::new(0);
/// Hyprland says a share stopped whenever the picture stands still for half a second, and may say nothing when it really ends. So
/// from the first such word on, PipeWire is asked every two seconds whether the stream is still there.
fn share_ended_later(ws: &Arc<Workspace>) {
    let (ws, share) = (ws.clone(), SHARES.fetch_add(1, SeqCst) + 1);
    change(&ws, |now| now.moment.sharing = true);
    thread::spawn(move || {
        while SHARES.load(SeqCst) == share {
            thread::sleep(Duration::from_secs(2));
            if !shared() && SHARES.load(SeqCst) == share {
                change(&ws, |now| now.moment.sharing = false);
                return;
            }
        }
    });
}
/// Hyprland's portal gives each shared screen a stream of this name.
fn shared() -> bool {
    let Some(dump) = paths::which("pw-dump") else { return false };
    let out = Command::new("timeout").arg("2").arg(dump).stdin(Stdio::null()).stderr(Stdio::null()).output();
    out.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("xdph-streaming"))
}
