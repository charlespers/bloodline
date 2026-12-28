mod ask;
mod browser;
mod client;
mod daemon;
mod jobs;
mod login;
mod markdown;
mod mcp;
mod outline;
mod paths;
mod script;
mod session;

use paths::Result;
use serde_json::{Map, Value, json};
use std::io::{Read, Write};
use std::sync::mpsc;
use std::time::Duration;
use std::{env, fs, io, process};

const HELP: &str = "bloodline: background browser sessions for coding agents, one per thread

  bloodline read URL...  [--selector CSS] [--main] [--offset N] [--max N]
  bloodline run CODE | --file FILE | -   [--background] [--tab NAME] [--wait S] [--limit S] [-o IMAGE]
  bloodline job list|wait|cancel [ID]    [--wait S] [--all]
  bloodline session [--engine blood|chrome] [--login NAME] [--read-only | --no-read-only] [--close]
  bloodline login NAME URL    sign in yourself, in a window of its own, and save it for agents
  bloodline approve           see what agents want to do, and say yes or no
  bloodline status | stop [--force] | doctor
  bloodline mcp               the same tools as an MCP server on standard I/O

The thread comes from the agent (Codex, T3 Code, Claude Code), or --thread NAME.
\"job wait\" exits when the job does, so run it as a background command to be told.";

fn main() {
    let mut args = env::args().skip(1);
    let command = args.next().unwrap_or_default();
    let done = match command.as_str() {
        "mcp" => client::pipe().map(|_| true),
        "daemon" => daemon::serve().map(|_| true),
        "" | "help" | "--help" | "-h" => {
            println!("{HELP}");
            Ok(true)
        }
        _ => run(&command, args.collect()),
    };
    process::exit(match done {
        Ok(fine) => !fine as i32,
        Err(e) => {
            eprintln!("Error: {e}");
            1
        }
    });
}

/// True when all went well.
fn run(command: &str, given: Vec<String>) -> Result<bool> {
    let (mut options, mut words) = (Map::new(), Vec::new());
    let mut given = given.into_iter();
    while let Some(arg) = given.next() {
        let (name, inline) = match arg.split_once('=') {
            Some((n, v)) if n.starts_with("--") => (n.to_string(), Some(v.to_string())),
            _ => (arg, None),
        };
        let mut value = || inline.clone().or_else(|| given.next()).ok_or_else(|| format!("{name} needs a value."));
        let (key, value) = match name.as_str() {
            "--main" | "--background" | "--all" | "--close" | "--force" => (&name[2..], json!(true)),
            "--read-only" => ("readOnly", json!(true)),
            "--no-read-only" => ("readOnly", json!(false)),
            "--selector" | "--tab" | "--engine" | "--login" | "--file" | "--thread" => (&name[2..], json!(value()?)),
            "-o" | "--output" => ("output", json!(value()?)),
            "--offset" | "--max" | "--wait" | "--limit" => (
                &name[2..],
                serde_json::from_str::<Value>(&value()?).ok().filter(Value::is_number).ok_or_else(|| format!("{name} takes a number."))?,
            ),
            _ if name.len() > 1 && name.starts_with('-') => return Err(format!("Unknown option: {name}")),
            _ => {
                words.push(name);
                continue;
            }
        };
        options.insert(key.into(), value);
    }
    let mut text = |key: &str| options.remove(key).and_then(|v| v.as_str().map(String::from));
    let (thread, output, file) = (text("thread"), text("output"), text("file"));
    let mut words = words.into_iter();
    match command {
        "read" => {
            options.insert("urls".into(), words.collect());
        }
        "run" => {
            let word = words.next();
            let code = match (file, word.as_deref()) {
                (Some(file), _) => fs::read_to_string(&file).map_err(|e| format!("{file}: {e}"))?,
                (_, Some("-")) => {
                    let mut code = String::new();
                    io::stdin().read_to_string(&mut code).map_err(|e| e.to_string())?;
                    code
                }
                _ => word.unwrap_or_default(),
            };
            options.insert("code".into(), code.into());
        }
        "job" => {
            let action = words.next().unwrap_or_else(|| "list".into());
            if action == "wait" {
                options.entry("wait").or_insert(json!(86400));
            }
            options.insert("action".into(), action.into());
            if let Some(id) = words.next() {
                options.insert("id".into(), id.into());
            }
        }
        "session" => {}
        "status" => {
            match client::connect(thread, false) {
                Ok(link) => println!("{}", serde_json::to_string_pretty(&client::call(link, "bloodline/status", json!({}))?).unwrap()),
                Err(_) => println!("not running"),
            }
            return Ok(true);
        }
        "stop" => {
            if let Ok(link) = client::connect(thread, false) {
                client::call(link, "bloodline/stop", options.into())?;
            }
            println!("Stopped. Sessions are saved.");
            return Ok(true);
        }
        "login" => {
            let (Some(name), Some(url)) = (words.next(), words.next()) else { return Err("Usage: bloodline login NAME URL".into()) };
            return login(&name, &url).map(|_| true);
        }
        "approve" => return approve().map(|_| true),
        "doctor" => return Ok(doctor()),
        _ => return Err(format!("Unknown command: {command}\n\n{HELP}")),
    }
    let answer = client::call(client::connect(thread, true)?, "tools/call", json!({ "name": command, "arguments": options }))?;
    // `bloodline … | head` ends quietly.
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    let mut pictures = 0;
    for part in answer["content"].as_array().into_iter().flatten() {
        if let Some(text) = part["text"].as_str() {
            println!("{text}")
        }
        if let (Some(file), Some(data)) = (&output, part["data"].as_str()) {
            let file = if pictures == 0 { file.clone() } else { format!("{file}.{pictures}") };
            fs::write(&file, script::decode(data)?).map_err(|e| format!("{file}: {e}"))?;
            pictures += 1;
        }
    }
    Ok(answer["isError"] != true)
}

/// Opens an ordinary window with an empty profile for a person to sign in to, and keeps what it then holds.
fn login(name: &str, url: &str) -> Result<()> {
    let window = login::Window::open(name, url)?;
    print!("Sign in in the new window. Keep it open, then press Enter here to save it as \"{name}\". ");
    let _ = io::stdout().flush();
    let (enter, pressed) = mpsc::channel();
    std::thread::spawn(move || enter.send(io::stdin().read_line(&mut String::new())));
    while pressed.recv_timeout(Duration::from_millis(200)).is_err() {
        if !window.browser.alive() {
            return Err("The window was closed before you pressed Enter, so nothing was saved.".into());
        }
    }
    let count = window.save()?;
    println!("Saved {count} cookies. Agents can use it with session({{login:\"{name}\"}}), and keep it fresh.");
    Ok(())
}

/// Puts each open question to the person at the terminal.
fn approve() -> Result<()> {
    if unsafe { libc::isatty(0) } == 0 {
        return Err("Only the user can answer, at a terminal.".into());
    }
    let link = client::connect(None, false).map_err(|_| "Nothing is waiting for you.")?;
    let asks = client::call(link, "bloodline/asks", json!({}))?;
    let asks = asks.as_array().filter(|a| !a.is_empty()).ok_or("Nothing is waiting for you.")?;
    for ask in asks {
        let card = &ask["card"];
        let text = |key: &str| card[key].as_str().unwrap_or_default().to_string();
        println!("{}\n\n{}\n", text("title"), text("text"));
        if !card["picture"].is_null() {
            println!("Picture: {}\n", text("picture"))
        }
        print!("{}? [y/n, Enter to leave it open] ", text("yes"));
        let _ = io::stdout().flush();
        let mut line = String::new();
        io::stdin().read_line(&mut line).map_err(|e| e.to_string())?;
        let yes = match line.trim().to_lowercase().as_str() {
            "y" | "yes" => true,
            "n" | "no" => false,
            _ => continue,
        };
        client::call(client::connect(None, false)?, "bloodline/answer", json!({ "id": ask["id"], "yes": yes }))?;
    }
    Ok(())
}

fn doctor() -> bool {
    let version = |blood: std::path::PathBuf| {
        process::Command::new(&blood)
            .arg("version")
            .output()
            .map(|o| format!("{} {}", blood.display(), String::from_utf8_lossy(&o.stdout).trim()))
            .map_err(|e| e.to_string())
    };
    let checks = [
        ("blood-browser", paths::blood().and_then(version)),
        ("chrome", paths::chrome().map(|p| p.display().to_string())),
        (
            "config",
            paths::config().map(|_| {
                paths::config_file().display().to_string() + if paths::config_file().exists() { "" } else { " (optional, using defaults)" }
            }),
        ),
        ("state", Ok(paths::state().display().to_string())),
        ("this thread", Ok(paths::thread())),
    ];
    for (name, result) in &checks {
        match result {
            Ok(text) => println!("ok   {name}: {text}"),
            Err(e) => println!("FAIL {name}: {e}"),
        }
    }
    checks.iter().all(|(_, r)| r.is_ok())
}
