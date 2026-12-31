//! The ways in for front ends: Chrome's native messaging, and the command line.
use super::{LARGEST, socket};
use crate::client;
use crate::paths::Result;
use serde_json::{Value, json};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;
use std::{mem, thread};

/// Set for the browser that `bloodline browser` starts, and so for what that starts.
pub const OWN: &str = "BLOODLINE_BROWSER";
/// Chrome ends the connection on a longer message.
const CHROME_TAKES: usize = 1024 * 1024;

pub fn connect() -> Result<UnixStream> {
    if let Ok(link) = UnixStream::connect(socket()?) {
        return Ok(link);
    }
    client::connect(None, true)?;
    UnixStream::connect(socket()?).map_err(|e| match e.kind() {
        io::ErrorKind::NotFound => "The workspace isn't ready. If you just updated, let running jobs finish and try again.".into(),
        _ => format!("The workspace can't be reached: {e}"),
    })
}

/// Between Chrome's frames, a length and then JSON, and the daemon's lines. It ends when either side does.
pub fn native_host() -> Result<()> {
    let own = std::env::var_os(OWN).is_some();
    // Not for the daemon, should this start it, nor for a browser the daemon starts. Nothing else runs in here yet.
    unsafe { std::env::remove_var(OWN) };
    let link = connect()?;
    let mut to = link.try_clone().map_err(|e| e.to_string())?;
    thread::spawn(move || {
        let mut from = io::stdin().lock();
        let mut first = true;
        loop {
            let mut size = [0; 4];
            if from.read_exact(&mut size).is_err() {
                break;
            }
            let size = u32::from_ne_bytes(size) as u64;
            if size > LARGEST {
                eprintln!("A message of {size} bytes is too long.");
                break;
            }
            let mut text = vec![0; size as usize];
            if from.read_exact(&mut text).is_err() {
                break;
            }
            // Written anew, so that no line break in it makes two requests.
            let Ok(mut message) = serde_json::from_slice::<Value>(&text) else { break };
            // Only this side can tell which browser started it.
            if message["op"] == "hello" && message["arg"].is_object() {
                message["arg"]["own"] = own.into();
            }
            // The daemon must know that this is Chrome, also when the panel doesn't say which profile it is in.
            if mem::take(&mut first) && message["op"] != "hello" && to.write_all(b"{\"op\":\"hello\"}\n").is_err() {
                break;
            }
            if to.write_all((message.to_string() + "\n").as_bytes()).is_err() {
                break;
            }
        }
        std::process::exit(0)
    });
    let mut out = io::stdout().lock();
    for line in BufReader::new(link).lines() {
        let mut line = line.map_err(|e| e.to_string())?;
        if line.len() > CHROME_TAKES {
            let id = serde_json::from_str::<Value>(&line).map(|m| m["id"].clone()).unwrap_or_default();
            line =
                json!({ "id": id, "error": { "code": "large", "message": "The answer is too long. Ask for a part of it." } }).to_string();
        }
        let sent = out.write_all(&(line.len() as u32).to_ne_bytes()).and_then(|_| out.write_all(line.as_bytes())).and_then(|_| out.flush());
        if sent.is_err() {
            break;
        }
    }
    Ok(())
}

/// One request, for its answer alone.
pub fn once(op: &str, arg: Value) -> Result<Value> {
    ask(op, arg).map(|(answer, _)| answer)
}
/// One request, and what comes after its answer.
pub fn ask(op: &str, arg: Value) -> Result<(Value, impl Iterator<Item = io::Result<String>>)> {
    for attempt in 0..50 {
        let mut link = connect()?;
        let sent = link.write_all((json!({ "id": 1, "op": op, "arg": arg }).to_string() + "\n").as_bytes());
        let mut lines = BufReader::new(link).lines();
        // The dead daemon's listener may still accept while its last thread
        // exits. Reconnect for the first task read only, never replay a send.
        let first = match sent.and_then(|_| lines.next().transpose()) {
            Ok(None) | Err(_) if attempt == 0 && matches!(op, "task.get" | "task.list") => {
                thread::sleep(Duration::from_millis(10));
                continue;
            }
            got => got.map_err(|e| e.to_string())?.ok_or("The daemon ended.")?,
        };
        let mut first: Value = serde_json::from_str(&first).map_err(|e| e.to_string())?;
        match first.get("error") {
            None => return Ok((first["ok"].take(), lines)),
            // It wasn't done. The next daemon does it.
            Some(e) if e["code"] == "leaving" => thread::sleep(Duration::from_millis(100)),
            Some(e) => return Err(e["message"].as_str().unwrap_or("It failed.").into()),
        }
    }
    Err("bloodline is still ending. Try again.".into())
}
/// `ws OP [JSON]` prints the answer. `ws watch SCOPE...` prints a line for every change until it is stopped.
pub fn command(words: Vec<String>) -> Result<bool> {
    let (op, rest) = words.split_first().ok_or("Usage: bloodline ws OP [JSON]")?;
    let arg = match (op.as_str(), rest) {
        ("watch", scopes) => json!({ "scopes": scopes }),
        (_, []) => json!({}),
        (_, [json, ..]) => serde_json::from_str(json).map_err(|e| format!("The argument is not JSON: {e}"))?,
    };
    let (first, lines) = ask(op, arg)?;
    if op != "watch" {
        println!("{}", serde_json::to_string_pretty(&first).unwrap());
        return Ok(true);
    }
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    for line in lines {
        println!("{}", line.map_err(|e| e.to_string())?)
    }
    Ok(true)
}
