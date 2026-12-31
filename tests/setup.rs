//! Setup, doctor and the desktop, on a machine made up for the test: nothing here touches the real one.
#![cfg(target_os = "linux")]
#[macro_use]
mod common;
use common::{Home, pause};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{env, fs};

struct Desk {
    h: Home,
    root: PathBuf,
}
const HYPRLAND: &str = "-- mine\nrequire(\"hypr.bindings\")";
impl Desk {
    fn new() -> Desk {
        let h = Home::new(json!({}));
        let root = h.dir.join("machine");
        let d = Desk { h, root };
        for dir in ["home/.config/hypr", "home/.config/omarchy", "bin", "run"] {
            fs::create_dir_all(d.root.join(dir)).unwrap()
        }
        fs::write(d.config("hypr/hyprland.lua"), HYPRLAND).unwrap();
        fs::write(
            d.config("omarchy/shell.json"),
            json!({ "version": 1, "bar": { "layout": { "right": [{ "id": "omarchy.audio" }] } } }).to_string(),
        )
        .unwrap();
        // They stand in for Omarchy's own, which put the plugin into the bar's file and take it out.
        d.program("hyprctl", "echo \"$@\" >> \"$BLOODLINE_ROOT/hyprctl\"; case \"$*\" in '-j binds') cat \"$BLOODLINE_ROOT/binds\" 2>/dev/null || echo '[]';; esac");
        d.program("omarchy-shell", "exit 0");
        d.program("omarchy-cmd-default-browser", "echo google-chrome.desktop");
        d.program("omarchy-launch-browser", "echo \"$@\" > \"$BLOODLINE_ROOT/browser\"");
        let edit = |what: &str| {
            format!("f=\"$XDG_CONFIG_HOME/omarchy/shell.json\"; new=$(jq -c --arg id \"$1\" '{what}' \"$f\") && echo \"$new\" > \"$f\"")
        };
        d.program("omarchy-plugin-enable", &edit(".bar.layout.right += [{id: $id}]"));
        d.program("omarchy-plugin-disable", &edit(".bar.layout.right |= map(select(.id != $id))"));
        d
    }
    fn program(&self, name: &str, script: &str) {
        let path = self.root.join("bin").join(name);
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fn config(&self, name: &str) -> PathBuf {
        self.root.join("home/.config").join(name)
    }
    fn command(&self, args: &[&str]) -> Command {
        let mut command = self.h.command(args);
        command
            .env("BLOODLINE_ROOT", &self.root)
            .env("HOME", self.root.join("home"))
            .env("XDG_CONFIG_HOME", self.root.join("home/.config"))
            .env("XDG_RUNTIME_DIR", self.root.join("run"))
            // Not the desktop of whoever runs the tests.
            .env("XDG_CURRENT_DESKTOP", "Hyprland")
            .env_remove("XDG_SESSION_TYPE")
            .env_remove("SWAYSOCK")
            .env_remove("NIRI_SOCKET")
            .env(
                "PATH",
                format!("{}:{}:{}/.local/bin", self.root.join("bin").display(), env::var("PATH").unwrap(), env::var("HOME").unwrap()),
            );
        command
    }
    /// What it said, and whether it went well.
    fn run(&self, args: &[&str]) -> (String, bool) {
        let out = self.command(args).stdin(Stdio::null()).output().unwrap();
        (String::from_utf8([out.stdout, out.stderr].concat()).unwrap(), out.status.success())
    }
    fn good(&self, args: &[&str]) -> String {
        let (said, good) = self.run(args);
        assert!(good, "{args:?}: {said}");
        said
    }
    /// Every file of the machine and what is in it, without what the stand-ins and the daemon write.
    fn files(&self) -> BTreeMap<String, Vec<u8>> {
        fn walk(dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
            for path in fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()) {
                if path.is_dir() {
                    walk(&path, out)
                } else {
                    drop(out.insert(path.display().to_string(), fs::read(&path).unwrap_or_default()))
                }
            }
        }
        let mut all = BTreeMap::new();
        walk(&self.root, &mut all);
        all.retain(|name, _| !name.ends_with("/hyprctl"));
        all
    }
    fn id(&self) -> String {
        fs::read_to_string(self.root.join("usr/share/bloodline/id")).unwrap()
    }
}

#[test]
fn setup_twice_changes_nothing_and_remove_gives_the_machine_back_as_it_was() {
    let d = Desk::new();
    let before = d.files();
    has!(d.good(&["setup", "--plan"]), "to do   panel", "Nothing was changed");
    assert_eq!(d.files(), before, "a plan changes nothing");
    d.good(&["setup", "--yes"]);
    let after = d.files();
    let main = fs::read_to_string(d.config("hypr/hyprland.lua")).unwrap();
    assert_eq!(main, format!("{HYPRLAND}\npcall(require, \"hypr.bloodline\") -- bloodline setup"));
    assert_eq!(fs::read_to_string(d.h.dir.join("copies/hyprland.lua")).unwrap(), HYPRLAND, "his is kept first");
    has!(fs::read_to_string(d.config("hypr/bloodline.lua")).unwrap(), "SUPER + B", d.id());
    has!(d.good(&["setup", "--yes"]), "Everything is in place");
    assert_eq!(d.files(), after);
    d.good(&["setup", "--remove"]);
    let left = d.files();
    assert_eq!(left.keys().collect::<Vec<_>>(), before.keys().collect::<Vec<_>>());
    for (name, was) in before {
        let json = |data: &[u8]| serde_json::from_slice::<Value>(data).ok();
        assert!(left[&name] == was || json(&was).is_some() && json(&left[&name]) == json(&was), "{name}")
    }
}
#[test]
fn chrome_gets_a_signed_panel_and_only_our_policy() {
    let d = Desk::new();
    let strict = format!("umask 077; exec {} setup --yes", env!("CARGO_BIN_EXE_bloodline"));
    let mut shell = Command::new("sh");
    shell.args(["-c", &strict]).env_clear().envs(d.command(&[]).get_envs().filter_map(|(k, v)| Some((k, v?))));
    assert!(shell.stdin(Stdio::null()).output().unwrap().status.success());
    for path in ["usr/share/bloodline/panel", "etc/opt/chrome/policies/managed"] {
        assert_eq!(d.root.join(path).metadata().unwrap().permissions().mode() & 0o777, 0o755, "Chrome can read {path}");
    }
    let rules = d.root.join("usr/share/bloodline/panel/rules");
    assert!(rules.join("noise.json").is_file() && !rules.join("make.mjs").exists());
    let policy: Value = serde_json::from_slice(&fs::read(d.root.join("etc/opt/chrome/policies/managed/bloodline.json")).unwrap()).unwrap();
    let list = d.root.join("usr/share/bloodline/updates.xml");
    assert_eq!(policy, json!({ "ExtensionInstallForcelist": [format!("{};file://{}", d.id(), list.display())] }));
    let key = d.root.join("etc/bloodline/panel.pem");
    assert_eq!(key.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    // What Chrome checks: the id is that of the key, and the package is signed with it.
    let list = fs::read_to_string(list).unwrap();
    let crx = fs::read(list.split("codebase='file://").nth(1).unwrap().split('\'').next().unwrap()).unwrap();
    assert_eq!(&crx[..8], b"Cr24\x03\0\0\0");
    let header = u32::from_le_bytes(crx[8..12].try_into().unwrap()) as usize;
    assert_eq!(&crx[12 + header..16 + header], b"PK\x03\x04");
    let zip = d.root.join("panel.zip");
    fs::write(&zip, &crx[12 + header..]).unwrap();
    let out = Command::new("python3")
        .args([
            "-c",
            "import sys,zipfile; z=zipfile.ZipFile(sys.argv[1]); assert z.testzip() is None; print(z.read('manifest.json').decode())",
        ])
        .arg(&zip)
        .output()
        .unwrap();
    let manifest: Value = serde_json::from_slice(&out.stdout).expect("the zip is whole");
    assert!(manifest["update_url"].as_str().unwrap().ends_with("/updates.xml") && manifest.get("key").is_none());
    assert_eq!(manifest["commands"]["_execute_action"]["suggested_key"]["default"], "Alt+B");
    assert_eq!(manifest["commands"]["find"]["suggested_key"]["default"], "Alt+K");
}
#[test]
fn a_changed_panel_gets_a_higher_version_and_keeps_its_id() {
    let d = Desk::new();
    d.good(&["setup", "--yes"]);
    let id = d.id();
    let version = || {
        let manifest: Value = serde_json::from_slice(&fs::read(d.root.join("usr/share/bloodline/panel/manifest.json")).unwrap()).unwrap();
        manifest["version"].as_str().unwrap().split('.').map(|n| n.parse().unwrap()).collect::<Vec<u32>>()
    };
    let first = version();
    fs::write(d.root.join("usr/share/bloodline/panel/task.html"), "from an older bloodline").unwrap();
    has!(d.run(&["doctor"]).0, "FAIL panel: The panel is from another version of bloodline. Repair it with: bloodline setup");
    d.good(&["setup", "--yes"]);
    assert!(version() > first, "Chrome takes only a higher one");
    assert_eq!(d.id(), id);
    let packages = fs::read_dir(d.root.join("usr/share/bloodline"))
        .unwrap()
        .filter(|f| f.as_ref().unwrap().path().extension().is_some_and(|e| e == "crx"));
    assert_eq!(packages.count(), 1);
}
#[test]
fn what_he_changed_is_left_alone() {
    let d = Desk::new();
    d.good(&["setup", "--yes"]);
    let ours = d.config("hypr/bloodline.lua");
    let his = fs::read_to_string(&ours).unwrap().replace("SUPER + B", "SUPER + Y");
    fs::write(&ours, &his).unwrap();
    d.good(&["setup", "--yes"]);
    d.run(&["doctor", "--fix"]);
    assert_eq!(fs::read_to_string(&ours).unwrap(), his);
}
#[test]
fn one_step_that_fails_does_not_keep_the_others_from_being_done() {
    let d = Desk::new();
    d.program("omarchy-plugin-enable", "exit 1");
    let (said, good) = d.run(&["setup", "--yes"]);
    assert!(!good);
    has!(
        said,
        "Did key",
        "Could not do bar: Omarchy didn't take the plugin into the bar. Try: omarchy plugin enable bloodline.tasks",
        "Did links"
    );
}
#[test]
fn a_key_that_is_taken_is_not_taken_from_him() {
    let d = Desk::new();
    fs::write(
        d.root.join("binds"),
        json!([{ "modmask": 64, "key": "b", "description": "Books" }, { "modmask": 65, "key": "Y" }]).to_string(),
    )
    .unwrap();
    has!(d.good(&["setup", "--plan"]), "Super+Y");
}
#[test]
fn a_linked_configuration_stays_a_link() {
    let d = Desk::new();
    let (main, real) = (d.config("hypr/hyprland.lua"), d.root.join("dotfiles.lua"));
    fs::rename(&main, &real).unwrap();
    std::os::unix::fs::symlink(&real, &main).unwrap();
    d.good(&["setup", "--yes"]);
    assert!(main.is_symlink());
    has!(fs::read_to_string(real).unwrap(), "bloodline setup");
}
#[test]
fn doctor_names_what_is_broken_and_repairs_it() {
    let d = Desk::new();
    let (said, good) = d.run(&["doctor"]);
    assert!(good, "a machine without the panel isn't broken: {said}");
    d.good(&["setup", "--yes"]);
    fs::write(d.root.join("binds"), json!([{ "modmask": 64, "key": "B", "description": "Bloodline" }]).to_string()).unwrap();
    has!(d.good(&["doctor"]), "ok   answer", "press Alt+B there.", "press Alt+K there.");
    fs::remove_file(d.config("google-chrome/NativeMessagingHosts/io.bloodline.json")).unwrap();
    fs::remove_file(d.config("hypr/bloodline.lua")).unwrap();
    let (said, good) = d.run(&["doctor"]);
    assert!(!good);
    has!(said, "FAIL link: Chrome can't start bloodline for the panel. Repair it with: bloodline doctor --fix", "FAIL key", "FAIL answer");
    has!(d.good(&["doctor", "--fix"]), "Repaired link", "Repaired key", "ok   answer");
    // Two lists of extensions, of which Chrome would read one and say nothing.
    fs::write(d.root.join("etc/opt/chrome/policies/managed/other.json"), r#"{"ExtensionInstallForcelist":["x;y"]}"#).unwrap();
    has!(d.run(&["doctor"]).0, "other.json lists extensions too");
}
#[test]
fn an_update_ends_the_old_program_or_says_that_it_goes_on() {
    let d = Desk::new();
    d.good(&["setup", "--yes"]);
    let old = d.root.join("bin/earlier");
    let pid = || d.h.status()["pid"].as_u64().unwrap();
    // The daemon of an earlier program, in whose place this one was put.
    let earlier = |code: &str| {
        d.good(&["stop", "--force"]);
        let _ = fs::remove_file(&old); // The one that is just ending can still use it.
        fs::copy(env!("CARGO_BIN_EXE_bloodline"), &old).unwrap();
        let mut command = Command::new(&old);
        command.args(["run", code, "--background"]).env_clear().envs(d.command(&[]).get_envs().filter_map(|(k, v)| Some((k, v?))));
        // Another test that starts a program just now can still hold the copy open for writing.
        let out = common::until("a copy that is closed", || command.output().ok());
        assert!(out.status.success());
        pid()
    };
    let was = earlier("for (;;) await new Promise(done => setTimeout(done, 500))");
    let says = "still runs, because something is open";
    has!(d.good(&["setup", "--yes"]), says, "bloodline stop --force");
    has!(d.run(&["doctor"]).0, says);
    assert_eq!(pid(), was, "his work goes on");
    let was = earlier("1");
    assert!(!d.good(&["setup", "--yes"]).contains(says));
    d.good(&["ws", "desk.state"]);
    assert_ne!(pid(), was, "nothing was open, so the new one is there at once");
    assert!(!d.run(&["doctor"]).0.contains(says));
}
#[test]
fn hyprland_can_read_our_file() {
    let Some(lua) = ["lua", "lua5.4", "luajit"].iter().find(|l| Command::new(l).arg("-v").output().is_ok()) else { return };
    let d = Desk::new();
    d.good(&["setup", "--yes"]);
    // Hyprland as our file sees it: what it asks for is written down, and a move is done.
    let script = r#"
        local on, later, keys, rules, space = {}, {}, {}, {}, { id = 3, name = "3", monitor = { x = 0, y = 0, id = 0, name = "big", width = 1920, height = 1200, scale = 1, reserved = { top = 26, right = 0, bottom = 0, left = 0 } } }
        local windows, ran = {}, nil
        local function find(name) for _, w in ipairs(windows) do if "address:" .. w.address == name then return w end end end
        local act = {
          move = function(o) return function() local w = find(o.window)
            if o.workspace == 3 then w.workspace = space elseif o.workspace then w.workspace = { id = -98, name = o.workspace, special = true } else w.at = { x = o.x, y = o.y } end end end,
          resize = function(o) return function() find(o.window).size = { x = o.x, y = o.y } end end,
          float = function(o) return function() find(o.window).floating = true end end,
          fullscreen = function(o) return function() assert(o.action == "unset"); find(o.window).fullscreen = 0 end end,
          close = function(o) return function() for i, w in ipairs(windows) do if w == find(o.window) then table.remove(windows, i) break end end end end,
        }
        hl = {
          on = function(event, f) local had = on[event]; on[event] = function(...) if had then had(...) end; f(...) end end, timer = function(f) table.insert(later, f) end, dispatch = function(f) f() end,
          bind = function(k, f) keys[k] = f end, exec_cmd = function(c) ran = c end,
          get_windows = function() return windows end, get_active_monitor = function() return { active_workspace = space } end,
          get_active_window = function() for _, w in ipairs(windows) do if w.focus_history_id == 0 then return w end end end,
          get_config = function(name) return ({ ["general.gaps_out"] = { top = 10, right = 10, bottom = 10, left = 10 }, ["general.gaps_in"] = 5, ["general.border_size"] = 2 })[name] end,
          workspace_rule = function(r) r.set_enabled = function(r, yes) r.off = not yes end; table.insert(rules, r); return r end,
          dsp = { group = {
            toggle = function(o) return function() local w = find(o.window); w.group = { locked = false, members = { w } }
              w.group.add = function(g, new) assert(not g.locked); new.group = g; table.insert(g.members, new) end end end,
            lock = function(o) return function() local g = find(o.window).group; g.locked = not g.locked end end,
          }, window = act, focus = function(o) return function() for _, w in ipairs(windows) do w.focus_history_id = w.focus_history_id + 1 end; find(o.window).focus_history_id = 0 end end,
            send_shortcut = function(o) return function() assert(find(o.window).focus_history_id == 0); sent = o.mods .. o.key end end },
        }
        o = { bind = function(k, d, f) print(k, d); keys[k] = f end, window = function(m, r) print(m, r.float) end }
        dofile(arg[1])
        local function wait() while #later > 0 do table.remove(later, 1)() end end
        wait()
        keys["SUPER + B"]()
        print("ran " .. ran)
        local his = { address = "1", class = "foot", title = "", workspace = space, focus_history_id = 0, fullscreen = 2, floating = false, at = { x = 0, y = 0 }, size = { x = 1920, y = 1200 } }
        local panel = { address = "2", class = "chrome-" .. arg[2] .. "__task.html-Default", title = "Tasks", workspace = { id = -98, name = "special:bloodline", special = true }, focus_history_id = 1, fullscreen = 0, floating = true, at = { x = 0, y = 0 }, size = { x = 480, y = 720 } }
        local loose = { address = "3", class = "mail", title = "", workspace = space, focus_history_id = 2, fullscreen = 0, floating = true, at = { x = 900, y = 100 }, size = { x = 900, y = 600 } }
        windows = { his, panel, loose }
        local function side(what)
          wait()
          local rule = rules[#rules]
          print(what .. " beside", loose.at.x, loose.size.x)
          print(what, panel.workspace.name, panel.at.x, panel.at.y, panel.size.x, panel.size.y, rule.workspace, rule.gaps_out.right, rule.off and "off" or "on")
        end
        keys["SUPER + B"](); side("shown")
        assert(his.fullscreen == 0 and panel.focus_history_id == 0)
        keys["SUPER + LEFT"](); assert(his.focus_history_id == 0)
        panel.size.x = 400
        keys["mouse:273"](); side("dragged")
        hl.dispatch(hl.dsp.focus({ window = "address:2" }))
        keys["SUPER + B"](); side("away"); assert(his.focus_history_id == 0)
        on["workspace.special_active"]({ name = "special:bloodline" }); side("asked")
        -- Links: beside a window that filled the screen, then all in one tile, which nothing else gets into.
        his.fullscreen = 2
        local function link(name, where)
          local w = { address = name, class = "chrome-" .. arg[2] .. "__little.html-Default", title = name, workspace = where or space, focus_history_id = 9, fullscreen = 0, floating = false }
          table.insert(windows, w); on["window.open"](w); wait()
          return w
        end
        local first = link("11"); assert(his.fullscreen == 0 and not first.group)
        local second, third = link("12"), link("13")
        assert(first.group == second.group and second.group == third.group and #first.group.members == 3 and first.group.locked)
        assert(third.focus_history_id == 0 and not his.group and not panel.group)
        assert(not link("14", { id = 4, name = "4" }).group)
        space.monitor.name, space.monitor.width, space.monitor.height = "small", 1280, 800
        on["monitor.layout_changed"](); side("small")
        -- Chrome passes its keys on only in windows with tabs. The third link has the keyboard.
        keys["ALT + B"](); wait(); assert(panel.workspace.special)
        keys["ALT + B"](); wait(); assert(panel.workspace == space and panel.focus_history_id == 0)
        keys["ALT + B"](); wait(); assert(panel.workspace.special and third.focus_history_id == 0)
        keys["ALT + K"](); wait(); assert(panel.workspace == space and sent == "CTRLK")
        keys["ALT + B"](); wait(); hl.dispatch(hl.dsp.focus({ window = "address:1" })); sent = nil
        keys["ALT + B"](); keys["ALT + K"](); wait(); assert(panel.workspace.special and not sent)
        -- An update left an empty tab in the hidden window: it goes, and the new window has the keyboard.
        panel.title, ran = "New Tab", nil
        keys["SUPER + B"](); wait(); assert(ran and not find("address:2"))
        local new = { address = "5", class = panel.class, title = "", workspace = space, focus_history_id = 9, fullscreen = 0, floating = true }
        table.insert(windows, new); on["window.open"](new); wait(); assert(new.focus_history_id == 0)"#;
    fs::write(d.root.join("try.lua"), script).unwrap();
    let out = Command::new(lua).arg(d.root.join("try.lua")).arg(d.config("hypr/bloodline.lua")).arg(d.id()).output().unwrap();
    let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    let id = d.id();
    has!(said, format!("^chrome-{id}__.*$\ttrue"), "SUPER + B\tBloodline");
    has!(said, format!("ran {} open", env!("CARGO_BIN_EXE_bloodline")));
    assert!(out.status.success(), "{said}");
    has!(
        said,
        "shown\t3\t1428\t38\t480\t1150\tr[3-3]\t504\ton",
        "dragged\t3\t1508\t38\t400\t1150\tr[3-3]\t424\ton",
        "away\tspecial:bloodline\t1508\t38\t400\t1150\tr[3-3]\t424\toff"
    );
    has!(said, "shown beside\t514\t900", "dragged beside\t594\t900", "away beside\t900\t900");
    has!(said, "small\t3\t908\t38\t360\t750\tr[3-3]\t384\ton");
    has!(said, format!("^chrome-{id}__little\\.html.*$\tfalse"));
    has!(said, "asked\t3\t1508\t38\t400\t1150\tr[3-3]\t424\ton");
}

#[test]
fn a_file_of_ours_that_was_cut_off_stops_nothing() {
    let Some(lua) = ["lua", "lua5.4", "luajit"].iter().find(|l| Command::new(l).arg("-v").output().is_ok()) else { return };
    let d = Desk::new();
    d.good(&["setup", "--yes"]);
    // His file goes on after our line, however much of ours is there. What is missing of Hyprland is an error too.
    let script = r#"
        local whole = io.open(arg[1]):read("a")
        local cut = arg[1] .. ".cut"
        for length = 0, #whole, 7 do
          local file = io.open(cut, "w") file:write(whole:sub(1, length)) file:close()
          pcall(dofile, cut)
        end
        print("his settings go on")"#;
    fs::write(d.root.join("cut.lua"), script).unwrap();
    let out = Command::new("timeout").arg("20").arg(lua).arg(d.root.join("cut.lua")).arg(d.config("hypr/bloodline.lua")).output().unwrap();
    has!(String::from_utf8([out.stdout, out.stderr].concat()).unwrap(), "his settings go on");
}

/// A machine with another desktop, and what is his on it.
fn other(desktop: &str) -> (Desk, Vec<(&'static str, &'static str)>) {
    let d = Desk::new();
    fs::remove_dir_all(d.config("hypr")).unwrap();
    fs::remove_dir_all(d.config("omarchy")).unwrap();
    d.program("niri", "case $1 in --version) echo 'niri 26.12 (v26.12)';; validate) ! grep -q MISTAKE \"$BLOODLINE_ROOT/run/bloodline.kdl\" \"$3\" 2>/dev/null;; esac");
    d.program("sway", "grep -q MISTAKE \"$(dirname \"$3\")\"/* && echo 'Error(s) loading config!'; exit 0");
    d.program("swaymsg", "echo \"$@\" >> \"$BLOODLINE_ROOT/hyprctl\"");
    d.program("kwin_wayland", "echo 'kwin 6.8.4'");
    d.program("kbuildsycoca6", "exit 0");
    d.program("gsettings", "f=\"$XDG_CONFIG_HOME/enabled\"; case $1 in get) cat \"$f\";; set) echo \"$4\" > \"$f\";; *) echo \"x toggle-overview ['<Super>b']\";; esac");
    d.program("gdbus", "exit 1");
    d.program("busctl", "echo 'as 4 \"bloodline-panel.desktop\"'");
    let his = match desktop {
        "sway" => vec![("sway/config", "set $mod Mod4\nbindsym $mod+b splith\nbindsym $mod+Shift+y exec x")],
        "niri" => vec![("niri/config.kdl", "binds {\n    Mod+B { spawn \"x\"; }\n}\n")],
        "GNOME" => vec![("enabled", "['his@own']\n")],
        _ => vec![("kglobalshortcutsrc", "[kwin]\nx=Meta+Y,Meta+Y,His own\n")],
    };
    for (name, text) in &his {
        fs::create_dir_all(d.config(name).parent().unwrap()).unwrap();
        fs::write(d.config(name), text).unwrap()
    }
    (d, his)
}
fn on(d: &Desk, desktop: &str, args: &[&str]) -> String {
    let out = d.command(args).env("XDG_CURRENT_DESKTOP", desktop).stdin(Stdio::null()).output().unwrap();
    String::from_utf8([out.stdout, out.stderr].concat()).unwrap()
}
#[test]
fn each_desktop_gets_a_free_key_and_is_as_before_when_it_is_taken_back() {
    for (desktop, key, file) in [
        ("sway", "Super+Y", "home/.config/sway/bloodline.conf"),
        ("niri", "Super+Y", "run/bloodline.kdl"),
        ("KDE", "Super+U", "home/.local/share/applications/bloodline-panel.desktop"),
        ("GNOME", "Super+Y", "home/.local/share/gnome-shell/extensions/bloodline@bloodline.io/extension.js"),
    ] {
        let (d, _) = other(desktop);
        let before = d.files();
        has!(on(&d, desktop, &["setup", "--plan"]), key, "Nothing was changed");
        assert_eq!(d.files(), before, "{desktop}: a plan changes nothing");
        let said = on(&d, desktop, &["setup", "--yes"]);
        has!(said, "Did key.", if desktop == "GNOME" { "Sign out and in once" } else { "shows the panel at the side" });
        let after = d.files();
        let ours = String::from_utf8(after[&d.root.join(file).display().to_string()].clone()).unwrap();
        has!(ours, env!("CARGO_BIN_EXE_bloodline"));
        assert!(desktop == "KDE" || ours.contains(&d.id()));
        assert!(!["PROGRAM", "KEPT_AT", "ROOM", "chrome-ID", "+KEY", ">KEY"].iter().any(|left| ours.contains(left)), "{desktop}: {ours}");
        has!(on(&d, desktop, &["setup", "--yes"]), "Everything is in place");
        assert_eq!(d.files(), after, "{desktop}: twice is once");
        // Also from another desktop than the one it was done on.
        has!(on(&d, "Hyprland", &["setup", "--remove"]), "Took back key.");
        let mut left = d.files();
        left.retain(|name, _| !name.contains("bloodline-dock"));
        assert_eq!(left, before, "{desktop}");
    }
}
#[test]
fn settings_that_the_desktop_can_no_longer_read_are_put_back_at_once() {
    for (desktop, file) in [("sway", "sway/bloodline.conf"), ("niri", "../../run/bloodline.kdl")] {
        let (d, his) = other(desktop);
        // The program stands in the file, and this one makes the file one that the desktop refuses.
        let program = d.root.join("MISTAKE");
        fs::copy(env!("CARGO_BIN_EXE_bloodline"), &program).unwrap();
        let out = Command::new(&program)
            .args(["setup", "--yes"])
            .env_clear()
            .envs(d.command(&[]).get_envs().filter_map(|(k, v)| Some((k, v?))))
            .env("XDG_CURRENT_DESKTOP", desktop)
            .stdin(Stdio::null())
            .output()
            .unwrap();
        has!(String::from_utf8([out.stdout, out.stderr].concat()).unwrap(), "Could not do key", "they are as they were");
        assert_eq!(fs::read_to_string(d.config(his[0].0)).unwrap(), his[0].1, "{desktop}");
        assert!(!d.config(file).exists(), "{desktop}");
    }
}
#[test]
fn a_desktop_that_can_not_do_it_is_told_so_and_nothing_is_written() {
    let (d, _) = other("XFCE");
    let said = on(&d, "XFCE", &["setup", "--yes"]);
    has!(said, "This desktop has no way to keep a place for the panel. It opens at the side of Chrome, with Alt+B there.");
    d.program("niri", "echo 'niri 25.11 (v25.11)'");
    fs::create_dir_all(d.config("niri")).unwrap();
    fs::write(d.config("niri/config.kdl"), "").unwrap();
    has!(on(&d, "niri", &["setup", "--plan"]), "It needs niri 26.04 or newer.");
    d.program("kwin_wayland", "echo 'kwin 5.27.11'");
    has!(on(&d, "KDE", &["setup", "--plan"]), "It needs Plasma 6.");
}

struct Bar(std::process::Child, BufReader<std::process::ChildStdout>);
impl Bar {
    fn new(d: &Desk) -> Bar {
        let mut child = d.command(&["bar"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        Bar(child, out)
    }
    fn next(&mut self) -> Value {
        let mut line = String::new();
        self.1.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap_or_default()
    }
}
impl Drop for Bar {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
#[test]
fn the_bar_counts_and_comes_back_when_the_daemon_dies() {
    let d = Desk::new();
    let mut bar = Bar::new(&d);
    assert_eq!(bar.next(), json!({ "working": 0, "waiting": 0, "quiet": false }));
    d.good(&["ws", "desk.test"]);
    assert_eq!(bar.next(), json!({ "working": 0, "waiting": 1, "quiet": false }));
    writeln!(bar.0.stdin.as_mut().unwrap(), "{}", json!({ "locked": true })).unwrap();
    assert_eq!(bar.next(), json!({ "working": 0, "waiting": 1, "quiet": true }));
    let pid = d.h.status()["pid"].to_string();
    Command::new("kill").args(["-9", &pid]).status().unwrap();
    assert_eq!(bar.next(), json!({ "working": 0, "waiting": 2, "quiet": true }), "it is back, and asks about the crash");
    assert_ne!(d.h.status()["pid"].to_string(), pid);
    writeln!(bar.0.stdin.as_mut().unwrap(), "{}", json!({ "locked": false })).unwrap();
    assert_eq!(bar.next(), json!({ "working": 0, "waiting": 2, "quiet": false }), "and knows what it knew");
}

/// Follows the scope "desk".
struct Watch(BufReader<std::os::unix::net::UnixStream>);
impl Watch {
    fn new(d: &Desk) -> Watch {
        d.good(&["ws", "desk.state"]);
        let mut link = std::os::unix::net::UnixStream::connect(d.h.dir.join("bloodline.front")).unwrap();
        link.set_read_timeout(Some(std::time::Duration::from_secs(8))).unwrap();
        writeln!(link, "{}", json!({ "id": 1, "op": "watch", "arg": { "scopes": ["desk"] } })).unwrap();
        let mut w = Watch(BufReader::new(link));
        w.line();
        w
    }
    fn line(&mut self) -> Value {
        let mut line = String::new();
        self.0.read_line(&mut line).expect("a change in time");
        serde_json::from_str(&line).unwrap()
    }
    fn why(&mut self) -> Value {
        self.line()["live"]["why"].take()
    }
}
/// Omarchy builds the next theme beside the current one, removes that, and puts the next in its place.
fn set_theme(d: &Desk, bg: &str, fg: &str) {
    let dir = d.root.join("home/.local/state/omarchy/current");
    fs::create_dir_all(dir.join("next-theme")).unwrap();
    let text = format!("mode = \"dark\"\n\naccent = \"#7aa2f7\"\nbackground = \"{bg}\"\nforeground = \"{fg}\"\n");
    fs::write(dir.join("next-theme/colors.toml"), text).unwrap();
    let _ = fs::remove_dir_all(dir.join("theme"));
    fs::rename(dir.join("next-theme"), dir.join("theme")).unwrap();
}
#[test]
fn the_panel_gets_the_colours_of_a_new_theme_at_once() {
    let d = Desk::new();
    set_theme(&d, "#1a1b26", "#a9b1d6");
    let mut watch = Watch::new(&d);
    let state: Value = serde_json::from_str(&d.good(&["ws", "desk.state"])).unwrap();
    assert_eq!((&state["theme"]["mode"], &state["theme"]["colors"]["bg"]), (&json!("dark"), &json!("#1a1b26")));
    let at = std::time::Instant::now();
    set_theme(&d, "#fafafa", "#212121");
    let theme = watch.line()["live"]["theme"].take();
    assert_eq!((&theme["mode"], &theme["colors"]["bg"]), (&json!("light"), &json!("#fafafa")));
    assert!(at.elapsed().as_millis() < 500);
}
#[test]
fn a_theme_that_comes_after_the_daemon_is_found() {
    let d = Desk::new();
    fs::create_dir_all(d.root.join("home/.local/state/omarchy")).unwrap();
    let mut watch = Watch::new(&d);
    set_theme(&d, "#1a1b26", "#a9b1d6");
    set_theme(&d, "#1a1b27", "#a9b1d6");
    while watch.line()["live"]["theme"]["colors"]["bg"] != "#1a1b27" {}
}
struct Hyprland(std::os::unix::net::UnixListener, PathBuf);
impl Hyprland {
    fn new(d: &Desk, name: &str) -> Hyprland {
        let dir = d.root.join("run/hypr").join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("hyprland.lock"), "1\nwayland-1\n").unwrap();
        fs::write(dir.join("window"), r#"{"fullscreen":0}"#).unwrap();
        let (events, asked) =
            [".socket2.sock", ".socket.sock"].map(|s| std::os::unix::net::UnixListener::bind(dir.join(s)).unwrap()).into();
        let window = dir.join("window");
        std::thread::spawn(move || {
            for mut link in asked.incoming().flatten() {
                let mut what = [0; 64];
                let n = std::io::Read::read(&mut link, &mut what).unwrap();
                match &what[..n] {
                    b"j/activewindow" => link.write_all(&fs::read(&window).unwrap()).unwrap(),
                    b"j/getoption decoration:rounding" => link.write_all(br#"{"option":"decoration:rounding","int":4}"#).unwrap(),
                    other => panic!("{}", String::from_utf8_lossy(other)),
                }
            }
        });
        Hyprland(events, dir)
    }
    fn front(&self, fullscreen: u8) {
        fs::write(self.1.join("window"), format!("{{\"fullscreen\":{fullscreen}}}")).unwrap()
    }
}
#[test]
fn questions_can_wait_for_the_right_moment() {
    let d = Desk::new();
    let quiet = |on: bool| {
        let dir = d.root.join("home/.local/state/omarchy/notifications");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("next"), json!({ "dnd": on }).to_string()).unwrap();
        fs::rename(dir.join("next"), dir.join("quiet.json")).unwrap();
    };
    quiet(false);
    // One that ended left its folder, and an agent's own came later than his.
    fs::create_dir_all(d.root.join("run/hypr/ended")).unwrap();
    let his = Hyprland::new(&d, "z-his");
    pause(20);
    let _agents = Hyprland::new(&d, "a-agent");
    d.program("pw-dump", "cat \"$BLOODLINE_ROOT/streams\" 2>/dev/null || echo '[]'; exit 0");
    // The initial Hyprland query publishes a desk event too. Subscribe
    // after the initial corners have arrived, not halfway through startup.
    let start = std::time::Instant::now();
    loop {
        let state: Value = serde_json::from_str(&d.good(&["ws", "desk.state"])).unwrap();
        if state["corners"] == 4 {
            break;
        }
        assert!(start.elapsed().as_secs() < 8);
        pause(10);
    }
    let mut watch = Watch::new(&d);
    let (mut events, _) = his.0.accept().unwrap();
    quiet(true);
    assert_eq!(watch.why(), "silenced");
    quiet(false);
    assert_eq!(watch.why(), Value::Null);
    his.front(1); // maximized, which Hyprland calls fullscreen too
    writeln!(events, "fullscreen>>1").unwrap();
    his.front(2);
    writeln!(events, "activewindowv2>>55d0").unwrap();
    assert_eq!(watch.why(), "fullscreen");
    his.front(0);
    writeln!(events, "workspacev2>>2,2").unwrap();
    assert_eq!(watch.why(), Value::Null, "it is over when he goes elsewhere, too");
    // The picture stands still, and Hyprland calls that the end.
    fs::write(d.root.join("streams"), "node.name = xdph-streaming-ab12").unwrap();
    writeln!(events, "screencast>>1,0").unwrap();
    assert_eq!(watch.why(), "sharing");
    writeln!(events, "screencast>>0,0").unwrap();
    pause(2600);
    let state: Value = serde_json::from_str(&d.good(&["ws", "desk.state"])).unwrap();
    assert_eq!(state["why"], "sharing", "it goes on");
    assert_eq!(state["corners"], 4);
    fs::remove_file(d.root.join("streams")).unwrap();
    assert_eq!(watch.why(), Value::Null, "the stream is gone");
}
#[test]
fn a_new_version_takes_over_when_the_work_is_done_and_nothing_is_lost() {
    let d = Desk::new();
    // As short as the daemon looks after itself: every half second.
    d.h.configure(json!({ "idleMinutes": 0.03 }));
    let (program, next) = (d.root.join("bloodline"), d.root.join("next"));
    fs::copy(d.command(&[]).get_program(), &program).unwrap();
    fs::copy(&program, &next).unwrap();
    let run = |args: &[&str]| {
        let mut command = Command::new(&program);
        command.args(args).env_clear().envs(d.command(&[]).get_envs().filter_map(|(k, v)| Some((k, v?))));
        command
    };
    let say = |args: &[&str]| String::from_utf8(run(args).output().unwrap().stdout).unwrap();
    let mut bar = run(&["bar"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut shown = BufReader::new(bar.stdout.take().unwrap()).lines();
    shown.next();
    say(&["ws", "desk.test"]);
    has!(shown.next().unwrap().unwrap(), "\"waiting\":1");
    say(&["ws", "draft.put", r#"{"place":"new","text":"half a thought"}"#]);
    let pid = d.h.status()["pid"].clone();
    let job = common::job(&say(&["run", "await sleep(3000); return 'it ' + 'ended'", "--background", "--thread", "a"]));
    fs::rename(&next, &program).unwrap();
    pause(1500);
    assert_eq!(d.h.status()["pid"], pid, "not while something is under way");
    has!(say(&["job", "wait", &job, "--thread", "a"]), "it ended");
    // Between the two nobody answers for a moment.
    let now = || serde_json::from_str::<Value>(&say(&["status"])).unwrap_or_default()["pid"].clone();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while [&Value::Null, &pid].contains(&&now()) {
        assert!(std::time::Instant::now() < end, "the old one stays");
        pause(100)
    }
    has!(say(&["ws", "draft.get", r#"{"place":"new"}"#]), "half a thought");
    // The bar's own process is the new program too, and nobody had to do anything for it.
    let exe = fs::read_link(format!("/proc/{}/exe", bar.id())).unwrap();
    assert_eq!(exe, program.canonicalize().unwrap());
    has!(shown.next().unwrap().unwrap(), "\"waiting\":1");
    bar.kill().unwrap();
    bar.wait().unwrap();
}
#[test]
fn a_backup_brings_everything_back_but_no_secret() {
    let d = Desk::new();
    let ws = |op: &str, arg: Value| -> Value { serde_json::from_str(&d.good(&["ws", op, &arg.to_string()])).unwrap() };
    d.h.configure(json!({ "keepDays": 5, "secrets": { "P": { "origin": "https://a.example", "command": ["echo", "hunter-two"] } } }));
    let task = ws("task.new", json!({ "title": "Kept", "key": "k" }));
    ws("draft.put", json!({ "place": "new", "text": "half a thought" }));
    let blob = ws("blob.put", json!({ "type": "text/plain", "data": "aGk=", "last": true }));
    let question = ws("desk.test", json!({}));
    fs::write(d.h.dir.join("logins/shop.json"), r#"{"cookies":[{"value":"hunter-two"}]}"#).unwrap();
    fs::create_dir_all(d.h.dir.join("memory/people")).unwrap();
    fs::write(d.h.dir.join("memory/people/Ana Núñez.md"), "likes tea").unwrap();
    // A secret he typed for an agent, and the request it came in, as another part may have left them.
    let db = rusqlite::Connection::open(d.h.dir.join("workspace.db")).unwrap();
    db.execute_batch(
        r#"INSERT INTO ask (id, state, source, made, hash, body, choice, text) VALUES ('qs', 'answered', 'x', 1, 'h', '{"kind":"secret"}', 'ok', 'hunter-two');
           INSERT INTO request VALUES ('r', 'w', 'hunter-two', unixepoch())"#,
    )
    .unwrap();
    drop(db);
    let file = d.root.join("mine.bloodline");
    let name = file.to_str().unwrap();
    d.good(&["backup", name]);
    assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    let data = fs::read(&file).unwrap();
    assert!(!data.windows(10).any(|w| w == b"hunter-two"), "no secret, also not in what SQLite threw away");
    has!(d.run(&["backup", name]).0, "is there already");

    // Another machine.
    d.good(&["stop"]);
    for entry in fs::read_dir(&d.h.dir).unwrap().map(|e| e.unwrap().path()).filter(|p| *p != d.root) {
        if entry.is_dir() { fs::remove_dir_all(entry).unwrap() } else { fs::remove_file(entry).unwrap() }
    }
    d.good(&["restore", name]);
    assert_eq!(ws("task.list", json!({}))[0]["id"], task["id"]);
    assert_eq!(ws("draft.get", json!({ "place": "new" }))["text"], "half a thought");
    assert_eq!(ws("ask.list", json!({}))[0]["id"], question["id"]);
    assert_eq!(ws("blob.get", json!({ "id": blob["id"] }))["data"], "aGk=");
    assert_eq!(fs::read_to_string(d.h.dir.join("memory/people/Ana Núñez.md")).unwrap(), "likes tea");
    has!(fs::read_to_string(d.h.dir.join("config.json")).unwrap(), "keepDays");

    // Over something that is there: that is kept.
    ws("task.new", json!({ "title": "Newer" }));
    let said = d.good(&["restore", name]);
    assert_eq!(ws("task.list", json!({})).as_array().unwrap().len(), 1);
    let kept = said.split("What was here before is in ").nth(1).unwrap().split(".\n").next().unwrap();
    d.good(&["restore", kept]);
    assert_eq!(ws("task.list", json!({})).as_array().unwrap().len(), 2);
    fs::write(d.root.join("junk"), "junk").unwrap();
    has!(d.run(&["restore", d.root.join("junk").to_str().unwrap()]).0, "is not a backup of bloodline");
    assert_eq!(ws("task.list", json!({})).as_array().unwrap().len(), 2);
}
#[test]
fn before_an_update_changes_the_store_a_copy_is_kept_and_the_old_version_can_use_it() {
    let d = Desk::new();
    d.good(&["ws", "task.new", r#"{"title":"Old"}"#]);
    d.good(&["stop"]);
    let db = rusqlite::Connection::open(d.h.dir.join("workspace.db")).unwrap();
    // As a newer version would leave it. This one can't read that, and says what to do.
    db.execute("INSERT INTO migration VALUES ('tasks', 99)", []).unwrap();
    drop(db);
    has!(d.run(&["ws", "task.list"]).0, "daemon did not start");
    has!(fs::read_to_string(d.h.dir.join("daemon.log")).unwrap(), "was written by a newer bloodline", "bloodline restore");
    // And as an older version would have left it.
    let db = rusqlite::Connection::open(d.h.dir.join("workspace.db")).unwrap();
    db.execute_batch("DELETE FROM migration WHERE number = 99; DELETE FROM migration WHERE module = 'blobs'; DROP TABLE blob").unwrap();
    drop(db);
    d.good(&["ws", "task.list"]);
    assert!(!d.h.dir.join("backups").exists(), "a module that is new changes nothing of the others");
}

#[test]
fn links_from_other_apps_go_to_the_running_chrome_in_a_small_window() {
    let d = Desk::new();
    d.good(&["setup", "--yes"]);
    let entry = d.root.join("home/.local/share/applications/omarchy-browser.desktop");
    has!(fs::read_to_string(&entry).unwrap(), "open %u", "x-scheme-handler/https");
    // Chrome's own way: its second process says this to the first.
    let chrome = std::os::unix::net::UnixListener::bind(d.config("google-chrome/SingletonSocket")).unwrap();
    let heard = std::thread::spawn(move || {
        (0..3)
            .map(|_| {
                let (mut link, _) = chrome.accept().unwrap();
                let mut said = String::new();
                std::io::Read::read_to_string(&mut link, &mut said).unwrap();
                link.write_all(b"ACK").unwrap();
                said.split('\0').map(String::from).collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    });
    d.good(&["open", "https://a.example/?q=1&r=\u{e9}#x"]);
    d.good(&["open", "task:t1&x"]);
    // A link in the panel's own window comes the same way, and only one to a page.
    d.good(&["ws", "desk.link", r#"{"url":"https://b.example/"}"#]);
    assert!(!d.run(&["ws", "desk.link", r#"{"url":"file:///etc/hosts"}"#]).1);
    let heard = heard.join().unwrap();
    let id = d.id();
    assert_eq!((heard[0][0].as_str(), heard[0].len()), ("START", 4));
    assert_eq!(heard[0][3], format!("--app=chrome-extension://{id}/little.html?u=https%3A%2F%2Fa%2Eexample%2F%3Fq%3D1%26r%3D%C3%A9%23x"));
    assert_eq!(heard[1][3], format!("--app=chrome-extension://{id}/task.html?id=t1%26x"));
    assert_eq!(heard[2][3], format!("--app=chrome-extension://{id}/little.html?u=https%3A%2F%2Fb%2Eexample%2F"));
    // What isn't a web page is his browser's, and never the panel's.
    d.good(&["open", "file:///etc/hosts"]);
    assert_eq!(fs::read_to_string(d.root.join("browser")).unwrap().trim(), "file:///etc/hosts");
    // One he has made himself stays.
    fs::write(&entry, "[Desktop Entry]\nName=mine\n").unwrap();
    d.good(&["setup", "--yes"]);
    d.good(&["setup", "--remove"]);
    has!(fs::read_to_string(&entry).unwrap(), "mine");
}
#[test]
fn one_card_says_what_happened_while_he_was_away() {
    let d = Desk::new();
    d.program(
        "omarchy-notification-send",
        "for a in \"$@\"; do echo \"$a\"; done > \"$BLOODLINE_ROOT/card.part\"; mv \"$BLOODLINE_ROOT/card.part\" \"$BLOODLINE_ROOT/card\"",
    );
    let ws = |op: &str, arg: Value| -> Value { serde_json::from_str(&d.good(&["ws", op, &arg.to_string()])).unwrap() };
    let locked = |is: bool| ws("desk.locked", json!({ "locked": is }));
    let card = || {
        pause(400);
        let text = fs::read_to_string(d.root.join("card")).unwrap_or_default();
        let _ = fs::remove_file(d.root.join("card"));
        text
    };
    let before = ws("task.new", json!({ "title": "Before", "text": "x" })); // fails: no plan is connected
    while ws("task.get", json!({ "id": before["id"] }))["task"]["state"] != "failed" {
        pause(20);
    }
    locked(true);
    let failed = ws("task.new", json!({ "title": "Compare <b>hotels</b>", "text": "x" }));
    let done = ws("task.new", json!({ "title": "Tidy the notes" }));
    let db = rusqlite::Connection::open(d.h.dir.join("workspace.db")).unwrap();
    db.execute("UPDATE task SET state = 'done', changed = unixepoch('subsec') WHERE id = ?", [done["id"].as_str().unwrap()]).unwrap();
    // The daemon may be another one when he comes back, and the bar says again that the screen is locked.
    d.good(&["stop"]);
    locked(true);
    ws("desk.test", json!({}));
    assert_eq!(card(), "");
    locked(false);
    let said = card();
    has!(said, "While you were away", "Failed: Compare &lt;b&gt;hotels&lt;/b&gt;\nDone: Tidy the notes\n1 question waits for you.");
    has!(said, format!("open\ntask:{}", failed["id"].as_str().unwrap()), format!("open\ntask:{}", done["id"].as_str().unwrap()));
    assert!(!said.contains("Before"));
    locked(false);
    assert_eq!(card(), "", "once is enough");
}
#[test]
fn a_crash_is_told_once_without_what_it_was_working_on() {
    let d = Desk::new();
    let ws = |op: &str, arg: Value| -> Value { serde_json::from_str(&d.good(&["ws", op, &arg.to_string()])).unwrap() };
    ws("desk.test", json!({}));
    let kill = || {
        let pid = d.h.status()["pid"].to_string();
        Command::new("kill").args(["-ABRT", &pid]).status().unwrap();
        // It keeps its socket until the system has written the core down and the last thread is gone.
        let ended = |stat: String| stat.rsplit_once(") ").is_none_or(|(_, rest)| rest.starts_with('Z'));
        let proc = Path::new("/proc").join(&pid);
        while !fs::read_to_string(proc.join("stat")).map_or(true, ended) || fs::read_dir(proc.join("task")).is_ok_and(|t| t.count() > 1) {
            pause(20)
        }
    };
    let log = fs::OpenOptions::new().append(true).open(d.h.dir.join("daemon.log"));
    write!(log.unwrap(), "thread 'main' (7) panicked at src/script.rs:12:5:\ncalled unwrap on \"card 4111 1111\"\n").unwrap();
    let mut bar = Bar::new(&d);
    bar.next();
    kill();
    let at = std::time::Instant::now();
    assert_eq!(bar.next()["waiting"], 2, "it is back, with the question that was open and one about the crash");
    assert!(at.elapsed().as_millis() < 2000);
    let asks = ws("ask.list", json!({}));
    let crash = asks.as_array().unwrap().iter().find(|a| a["source"] == "crash").unwrap().clone();
    has!(crash, "src/script.rs:12:5", "all tasks, and 1 open question");
    assert!(!crash.to_string().contains("card 4111"), "{crash}");
    kill();
    let asks = ws("ask.list", json!({}));
    let again: Vec<_> = asks.as_array().unwrap().iter().filter(|a| a["source"] == "crash").collect();
    assert_eq!(again.len(), 1);
    has!(again[0], "broke again", "It left no word");
    // The daemon that asked may have ended since. His answer still does what it says.
    d.good(&["stop"]);
    ws("ask.answer", json!({ "id": again[0]["id"], "hash": again[0]["hash"], "choice": "look" }));
    let task = common::until("the task he asked for", || ws("task.list", json!({})).get(0).cloned());
    assert_eq!((&task["title"], &task["access"]), (&json!("Find out why bloodline broke, and say how to repair it."), &json!("read")));
    // Ending as it should is no crash.
    assert_eq!(ws("ask.list", json!({})).as_array().unwrap().len(), 1);
}

/// What Chrome starts for one page of the panel.
struct Panel(std::process::Child, std::process::ChildStdout);
impl Panel {
    fn new(d: &Desk) -> Panel {
        let origin = format!("chrome-extension://{}/", d.id());
        let mut child = d.command(&[&origin]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let out = child.stdout.take().unwrap();
        Panel(child, out)
    }
    fn send(&mut self, op: &str, arg: Value) {
        let text = json!({ "id": 1, "op": op, "arg": arg }).to_string();
        let to = self.0.stdin.as_mut().unwrap();
        to.write_all(&(text.len() as u32).to_ne_bytes()).and_then(|_| to.write_all(text.as_bytes())).unwrap();
    }
    /// Null when it was ended.
    fn next(&mut self) -> Value {
        use std::io::Read;
        let mut size = [0; 4];
        if self.1.read_exact(&mut size).is_err() {
            return Value::Null;
        }
        let mut text = vec![0; u32::from_ne_bytes(size) as usize];
        self.1.read_exact(&mut text).unwrap();
        serde_json::from_slice(&text).unwrap()
    }
    fn ask(&mut self, op: &str, arg: Value) -> Value {
        self.send(op, arg);
        loop {
            let got = self.next();
            if got["id"] == 1 || got.is_null() {
                return got;
            }
        }
    }
}
impl Drop for Panel {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
#[test]
fn only_the_profile_he_chose_sees_the_workspace() {
    let d = Desk::new();
    d.good(&["setup", "--yes"]);
    // A panel that doesn't know of profiles works, as long as there is none to tell it from.
    assert!(Panel::new(&d).ask("task.list", json!({}))["ok"].is_array());
    let hello = |name: &str| {
        let mut panel = Panel::new(&d);
        let said = panel.ask("hello", json!({ "profile": name }));
        (panel, said)
    };
    let (mut his, said) = hello("aaaa-his");
    assert_eq!(said["ok"]["protocol"], 1);
    assert!(his.ask("watch", json!({ "scopes": ["tasks"] }))["ok"].is_object());
    let (mut work, said) = hello("bbbb-work");
    has!(said["error"], "unpaired", "bloodline profiles allow");
    for op in ["task.list", "watch", "ask.list", "desk.profile"] {
        assert_eq!(work.ask(op, json!({ "scopes": ["*"], "id": "bbbb-work", "allowed": true }))["error"]["code"], "unpaired", "{op}");
    }
    assert_eq!(Panel::new(&d).ask("task.list", json!({}))["error"]["code"], "unpaired", "one that keeps silent about it");
    has!(d.run(&["doctor"]).0, "ok   answer", "ok   profile");
    // Taken back, what is open ends.
    d.good(&["profiles", "stop", "aaaa"]);
    assert_eq!(his.next(), Value::Null);
    has!(hello("aaaa-his").1["error"], "unpaired");
    d.good(&["profiles", "allow", "bbbb"]);
    assert_eq!(work.next(), Value::Null, "it connects again");
    assert!(hello("bbbb-work").1["ok"].is_object());
    has!(d.good(&["profiles"]), "bbbb-wor shows your tasks", "aaaa-his sees nothing");
    // Installed anew, the panel has other names for the same profiles.
    d.good(&["setup", "--remove"]);
    d.good(&["setup", "--yes"]);
    assert!(hello("cccc-his").1["ok"].is_object());
}
#[test]
fn a_page_that_was_being_read_when_he_disconnected_them_brings_nothing() {
    let d = Desk::new();
    let Ok(_) = Command::new("node").arg("--version").output() else { return };
    // The panel's own module, with a storage of the test's, and a daemon that is real.
    let script = r#"
        navigator.locks ??= { request: async (name, how, f = how) => f() }; // Node has them from 24 on
        let kept = {}; globalThis.chrome = { storage: { local: { get: async () => structuredClone(kept), set: async (v) => void Object.assign(kept, v) } } };
        const { reading, turn, follow } = await import(process.argv[2]);
        const { createConnection } = await import("node:net");
        const { createInterface } = await import("node:readline");
        const open = () => {
          const link = createConnection(process.argv[3]), lines = createInterface(link)[Symbol.asyncIterator]();
          return async (op, arg, pages) => { link.write(JSON.stringify({ id: 1, op, arg, pages }) + "\n"); return JSON.parse((await lines.next()).value); };
        };
        const call = open();
        const put = { type: "text/plain", data: "aGk=", last: true };
        const said = (e) => console.log(e.message ?? e);
        // Attached, read and sent.
        const first = await reading(async () => "text");
        said("sent " + !!(await call("blob.put", put, first.pages)).ok);
        // Pressed while the read waits, with no daemon to tell. The read is then let go.
        let release; const slow = reading(() => new Promise((r) => (release = () => r("late")))); await 0;
        await new Promise((r) => setTimeout(r, 20));
        await turn(true); release(); await slow.catch(said);
        await reading(async () => said("never read")).catch(said);
        // The daemon hears of it later, and refuses what was read before.
        await follow((await call("desk.state", {})).ok.pages, call);
        said((await call("blob.put", put, first.pages)).error.code);
        // Allowed again somewhere else. What is old stays refused, and new reads work.
        await call("desk.pages", { off: false });
        await follow((await call("desk.state", {})).ok.pages, call);
        said((await call("blob.put", put, first.pages)).error.code);
        const again = await reading(async () => "text");
        said("sent " + !!(await call("blob.put", put, again.pages)).ok);
        process.exit(0)"#;
    let file = d.root.join("try.mjs");
    fs::write(&file, script).unwrap();
    let job = common::job(&d.good(&["run", "await sleep(1500); return 'went on'", "--background", "--thread", "a"]));
    let module = Path::new(env!("CARGO_MANIFEST_DIR")).join("ext/pages.js");
    let module_copy = d.root.join("pages.mjs");
    fs::copy(module, &module_copy).unwrap();
    let out = Command::new("node").arg(&file).arg(&module_copy).arg(d.h.dir.join("bloodline.front")).output().unwrap();
    let off = "You disconnected your pages, so nothing was taken from this one.";
    let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
    assert_eq!(said.trim(), format!("sent true\n{off}\n{off}\ndetached\ndetached\nsent true"));
    has!(d.good(&["job", "wait", &job, "--thread", "a"]), "went on");
    d.good(&["pages", "off"]);
    has!(d.good(&["ws", "desk.state"]), "\"off\": true");
}
#[test]
fn a_local_port_is_traced_to_its_folder_branch_and_agent() {
    let d = Desk::new();
    let (main, tree) = (d.root.join("shop"), d.root.join("shop-fix"));
    fs::create_dir_all(&main).unwrap();
    let git = |args: &[&str]| assert!(Command::new("git").arg("-C").arg(&main).args(args).output().unwrap().status.success(), "{args:?}");
    git(&["init", "-q"]);
    git(&["-c", "user.name=a", "-c", "user.email=a@a.example", "commit", "-q", "--allow-empty", "-m", "a"]);
    git(&["worktree", "add", "-q", "-b", "fix-cart", tree.to_str().unwrap()]);
    let serve = "import http.server as h; s = h.HTTPServer(('127.0.0.1', 0), h.BaseHTTPRequestHandler); print(s.server_port, flush=True); s.serve_forever()";
    let mut server = Command::new("python3")
        .args(["-c", serve])
        .current_dir(&tree)
        .env("T3CODE_THREAD_ID", "th-7")
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut port = String::new();
    BufReader::new(server.stdout.take().unwrap()).read_line(&mut port).unwrap();
    let all: Value = serde_json::from_str(&d.good(&["ws", "port.list"])).unwrap();
    server.kill().unwrap();
    server.wait().unwrap();
    let one = all.as_array().unwrap().iter().find(|p| p["port"] == port.trim().parse::<u16>().unwrap()).expect("the port");
    assert_eq!((&one["branch"], &one["agent"]), (&json!("fix-cart"), &json!("t3:th-7")));
    assert_eq!(one["folder"], json!(tree.canonicalize().unwrap()));
}

#[test]
fn the_stock_omarchy_launcher_and_bar_come_back_byte_for_byte() {
    let d = Desk::new();
    let stock = d.root.join("omarchy/applications/omarchy-browser.desktop");
    let entry = d.root.join("home/.local/share/applications/omarchy-browser.desktop");
    let shell = d.config("omarchy/shell.json");
    let original = fs::read(&shell).unwrap();
    let text = "[Desktop Entry]\nExec=omarchy-launch-browser %U\n";
    for path in [&stock, &entry] {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let setup = |what: &str| {
        let out = d.command(&["setup", what]).env("OMARCHY_PATH", d.root.join("omarchy")).output().unwrap();
        assert!(out.status.success(), "{out:?}");
    };
    setup("--yes");
    has!(fs::read_to_string(&entry).unwrap(), "bloodline open");
    // Enabling any widget adds an empty tray to 4.6.3's stock layout.
    let mut now: Value = serde_json::from_slice(&fs::read(&shell).unwrap()).unwrap();
    now["bar"]["layout"]["tray"] = json!([]);
    fs::write(&shell, now.to_string()).unwrap();
    setup("--remove");
    assert_eq!(fs::read_to_string(entry).unwrap(), text);
    assert_eq!(fs::read(shell).unwrap(), original);
}

#[test]
fn removal_keeps_his_edits_and_files_beside_ours() {
    let d = Desk::new();
    d.good(&["setup", "--yes"]);
    let files = [
        d.config("hypr/bloodline.lua"),
        d.config("omarchy/plugins/bloodline.tasks/Service.qml"),
        d.config("omarchy/plugins/bloodline.tasks/mine"),
        d.root.join("home/.local/share/applications/omarchy-browser.desktop"),
    ];
    for file in &files {
        writeln!(fs::OpenOptions::new().append(true).create(true).open(file).unwrap(), "mine").unwrap();
    }
    d.good(&["setup", "--remove"]);
    for file in files {
        has!(fs::read_to_string(file).unwrap(), "mine")
    }
}

#[test]
fn the_launcher_gets_our_lines_and_loses_only_them() {
    let d = Desk::new();
    d.program("omarchy-menu-select", "exit 1");
    let file = d.config("omarchy/extensions/omarchy-menu.jsonc");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    // His last entry has no comma after it, and he has one that begins like ours.
    let his =
        "// mine\n{\n  // notes\n  \"bloodline.mine\": {\"label\":\"Mine\",\"action\":\"x\"},\n  \"notes\": {\"label\":\"Notes\"}\n}\n";
    fs::write(&file, his).unwrap();
    d.good(&["setup", "--yes"]);
    let now = fs::read_to_string(&file).unwrap();
    // As Omarchy reads it: without the lines that are comments.
    let text: String = now.lines().filter(|l| !l.trim().starts_with("//")).collect();
    let menu: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(menu["bloodline.tabs"]["action"], format!("'{}' launcher tabs", env!("CARGO_BIN_EXE_bloodline")));
    assert_eq!((menu["notes"]["label"].as_str(), menu["bloodline.mine"]["label"].as_str()), (Some("Notes"), Some("Mine")));
    d.good(&["setup", "--yes"]);
    assert_eq!(fs::read_to_string(&file).unwrap(), now, "twice is once");
    d.good(&["setup", "--remove"]);
    assert_eq!(fs::read_to_string(&file).unwrap(), his);
    // One that can't be read as ours is left alone, and he is told.
    fs::write(&file, "{ \"notes\": {} }\n").unwrap();
    has!(d.run(&["setup", "--yes"]).0, "Could not do menu", "so nothing was changed");
    assert_eq!(fs::read_to_string(&file).unwrap(), "{ \"notes\": {} }\n");
}
#[test]
fn a_tab_picked_in_the_launcher_opens_in_the_chrome_it_came_from() {
    let d = Desk::new();
    d.good(&["setup", "--yes"]);
    // Two Chromes, each with a tab. The second also has one of the same name and address as the first.
    let mut chromes = ["one", "two"].map(|name| {
        let mut page = Panel::new(&d);
        page.ask("watch", json!({ "scopes": ["launcher"] }));
        (name, page)
    });
    d.program("omarchy-menu-select", "cat > \"$BLOODLINE_ROOT/rows\"; printf 'Bo writes\\tmail.test/2\\n'");
    let run = d.command(&["launcher", "tabs"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    for (name, page) in &mut chromes {
        let asked = loop {
            let got = page.next();
            if got["scope"] == "launcher" {
                break got["live"].clone();
            }
        };
        assert_eq!((asked["want"].as_str(), asked["to"].is_null()), (Some("tabs"), true));
        let shared = json!({ "key": 1, "title": "News", "url": "https://news.test/" });
        // A title can't make a second row, or a mark of its own.
        let own = json!({ "key": 7, "title": "Bo\twrites\n", "url": "https://mail.test/2" });
        let got = if *name == "one" { json!([shared]) } else { json!([shared, own]) };
        page.send("launcher.here", json!({ "id": asked["id"], "from": name, "got": got }));
    }
    // Everyone hears it, and it is for the second.
    for (name, page) in &mut chromes {
        let told = loop {
            let got = page.next();
            if got["live"]["want"] == "tab" {
                break got["live"].clone();
            }
        };
        assert_eq!((told["to"].as_str(), told["arg"].as_i64()), (Some("two"), Some(7)));
        if *name == "two" {
            page.send("launcher.here", json!({ "id": told["id"], "from": "two" }));
        }
    }
    let out = run.wait_with_output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(fs::read_to_string(d.root.join("rows")).unwrap(), "󰖟\tNews\tnews.test\n󰖟\tBo writes\tmail.test/2");
}
#[test]
fn interrupted_update_never_goes_backwards_or_points_at_an_old_package() {
    let d = Desk::new();
    d.good(&["setup", "--yes"]);
    let dir = d.root.join("usr/share/bloodline");
    let old = fs::read(dir.join("updates.xml")).unwrap();
    fs::remove_dir_all(dir.join("panel")).unwrap();
    d.good(&["setup", "--yes"]);
    assert_ne!(fs::read(dir.join("updates.xml")).unwrap(), old);
    fs::write(dir.join("updates.xml"), &old).unwrap();
    d.good(&["setup", "--yes"]);
    assert_ne!(fs::read(dir.join("updates.xml")).unwrap(), old);
}

#[test]
fn setup_never_writes_a_competing_policy_or_removes_unrelated_settings() {
    let d = Desk::new();
    let dir = d.root.join("etc/opt/chrome/policies/managed");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("company.json"), r#"{"ExtensionInstallForcelist":["x;y"]}"#).unwrap();
    assert!(!d.run(&["setup", "--yes"]).1);
    assert!(!dir.join("bloodline.json").exists());
    fs::remove_file(dir.join("company.json")).unwrap();
    d.good(&["setup", "--yes"]);
    let mine = d.root.join("etc/bloodline/other.json");
    fs::write(&mine, "mine").unwrap();
    d.good(&["setup", "--remove"]);
    assert_eq!(fs::read_to_string(mine).unwrap(), "mine");
}

#[test]
fn export_is_a_preview_then_read_only_notes_bookmarks_and_a_chrome_handoff() {
    let d = Desk::new();
    let dir = d.root.join("export");
    fs::create_dir_all(dir.join("Memory/Work")).unwrap();
    fs::write(dir.join("Memory/Work/Tea.md"), "# Tea\nCardamom").unwrap();
    fs::write(
        dir.join("Bookmarks.html"),
        r#"<!DOCTYPE NETSCAPE-Bookmark-file-1>
      <DL><p><DT><H3>Work</H3><DL><p>
      <DT><A HREF="https://shop.example/tea">Tea &amp; coffee</A>
      <DT><A HREF="javascript:alert(1)">No</A>
      </DL><p></DL>"#,
    )
    .unwrap();
    fs::write(dir.join("Bookmarks.json"), r#"[{"title":"Post","url":"https://post.example/"}]"#).unwrap();
    let csv = dir.join("Passwords.csv");
    fs::write(&csv, "").unwrap();
    fs::set_permissions(&csv, fs::Permissions::from_mode(0o000)).unwrap();
    std::os::unix::fs::symlink(&csv, dir.join("Bookmarks-2.html")).unwrap();
    let path = dir.to_str().unwrap();
    has!(d.good(&["setup", "--import", path]), "Bookmarks: 3. Note files: 1. Password files: 1.", "Nothing changed");
    assert!(!d.h.dir.join("workspace.db").exists());
    d.good(&["setup", "--yes"]);
    let chrome = std::os::unix::net::UnixListener::bind(d.config("google-chrome/SingletonSocket")).unwrap();
    let got = std::thread::spawn(move || {
        let (mut link, _) = chrome.accept().unwrap();
        let mut line = String::new();
        std::io::Read::read_to_string(&mut link, &mut line).unwrap();
        link.write_all(b"ACK").unwrap();
        line
    });
    let text = d.good(&["setup", "--import", path, "--yes"]);
    has!(text, "Bookmarks imported: 2", "Skipped 1 private", "Notes: 1 added");
    let line = got.join().unwrap();
    assert_eq!(line.split('\0').skip(3).collect::<Vec<_>>(), [format!("--app=chrome-extension://{}/passwords.html", d.id())]);
    has!(d.good(&["ws", "history.get", r#"{"url":"https://shop.example/tea"}"#]), "Tea & coffee", "Imported/Work");
    has!(d.good(&["ws", "memory.search", r#"{"query":"cardamom"}"#]), "Tea.md");
    assert_eq!(fs::read_to_string(dir.join("Memory/Work/Tea.md")).unwrap(), "# Tea\nCardamom");
    fs::remove_file(csv).unwrap();
    has!(d.good(&["setup", "--import", path, "--yes"]), "1 already there");
    has!(d.good(&["ws", "history.stats"]), "\"bookmarks\": 2");
}

#[test]
fn backup_keeps_project_memory_and_privacy_but_never_follows_a_link() {
    let d = Desk::new();
    d.good(&["ws", "task.new", r#"{"title":"Local"}"#]);
    for file in ["privacy.toml", "projects/tea/MEMORY.md", "routine-notes/r/MEMORY.md"] {
        let path = d.h.dir.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "# local").unwrap();
    }
    let outside = d.root.join("elsewhere");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("private"), "do not copy").unwrap();
    std::os::unix::fs::symlink(&outside, d.h.dir.join("skills")).unwrap();
    let file = d.root.join("saved");
    d.good(&["backup", file.to_str().unwrap()]);
    let db = rusqlite::Connection::open(&file).unwrap();
    let mut ask = db.prepare("SELECT name FROM file ORDER BY name").unwrap();
    let entries = ask.query_map([], |r| r.get::<_, String>(0)).unwrap().collect::<Result<Vec<_>, _>>().unwrap();
    assert_eq!(entries, ["config.json", "privacy.toml", "projects/tea/MEMORY.md", "routine-notes/r/MEMORY.md"]);
    fs::remove_dir_all(d.h.dir.join("projects")).unwrap();
    std::os::unix::fs::symlink(&outside, d.h.dir.join("projects")).unwrap();
    let (msg, ok) = d.run(&["restore", file.to_str().unwrap()]);
    assert!(!ok && msg.contains("is a link"), "{msg}");
    assert!(!outside.join("tea").exists());
}

#[test]
fn a_restart_waits_for_the_bar_before_treating_the_screen_as_unlocked() {
    let d = Desk::new();
    d.good(&["ws", "desk.locked", r#"{"locked":true}"#]);
    d.good(&["stop"]);
    let mut bar = Bar::new(&d);
    assert_eq!(bar.next()["quiet"], true);
    writeln!(bar.0.stdin.as_mut().unwrap(), "{}", json!({"locked":false})).unwrap();
    assert_eq!(bar.next()["quiet"], false);
}

#[test]
fn no_notification_on_recovery_until_unlock() {
    let d = Desk::new();
    // The separate welcome-back summary goes through Omarchy, not the
    // fallback notify-send. Count and check both.
    d.program("omarchy-notification-send", "echo summary >> \"$BLOODLINE_ROOT/summary\"");
    d.program("notify-send", "echo shown >> \"$BLOODLINE_ROOT/notices\"; echo 17; exec sleep 30");
    d.good(&["ws", "desk.locked", r#"{"locked":true}"#]);
    d.good(&["ws", "desk.test"]);
    d.good(&["stop"]);
    has!(d.good(&["ws", "desk.state"]), "\"away\"");
    assert!(!d.root.join("notices").exists());
    assert!(!d.root.join("summary").exists());
    d.good(&["ws", "desk.locked", r#"{"locked":false}"#]);
    let start = std::time::Instant::now();
    while ["notices", "summary"].iter().any(|name| fs::read(d.root.join(name)).unwrap_or_default().is_empty()) {
        assert!(start.elapsed().as_secs() < 5);
        pause(20)
    }
    assert_eq!(fs::read_to_string(d.root.join("notices")).unwrap(), "shown\n");
    assert_eq!(fs::read_to_string(d.root.join("summary")).unwrap(), "summary\n");
}

#[test]
fn setup_reports_the_live_binding_not_the_text_it_wrote() {
    let d = Desk::new();
    let first = d.good(&["setup", "--yes"]);
    has!(first, "Hyprland doesn't know the key", "Alt+B", "Alt+K", "bloodline open");
    assert!(!first.contains("Super+B shows"));
    fs::write(d.root.join("binds"), json!([{"description":"Bloodline","key":"Y","modmask":64}]).to_string()).unwrap();
    has!(d.good(&["setup", "--yes"]), "Super+Y shows the panel");
}

#[test]
fn routine_alert_survives_quiet_restart_and_a_failed_delivery() {
    let d = Desk::new();
    d.program(
        "omarchy-notification-send",
        r#"
        case "$*" in *"Routine failed"*) ;; *) exit 0;; esac
        mark=$BLOODLINE_ROOT
        if [ ! -e "$mark/tried" ]; then touch "$mark/tried"; exit 1; fi
        printf '%s\n' "$@" >"$mark/notice.part"
        mv "$mark/notice.part" "$mark/notice"
    "#,
    );
    let ws = |op: &str, arg: Value| -> Value { serde_json::from_str(&d.good(&["ws", op, &arg.to_string()])).unwrap() };
    ws("desk.locked", json!({"locked":true}));
    let r = ws("routine.put", json!({"name":"Check <b> & --exec","instructions":"test","schedule":"every hour","engine":"none"}));
    ws("routine.run", json!({"id":r["id"]}));
    let start = std::time::Instant::now();
    while ws("routine.alerts", json!({}))[0]["kind"] != "failure" {
        assert!(start.elapsed().as_secs() < 8);
        pause(20)
    }
    // Lose the daemon while the desktop is quiet, as on a crash.
    let pid = d.h.status()["pid"].as_i64().unwrap();
    assert_eq!(unsafe { libc::kill(pid as i32, libc::SIGKILL) }, 0);
    // Its program is gone from /proc a moment before its socket is.
    while Path::new(&format!("/proc/{pid}")).exists() {
        assert!(start.elapsed().as_secs() < 10);
        pause(20);
    }
    assert!(!d.root.join("tried").exists());
    ws("desk.locked", json!({"locked":false}));
    while !d.root.join("notice").exists() {
        assert!(start.elapsed().as_secs() < 15);
        pause(20)
    }
    let note = fs::read_to_string(d.root.join("notice")).unwrap();
    has!(note, "Routine failed", "Check &lt;b&gt; &amp; --exec");
    assert!(!note.lines().any(|s| s == "--exec"));
    let db = rusqlite::Connection::open(d.h.dir.join("workspace.db")).unwrap();
    while !db.query_row("SELECT EXISTS(SELECT 1 FROM desk WHERE name='alert-seq')", [], |r| r.get::<_, bool>(0)).unwrap() {
        assert!(start.elapsed().as_secs() < 15);
        pause(20)
    }
}

#[test]
fn the_copy_before_restore_survives_the_clock_going_back() {
    let d = Desk::new();
    d.good(&["ws", "task.new", r#"{"title":"Today"}"#]);
    let dir = d.h.dir.join("backups");
    fs::create_dir(&dir).unwrap();
    for stamp in 4102444800u64..4102444803 {
        d.good(&["backup", dir.join(format!("{stamp}.bloodline")).to_str().unwrap()]);
    }
    d.good(&["ws", "task.new", r#"{"title":"Only here"}"#]);
    let said = d.good(&["restore", dir.join("4102444802.bloodline").to_str().unwrap()]);
    let kept = said.split("What was here before is in ").nth(1).unwrap().split(".\n").next().unwrap();
    assert!(Path::new(kept).is_file(), "{said}");
    assert_eq!(fs::read_dir(dir).unwrap().count(), 3);
}

#[test]
fn the_oldest_of_three_backups_can_still_be_restored() {
    let d = Desk::new();
    d.good(&["ws", "task.new", r#"{"title":"Before"}"#]);
    let dir = d.h.dir.join("backups");
    fs::create_dir(&dir).unwrap();
    for stamp in 1..=3 {
        d.good(&["backup", dir.join(format!("{stamp}.bloodline")).to_str().unwrap()]);
    }
    d.good(&["ws", "task.new", r#"{"title":"After"}"#]);
    d.good(&["restore", dir.join("1.bloodline").to_str().unwrap()]);
    assert!(!d.good(&["ws", "task.list"]).contains("After"));
}

#[test]
fn the_version_without_login_tables_gets_a_rollback_copy() {
    let d = Desk::new();
    d.good(&["ws", "task.new", r#"{"title":"Kept"}"#]);
    d.good(&["stop"]);
    let db = rusqlite::Connection::open(d.h.dir.join("workspace.db")).unwrap();
    db.execute_batch(
        "DELETE FROM migration WHERE module='logins';
         DROP TRIGGER login_moved; DROP TRIGGER login_block;
         DROP TABLE login_last; DROP TABLE login_choice; DROP TABLE login_move; DROP TABLE key_attempt;",
    )
    .unwrap();
    drop(db);
    d.good(&["ws", "task.list"]);
    let copy = fs::read_dir(d.h.dir.join("backups")).unwrap().next().unwrap().unwrap().path();
    let db = rusqlite::Connection::open(copy).unwrap();
    assert_eq!(db.query_row("SELECT title FROM task", [], |r| r.get::<_, String>(0)).unwrap(), "Kept");
    assert_eq!(db.query_row("SELECT count(*) FROM migration WHERE module='logins'", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
}

#[test]
fn a_backup_does_not_silently_leave_out_broken_settings() {
    let d = Desk::new();
    d.good(&["ws", "task.list"]);
    d.good(&["stop"]);
    fs::write(d.h.dir.join("config.json"), r#"{"access":"rea"#).unwrap();
    let file = d.root.join("incomplete");
    assert!(!d.run(&["backup", file.to_str().unwrap()]).1);
    assert!(!file.exists());
}

#[test]
fn a_new_backup_does_not_export_pictures_from_a_replaced_workspace() {
    let d = Desk::new();
    d.good(&["ws", "task.list"]);
    let empty = d.root.join("empty");
    d.good(&["backup", empty.to_str().unwrap()]);
    d.good(&["ws", "blob.put", r#"{"data":"T3JwaGFuQ2FuYXJ5","last":true}"#]);
    d.good(&["restore", empty.to_str().unwrap()]);
    let saved = d.root.join("saved");
    d.good(&["backup", saved.to_str().unwrap()]);
    assert!(!fs::read(saved).unwrap().windows(12).any(|s| s == b"OrphanCanary"));
}

#[test]
fn a_restore_blocked_by_a_directory_leaves_his_current_notes_alone() {
    let d = Desk::new();
    d.good(&["ws", "task.list"]);
    let note = d.h.dir.join("memory/first.md");
    let skill = d.h.dir.join("skills/last");
    fs::create_dir_all(note.parent().unwrap()).unwrap();
    fs::create_dir_all(skill.parent().unwrap()).unwrap();
    fs::write(&note, "old").unwrap();
    fs::write(&skill, "skill").unwrap();
    let saved = d.root.join("saved");
    d.good(&["backup", saved.to_str().unwrap()]);
    fs::write(&note, "current").unwrap();
    fs::remove_file(&skill).unwrap();
    fs::create_dir(skill).unwrap();
    assert!(!d.run(&["restore", saved.to_str().unwrap()]).1);
    assert_eq!(fs::read_to_string(note).unwrap(), "current");
    assert!(!d.h.dir.join("workspace.next").exists());
}

#[test]
fn a_backup_can_restore_a_missing_picture() {
    let d = Desk::new();
    let part = d.good(&["ws", "blob.put", r#"{"data":"aGk=","last":true}"#]);
    let id = serde_json::from_str::<Value>(&part).unwrap()["id"].as_str().unwrap().to_owned();
    let saved = d.root.join("saved");
    d.good(&["backup", saved.to_str().unwrap()]);
    let picture = d.h.dir.join("blobs").join(id);
    fs::remove_file(&picture).unwrap();
    d.good(&["restore", saved.to_str().unwrap()]);
    assert_eq!(fs::read(picture).unwrap(), b"hi");
}
