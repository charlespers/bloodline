//! `bloodline dock`: the panel as a column at the right side of the screen, beside his windows and never over them. The first call
//! shows it, the next puts it away.
//!
//! Hyprland and GNOME do it themselves, with a file of ours: `setup/bloodline.lua`, `setup/gnome`. For the others one process stays
//! while the panel is shown. It keeps a strip of the screen free, as a bar does, so all windows give way as they do for a bar. The
//! strip is gone with the process, however that ends. It sleeps until something happens.
#[cfg(target_os = "linux")]
mod hold;
#[cfg(target_os = "linux")]
mod kde;
#[cfg(target_os = "linux")]
mod niri;
#[cfg(target_os = "linux")]
mod strip;
#[cfg(target_os = "linux")]
mod sway;

use crate::paths::{self, Result};
use crate::setup::Place;
use std::env;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Which desktop he sits at.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Desktop {
    Hyprland,
    Sway,
    Niri,
    Kde,
    Gnome,
    /// One that offers no way to do it. Chrome's own side panel is there on each.
    Other,
}
pub fn desktop() -> Desktop {
    let has = |name| env::var_os(name).is_some_and(|v| !v.is_empty());
    let named = env::var("XDG_CURRENT_DESKTOP").unwrap_or_default().to_lowercase();
    match () {
        _ if has("HYPRLAND_INSTANCE_SIGNATURE") => Desktop::Hyprland,
        _ if has("NIRI_SOCKET") => Desktop::Niri,
        _ if has("SWAYSOCK") => Desktop::Sway,
        _ if named.contains("hyprland") => Desktop::Hyprland,
        _ if named.contains("niri") => Desktop::Niri,
        _ if named.contains("sway") => Desktop::Sway,
        _ if named.contains("kde") => Desktop::Kde,
        _ if named.contains("gnome") => Desktop::Gnome,
        // Setup may run where nothing says it, as in a terminal from before.
        _ if named.is_empty() && Place::here().hyprland().exists() => Desktop::Hyprland,
        _ => Desktop::Other,
    }
}

/// How wide he made the panel on each screen: a line for each, the width and then the screen's name. Hyprland's file writes it too.
pub fn kept() -> PathBuf {
    paths::state().join("dock")
}
/// The file that makes room on niri.
pub fn room() -> PathBuf {
    runtime("bloodline-dock.kdl")
}

/// How the desktop names the panel's window.
fn window() -> Result<String> {
    Ok(format!("chrome-{}__task.html", Place::here().id().ok_or("The panel isn't set up. Do it with: bloodline setup")?))
}
/// In the folder of this session, which is empty when he signs in.
pub fn runtime(name: &str) -> PathBuf {
    let dir = env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    dir.unwrap_or_else(|| format!("/run/user/{}", unsafe { libc::getuid() }).into()).join(name)
}

/// What to do when the panel is shown already, and when it isn't open.
#[derive(Clone, Copy, PartialEq)]
pub enum How {
    /// His key: put it away, and open it.
    Key,
    /// Leave it there, and open it.
    Show,
    /// Leave it there, and wait for the window that is about to open.
    Wait,
}
pub fn command(args: &[String]) -> Result<bool> {
    match args {
        [] => go(How::Key).map(|_| true),
        [how] if how == "--show" => go(How::Show).map(|_| true),
        [how] if how == "--wait" => go(How::Wait).map(|_| true),
        [ready] if ready == "--ready" => crate::setup::desk::ready().map(|_| true),
        _ => Err("Usage: bloodline dock".into()),
    }
}
/// The same in a process of its own.
pub fn bring(how: How) -> Result<()> {
    if desktop() == Desktop::Other {
        return super::open::open(None);
    }
    // In a group of its own, so that it stays when the terminal goes.
    let me = env::current_exe().map_err(|e| e.to_string())?;
    let mut own = Command::new(me);
    own.args(["dock", if how == How::Wait { "--wait" } else { "--show" }]);
    own.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
    own.spawn().map(|_| ()).map_err(|e| e.to_string())
}
fn go(how: How) -> Result<()> {
    window()?;
    let desktop = desktop();
    match desktop {
        Desktop::Hyprland => return run("hyprctl", &["eval", if how == How::Key { "bloodline.toggle()" } else { "bloodline.show()" }]),
        Desktop::Gnome => {
            let call = "call --session --dest org.gnome.Shell --object-path /io/bloodline/Dock --method";
            let name = if how == How::Key { "io.bloodline.Dock.Toggle" } else { "io.bloodline.Dock.Show" };
            return run("gdbus", &call.split(' ').chain([name]).collect::<Vec<_>>());
        }
        Desktop::Other => return super::open::open(None),
        _ => {}
    }
    #[cfg(target_os = "linux")]
    return hold::go(desktop, how);
    #[cfg(not(target_os = "linux"))]
    super::open::open(None)
}
fn run(program: &str, args: &[&str]) -> Result<()> {
    let out = Command::new(program).args(args).stdin(Stdio::null()).output().map_err(|e| format!("{program}: {e}"))?;
    if out.status.success() { Ok(()) } else { Err(format!("The desktop didn't take it. {}", String::from_utf8_lossy(&out.stderr).trim())) }
}
