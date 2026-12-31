// The daemon's stderr is on the same disk as its state. Reporting a full disk must not abort every session.
macro_rules! eprintln {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($arg)*);
    }};
}

mod ask;
mod browser;
mod client;
mod daemon;
mod doctor;
mod hooks;
mod jobs;
mod login;
mod markdown;
mod mcp;
#[path = "workspace/parts/engines/offline.rs"]
mod offline;
mod outline;
mod paths;
mod script;
mod session;
mod setup;
#[path = "workspace/parts/engines/proxy.rs"]
mod task_mcp;
mod workspace;

use paths::Result;
use serde_json::{Map, Value, json};
use std::io::Read;
use std::{env, fs, io, process};

const HELP: &str = "bloodline: background browser sessions for coding agents, one per thread

  bloodline read URL...  [--selector CSS] [--main] [--offset N] [--max N]
  bloodline run|exec JavaScript | --file FILE | -   [--background] [--tab NAME] [--wait S] [--limit S] [-o IMAGE]
    await open(url); return snap()   (help: return snap({help:true})). Always await approve(locator,reason) for effects.
  bloodline job list|wait|cancel [ID]    [--wait S] [--all]
  bloodline memory search WORDS | memory get ID | memory propose TEXT | history search WORDS
  bloodline steer TASK TEXT [--now]
  bloodline session [list|stop|resume] [--engine blood|lightpanda|chrome|firefox] [--login NAME] [--read-only | --no-read-only] [--close]
  bloodline cdp [--thread NAME] [--engine chrome] [--login NAME]    private address for one script. Review writes in the panel
  bloodline check URL|localhost:PORT [--playwright]    try the app without a sign-in or posts
  bloodline private MODEL     one offline question from standard input, no saved task
  bloodline login NAME URL    sign in yourself, in a window of its own, and save it for agents
  bloodline login --from BROWSER [--profile NAME] [SITE...]   list accounts or let agents use the sites you name (including firefox and zen)
  bloodline password [--from-chrome [SITE...] | add ADDRESS USER | forget NAME]   passwords agents may type, but never see
  bloodline approve           review questions and answer them
  bloodline status | stop [--force]     status shows which browser worked for each site
  bloodline setup agents [--plan] [--remove] [--yes]   review and connect your coding tools, or undo it
  bloodline setup [--browser NAME,...] [--plan | --remove]   the panel in your default browser, its key and the bar, with one password; or take all of it back
  bloodline rollback          go back one install.sh update without changing the workspace
  bloodline setup --import FOLDER [--yes]   preview bookmarks, notes and password files; --yes imports
  bloodline doctor [--fix]    what is wrong, and what repairs it
  bloodline open [questions | agents | task:ID | URL]   panel, questions, agents at work, a task or a link
  bloodline dock              show the panel beside your windows, or put it away; setup gives it a key
  bloodline browser [URL]     a browser of its own with the panel in it, which starts with what you have in your browser
  bloodline browser --import [--from NAME] [--profile NAME]  preview the move or update sign-ins; repeat with --yes
  bloodline screen           draw a box and keep the picture in a task
  bloodline pages off | on    keep every page of your Chrome from the workspace, at once
  bloodline profiles [allow | stop] [ID]   which of your Chrome profiles show your tasks
  bloodline backup FILE | restore FILE    tasks, questions, memory and settings, without sign-ins and secrets
  bloodline ws reach.hook JSON   sign a routine trigger, setup in reach/README.md
  bloodline phone [pair | off]    send questions to your phone when the screen is locked
  bloodline pause | resume | receipts
  bloodline hooks add|remove [--yes]   preview or apply Claude Code and Codex hooks
  bloodline ws t3.connect JSON | ws t3.status    local T3 Code, setup in src/workspace/parts/agents/t3.rs
  bloodline ws OP [JSON]      operations in docs/WORKSPACE.md; ws watch SCOPE... follows changes
  bloodline mcp               the same tools as an MCP server on standard I/O

The thread comes from the agent (Codex, T3 Code, Claude Code), or give --thread NAME after the command.
\"job wait\" exits when the job does, so run it as a background command to be told.";

fn main() {
    let mut args = env::args().skip(1);
    let command = args.next().unwrap_or_default();
    let done = match command.as_str() {
        "--version" | "-V" => {
            println!("bloodline {}", env!("CARGO_PKG_VERSION"));
            Ok(true)
        }
        "hook" => hooks::run(args.next().as_deref(), args.next().as_deref() == Some("rest")),
        "hooks" => hooks::settings(args.collect()),
        "task-mcp" => task_mcp::serve().map(|_| true),
        "local-chat" => offline::serve().map(|_| true).map_err(|e| e.to_string()),
        "password" => workspace::parts::logins::passwords::command(&env::args().skip(2).collect::<Vec<_>>()),
        "login" if matches!(env::args().nth(2).as_deref(), Some("--from-chrome" | "--from")) => {
            let mut words: Vec<_> = args.collect();
            if words[0] == "--from-chrome" {
                words.splice(..1, ["--from".into(), "chrome".into()]);
            }
            workspace::parts::logins::bring::command(words)
        }
        "check" => workspace::parts::qa::command(args.collect()),
        "browser" => workspace::parts::desk::own::command(args.collect()),
        "mcp" => client::pipe().map(|_| true),
        "daemon" => daemon::serve().map(|_| true),
        "native-host" => workspace::bridge::native_host().map(|_| true),
        "rollback" if env::args().len() == 2 => workspace::parts::desk::update::rollback(),
        "far" => workspace::parts::far::pipe().map(|_| true),
        // Chrome starts it with the extension's address, and nothing else.
        c if c.starts_with("chrome-extension://") => workspace::bridge::native_host().map(|_| true),
        "screen" => workspace::parts::screen::capture(),
        "dock" => workspace::parts::desk::dock::command(&args.collect::<Vec<_>>()),
        "launcher" => workspace::parts::desk::launcher::command(&args.collect::<Vec<_>>()),
        "bar" => workspace::parts::desk::bar::run().map(|_| true),
        "phone" => workspace::parts::reach::command(args.collect()),
        "setup" => setup::command(&args.collect::<Vec<_>>()),
        "" | "help" | "--help" | "-h" => {
            println!("{HELP}");
            Ok(true)
        }
        _ => run(&command, args.collect()),
    };
    process::exit(match done {
        Ok(fine) => !fine as i32,
        Err(e) => {
            eprintln!("Error: {}", workspace::parts::desk::explain(e));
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
            "--now" | "--main" | "--background" | "--all" | "--close" | "--force" | "--fix" => (&name[2..], json!(true)),
            "--read-only" => ("readOnly", json!(true)),
            "--no-read-only" => ("readOnly", json!(false)),
            "--selector" | "--tab" | "--engine" | "--login" | "--file" | "--thread" => (&name[2..], json!(value()?)),
            "-o" | "--output" => ("output", json!(value()?)),
            "--offset" | "--max" | "--wait" | "--limit" => (
                &name[2..],
                serde_json::from_str::<Value>(&value()?).ok().filter(Value::is_number).ok_or_else(|| format!("{name} takes a number."))?,
            ),
            _ if name.len() > 1 && name.starts_with('-') => return Err(format!("Unknown option: {name}. See bloodline --help.")),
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
        "run" | "exec" => {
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
        "cdp" if words.next().is_none() && file.is_none() && output.is_none() => {
            options.insert("thread".into(), thread.unwrap_or_else(paths::thread).into());
            println!("{}", workspace::bridge::once("cdp.open", options.into())?["url"].as_str().ok_or("No browser address.")?);
            return Ok(true);
        }
        "session" | "steer" | "history" | "memory" => mcp::arguments(command, words.collect(), &mut options)?,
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
        "private" => return workspace::parts::logins::private::terminal(words.next()),
        "login" => {
            let (Some(name), Some(url)) = (words.next(), words.next()) else { return Err("Usage: bloodline login NAME URL".into()) };
            return login::terminal(&name, &url).map(|_| true);
        }
        "approve" => return approve().map(|_| true),
        "pause" => return workspace::bridge::command(vec!["agents.pause".into()]),
        "resume" => return workspace::bridge::command(vec!["agents.go".into()]),
        "receipts" => return workspace::bridge::command(vec!["receipt.list".into()]),
        "doctor" => return doctor::command(options.contains_key("fix")),
        "open" => return workspace::parts::desk::open::open(words.next().as_deref()).map(|_| true),
        "backup" | "restore" => {
            let file = words.next().ok_or(format!("Usage: bloodline {command} FILE"))?;
            let work = if command == "backup" { workspace::parts::desk::backup::backup } else { workspace::parts::desk::backup::restore };
            work(file.as_ref())?;
            println!(
                "{}",
                if command == "backup" { "Written. Sign-ins and secrets are not in it." } else { "Restored. Sign in to your sites again." }
            );
            return Ok(true);
        }
        "pages" => {
            let off = match words.next().as_deref() {
                Some("off") => true,
                Some("on") => false,
                _ => return Err("Usage: bloodline pages off | on".into()),
            };
            workspace::bridge::once("desk.pages", json!({ "off": off }))?;
            println!("{}", if off { "No page of your Chrome reaches the workspace now." } else { "You can attach pages again." });
            return Ok(true);
        }
        "profiles" => return workspace::parts::desk::profiles::command(words.collect()),
        "ws" => return workspace::bridge::command(words.collect()),
        _ => return Err(format!("Unknown command: {command}. See bloodline --help.")),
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
        let Some(choice) = ask::pick(ask)? else { continue };
        let arg = json!({"id":ask["id"],"hash":ask["hash"],"choice":choice});
        workspace::bridge::command(vec!["ask.answer".into(), arg.to_string()])?;
    }
    Ok(())
}
