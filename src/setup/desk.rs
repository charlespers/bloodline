//! The key and the panel's place, on the desktop he uses. Each takes a file of ours and at most one line in a file of his, which
//! the desktop passes over when ours is gone.
use super::{Is, Is::*, Place, Result, fail, gone, keep_copy, ours, program, put, run, show, stands, unedited};
use crate::paths;
use crate::workspace::parts::desk::dock::{self, Desktop};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

/// Free in Omarchy 4.6.3. The first that is also free on this machine is taken.
const KEYS: [&str; 6] = ["B", "Y", "U", "Z", "N", "D"];
const ALL: [Desktop; 5] = [Desktop::Hyprland, Desktop::Sway, Desktop::Niri, Desktop::Kde, Desktop::Gnome];
const EXTENSION: &str = "bloodline@bloodline.io";
/// A new file of settings begins with this where he had none of his own.
const STOCK_SWAY: &str = "include /etc/sway/config\n";

/// What one desktop needs.
struct Way {
    file: PathBuf,
    comment: &'static str,
    body: &'static str,
    /// What stands before the key in the file.
    before: &'static str,
    /// His file, and our line in it.
    line: Option<(PathBuf, String)>,
}
fn way(p: &Place, desktop: Desktop) -> Option<Way> {
    let config = |name: &str| p.config.join(name);
    Some(match desktop {
        Desktop::Hyprland => {
            let (main, file) = (p.hyprland(), config("hypr/bloodline.lua"));
            // Omarchy's settings find ours by name. Hyprland alone has no such list of places.
            let named = fs::read_to_string(&main).is_ok_and(|t| t.contains("require(\"hypr.") || t.contains("default/hypr"));
            let find = if named { "require, \"hypr.bloodline\"".into() } else { format!("dofile, {:?}", file.display().to_string()) };
            Way {
                file,
                comment: "--",
                body: include_str!("../../setup/bloodline.lua"),
                before: "o.bind(\"SUPER + ",
                line: Some((main, format!("pcall({find}) -- bloodline setup"))),
            }
        }
        Desktop::Sway => {
            let old = paths::home().join(".sway/config");
            let main = if old.exists() { old } else { config("sway/config") };
            Way {
                file: main.with_file_name("bloodline.conf"),
                comment: "#",
                body: include_str!("../../setup/sway.conf"),
                before: "bindsym --no-warn Mod4+",
                line: Some((main, "include bloodline.conf".into())),
            }
        }
        // With one mistake in any file niri drops all his settings. So nothing of ours lies there when it starts: we write it into the
        // folder of the session then, and only if niri finds no mistake in it.
        Desktop::Niri => Way {
            file: dock::runtime("bloodline.kdl"),
            comment: "//",
            body: include_str!("../../setup/niri.kdl"),
            before: "    Super+",
            line: Some((
                config("niri/config.kdl"),
                format!(
                    "spawn-at-startup {:?} \"dock\" \"--ready\"; include optional=true {:?} // bloodline setup",
                    program(),
                    dock::runtime("bloodline.kdl").display().to_string()
                ),
            )),
        },
        Desktop::Kde => Way {
            file: p.data().join("applications/bloodline-panel.desktop"),
            comment: "#",
            body: include_str!("../../setup/kde.desktop"),
            before: "X-KDE-Shortcuts=Meta+",
            line: None,
        },
        Desktop::Gnome => Way {
            file: p.data().join("gnome-shell/extensions").join(EXTENSION).join("extension.js"),
            comment: "//",
            body: include_str!("../../setup/gnome/extension.js"),
            before: "grab_accelerator('<Super>",
            line: None,
        },
        Desktop::Other => return None,
    })
}
/// What GNOME reads of an extension before its code.
const ABOUT: &str = include_str!("../../setup/gnome/metadata.json");
impl Way {
    fn about(&self) -> Option<PathBuf> {
        self.file.ends_with("extension.js").then(|| self.file.with_file_name("metadata.json"))
    }
    fn key(&self, desktop: Desktop) -> String {
        let had = fs::read_to_string(&self.file).unwrap_or_default();
        if let Some(rest) = had.split(self.before).nth(1) {
            return rest.chars().take_while(char::is_ascii_alphanumeric).collect::<String>().to_uppercase();
        }
        let taken = taken(desktop, self);
        KEYS.iter().find(|key| !taken(key)).unwrap_or(&KEYS[0]).to_string()
    }
    fn text(&self, desktop: Desktop, id: &str) -> String {
        let key = self.key(desktop);
        let key = if matches!(desktop, Desktop::Gnome | Desktop::Sway) { key.to_lowercase() } else { key };
        let text = self.body.replace("chrome-ID", &format!("chrome-{id}")).replace("KEPT_AT", &dock::kept().display().to_string());
        ours(self.comment, &text.replace("KEY", &key).replace("ROOM", &dock::room().display().to_string()).replace("PROGRAM", &program()))
    }
    fn has_line(&self) -> bool {
        self.line.as_ref().is_none_or(|(main, line)| fs::read_to_string(main).is_ok_and(|t| t.lines().any(|l| l.trim() == line)))
    }
}
/// Whether something of his has the key already.
fn taken(desktop: Desktop, way: &Way) -> impl Fn(&str) -> bool {
    let binds: Vec<Value> = match desktop {
        Desktop::Hyprland => run("hyprctl", &["-j", "binds"]).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default(),
        _ => vec![],
    };
    // Plasma has Super+B for the power profile, and writes that down only later.
    let mut text = if desktop == Desktop::Kde { "meta+b\n".to_string() } else { String::new() };
    let more = match desktop {
        Desktop::Sway | Desktop::Niri => {
            way.line.as_ref().and_then(|(main, _)| fs::read_to_string(main).or(fs::read_to_string("/etc/sway/config")).ok())
        }
        Desktop::Kde => fs::read_to_string(paths::home().join(".config/kglobalshortcutsrc")).ok(),
        Desktop::Gnome => run("gsettings", &["list-recursively"]),
        _ => None,
    };
    text += &more.unwrap_or_default().to_lowercase();
    move |key| {
        const SUPER: i64 = 64;
        let key = key.to_lowercase();
        let named = |b: &Value| b["key"].as_str().is_some_and(|k| k.eq_ignore_ascii_case(&key));
        binds.iter().any(|b| [SUPER, SUPER + 8, SUPER + 9].iter().any(|m| b["modmask"] == *m) && named(b))
            || ["$mod+", "mod4+", "mod+", "super+", "meta+", "<super>"].iter().any(|with| {
                text.match_indices(&format!("{with}{key}")).any(|(at, found)| {
                    // Not the start of another word, and not with one more key held.
                    let after = text[at + found.len()..].chars().next();
                    let before = text[..at].chars().next_back();
                    !after.is_some_and(|c| c.is_ascii_alphanumeric())
                        && !before.is_some_and(|c| c.is_ascii_alphanumeric() || "+>".contains(c))
                })
            })
    }
}

pub fn says(p: &Place) -> String {
    let desktop = dock::desktop();
    let Some(way) = way(p, desktop) else { return String::new() };
    let key = way.key(desktop);
    let shot = if matches!(desktop, Desktop::Kde | Desktop::Gnome) {
        String::new()
    } else {
        format!(" and captures an area with Super+Alt+{key}")
    };
    let line = way
        .line
        .as_ref()
        .map_or(String::new(), |(main, _)| format!(", and one line at the end of {}. A copy of yours is kept first", show(main)));
    let more = if desktop == Desktop::Gnome { " GNOME loads it when you sign in the next time." } else { "" };
    format!("Shows the panel at the side of the screen with Super+{key}{shot}: a file of ours, {}{line}.{more}", show(&way.file))
}
pub fn check(p: &Place) -> Is {
    let desktop = dock::desktop();
    let Some(way) = way(p, desktop) else {
        return Not("This desktop has no way to keep a place for the panel. It opens at the side of Chrome, with Alt+B there.".into());
    };
    if let Some(why) = missing(p, desktop, &way) {
        return Not(why);
    }
    let Some(id) = p.id() else { return Todo("It needs the panel first.".into()) };
    if !stands(&way.file, &way.text(desktop, &id)) || way.about().is_some_and(|f| fs::read_to_string(f).ok().as_deref() != Some(ABOUT)) {
        return Todo("The key and the window's rules are missing.".into());
    }
    if let Some((main, _)) = way.line.as_ref().filter(|_| !way.has_line()) {
        return Todo(format!("{} doesn't load them.", show(main)));
    }
    if desktop == Desktop::Gnome && !enabled().contains(&EXTENSION.to_string()) {
        return Todo("GNOME isn't told to use the extension.".into());
    }
    Done
}
/// Why it can't be done here, if it can't.
fn missing(p: &Place, desktop: Desktop, way: &Way) -> Option<String> {
    let version = |text: Option<String>| -> Option<u32> {
        text?.split(|c: char| !c.is_ascii_digit() && c != '.').find(|w| w.contains('.'))?.split('.').next()?.parse().ok()
    };
    match desktop {
        Desktop::Hyprland if !p.hyprland().exists() => Some("There is no Hyprland configuration in Lua here.".into()),
        Desktop::Niri if way.line.as_ref().is_some_and(|(main, _)| !main.exists()) => Some("niri has no settings here yet.".into()),
        // `optional` came with 26.04.
        Desktop::Niri if version(run("niri", &["--version"])).is_none_or(|v| v < 26) => Some("It needs niri 26.04 or newer.".into()),
        Desktop::Kde if version(run("kwin_wayland", &["--version"])).is_none_or(|v| v < 6) => Some("It needs Plasma 6.".into()),
        Desktop::Kde | Desktop::Gnome if std::env::var("XDG_SESSION_TYPE").is_ok_and(|t| t == "x11") => {
            Some("It needs a Wayland session. The panel opens at the side of Chrome, with Alt+B there.".into())
        }
        _ => None,
    }
}
pub fn apply(p: &Place) -> Result<()> {
    let desktop = dock::desktop();
    let way = way(p, desktop).ok_or("This desktop has no way to do it.")?;
    let id = p.id().ok_or("The panel isn't installed.")?;
    let text = way.text(desktop, &id);
    if let Some(about) = way.about() {
        put(&about, ABOUT.as_bytes())?
    }
    // Asked before anything of ours changes.
    let sound = way.line.as_ref().is_some_and(|(main, _)| main.exists() && sound(desktop, main));
    let had = fs::read(&way.file).ok();
    // The one for niri is never his: it is made anew each time.
    if desktop == Desktop::Niri || !stands(&way.file, &text) {
        put(&way.file, text.as_bytes())?
    }
    if let Some((main, line)) = &way.line {
        let before = match fs::read_to_string(main) {
            Err(_) if desktop == Desktop::Sway => STOCK_SWAY.into(),
            read => read.map_err(fail(main))?,
        };
        if !way.has_line() {
            keep_copy(main)?;
            put(main, with_line(&before, line).as_bytes())?
        }
        // Not one start of his desktop with settings that it can't read.
        if sound && !self::sound(desktop, main) {
            put(main, before.as_bytes())?;
            match had {
                Some(had) => put(&way.file, &had)?,
                None => gone(&way.file)?,
            }
            return Err("The desktop can't read its settings with ours, so they are as they were.".into());
        }
    }
    match desktop {
        // It loads a changed main file by itself, but not a changed file of ours.
        Desktop::Hyprland => drop(run("hyprctl", &["reload"])),
        // A reload would put back everything he changed since he signed in.
        Desktop::Sway => text.lines().filter(|l| !l.is_empty() && !l.starts_with('#')).for_each(|line| drop(run("swaymsg", &["--", line]))),
        Desktop::Niri => drop(run("niri", &["msg", "action", "load-config-file"])),
        Desktop::Kde => drop(run("kbuildsycoca6", &[])),
        Desktop::Gnome => {
            let mut all = enabled();
            if !all.contains(&EXTENSION.to_string()) {
                all.push(EXTENSION.into());
                enable(&all)?
            }
        }
        Desktop::Other => {}
    }
    Ok(())
}
/// Whether the desktop can read its settings, asked of the desktop itself. True where it can't be asked.
fn sound(desktop: Desktop, main: &Path) -> bool {
    let main = main.display().to_string();
    match desktop {
        // It ends well also when it found errors.
        Desktop::Sway => paths::which("sway").is_none_or(|sway| {
            let out = std::process::Command::new("timeout").arg("5").arg(sway).args(["-C", "-c", &main]).output();
            out.is_ok_and(|o| !String::from_utf8_lossy(&[o.stdout, o.stderr].concat()).contains("Error(s) loading config"))
        }),
        Desktop::Niri => paths::which("niri").is_none() || run("niri", &["validate", "-c", &main]).is_some(),
        _ => true,
    }
}
fn enabled() -> Vec<String> {
    let text = run("gsettings", &["get", "org.gnome.shell", "enabled-extensions"]).unwrap_or_default();
    text.split('\'').skip(1).step_by(2).map(String::from).collect()
}
fn enable(all: &[String]) -> Result<()> {
    let list = all.iter().map(|e| format!("'{e}'")).collect::<Vec<_>>().join(", ");
    run("gsettings", &["set", "org.gnome.shell", "enabled-extensions", &format!("[{list}]")])
        .map(|_| ())
        .ok_or("GNOME didn't take the extension into its list.".into())
}
/// At the start of the session, for a desktop whose settings of ours are written then.
pub fn ready() -> Result<()> {
    let p = Place::here();
    if way(&p, dock::desktop()).is_some_and(|w| w.has_line()) { apply(&p) } else { Ok(()) }
}
/// Asks the desktop whether it has the key: how he presses it, or what is wrong, or what has to happen first. None when this isn't
/// set up here.
pub fn works(p: &Place) -> Option<std::result::Result<String, Is>> {
    let desktop = dock::desktop();
    let way = way(p, desktop)?;
    if !way.file.exists() {
        return None;
    }
    let main = way.line.as_ref().map(|(main, _)| main);
    let press = format!("Super+{} shows the panel at the side, and puts it away.", way.key(desktop));
    let no = |why: &str| Some(Err(Todo(why.to_string())));
    let later = |why: &str| Some(Err(Not(why.to_string())));
    match desktop {
        Desktop::Hyprland => {
            let binds: Vec<Value> = serde_json::from_str(&run("hyprctl", &["-j", "binds"])?).ok()?;
            // A line in a Lua file does not mean Hyprland took the binding.
            match binds.iter().find(|b| b["description"] == "Bloodline" && b["modmask"] == 64).and_then(|b| b["key"].as_str()) {
                Some(key) => Some(Ok(format!("Super+{} shows the panel at the side, and puts it away.", key.to_uppercase()))),
                None => {
                    let errors = run("hyprctl", &["configerrors"]).unwrap_or_default();
                    no(format!("Hyprland doesn't know the key. {}", errors.trim().trim_start_matches("no errors")).trim())
                }
            }
        }
        Desktop::Sway | Desktop::Niri if main.is_some_and(|main| !sound(desktop, main)) => {
            no(&format!("The desktop finds a mistake in {}. Until it is mended, some of your settings are missing.", show(main?)))
        }
        Desktop::Kde => {
            let key = way.key(desktop).bytes().next().unwrap_or(b'Y') as i64 + 0x1000_0000;
            let ask = ["--user", "call", "org.kde.kglobalaccel", "/kglobalaccel", "org.kde.KGlobalAccel", "action", "i", &key.to_string()];
            // It reads a new launcher some moments after it was told.
            let known = (0..20).any(|i| {
                std::thread::sleep(std::time::Duration::from_millis(if i == 0 { 0 } else { 100 }));
                run("busctl", &ask).is_some_and(|who| who.contains("bloodline-panel"))
            });
            if known { Some(Ok(press)) } else { later("Plasma doesn't know the key yet. It does once you sign out and in.") }
        }
        Desktop::Gnome => match run(
            "gdbus",
            &"introspect --session --dest org.gnome.Shell --object-path /io/bloodline/Dock".split(' ').collect::<Vec<_>>(),
        ) {
            Some(said) if said.contains("Toggle") => Some(Ok(press)),
            _ => later("GNOME loads it when you sign in the next time. Sign out and in once. Until then, press Alt+B in Chrome."),
        },
        _ => Some(Ok(press)),
    }
}
pub fn there(p: &Place) -> bool {
    ALL.iter().filter_map(|d| way(p, *d)).any(|w| unedited(&w.file, w.comment) || w.line.is_some() && w.has_line())
}
/// On every desktop he may have done it on.
pub fn remove(p: &Place) -> Result<()> {
    for (desktop, way) in ALL.iter().filter_map(|d| Some((*d, way(p, *d)?))) {
        if let Some((main, line)) = way.line.as_ref().filter(|_| way.has_line()) {
            let text = without_line(&fs::read_to_string(main).map_err(fail(main))?, line);
            if desktop == Desktop::Sway && text == STOCK_SWAY && !paths::state().join("copies/config").exists() {
                gone(main)?;
                let _ = fs::remove_dir(main.parent().unwrap());
            } else {
                put(main, text.as_bytes())?
            }
        }
        if !unedited(&way.file, way.comment) {
            continue;
        }
        let key = way.key(desktop).to_lowercase();
        gone(&way.file)?;
        if let Some(about) = way.about() {
            gone(&about)?;
            let _ = fs::remove_dir(about.parent().unwrap());
            enable(&enabled().into_iter().filter(|e| e != EXTENSION).collect::<Vec<_>>())?
        }
        match desktop {
            Desktop::Hyprland => drop(run("hyprctl", &["reload"])),
            Desktop::Sway => {
                for keys in ["Mod4+", "Mod4+Mod1+"] {
                    run("swaymsg", &["unbindsym", &format!("{keys}{key}")]);
                }
                let _ = fs::remove_dir(way.file.parent().unwrap());
            }
            Desktop::Niri => drop(run("niri", &["msg", "action", "load-config-file"])),
            Desktop::Kde => drop(run("kbuildsycoca6", &[])),
            _ => {}
        }
    }
    gone(&dock::kept())
}
fn with_line(text: &str, line: &str) -> String {
    if text.is_empty() || text.ends_with('\n') { format!("{text}{line}\n") } else { format!("{text}\n{line}") }
}
fn without_line(text: &str, line: &str) -> String {
    match text.strip_suffix(&format!("\n{line}")) {
        Some(before) => before.into(),
        None => text.split_inclusive('\n').filter(|l| l.trim() != line).collect(),
    }
}

#[test]
fn taking_the_line_out_gives_the_file_back_as_it_was() {
    for text in ["", "a\n", "a\nb", "a\r\nb\r\n", "\n\n"] {
        assert_eq!(without_line(&with_line(text, "ours"), "ours"), text);
    }
}
