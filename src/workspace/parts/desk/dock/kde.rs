//! KDE Plasma 6: KWin moves windows only for its own scripts. It takes one over D-Bus and forgets it when told, so nothing of ours
//! is installed in it. What a script has to say it calls out on D-Bus, and `busctl`, which is on every machine with systemd, hears it.
use super::hold::{Desk, Heard, Screen, drain};
use super::{run, runtime, window};
use crate::paths::Result;
use serde_json::{Value, json};
use std::fs;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};

const SCRIPT: &str = include_str!("../../../../../setup/kwin.js");
const NAME: &str = "bloodline";

pub struct Kde {
    monitor: Child,
    said: UnixStream,
    read: Vec<u8>,
    panel: String,
    /// The windows that stepped aside, for the way back.
    aside: Value,
}
fn call(what: &[&str]) -> Result<()> {
    run("busctl", &[&["--user", "--quiet", "call", "org.kde.KWin"], what].concat())
}
impl Kde {
    pub fn new() -> Result<Kde> {
        let (said, theirs) = UnixStream::pair().map_err(|e| e.to_string())?;
        let monitor = Command::new("busctl")
            .args(["--user", "--json=short", "monitor", "--match", "interface='io.bloodline.Dock'"])
            .stdin(Stdio::null())
            .stdout(OwnedFd::from(theirs))
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("busctl: {e}"))?;
        Ok(Kde { monitor, said, read: vec![], panel: window()?, aside: json!([]) })
    }
    fn script(&mut self, act: &str, more: Value) -> Result<()> {
        let file = runtime("bloodline-dock.js");
        let given = json!({ "act": act, "panel": self.panel, "aside": self.aside, "more": more });
        fs::write(&file, format!("const given = {given}\n{SCRIPT}")).map_err(|e| e.to_string())?;
        let at = ["/Scripting", "org.kde.kwin.Scripting"];
        let _ = call(&[at[0], at[1], "unloadScript", "s", NAME]);
        call(&[at[0], at[1], "loadScript", "ss", file.to_str().unwrap_or_default(), NAME])?;
        call(&[at[0], at[1], "start"])
    }
    fn events(&mut self) -> Result<Vec<Value>> {
        drain(&self.said, &mut self.read)?;
        let mut all = vec![];
        while let Some(end) = self.read.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.read.drain(..=end).collect();
            let call: Value = serde_json::from_slice(&line).unwrap_or_default();
            if let Some(said) = call["payload"]["data"][0].as_str().and_then(|text| serde_json::from_str::<Value>(text).ok()) {
                all.push(said)
            }
        }
        Ok(all)
    }
    /// The answer of a script that was just started.
    fn answer(&mut self, name: &str, tenths: u32) -> Result<Value> {
        for _ in 0..tenths {
            if let Some(said) = self.events()?.into_iter().find(|said| said[0] == name) {
                return Ok(said[1].clone());
            }
            let mut wait = libc::pollfd { fd: self.fd(), events: libc::POLLIN, revents: 0 };
            unsafe { libc::poll(&mut wait, 1, 100) };
        }
        Err("KWin didn't answer.".into())
    }
}
impl Drop for Kde {
    fn drop(&mut self) {
        let _ = call(&["/Scripting", "org.kde.kwin.Scripting", "unloadScript", "s", NAME]);
        let _ = fs::remove_file(runtime("bloodline-dock.js"));
        let _ = self.monitor.kill();
        let _ = self.monitor.wait();
    }
}
impl Desk for Kde {
    fn screen(&mut self) -> Result<Screen> {
        // Nothing says when busctl listens, so the first answers may go by unheard.
        let mut said = Err(String::new());
        for _ in 0..10 {
            self.script("screen", Value::Null)?;
            said = self.answer("screen", 2);
            if said.is_ok() {
                break;
            }
        }
        let said = said?;
        let text = |i: usize| said[i].as_str().unwrap_or_default().to_string();
        Ok(Screen { name: text(0), label: text(1), width: said[2].as_f64().unwrap_or(1920.0) as i32 })
    }
    fn show(&mut self, on: &Screen, wide: i32, strip: i32, called: bool) -> Result<bool> {
        self.script("show", json!({ "screen": on.name, "wide": wide, "strip": strip, "called": called }))?;
        let said = self.answer("shown", 50)?;
        if said["aside"].is_null() {
            return Ok(false);
        }
        self.aside = said["aside"].clone();
        Ok(true)
    }
    fn hide(&mut self) -> Result<()> {
        self.script("hide", Value::Null)?;
        self.answer("hidden", 50).map(|_| ())
    }
    /// The script sees to it.
    fn stands(&mut self) -> Result<bool> {
        Ok(true)
    }
    fn fd(&self) -> RawFd {
        self.said.as_raw_fd()
    }
    fn heard(&mut self) -> Result<Vec<Heard>> {
        let said = self.events()?;
        Ok(said
            .iter()
            .filter_map(|said| match said[0].as_str()? {
                "came" => Some(Heard::Came),
                "gone" => Some(Heard::Gone),
                "moved" => Some(Heard::Moved),
                "wide" => said[1].as_f64().map(|wide| Heard::Wide(wide as i32)),
                _ => None,
            })
            .collect())
    }
}
