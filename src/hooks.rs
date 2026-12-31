//! Terminal hooks never start a daemon. Empty stdout leaves the decision to the terminal.
use crate::{paths, workspace};
use serde_json::{Value, json};
use std::io::{self, BufRead, BufReader, IsTerminal, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{env, fs, process};

// Only Claude permissions are known to race a live terminal prompt.
// The socket and vendor must outlive the card, in that order.
pub fn wait(vendor: &str, event: &str) -> Duration {
    if vendor == "claude" && event == "PermissionRequest" { crate::ask::LONGEST } else { Duration::from_secs(55) }
}

pub fn run(vendor: Option<&str>, rest: bool) -> paths::Result<bool> {
    if rest {
        if let Some(text) = resting() {
            let _ = write!(io::stderr(), "{text}");
            process::exit(2);
        }
        return Ok(true);
    }
    if let Some(reply) = send(vendor) {
        let _ = writeln!(io::stdout(), "{reply}");
    }
    Ok(true)
}
/// Claude Code starts this when it comes to rest, and lets it run beside the session. When he hands a page over it ends with 2, which is
/// Claude Code's own way to be woken (`asyncRewake`). So nobody types in his terminal, and an idle agent starts at once. It sleeps until
/// it is called or the session ends. The next one takes its place.
fn resting() -> Option<String> {
    use std::os::fd::AsRawFd;
    let mut raw = Vec::new();
    io::stdin().take(2 << 20).read_to_end(&mut raw).ok()?;
    if env::var("CLAUDE_CODE_ENTRYPOINT").as_deref() != Ok("cli") || env::var_os("T3CODE_THREAD_ID").is_some() {
        return None;
    }
    let event: Value = serde_json::from_slice(&raw).ok()?;
    let page = || {
        let mut link = UnixStream::connect(workspace::socket().ok()?).ok()?;
        let event = json!({"hook_event_name":"Idle","session_id":event["session_id"],"cwd":event["cwd"]});
        writeln!(link, "{}", json!({"id":1,"op":"thread.hook","arg":{"vendor":"claude","event":event}})).ok()?;
        link.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
        let mut line = String::new();
        BufReader::new(link).read_line(&mut line).ok()?;
        let reply: Value = serde_json::from_str(&line).ok()?;
        Some(reply["ok"]["hookSpecificOutput"]["additionalContext"].as_str()?.to_string())
    };
    let agent = workspace::parts::agents::above(process::id() as i32, "claude")?;
    let door = door(agent);
    if let Ok(mut before) = UnixStream::connect(&door) {
        let _ = before.write_all(b"next");
    }
    let _ = fs::remove_file(&door);
    let calls = std::os::unix::net::UnixListener::bind(&door).ok()?;
    // Something may have come while it was at work.
    if let Some(text) = page() {
        return Some(text);
    }
    // Where the system can't tell us that the session ended, we look once a minute.
    #[cfg(target_os = "linux")]
    let life = unsafe { libc::syscall(libc::SYS_pidfd_open, agent, 0) } as i32;
    #[cfg(not(target_os = "linux"))]
    let life = -1;
    loop {
        let on = |fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        let mut both = [on(calls.as_raw_fd()), on(life)];
        unsafe { libc::poll(both.as_mut_ptr(), 2, if life < 0 { 60_000 } else { -1 }) };
        if both[1].revents != 0 || unsafe { libc::kill(agent, 0) } != 0 {
            let _ = fs::remove_file(&door);
            return None;
        }
        if both[0].revents == 0 {
            continue;
        }
        let (mut call, _) = calls.accept().ok()?;
        let _ = call.set_read_timeout(Some(Duration::from_secs(1)));
        let mut what = String::new();
        let _ = call.read_to_string(&mut what);
        if what == "next" {
            return None;
        }
        if let Some(text) = page() {
            return Some(text);
        }
    }
}
/// Where the one that rests beside this process listens.
fn door(agent: i32) -> PathBuf {
    paths::state().join(format!("rest-{agent}"))
}
/// A terminal that was killed leaves its door behind.
pub fn tidy() {
    for file in fs::read_dir(paths::state()).into_iter().flatten().flatten() {
        let gone = |pid: i32| unsafe { libc::kill(pid, 0) } != 0;
        if file.file_name().to_str().and_then(|n| n.strip_prefix("rest-")?.parse().ok()).is_some_and(gone) {
            let _ = fs::remove_file(file.path());
        }
    }
}
pub fn call(agent: i32) -> bool {
    UnixStream::connect(door(agent)).and_then(|mut s| s.write_all(b"page")).is_ok()
}

fn send(vendor: Option<&str>) -> Option<Value> {
    let vendor = vendor.filter(|s| matches!(*s, "claude" | "codex"))?;
    // Read before leaving, even when offline: the writer may treat a broken pipe as a failed hook.
    if io::stdin().is_terminal() {
        return None;
    }
    let mut raw = Vec::new();
    if io::stdin().take(2 << 20).read_to_end(&mut raw).ok()? >= 2 << 20 {
        return None;
    }
    // T3 shares one Codex app-server: its hooks need not inherit the per-shell thread id.
    if env::var_os("T3CODE_THREAD_ID").is_some() || env::var("CODEX_INTERNAL_ORIGINATOR_OVERRIDE").as_deref() == Ok("T3 Code") {
        return None;
    }
    let mut link = UnixStream::connect(workspace::socket().ok()?).ok()?;
    let mut event: Value = serde_json::from_slice(&raw).ok()?;
    let name = event["hook_event_name"].as_str()?;
    let limit = wait(vendor, name);
    let question = name == "PreToolUse" && matches!(event["tool_name"].as_str(), Some("AskUserQuestion" | "request_user_input"));
    let blocking = name == "PermissionRequest" || question;
    let page = matches!(name, "UserPromptSubmit" | "PostToolUse");
    let mut repeat = String::new();
    if matches!(name, "PostToolUse" | "PostToolUseFailure") {
        let output = &event["tool_response"];
        let failure = name == "PostToolUseFailure"
            || output["isError"] == true
            || output["is_error"] == true
            || ["exit_code", "exitCode", "code"].iter().any(|k| output[k].as_i64().is_some_and(|code| code != 0))
            || output
                .as_str()
                .is_some_and(|s| s.lines().take(6).any(|l| l.strip_prefix("Process exited with code ").is_some_and(|n| n.trim() != "0")));
        let page = matches!(event["tool_name"].as_str(), Some("WebFetch" | "browser_navigate" | "mcp__playwright__browser_navigate"));
        if failure || page {
            repeat = paths::key(&format!(
                "{}:{}:{}",
                event["tool_name"],
                event["tool_input"],
                if failure { "failed".into() } else { output.to_string() }
            ));
        }
    }
    event.as_object_mut()?.retain(|k, _| {
        matches!(
            k.as_str(),
            "hook_event_name"
                | "session_id"
                | "agent_id"
                | "cwd"
                | "tool_name"
                | "tool_input"
                | "prompt"
                | "message"
                | "last_assistant_message"
                | "notification_type"
        )
    });
    if blocking {
        let input = event["tool_input"].to_string();
        if input.len() > 16000 || sensitive(&input) || sensitive(event["tool_name"].as_str().unwrap_or_default()) {
            event = json!({"session_id":event["session_id"],"cwd":event["cwd"],"hook_event_name":"Notification",
                "notification_type":"permission_prompt","message":"Answer in the terminal."});
        }
    }
    if !blocking {
        for key in ["prompt", "message", "last_assistant_message"] {
            if let Some(text) = event[key].as_str() {
                event[key] = text.chars().take(512).collect::<String>().into();
            }
        }
        if let Some(input) = event["tool_input"].as_object_mut() {
            input.retain(|k, v| {
                matches!(k.as_str(), "command" | "file_path" | "path" | "description")
                    && v.as_str().is_some_and(|s| s.len() <= 1024 && !sensitive(s))
            });
        }
    }
    // Claude starts its hook in a separate session with pipes, even in a terminal.
    let interactive =
        env::var("TERM").is_ok_and(|t| !t.is_empty() && t != "dumb") || env::var("CLAUDE_CODE_ENTRYPOINT").as_deref() == Ok("cli");
    let arg = json!({"interactive":interactive,"vendor":vendor,"pid":process::id(),"repeat":repeat,"event":event});
    let line = json!({"id":1,"op":"thread.hook","arg":arg}).to_string() + "\n";
    if line.len() > 256 * 1024 {
        return None;
    }
    link.set_write_timeout(Some(Duration::from_millis(100))).ok()?;
    link.write_all(line.as_bytes()).ok()?;
    link.set_read_timeout(Some(if blocking {
        limit + Duration::from_secs(5)
    } else if page {
        Duration::from_secs(2)
    } else {
        Duration::from_millis(150)
    }))
    .ok()?;
    let mut line = String::new();
    BufReader::new(link).read_line(&mut line).ok()?;
    let mut reply: Value = serde_json::from_str(&line).ok()?;
    ((blocking || page) && reply["ok"]["hookSpecificOutput"].is_object()).then(|| reply["ok"].take())
}

// Never put a credential-bearing command on a card or shorten it into a different command.
pub fn sensitive(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "password",
        "passwd",
        "authorization",
        "bearer ",
        "token",
        "secret",
        "api_key",
        "api-key",
        "apikey",
        "private key",
        "cookie",
        "sk-",
        "ghp_",
        ".credentials",
        "auth.json",
    ]
    .iter()
    .any(|key| lower.contains(key))
}
fn read(file: &Path) -> paths::Result<Option<Vec<u8>>> {
    if file.is_symlink() {
        return Err(format!("{} is a link. Edit it directly.", file.display()));
    }
    match fs::read(file) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", file.display())),
    }
}

pub fn settings(args: Vec<String>) -> paths::Result<bool> {
    let (add, yes) = match args.as_slice() {
        [action, rest @ ..] if matches!(action.as_str(), "add" | "remove") && (rest.is_empty() || rest == ["--yes"]) => {
            (action == "add", !rest.is_empty())
        }
        _ => return Err("Usage: bloodline hooks add|remove [--yes]".into()),
    };
    let edits = edits(add)?;
    if edits.is_empty() {
        println!("No changes.");
        return Ok(true);
    }
    let what = if add {
        "Show Claude Code and Codex terminal activity in Bloodline and let you answer questions there"
    } else {
        "Stop showing Claude Code and Codex terminal activity and questions in Bloodline"
    };
    if !yes {
        if !io::stdin().is_terminal() {
            println!("{what} with: bloodline hooks {} --yes", if add { "add" } else { "remove" });
            return Ok(true);
        }
        print!("{what}? [y/N] ");
        io::stdout().flush().map_err(|e| e.to_string())?;
        let mut line = String::new();
        io::stdin().read_line(&mut line).map_err(|e| e.to_string())?;
        if !line.trim().eq_ignore_ascii_case("y") {
            return Ok(true);
        }
    }
    write(edits)?;
    println!("{}", if add { AFTER } else { "Hooks removed. Restart Claude Code and Codex." });
    Ok(true)
}
pub const AFTER: &str = "Restart Claude Code and Codex where they run. Codex asks once whether you trust this: choose Trust all.";
type Edit = (PathBuf, Option<Vec<u8>>, String);
pub const VENDORS: [(&str, &str, &str, &str, &str); 2] =
    [("claude", "Claude Code", "CLAUDE_CONFIG_DIR", ".claude", "settings.json"), ("codex", "Codex", "CODEX_HOME", ".codex", "hooks.json")];
fn folder(home: &Path, var: &str, dir: &str) -> PathBuf {
    env::var_os(var).map(PathBuf::from).unwrap_or_else(|| home.join(dir))
}
/// The settings of one tool. Omarchy gives each account a folder of its own, where most files are links to the first one's.
fn files(home: &Path, (vendor, _, var, dir, name): (&str, &str, &str, &str, &str)) -> Vec<PathBuf> {
    let mut folders = workspace::parts::engines::accounts::folders(vendor);
    folders.sort_by_key(|f| *f != home.join(dir));
    folders.push(folder(home, var, dir));
    let (mut files, mut seen) = (vec![], vec![]);
    for file in folders.into_iter().map(|f| f.join(name)) {
        let real = file.canonicalize().unwrap_or_else(|_| file.clone());
        if !seen.contains(&real) {
            seen.push(real);
            files.push(file);
        }
    }
    files
}
/// How it stands: `state` is "none" (neither is here), "fine", "missing" or "old", and `running` those at work in a terminal now.
pub fn stand() -> paths::Result<Value> {
    let home = PathBuf::from(env::var_os("HOME").ok_or("Set HOME first.")?);
    let here = |v: &(&str, &str, &str, &str, &str)| paths::which(v.0).is_some() || folder(&home, v.2, v.3).is_dir();
    let names: Vec<_> = VENDORS.iter().filter(|v| here(v)).map(|v| v.1).collect();
    let todo = edits(true)?;
    let ours = |text: &Option<Vec<u8>>| text.as_ref().is_some_and(|t| String::from_utf8_lossy(t).contains("bloodline hook "));
    let state = match () {
        _ if names.is_empty() => "none",
        _ if todo.is_empty() => "fine",
        _ if todo.iter().all(|(_, before, _)| ours(before)) => "old",
        _ => "missing",
    };
    let lacks = |v: &&(&str, &str, &str, &str, &str)| todo.iter().any(|(file, ..)| files(&home, **v).contains(file));
    let running: Vec<_> = VENDORS.iter().filter(lacks).filter(|v| workspace::parts::agents::in_terminal(v.0)).map(|v| v.1).collect();
    Ok(json!({"state":state,"names":names,"running":running}))
}
/// What is missing in the settings of the two, or what of ours is there to take out. Nothing when all is as it should be.
pub fn edits(add: bool) -> paths::Result<Vec<Edit>> {
    let home = PathBuf::from(env::var_os("HOME").ok_or("Set HOME first.")?);
    let mut edits = vec![];
    for (vendor, file) in VENDORS.into_iter().flat_map(|v| files(&home, v).into_iter().map(move |f| (v.0, f))) {
        // One that he doesn't have gets no folder from us.
        if add && !file.parent().unwrap().is_dir() && paths::which(vendor).is_none() {
            continue;
        }
        let before = read(&file)?;
        let mut data: Value = serde_json::from_slice(before.as_deref().unwrap_or(b"{}")).map_err(|e| format!("{}: {e}", file.display()))?;
        // A JSON object with duplicate keys would silently lose settings on rewrite.
        fn keys(bytes: &[u8]) -> usize {
            let (mut count, mut quoted, mut escape) = (0, false, false);
            for &b in bytes {
                if escape {
                    escape = false;
                } else if b == b'\\' {
                    escape = true;
                } else if b == b'"' {
                    quoted = !quoted;
                } else if !quoted && b == b':' {
                    count += 1;
                }
            }
            count
        }
        if before.as_ref().is_some_and(|b| keys(b) != keys(data.to_string().as_bytes())) {
            return Err(format!("{} has duplicate keys. Nothing changed.", file.display()));
        }
        let invalid = format!("Check the hooks in {}. Nothing changed.", file.display());
        let root = data.as_object_mut().ok_or(&invalid)?;
        let hooks = root.entry("hooks").or_insert(json!({})).as_object_mut().ok_or(&invalid)?;
        let mut changed = false;
        for event in [
            "SessionStart",
            "UserPromptSubmit",
            "PreToolUse",
            "PermissionRequest",
            "PostToolUse",
            "PostToolUseFailure",
            "Stop",
            "Interrupt",
            "SessionEnd",
            "Notification",
        ] {
            if vendor == "codex" && matches!(event, "Notification" | "PostToolUseFailure") {
                continue;
            }
            if !add && !hooks.contains_key(event) {
                continue;
            }
            let groups = hooks.entry(event).or_insert(json!([])).as_array_mut().ok_or(&invalid)?;
            let command = format!("bloodline hook {vendor}");
            let hook = |seconds: u64| json!({"hooks":[{"type":"command","command":command,"timeout":seconds}]});
            // Codex takes no more than three seconds for these.
            let mut ours = vec![hook(if matches!(event, "Interrupt" | "SessionEnd") { 3 } else { wait(vendor, event).as_secs() + 10 })];
            if vendor == "claude" && matches!(event, "SessionStart" | "Stop") {
                let rest = json!({"type":"command","command":format!("exec {command} rest"),"asyncRewake":true,"timeout":7 * 86400});
                ours.push(json!({"hooks":[rest]}));
            }
            let before = groups.clone();
            // An older version of ours may be there too.
            groups.retain(|v| if add { ours.contains(v) || v != &hook(65) } else { !ours.contains(v) && v != &hook(65) });
            if add {
                for entry in ours {
                    if !groups.contains(&entry) {
                        groups.push(entry);
                    }
                }
            }
            changed |= *groups != before;
            if groups.is_empty() {
                hooks.remove(event);
            }
        }
        if changed {
            if hooks.is_empty() {
                root.remove("hooks");
            }
            edits.push((file, before, format!("{data:#}\n")));
        }
    }
    Ok(edits)
}
pub fn write(edits: Vec<Edit>) -> paths::Result<()> {
    for (file, before, data) in edits {
        let parent = file.parent().unwrap();
        if !parent.exists() {
            paths::private_dir(parent)?;
        }
        let lock = fs::File::open(parent).map_err(|e| e.to_string())?;
        lock.lock().map_err(|e| e.to_string())?;
        if read(&file)? != before {
            return Err(format!("{} changed. Check it and try again.", file.display()));
        }
        paths::write_private(&file, data.as_bytes())?;
    }
    Ok(())
}
