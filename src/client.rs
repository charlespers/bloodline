//! Reaches the daemon, starting it when needed. `pipe` is all that an agent's MCP server is.
use crate::mcp::Hello;
use crate::paths::{self, Result};
use serde::Deserialize;
use serde_json::{Value, json, value::RawValue};
use std::io::{self, BufRead, BufReader, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use std::{env, fs, thread};

fn dial(hello: &str) -> Option<BufReader<UnixStream>> {
    let mut socket = UnixStream::connect(paths::socket().ok()?).ok()?;
    socket.write_all(hello.as_bytes()).ok()?;
    let mut from = BufReader::new(socket);
    let mut line = String::new();
    from.read_line(&mut line).ok()?;
    (serde_json::from_str::<Value>(&line).ok()?["ready"] == true).then_some(from)
}
pub fn connect(thread: Option<String>, start: bool) -> Result<BufReader<UnixStream>> {
    connect_as(thread, start, false)
}
fn connect_as(thread: Option<String>, start: bool, asks: bool) -> Result<BufReader<UnixStream>> {
    let fixed = thread.is_some() || env::var_os("BLOODLINE_THREAD").is_some();
    let folder = env::current_dir().ok().and_then(|p| p.to_str().map(String::from)).unwrap_or_default();
    let hello = Hello { version: env!("CARGO_PKG_VERSION").into(), thread: thread.unwrap_or_else(paths::thread), fixed, asks, folder };
    let hello = serde_json::to_string(&hello).unwrap() + "\n";
    if let Some(link) = dial(&hello) {
        return Ok(link);
    }
    if !start {
        return Err("The bloodline daemon is not running.".into());
    }
    paths::private_dir(&paths::state())?;
    let mut free = 0;
    for i in 0..15_000 {
        if i >= 1500 {
            // On a busy machine it can take longer. While somebody has its lock there is something to wait for. Between one that ends
            // and the next it is free for a moment.
            free = if starting() { 0 } else { free + 1 };
            if free > 50 {
                break;
            }
        } else if i % 200 == 0 {
            launch(i / 200)? // harmless when one is starting already
        }
        thread::sleep(Duration::from_millis(4));
        if let Some(link) = dial(&hello) {
            return Ok(link);
        }
    }
    Err(format!("The bloodline daemon did not start. See {}", log().display()))
}
fn starting() -> bool {
    let lock = fs::File::open(paths::state().join("daemon.lock"));
    lock.is_ok_and(|l| unsafe { libc::flock(l.as_raw_fd(), libc::LOCK_SH | libc::LOCK_NB) } != 0)
}
fn log() -> std::path::PathBuf {
    paths::state().join("daemon.log")
}
fn launch(attempt: usize) -> Result<()> {
    // The daemon serves every thread, so it must not inherit one agent's keys and tokens.
    let keep = [
        "PATH",
        "HOME",
        "USER",
        "LOGNAME",
        "SHELL",
        "LANG",
        "TZ",
        "TMPDIR",
        "DISPLAY",
        "XAUTHORITY",
        "WAYLAND_DISPLAY",
        "DBUS_SESSION_BUS_ADDRESS",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "NO_PROXY",
        "BLOODLINE_HOME",
        "BLOODLINE_ROOT",
        "BLOODLINE_SYSTEMD",
        "FONTCONFIG_FILE",
    ];
    let mut set: Vec<(String, String)> = env::vars()
        .filter(|(k, _)| keep.contains(&k.to_uppercase().as_str()) || ["LC_", "XDG_", "SSL_CERT_"].iter().any(|p| k.starts_with(p)))
        .collect();
    let runtime = format!("/run/user/{}", unsafe { libc::getuid() }); // systemd-run needs it, and some agents drop it
    if env::var_os("XDG_RUNTIME_DIR").is_none() && fs::exists(&runtime).unwrap_or(false) {
        set.push(("XDG_RUNTIME_DIR".into(), runtime))
    }
    // After an update Linux calls the file we were started from "… (deleted)", and the new one has its name.
    let me = env::current_exe().map_err(|e| e.to_string())?;
    let me = me.to_str().and_then(|m| m.strip_suffix(" (deleted)")).map(Into::into).unwrap_or(me);
    // As a user service it outlives the agent that started it, and yields the processor to whatever you are doing.
    if env::var_os("BLOODLINE_HOME").is_none()
        && let Some(run) = paths::which("systemd-run")
    {
        let out = format!("append:{}", log().display());
        let mut command = Command::new(run);
        if attempt == 0 {
            // Older systemd: retry without delegation.
            command.args(["--property=Delegate=yes", "--property=DelegateSubgroup=main"]);
        }
        command.args([
            "--user",
            "--quiet",
            "--collect",
            "--unit=bloodline-daemon",
            "--property=CPUWeight=30",
            "--property=IOWeight=30",
            "--property=MemoryHigh=6G",
            "--property=OOMPolicy=continue",
        ]);
        command
            .arg(format!("--property=StandardOutput={out}"))
            .arg(format!("--property=StandardError={out}"))
            .args(set.iter().map(|(k, _)| format!("--setenv={k}")));
        let done = command
            .arg(&me)
            .arg("daemon")
            .env_clear()
            .envs(set.iter().cloned())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        // It also fails while an earlier service is still ending, so do without only after a few tries.
        if done.is_ok_and(|s| s.success()) || attempt < 4 {
            return Ok(());
        }
    }
    let out = fs::OpenOptions::new().create(true).append(true).open(log()).map_err(|e| e.to_string())?;
    let err = out.try_clone().map_err(|e| e.to_string())?;
    let mut child = Command::new(me)
        .arg("daemon")
        .env_clear()
        .envs(set)
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(err)
        .process_group(0)
        .spawn()
        .map_err(|e| e.to_string())?;
    thread::spawn(move || child.wait()); // or it stays a zombie for as long as we run
    Ok(())
}

#[derive(Deserialize)]
struct Head<'a> {
    #[serde(borrow)]
    id: Option<&'a RawValue>,
    #[serde(default)]
    method: String,
}
fn id(line: &str) -> Option<String> {
    serde_json::from_str::<Head>(line).ok()?.id.map(|id| id.get().into())
}
/// Whether the user is who answers this app's questions. Others say they ask too, but T3 Code says yes for Codex by itself when that
/// has full access, so only an app known to ask counts.
fn asks(line: &str) -> Option<bool> {
    let v: Value = serde_json::from_str(line).ok().filter(|v: &Value| v["method"] == "initialize")?;
    Some(v["params"]["clientInfo"]["name"] == "claude-code" && v["params"]["capabilities"]["elicitation"].is_object())
}
/// Passes lines between the agent and the daemon. If the daemon goes, open calls fail and the next one starts another.
pub fn pipe() -> Result<()> {
    let mut link: Option<(UnixStream, Open)> = None;
    let mut asking = false;
    for line in io::stdin().lines() {
        let line = line.map_err(|e| e.to_string())? + "\n";
        let Ok(Head { id: Some(id), method }) = serde_json::from_str(&line) else { continue }; // notifications need nothing from us
        let id = id.get().to_string();
        if method.is_empty() {
            // An answer to a question of the daemon's.
            if let Some((to, _)) = &mut link {
                let _ = to.write_all(line.as_bytes());
            }
            continue;
        }
        if let Some(asks) = asks(&line).filter(|a| *a != asking) {
            asking = asks;
            link = None; // the daemon hears of it when we connect
        }
        if let Some((to, open)) = &mut link {
            open.lock().unwrap().push(id.clone());
            // When it could not be sent, it is still ours unless the reader has answered it with a failure.
            if to.write_all(line.as_bytes()).is_ok() || !close(open, &id) {
                continue;
            }
        }
        link = None;
        let open = Open::new(vec![id].into());
        match connect_as(None, true, asking) {
            Ok(from) => {
                let mut to = from.get_ref().try_clone().map_err(|e| e.to_string())?;
                let _ = to.write_all(line.as_bytes()); // if this fails, so does the reader, and says so
                link = Some((to, open.clone()));
                thread::spawn(move || answers(from, &open));
            }
            Err(e) => fail(&open, &e),
        }
    }
    Ok(())
}
/// Calls one connection has yet to answer.
type Open = Arc<Mutex<Vec<String>>>;
/// False when it was closed already.
fn close(open: &Open, id: &str) -> bool {
    let mut open = open.lock().unwrap();
    open.iter().position(|o| o == id).map(|i| open.remove(i)).is_some()
}
fn answers(mut from: BufReader<UnixStream>, open: &Open) {
    let mut line = String::new();
    while let Ok(1..) = from.read_line(&mut line) {
        let _ = io::stdout().write_all(line.as_bytes());
        if let Some(id) = id(&line) {
            close(open, &id);
        }
        line.clear();
        line.shrink_to(1 << 16);
    }
    // Writes fail from here on, so that the next call connects again.
    let _ = from.get_ref().shutdown(std::net::Shutdown::Both);
    fail(open, "The bloodline daemon stopped. Try again.");
}
fn fail(open: &Open, why: &str) {
    for id in open.lock().unwrap().drain(..) {
        println!("{{\"jsonrpc\":\"2.0\",\"id\":{id},\"error\":{}}}", json!({ "code": -32000, "message": why }));
    }
}

/// Whether the daemon runs a program other than this one, as after an update. The panel's new tasks fail with it.
pub fn outdated() -> Result<()> {
    let pid = connect(None, false).and_then(|link| call(link, "bloodline/status", json!({}))).map(|s| s["pid"].to_string());
    let theirs = pid.ok().and_then(|pid| fs::read_link(format!("/proc/{pid}/exe")).ok());
    if theirs.is_none_or(|exe| env::current_exe().is_ok_and(|me| me == exe)) {
        return Ok(());
    }
    Err("Bloodline from before the update still runs, because something is open. New tasks fail until it ends. Answer or stop what is open.".into())
}
/// Lets a daemon from before an update end, unless it has work.
pub fn renew() -> Result<()> {
    outdated().or_else(|_| {
        let _ = call(connect(None, false)?, "bloodline/stop", json!({}));
        outdated()
    })
}

/// One call, for the command line.
pub fn call(mut link: BufReader<UnixStream>, method: &str, mut params: Value) -> Result<Value> {
    if params["name"] == "read" && params["arguments"]["urls"].as_array().is_some_and(|v| v.len() > 1) {
        params["_meta"] = json!({"progressToken":1,"bloodline/stream":true});
    }
    let ask = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string() + "\n";
    link.get_mut().write_all(ask.as_bytes()).map_err(|e| e.to_string())?;
    let mut line = String::new();
    let mut answer = loop {
        line.clear();
        link.read_line(&mut line).map_err(|e| e.to_string())?;
        let answer: Value = serde_json::from_str(&line).map_err(|_| "The bloodline daemon stopped. Try again.")?;
        if answer["method"] != "notifications/progress" {
            break answer;
        }
        let page = &answer["params"];
        let sep = if page["progress"] == 1 { "" } else { "\n\n---\n\n" };
        let mut out = io::stdout().lock();
        if write!(out, "{sep}{}", page["message"].as_str().unwrap_or_default()).and_then(|_| out.flush()).is_err() {
            return Ok(json!({}));
        }
    };
    if let Some(message) = answer["error"]["message"].as_str() {
        return Err(message.into());
    }
    Ok(answer["result"].take())
}
