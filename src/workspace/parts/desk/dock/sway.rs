//! Sway: the panel floats over the strip, on every workspace of that screen. Away, it waits in the scratchpad.
use super::hold::{Desk, Heard, Screen, drain};
use super::window;
use crate::paths::Result;
use serde_json::Value;
use std::env;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;

const COMMAND: u32 = 0;
const WORKSPACES: u32 = 1;
const SUBSCRIBE: u32 = 2;
const OUTPUTS: u32 = 3;
const TREE: u32 = 4;
const MAGIC: &[u8; 6] = b"i3-ipc";

pub struct Sway {
    calls: UnixStream,
    events: UnixStream,
    read: Vec<u8>,
    panel: String,
    /// The panel's window, and where it belongs.
    at: Option<(i64, [i64; 4])>,
    gap: i32,
}
fn send(link: &mut UnixStream, kind: u32, text: &str) -> Result<Value> {
    let say = |e: std::io::Error| format!("Sway didn't answer: {e}");
    link.write_all(&[MAGIC, &(text.len() as u32).to_ne_bytes()[..], &kind.to_ne_bytes()[..], text.as_bytes()].concat()).map_err(say)?;
    let mut head = [0; 14];
    link.read_exact(&mut head).map_err(say)?;
    let mut body = vec![0; u32::from_ne_bytes(head[6..10].try_into().unwrap()) as usize];
    link.read_exact(&mut body).map_err(say)?;
    serde_json::from_slice(&body).map_err(|e| e.to_string())
}
fn rect(of: &Value) -> [i64; 4] {
    ["x", "y", "width", "height"].map(|side| of["rect"][side].as_i64().unwrap_or(0))
}
/// All windows in a part of the tree.
fn windows<'a>(node: &'a Value, out: &mut Vec<&'a Value>) {
    if node["pid"].is_i64() {
        out.push(node)
    }
    for kind in ["nodes", "floating_nodes"] {
        node[kind].as_array().into_iter().flatten().for_each(|n| windows(n, out))
    }
}
impl Sway {
    pub fn new() -> Result<Sway> {
        let link = || UnixStream::connect(env::var_os("SWAYSOCK").unwrap_or_default()).map_err(|e| format!("Sway didn't answer: {e}"));
        let mut events = link()?;
        send(&mut events, SUBSCRIBE, r#"["window","binding","output"]"#)?;
        Ok(Sway { calls: link()?, events, read: vec![], panel: window()?, at: None, gap: 0 })
    }
    fn ask(&mut self, kind: u32) -> Result<Value> {
        send(&mut self.calls, kind, "")
    }
    fn act(&mut self, what: &str) -> Result<()> {
        let done = send(&mut self.calls, COMMAND, what)?;
        match done.as_array().into_iter().flatten().find(|d| d["success"] != true) {
            Some(no) => Err(format!("Sway didn't take it: {}", no["error"].as_str().unwrap_or(what))),
            None => Ok(()),
        }
    }
    fn is_panel(&self, window: &Value) -> bool {
        window["app_id"].as_str().is_some_and(|id| id.starts_with(&self.panel))
    }
}
impl Desk for Sway {
    fn screen(&mut self) -> Result<Screen> {
        let outputs = self.ask(OUTPUTS)?;
        let all = || outputs.as_array().into_iter().flatten();
        let on = all().find(|o| o["focused"] == true).or(all().find(|o| o["active"] == true)).ok_or("Sway has no screen.")?;
        let [name, make, model, serial] = ["name", "make", "model", "serial"].map(|k| on[k].as_str().unwrap_or_default());
        let known = [make, model, serial].iter().any(|part| !part.is_empty() && !part.eq_ignore_ascii_case("unknown"));
        let label = if known { format!("{make} {model} {serial}") } else { name.into() };
        let [left, _, width, _] = rect(on);
        let [x, ..] = self.space(name)?;
        self.gap = (x - left).clamp(0, 40) as i32;
        Ok(Screen { name: name.into(), label, width: width as i32 })
    }
    fn gap(&self) -> i32 {
        self.gap
    }
    fn show(&mut self, on: &Screen, wide: i32, strip: i32, called: bool) -> Result<bool> {
        let tree = self.ask(TREE)?;
        let outputs = tree["nodes"].as_array().into_iter().flatten();
        let mut found = None;
        let mut hidden = false;
        let mut others = vec![];
        for output in outputs {
            let mut all = vec![];
            windows(output, &mut all);
            for window in all {
                if self.is_panel(window) && window["name"] != "New Tab" {
                    // The newest one.
                    if window["id"].as_i64() > found {
                        others.extend(found.filter(|_| !hidden));
                        (found, hidden) = (window["id"].as_i64(), output["name"] == "__i3")
                    } else if output["name"] != "__i3" {
                        others.extend(window["id"].as_i64())
                    }
                }
                // Beside a window that fills the screen there is no room.
                if output["name"] == on.name && window["fullscreen_mode"] != 0 && window["visible"] == true {
                    self.act(&format!("[con_id={}] fullscreen disable", window["id"]))?
                }
            }
        }
        let Some(id) = found else { return Ok(false) };
        for other in others {
            self.act(&format!("[con_id={other}] move scratchpad"))?
        }
        let its = format!("[con_id={id}]");
        if hidden {
            self.act(&format!("{its} scratchpad show"))?
        }
        self.act(&format!("{its} floating enable, border pixel, sticky disable, move container to output \"{}\", sticky enable", on.name))?;
        let [x, y, width, height] = self.space(&on.name)?;
        let x = x + width + (strip - wide) as i64;
        self.act(&format!("{its} resize set {wide} px {height} px, move absolute position {x} px {y} px"))?;
        if called {
            self.act(&format!("{its} focus"))?
        }
        self.at = Some((id, [x, y, wide as i64, height]));
        Ok(true)
    }
    fn hide(&mut self) -> Result<()> {
        let Some((id, _)) = self.at else { return Ok(()) };
        self.act(&format!("[con_id={id}] move scratchpad"))
    }
    fn stands(&mut self) -> Result<bool> {
        let Some((id, was)) = self.at else { return Ok(true) };
        Ok(self.now(id)?.is_none_or(|now| now == was))
    }
    fn fd(&self) -> RawFd {
        self.events.as_raw_fd()
    }
    fn heard(&mut self) -> Result<Vec<Heard>> {
        drain(&self.events, &mut self.read)?;
        let mut heard = vec![];
        while self.read.len() >= 14 {
            let end = 14 + u32::from_ne_bytes(self.read[6..10].try_into().unwrap()) as usize;
            if self.read.len() < end {
                break;
            }
            let event: Value = serde_json::from_slice(&self.read[14..end]).unwrap_or_default();
            self.read.drain(..end);
            let window = &event["container"];
            match (self.at, event["change"].as_str().unwrap_or_default()) {
                (Some((id, _)), "close") if window["id"] == id => heard.push(Heard::Gone),
                // He made it a window among the others. Then it is one.
                (Some((id, _)), "floating") if window["id"] == id && window["type"] == "con" => heard.push(Heard::Gone),
                (at, "new" | "title") if self.is_panel(window) && at.is_none_or(|(id, _)| window["id"].as_i64() > Some(id)) => {
                    heard.push(Heard::Came)
                }
                _ => {}
            }
        }
        // Sway doesn't say when a window gets another size. But something else happens right after: a key, or the mouse moves on.
        if heard.is_empty()
            && let Some((id, was)) = self.at
            && let Some(now) = self.now(id)?
        {
            if (now[2] - was[2]).abs() > 1 {
                heard.push(Heard::Wide(now[2] as i32))
            } else if now != was {
                heard.push(Heard::Moved)
            }
        }
        Ok(heard)
    }
}
impl Sway {
    /// What his windows have of a screen, without bars, gaps and the strip.
    fn space(&mut self, screen: &str) -> Result<[i64; 4]> {
        let spaces = self.ask(WORKSPACES)?;
        let space = spaces.as_array().into_iter().flatten().find(|s| s["output"] == screen && s["visible"] == true);
        space.map(rect).ok_or("Sway has no workspace on that screen.".into())
    }
    fn now(&mut self, id: i64) -> Result<Option<[i64; 4]>> {
        let tree = self.ask(TREE)?;
        let mut all = vec![];
        windows(&tree, &mut all);
        Ok(all.into_iter().find(|w| w["id"] == id).map(rect))
    }
}
