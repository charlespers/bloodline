//! niri: windows that float can't stand in a strip, but its own setting `struts` leaves room that they can use. It goes into a file
//! in the folder of this session, which his settings load when it is there. Nothing floats on all workspaces, so the panel comes
//! along when he goes to another. There is no place for windows out of sight, so away it is closed, and Chrome opens it anew.
use super::hold::{Desk, Heard, Screen, drain};
use super::{room, window};
use crate::paths::Result;
use serde_json::{Value, json};
use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;

pub struct Niri {
    events: UnixStream,
    read: Vec<u8>,
    panel: String,
    at: Option<At>,
    /// Around his windows.
    gap: f64,
    /// Of his windows, once one has been seen.
    height: Option<f64>,
}
struct At {
    window: u64,
    screen: String,
    space: u64,
    wide: i64,
    /// It has been that wide. Before, any other width is from the way there and not his doing.
    settled: bool,
}
fn link() -> Result<UnixStream> {
    UnixStream::connect(env::var_os("NIRI_SOCKET").unwrap_or_default()).map_err(|e| format!("niri didn't answer: {e}"))
}
fn ask(what: Value) -> Result<Value> {
    let mut link = link()?;
    let mut line = String::new();
    writeln!(link, "{what}").and_then(|_| BufReader::new(link).read_line(&mut line)).map_err(|e| format!("niri didn't answer: {e}"))?;
    let mut said: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
    match said["Err"].as_str() {
        Some(e) => Err(format!("niri didn't take it: {e}")),
        None => Ok(said["Ok"].take()),
    }
}
fn act(what: Value) -> Result<()> {
    ask(json!({ "Action": what })).map(|_| ())
}
impl Niri {
    pub fn new() -> Result<Niri> {
        let mut events = link()?;
        writeln!(events, "\"EventStream\"").map_err(|e| e.to_string())?;
        Ok(Niri { events, read: vec![], panel: window()?, at: None, gap: 0.0, height: None })
    }
    fn windows(&self) -> Result<Vec<Value>> {
        Ok(ask(json!("Windows"))?["Windows"].as_array().cloned().unwrap_or_default())
    }
    fn is_panel(&self, window: &Value) -> bool {
        window["app_id"].as_str().is_some_and(|id| id.starts_with(&self.panel)) && window["title"] != "New Tab"
    }
}
impl Drop for Niri {
    fn drop(&mut self) {
        if fs::remove_file(room()).is_ok() {
            let _ = act(json!({ "LoadConfigFile": {} }));
        }
    }
}
/// The workspace in front on a screen.
fn space(screen: &str) -> Result<u64> {
    let all = ask(json!("Workspaces"))?;
    let on = all["Workspaces"].as_array().into_iter().flatten().find(|s| s["output"] == screen && s["is_active"] == true);
    on.and_then(|s| s["id"].as_u64()).ok_or("niri has no workspace on that screen.".into())
}
impl Desk for Niri {
    fn screen(&mut self) -> Result<Screen> {
        let on = ask(json!("FocusedOutput"))?["FocusedOutput"].take();
        let [name, make, model, serial] = ["name", "make", "model", "serial"].map(|k| on[k].as_str().unwrap_or_default());
        if name.is_empty() {
            return Err("niri has no screen.".into());
        }
        // It doesn't say how wide his gaps are, but where his windows stand. A bar is at one of the two ends at most.
        let windows = self.windows()?;
        let tiles = windows.iter().filter(|w| w["is_floating"] == false).filter_map(|w| {
            let y = w["layout"]["tile_pos_in_workspace_view"][1].as_f64()?;
            Some((y, y + w["layout"]["tile_size"][1].as_f64()?))
        });
        if let Some((top, end)) = tiles.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))) {
            self.gap = top.min(on["logical"]["height"].as_f64().unwrap_or(end) - end).clamp(0.0, 64.0);
            self.height = Some(end - top)
        }
        let label = if serial.is_empty() { name.into() } else { format!("{make} {model} {serial}") };
        Ok(Screen { name: name.into(), label, width: on["logical"]["width"].as_i64().unwrap_or(1920) as i32 })
    }
    fn room(&mut self, on: &Screen, wide: i32) -> Option<Result<()>> {
        let text =
            format!("output {} {{\n    layout {{\n        struts {{ right {}; }}\n    }}\n}}\n", json!(on.name), wide + self.gap as i32);
        if fs::read_to_string(room()).is_ok_and(|had| had == text) {
            return Some(Ok(()));
        }
        let next = room().with_extension("new");
        let put = fs::write(&next, text).and_then(|_| fs::rename(next, room())).map_err(|e| e.to_string());
        Some(put.and_then(|_| act(json!({ "LoadConfigFile": {} }))))
    }
    fn show(&mut self, on: &Screen, wide: i32, _: i32, called: bool) -> Result<bool> {
        let windows = self.windows()?;
        let mut all: Vec<u64> = windows.iter().filter(|w| self.is_panel(w)).filter_map(|w| w["id"].as_u64()).collect();
        all.sort();
        // The newest one.
        let Some(id) = all.pop() else { return Ok(false) };
        for other in all {
            act(json!({ "CloseWindow": { "id": other } }))?
        }
        let space = space(&on.name)?;
        act(json!({ "MoveWindowToFloating": { "id": id } }))?;
        act(json!({ "MoveWindowToWorkspace": { "window_id": id, "reference": { "Id": space }, "focus": false } }))?;
        act(json!({ "SetWindowWidth": { "id": id, "change": { "SetFixed": wide } } }))?;
        let height = self.height.map_or(json!({ "SetProportion": 100.0 }), |h| json!({ "SetFixed": h.round() as i32 }));
        act(json!({ "SetWindowHeight": { "id": id, "change": height } }))?;
        act(
            json!({ "MoveFloatingWindow": { "id": id, "x": { "SetFixed": (on.width - wide) as f64 - self.gap }, "y": { "SetFixed": self.gap } } }),
        )?;
        if called {
            act(json!({ "FocusWindow": { "id": id } }))?
        }
        self.at = Some(At { window: id, screen: on.name.clone(), space, wide: wide as i64, settled: false });
        Ok(true)
    }
    fn hide(&mut self) -> Result<()> {
        self.at.as_ref().map_or(Ok(()), |at| act(json!({ "CloseWindow": { "id": at.window } })))
    }
    fn stands(&mut self) -> Result<bool> {
        let Some(at) = &self.at else { return Ok(true) };
        let windows = self.windows()?;
        let panel = windows.iter().find(|w| w["id"] == at.window);
        Ok(panel.is_none_or(|w| w["layout"]["window_size"][0] == at.wide))
    }
    fn fd(&self) -> RawFd {
        self.events.as_raw_fd()
    }
    fn heard(&mut self) -> Result<Vec<Heard>> {
        drain(&self.events, &mut self.read)?;
        let mut heard = vec![];
        while let Some(end) = self.read.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.read.drain(..=end).collect();
            let event: Value = serde_json::from_slice(&line).unwrap_or_default();
            let Some(at) = &mut self.at else {
                if self.is_panel(&event["WindowOpenedOrChanged"]["window"]) {
                    heard.push(Heard::Came)
                }
                continue;
            };
            if event["WindowClosed"]["id"] == at.window {
                heard.push(Heard::Gone)
            }
            let changed = &event["WindowOpenedOrChanged"]["window"];
            // He made it one among the others. This may be word from before it floated, so look.
            if changed["id"] == at.window && changed["is_floating"] == false {
                let now = ask(json!("Windows"))?;
                if now["Windows"].as_array().into_iter().flatten().any(|w| w["id"] == at.window && w["is_floating"] == false) {
                    heard.push(Heard::Gone)
                }
            }
            let panel = changed["app_id"].as_str().is_some_and(|id| id.starts_with(&self.panel));
            if panel && changed["title"] != "New Tab" && changed["id"].as_u64() > Some(at.window) {
                heard.push(Heard::Came)
            }
            for change in event["WindowLayoutsChanged"]["changes"].as_array().into_iter().flatten() {
                if change[0] == at.window
                    && let Some(wide) = change[1]["window_size"][0].as_i64()
                {
                    at.settled |= wide == at.wide;
                    if at.settled && wide != at.wide {
                        heard.push(Heard::Wide(wide as i32))
                    }
                }
            }
            if !event["WorkspaceActivated"].is_null() && space(&at.screen).is_ok_and(|now| now != at.space) {
                heard.push(Heard::Moved)
            }
            if !event["WorkspacesChanged"].is_null() && space(&at.screen).is_err() {
                return Err("The screen with the panel is gone.".into());
            }
        }
        Ok(heard)
    }
}
