//! `bloodline doctor`: tests every link of the chain, and names the command that repairs what is broken.
use crate::paths::{self, Result};
use crate::setup::{Is, Place, STEPS};
use crate::workspace::bridge;
use serde_json::{Value, json};
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

enum Found {
    Fine(String),
    /// Not wrong, and good to know.
    Not(String),
    /// What is wrong, and what repairs it.
    Broken(String, String),
}
use Found::{Broken, Fine, Not};

pub fn command(fix: bool) -> Result<bool> {
    let place = Place::here();
    if fix && place.id().is_some() {
        for step in STEPS.iter().filter(|s| !s.root && matches!((s.check)(&place), Is::Todo(_))) {
            match step.repair(&place) {
                Ok(()) => println!("Repaired {}.", step.name),
                Err(e) => println!("Could not repair {}: {e}", step.name),
            }
        }
    }
    let mut fine = true;
    let found = checks(&place);
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) }; // `bloodline doctor | head` ends quietly
    for (name, found) in found {
        match found {
            Fine(text) => println!("ok   {name}: {text}"),
            Not(text) => println!("-    {name}: {text}"),
            Broken(what, repair) => {
                fine = false;
                println!("FAIL {name}: {what}{}", if repair.is_empty() { String::new() } else { format!(" Repair it with: {repair}") })
            }
        }
    }
    Ok(fine)
}

/// The same for the panel. `mend` says who can: "here" at once, "terminal" with his password, or nobody but him.
pub fn seen() -> Value {
    let place = Place::here();
    let root = |name: &str| STEPS.iter().find(|s| s.name == name).map(|s| s.root);
    let all = checks(&place).into_iter().filter(|(name, _)| *name != "this thread").map(|(name, found)| {
        let (state, text, mend) = match found {
            Fine(text) => ("fine", text, None),
            Not(text) if name == "panel" || name == "system check" => ("not", text, Some("terminal")),
            Not(text) => ("not", text, None),
            Broken(text, _) => {
                ("broken", text, if name == "hyprland" { Some("here") } else { root(name).map(|r| if r { "terminal" } else { "here" }) })
            }
        };
        json!({"name":name,"state":state,"text":text,"mend":mend})
    });
    all.collect::<Vec<_>>().into()
}
pub fn mend(name: &str) -> Result<()> {
    if name == "hyprland" {
        let hyprctl = paths::which("hyprctl").ok_or("Hyprland isn't here.")?;
        return if Command::new(hyprctl).arg("reload").output().is_ok_and(|o| o.status.success()) {
            Ok(())
        } else {
            Err("Hyprland did not reload.".into())
        };
    }
    if name == "system check" {
        return if crate::ask::in_terminal(&["setup", "--system-check"]) {
            Ok(())
        } else {
            Err("No terminal opened. In one of yours, run: bloodline setup --system-check".into())
        };
    }
    let step = STEPS.iter().find(|s| s.name == name).ok_or("There is nothing to repair by that name.")?;
    if step.root {
        return if crate::ask::in_terminal(&["setup"]) {
            Ok(())
        } else {
            Err("No terminal opened. In one of yours, run: bloodline setup".into())
        };
    }
    step.repair(&Place::here())
}
fn storage() -> Found {
    let dir = paths::state();
    if !dir.exists()
        && let Err(e) = paths::private_dir(&dir)
    {
        return Broken(format!("Could not make the state folder. Check free space and permissions. {e}"), String::new());
    }
    let test = || -> io::Result<()> {
        let file = dir.join(format!(".check-{}", paths::random()));
        let mut probe = std::fs::File::create_new(&file)?;
        std::fs::remove_file(file)?;
        probe.write_all(&[0; 4096])?;
        probe.sync_data()
    };
    match test() {
        Ok(()) => Fine(dir.display().to_string()),
        Err(e) if matches!(e.raw_os_error(), Some(libc::ENOSPC | libc::EDQUOT)) => {
            Broken(format!("The disk is full. Free some space for {}.", dir.display()), String::new())
        }
        Err(_) => Broken(format!("Could not write to {}. Check the folder and its permissions.", dir.display()), String::new()),
    }
}

fn checks(place: &Place) -> Vec<(&'static str, Found)> {
    let or = |found: Result<String>, repair: &str| found.map_or_else(|e| Broken(e, repair.into()), Fine);
    let version = |blood: PathBuf| {
        let out = Command::new(&blood).arg("version").output();
        out.map(|o| format!("{} {}", blood.display(), String::from_utf8_lossy(&o.stdout).trim())).map_err(|e| e.to_string())
    };
    let file = paths::config_file();
    let config = paths::config().map(|_| file.display().to_string() + if file.exists() { "" } else { " (optional, using defaults)" });
    let mut all = vec![
        ("blood-browser", or(paths::blood().and_then(version), "")),
        ("chrome", or(paths::chrome().map(|p| p.display().to_string()), "")),
        ("config", or(config, "")),
        ("state", storage()),
        ("this thread", Fine(paths::thread())),
    ];
    if cfg!(not(target_os = "linux")) {
        return all;
    }
    all.push(("agents", agents()));
    all.extend(protection());
    if !place.share.exists() {
        all.push(("panel", Not("Not set up. Do it with: bloodline setup".into())));
        return all;
    }
    for step in STEPS {
        all.push((
            step.name,
            match (step.check)(place) {
                Is::Done => Fine("in place".into()),
                Is::Not(why) => Not(why),
                Is::Todo(why) => Broken(why, if step.root { "bloodline setup" } else { "bloodline doctor --fix" }.into()),
            },
        ));
    }
    if let Some(found) = pressed() {
        all.push(("hyprland", found))
    }
    let answers = as_chrome(place);
    let called = answers.is_ok().then(|| bridge::once("desk.profiles", json!({}))).and_then(Result::ok);
    all.push(("answer", or(answers, "bloodline stop --force")));
    if let Some(profiles) = called {
        let shown = profiles.as_array().into_iter().flatten().any(|p| p["allowed"] == true);
        all.push((
            "profile",
            if shown { Fine("the panel has called".into()) } else { Not("The panel hasn't called yet. Open Chrome.".into()) },
        ));
        all.extend(keys(place))
    }
    all
}

/// The two keys that Chrome gives to its address bar, and lets only the user move.
fn keys(place: &Place) -> Vec<(&'static str, Found)> {
    let id = place.id().unwrap_or_default();
    let mut set = Vec::new();
    for profile in std::fs::read_dir(place.chrome()).into_iter().flatten().flatten() {
        let Ok(text) = std::fs::read(profile.path().join("Preferences")) else { continue };
        let Ok(settings) = serde_json::from_slice::<Value>(&text) else { continue };
        for (key, what) in settings["extensions"]["commands"].as_object().into_iter().flatten() {
            if what["extension"] == id {
                set.push((key.trim_start_matches("linux:").to_string(), what["command_name"].as_str().unwrap_or_default().to_string()))
            }
        }
    }
    let there = |command: &str| set.iter().find(|(_, c)| c == command).map(|(key, _)| Fine(key.clone()));
    [("key: panel", "_execute_action", "Ctrl+E"), ("key: find", "find", "Ctrl+K")]
        .map(|(name, command, key)| {
            (name, there(command).unwrap_or(Not(format!("Not set. In Chrome, open chrome://extensions/shortcuts and press {key} there."))))
        })
        .into()
}

/// Whether Hyprland has the key. None when it isn't running here.
fn pressed() -> Option<Found> {
    let ask = |what: &[&str]| {
        let out = Command::new("timeout").arg("3").arg(paths::which("hyprctl")?).args(what).stdin(Stdio::null()).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    let binds: Vec<Value> = serde_json::from_str(&ask(&["-j", "binds"])?).ok()?;
    if binds.iter().any(|b| b["description"] == "Bloodline") {
        return Some(Fine("has the key".into()));
    }
    let errors = ask(&["configerrors"]).filter(|e| !e.is_empty() && e != "no errors").unwrap_or_default();
    Some(Broken(format!("It doesn't know the key. {errors}").trim().into(), "hyprctl reload".into()))
}

/// Starts what Chrome would start, says what the panel would say, and reads the answer.
fn as_chrome(place: &Place) -> Result<String> {
    let host: Value =
        std::fs::read(place.host()).ok().and_then(|t| serde_json::from_slice(&t).ok()).ok_or("Chrome has no way to bloodline.")?;
    let (path, origin) = (host["path"].as_str().unwrap_or_default(), host["allowed_origins"][0].as_str().unwrap_or_default());
    let mut child = Command::new(path)
        .arg(origin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{path} can't be started: {e}"))?;
    let (mut to, mut from) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
    let text = json!({ "id": 1, "op": "desk.state", "arg": {} }).to_string();
    let (heard, hear) = mpsc::channel();
    thread::spawn(move || {
        let mut size = [0; 4];
        let mut read = || {
            to.write_all(&(text.len() as u32).to_ne_bytes()).and_then(|_| to.write_all(text.as_bytes()))?;
            from.read_exact(&mut size)?;
            let mut answer = vec![0; u32::from_ne_bytes(size) as usize];
            from.read_exact(&mut answer).map(|_| answer)
        };
        let _ = heard.send(read());
    });
    let answer = hear.recv_timeout(Duration::from_secs(10));
    let _ = child.kill();
    let _ = child.wait();
    let answer = answer.map_err(|_| "bloodline didn't answer in 10 seconds.")?.map_err(|_| "bloodline ended before it answered.")?;
    let answer: Value = serde_json::from_slice(&answer).map_err(|e| e.to_string())?;
    // It asks a panel for its profile, and we have none.
    if answer["ok"].is_null() && answer["error"]["code"] != "unpaired" {
        return Err(format!("It answered with an error: {}", answer["error"]["message"].as_str().unwrap_or("unknown")));
    }
    Ok("bloodline answers the way Chrome asks".into())
}

/// Puts the test question and waits for its answer, or for Enter. True when he said yes.
pub fn test_question() -> Result<Option<bool>> {
    let (_, changes) = bridge::ask("watch", json!({ "scopes": ["asks"] }))?;
    let id = bridge::once("desk.test", json!({}))?["id"].as_str().unwrap_or_default().to_string();
    let (tell, told) = mpsc::channel();
    let (enter, mine) = (tell.clone(), id.clone());
    thread::spawn(move || {
        for line in changes.map_while(|l| l.ok()) {
            if serde_json::from_str::<Value>(&line).is_ok_and(|c| c["id"] == *mine && c["now"].is_null()) {
                let _ = tell.send(true);
            }
        }
        let _ = tell.send(true);
    });
    thread::spawn(move || {
        if io::stdin().read_line(&mut String::new()).is_ok_and(|n| n > 0) {
            let _ = enter.send(false);
        }
    });
    if told.recv() == Ok(false) {
        bridge::once("desk.test", json!({ "end": id }))?;
        return Ok(None);
    }
    let ask = bridge::once("ask.get", json!({ "id": id }))?;
    Ok(ask["choice"].as_str().map(|choice| choice == "yes"))
}

/// What stands beside the steps of setup: it changes the settings of other programs, or makes a key, so he says when.
pub fn beside() -> Vec<(&'static str, &'static str, &'static str)> {
    let mut all = vec![];
    if crate::hooks::stand().is_ok_and(|s| s["state"] == "missing" || s["state"] == "old") {
        all.push(("agents", "Shows Claude Code and Codex from your terminals in the panel, with their questions.", "bloodline hooks add"));
    }
    if !crate::workspace::parts::logins::vault::enrolled() {
        all.push((
            "sign-ins",
            "Makes a key in your keyring. Agents need it before they can use an account of yours.",
            "bloodline ws login.protect",
        ));
    }
    all
}
fn agents() -> Found {
    let repair = "bloodline hooks add";
    match crate::hooks::stand() {
        Err(e) => Broken(e, String::new()),
        Ok(s) => match s["state"].as_str() {
            Some("fine") => Fine("Claude Code and Codex in a terminal show in the panel".into()),
            Some("none") => Not("Neither Claude Code nor Codex is on this computer.".into()),
            Some("old") => Not(format!("What they tell the panel is from an older version. Renew it with: {repair}")),
            _ => Not(format!("Claude Code and Codex in a terminal don’t show in the panel. Change it with: {repair}")),
        },
    }
}

/// Do not start a daemon or prompt for a key while diagnosing a locked desktop.
fn protection() -> Vec<(&'static str, Found)> {
    use crate::workspace::parts::logins::vault;
    let mut checks = vec![];
    match vault::scan(false) {
        Err(e) => checks.push(("sign-ins", Not(e.message))),
        Ok(v) => {
            let (l, t) = (&v["logins"], &v["threads"]);
            let text = format!(
                "{} encrypted sign-ins, {} encrypted threads. {} plain sign-ins, {} plain threads.",
                l["encrypted"], t["encrypted"], l["plain"], t["plain"]
            );
            checks.push((
                "sign-ins",
                if v["enrolled"] == true && l["plain"] == 0 && t["plain"] == 0 {
                    Fine(text)
                } else {
                    Not(format!("{text} Protect them with: bloodline ws login.protect"))
                },
            ));
            checks.push((
                "outside encryption",
                Not(format!("{} job files, {} approval files. Chats and backups are not covered.", v["jobs"]["plain"], v["asks"]["plain"])),
            ));
        }
    }
    let has = |name| paths::which(name).is_some();
    let keyring = if !has("secret-tool") {
        Not("Install libsecret for secret-tool.".into())
    } else if !vault::enrolled() {
        Not("No key set up. Run bloodline ws login.protect.".into())
    } else if crate::workspace::socket().is_ok_and(|s| s.exists())
        && bridge::once("login.status", json!({})).is_ok_and(|v| v["locked"] == false)
    {
        Fine("Unlocked in the daemon. The collection's disk protection was not checked.".into())
    } else {
        Not("Key not checked. Run bloodline ws login.unlock.".into())
    };
    checks.push(("keyring", keyring));
    checks.push(("screen", Not("Lock needs the Omarchy bar. Sleep needs gdbus and logind. Test with bloodline ws login.status.".into())));
    checks.push(("manager", Not("Personal Chrome only. Check which extensions can run in Incognito.".into())));
    checks.push(("same user", Not("Any shell running as you can reach the files, keyring and sockets.".into())));
    checks.push((
        "private",
        Not(if has("bwrap") && has("ollama") {
            "Ollama and bubblewrap found. Namespace access and swap not checked."
        } else {
            "Requires bubblewrap and a local Ollama model."
        }
        .into()),
    ));
    let policy = std::fs::read("/usr/share/polkit-1/actions/io.bloodline.policy")
        .is_ok_and(|p| p == include_bytes!("workspace/parts/logins/io.bloodline.policy"));
    checks.push((
        "system check",
        if policy && has("pkcheck") {
            Fine("Its part of the system is in place. Turn it on under Sign-ins.".into())
        } else {
            Not("A part of the system has to be put in place first, as root.".into())
        },
    ));
    checks
}
