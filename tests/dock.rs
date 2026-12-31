//! `bloodline dock` on a real Sway without a screen. A terminal that says it is the panel stands in for Chrome's window.
#![cfg(target_os = "linux")]
#[macro_use]
mod common;
use common::Home;
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

const ID: &str = "abcdefghijklmnopabcdefghijklmnop";
struct Sway {
    h: Home,
    run: PathBuf,
    sway: Child,
}
impl Sway {
    /// None where there is no Sway, or no terminal to stand in.
    fn new() -> Option<Sway> {
        for program in ["sway", "swaymsg", "foot"] {
            Command::new(program).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().ok()?;
        }
        let h = Home::new(json!({}));
        let run = h.dir.join("run");
        for dir in ["run", "bin", "machine/usr/share/bloodline"] {
            fs::create_dir_all(h.dir.join(dir)).unwrap()
        }
        fs::set_permissions(&run, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(h.dir.join("machine/usr/share/bloodline/id"), ID).unwrap();
        fs::write(h.dir.join("sway"), "gaps inner 10\ndefault_border none\noutput * mode 1920x1080\n").unwrap();
        let chrome = h.dir.join("bin/google-chrome-stable");
        fs::write(&chrome, format!("#!/bin/sh\nexec foot --app-id=chrome-{ID}__task.html-Default --title=Tasks\n")).unwrap();
        fs::set_permissions(chrome, fs::Permissions::from_mode(0o755)).unwrap();
        let mut start = Command::new("sway");
        start.arg("-c").arg(h.dir.join("sway")).env("XDG_RUNTIME_DIR", &run).env("SWAYSOCK", run.join("sway"));
        start
            .env("WLR_BACKENDS", "headless")
            .env("WLR_RENDERER", "pixman")
            .env("WLR_LIBINPUT_NO_DEVICES", "1")
            .env("WLR_HEADLESS_OUTPUTS", "2");
        let sway = start.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        let s = Sway { h, run, sway };
        s.until("Sway is up", |_| !s.message(&["-t", "get_version"]).is_null());
        s.message(&["focus output HEADLESS-1"]);
        Some(s)
    }
    fn within(&self, mut command: Command) -> Command {
        let path = format!("{}:{}", self.h.dir.join("bin").display(), std::env::var("PATH").unwrap());
        command
            .env("XDG_RUNTIME_DIR", &self.run)
            .env("SWAYSOCK", self.run.join("sway"))
            .env("WAYLAND_DISPLAY", "wayland-1")
            .env("PATH", path);
        command.env("BLOODLINE_ROOT", self.h.dir.join("machine")).env("XDG_CONFIG_HOME", self.h.dir.join("config"));
        command.env_remove("NIRI_SOCKET").stdin(Stdio::null()).stderr(Stdio::null());
        command
    }
    fn message(&self, args: &[&str]) -> Value {
        let mut say = self.within(Command::new("swaymsg"));
        serde_json::from_slice(&say.arg("-r").args(args).output().unwrap().stdout).unwrap_or_default()
    }
    /// His key.
    fn press(&self) -> Child {
        self.within(self.h.command(&["dock"])).stdout(Stdio::null()).spawn().unwrap()
    }
    /// Name, x, width of each window that shows, from the left.
    fn seen(&self) -> Vec<(String, i64, i64)> {
        fn walk(node: &Value, out: &mut Vec<(String, i64, i64)>) {
            if node["visible"] == true {
                let name = if node["app_id"].as_str().unwrap().starts_with("chrome-") { "panel" } else { "his" };
                out.push((name.into(), node["rect"]["x"].as_i64().unwrap(), node["rect"]["width"].as_i64().unwrap()))
            }
            for kind in ["nodes", "floating_nodes"] {
                node[kind].as_array().into_iter().flatten().for_each(|n| walk(n, out))
            }
        }
        let mut all = vec![];
        walk(&self.message(&["-t", "get_tree"]), &mut all);
        all.sort_by_key(|w| w.1);
        all
    }
    fn until(&self, what: &str, is: impl Fn(&Sway) -> bool) {
        let start = Instant::now();
        while !is(self) {
            assert!(start.elapsed() < Duration::from_secs(20), "{what}: {:?}", self.seen());
            sleep(Duration::from_millis(30));
        }
    }
    fn stands(&self, windows: &[(&str, i64, i64)]) {
        let want: Vec<_> = windows.iter().map(|(name, x, width)| (name.to_string(), *x, *width)).collect();
        self.until(&format!("{want:?}"), |s| s.seen() == want);
    }
}
impl Drop for Sway {
    fn drop(&mut self) {
        let _ = self.sway.kill();
        let _ = self.sway.wait();
    }
}

#[test]
fn the_panel_stands_beside_his_windows_and_gives_the_room_back() {
    let Some(s) = Sway::new() else { return };
    let mut his = s.within(Command::new("foot")).spawn().unwrap();
    let alone: &[_] = &[("his", 10, 1900)];
    let beside: &[_] = &[("his", 10, 1410), ("panel", 1430, 480)];
    s.stands(alone);
    let mut first = s.press();
    s.stands(beside);
    // The second call is for the first, and ends at once.
    assert!(s.press().wait().unwrap().success());
    s.stands(alone);
    assert!(first.wait().unwrap().success());

    // He makes it wider. His windows follow, and it is as wide the next time.
    let mut again = s.press();
    s.stands(beside);
    sleep(Duration::from_millis(1200)); // what happens while a window opens is Chrome's doing, not his
    s.message(&["[title=Tasks] resize set width 600 px"]);
    s.message(&["[app_id=foot] focus"]);
    let wider: &[_] = &[("his", 10, 1290), ("panel", 1310, 600)];
    s.stands(wider);
    has!(fs::read_to_string(s.h.dir.join("dock")).unwrap(), "600 HEADLESS-1");

    // However the process ends, the room is his again. The next press takes the panel back.
    again.kill().unwrap();
    again.wait().unwrap();
    s.until("the room is free", |s| s.seen().contains(&("his".into(), 10, 1900)));
    let mut last = s.press();
    s.stands(wider);
    // The cursor comes last. Before that a change of the screen would be undone by it.
    s.until("the panel has the cursor", |s| s.message(&["[title=Tasks con_id=__focused__] nop"])[0]["success"] == true);
    // He goes to the other screen and wants it there. That one has a width of its own.
    s.message(&["focus output HEADLESS-2"]);
    s.press().wait().unwrap();
    s.stands(&[("his", 10, 1900), ("panel", 3350, 480)]);
    s.message(&["[title=Tasks] kill"]);
    s.stands(alone);
    assert!(last.wait().unwrap().success(), "without a panel nothing stays behind");
    let _ = his.kill();
    let _ = his.wait();
}
