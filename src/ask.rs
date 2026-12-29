//! Desktop, terminal and chat views of the same questions. Only delivery handles live here.
use crate::paths::{self, Result};
use crate::workspace::{
    Caller, Workspace,
    parts::{
        asks::{self, Ask, Choice, Kind},
        blobs,
    },
};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;
use std::{fs, thread};

pub const LONGEST: Duration = Duration::from_secs(12 * 3600);
pub type Out = Arc<Mutex<UnixStream>>;

pub fn card(kind: Kind, title: &str, words: &str, yes: &str) -> Ask {
    let choices = [("yes", yes), ("no", "No")].map(|(key, label)| Choice { key: key.into(), label: label.into(), danger: false }).into();
    Ask { kind, title: title.into(), words: words.into(), choices, ..Default::default() }
}

fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        // The same as the panel and the phone point out.
        if c.is_control()
            || matches!(c, '\u{ad}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}' | '\u{e0000}'..='\u{e007f}')
        {
            out.extend(c.escape_default());
        } else {
            out.push(c)
        }
    }
    out
}
fn view(q: &Value) -> Value {
    let mut text = plain(q["words"].as_str().unwrap_or_default());
    if q["kind"] == "act" {
        text.insert_str(0, "The agent says: ");
    }
    for (i, pair) in q["facts"].as_array().into_iter().flatten().enumerate() {
        text += &format!("\n{}: {}", plain(pair[0].as_str().unwrap_or_default()), plain(pair[1].as_str().unwrap_or_default()));
        for mark in q["marks"].as_array().into_iter().flatten().filter(|m| m["fact"] == i) {
            text += &format!("  [{}]", plain(mark["why"].as_str().unwrap_or_default()));
        }
    }
    let picture = q["picture"].as_str().and_then(|id| blobs::path(id).ok()).map(|file| {
        if q["job"].is_null() {
            return file;
        }
        let dir = paths::state().join("asks");
        let path = dir.join(q["id"].as_str().unwrap()).with_extension("png");
        let _ = paths::private_dir(&dir);
        let _ = fs::hard_link(file, &path);
        path
    });
    let label = |k: &str| q["choices"].as_array()?.iter().find(|c| c["key"] == k)?["label"].as_str().map(plain);
    json!({"id":q["id"],"hash":q["hash"],"job":q["job"],"choices":q["choices"],"default":q["default"],"card":{"title":plain(q["title"].as_str().unwrap_or_default()),"text":text,
        "yes":label("yes"),"no":label("no"),"picture":picture}})
}
/// What it asks, in one line, as the panel puts it: a command by its words, a message with whom it goes to.
fn headline(q: &Value) -> String {
    let fact = |name: &str| q["facts"].as_array()?.iter().find(|f| f[0] == name)?[1].as_str().map(plain);
    let title = plain(q["title"].as_str().unwrap_or_default());
    let short = |s: String| if s.chars().count() > 120 { s.chars().take(119).chain(['…']).collect() } else { s };
    match (fact("Command"), fact("Request.to")) {
        (Some(command), _) if q["kind"] == "act" => format!("Run {}", short(command)),
        (_, Some(to)) => format!("{title} To {}", short(to)),
        _ => title,
    }
}
fn open(ws: &Arc<Workspace>) -> Vec<Value> {
    ws.call(Caller::Front, "ask.list", json!({})).ok().and_then(|q| q.as_array().cloned()).unwrap_or_default()
}
struct Chat {
    jobs: Vec<String>,
    out: Out,
    // Job, question and request ids. Never re-elicit after a chat declines to show it.
    shown: Vec<(String, String, String)>,
}
fn send(out: &Out, message: Value) {
    let _ = out.lock().unwrap().write_all((message.to_string() + "\n").as_bytes());
}
impl Chat {
    fn show(&mut self, q: &Value) {
        let Some(job) = q["job"].as_str() else { return };
        let id = q["id"].as_str().unwrap();
        if !self.jobs.iter().any(|j| j == job) || self.shown.iter().any(|(_, i, _)| i == id) {
            return;
        }
        let request = format!("ask-{}", paths::random());
        let c = &view(q)["card"];
        let picture = c["picture"].as_str().map(|p| format!("\n\nPicture: {p}")).unwrap_or_default();
        let field = |k: &str| c[k].as_str().unwrap_or_default();
        let message = format!("{}\n\n{}{picture}\n\nApprove means \"{}\". Request {id}", field("title"), field("text"), field("yes"));
        let params = json!({"message":message,"requestedSchema":{"type":"object","properties":{}}});
        send(&self.out, json!({"jsonrpc":"2.0","id":request,"method":"elicitation/create","params":params}));
        self.shown.push((job.into(), id.into(), request));
    }
    fn withdraw(&mut self, id: Option<&str>) {
        for (_, _, request) in self.shown.extract_if(.., |(_, i, _)| id.is_none_or(|id| id == i)) {
            if !request.is_empty() {
                let params = json!({"requestId":request,"reason":"It was answered elsewhere, or is no longer needed."});
                send(&self.out, json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":params}));
            }
        }
    }
}
pub struct InChat<'a>(&'a Asks, Arc<Mutex<Chat>>);
impl Drop for InChat<'_> {
    fn drop(&mut self) {
        self.0.chats.lock().unwrap().retain(|c| !Arc::ptr_eq(c, &self.1));
        self.1.lock().unwrap().withdraw(None);
    }
}

pub struct Asks {
    pub ws: Arc<Workspace>,
    chats: Mutex<Vec<Arc<Mutex<Chat>>>>,
    desk: mpsc::Sender<Signal>,
}
impl Asks {
    pub fn new(ws: Arc<Workspace>) -> Self {
        let (desk, rx) = mpsc::channel();
        let (on, tx) = (ws.clone(), desk.clone());
        thread::spawn(move || desktop(on, tx, rx));
        Self { ws, chats: Mutex::default(), desk }
    }
    pub fn changed(&self) {
        let _ = self.desk.send(Signal::Change);
    }
    pub fn in_chat(&self, jobs: Vec<String>, out: &Out) -> InChat<'_> {
        let chat = Arc::new(Mutex::new(Chat { jobs, out: out.clone(), shown: vec![] }));
        self.chats.lock().unwrap().push(chat.clone());
        let mut c = chat.lock().unwrap();
        for q in open(&self.ws) {
            c.show(&q)
        }
        drop(c);
        InChat(self, chat)
    }
    pub fn shows(&self, job: &str) -> bool {
        self.chats.lock().unwrap().iter().any(|c| c.lock().unwrap().shown.iter().any(|(j, _, r)| j == job && !r.is_empty()))
    }
    pub fn heard(&self, request: &str, result: &Value) {
        if request.is_empty() {
            return;
        }
        for chat in self.chats.lock().unwrap().clone() {
            let mut chat = chat.lock().unwrap();
            if let Some((_, id, r)) = chat.shown.iter_mut().find(|(_, _, r)| r == request) {
                r.clear();
                if matches!(result["action"].as_str(), Some("accept" | "decline")) {
                    let _ = self.elicited(id, result["action"] == "accept");
                }
                return;
            }
        }
    }
    pub fn list(&self) -> Value {
        open(&self.ws).iter().filter(|q| q["job"].is_string() || q["kind"] == "question").map(view).collect()
    }
    // The agent socket also carries arbitrary MCP methods. The terminal
    // now answers on bloodline.front with the hash it actually displayed.
    pub fn answer(&self, _id: &str, _yes: bool) -> Result<()> {
        Err("Only the user can answer. Use bloodline approve.".into())
    }
    fn elicited(&self, id: &str, yes: bool) -> Result<()> {
        let q = self.ws.call(Caller::Front, "ask.get", json!({"id":id})).map_err(|e| e.message)?;
        if !q["job"].is_string() {
            return Err("Review this question in the panel.".into());
        }
        answer(&self.ws, &q, if yes { "yes" } else { "no" })
    }
    pub fn ask(&self, thread: &str, job: &str, q: Ask, picture: Option<Vec<u8>>, over: impl Fn() -> bool) -> Option<bool> {
        self.question(thread, job, q, picture, over).map(|(_, a)| a.choice == "yes")
    }
    pub fn question(
        &self,
        thread: &str,
        job: &str,
        mut q: Ask,
        picture: Option<Vec<u8>>,
        over: impl Fn() -> bool,
    ) -> Option<(String, asks::Answer)> {
        if crate::workspace::parts::logins::refusals::muted(thread, q.kind) {
            return None;
        }
        q.source = format!("thread:{thread}");
        q.job = Some(job.into());
        if let Some(bytes) = picture {
            q.picture = Some(blobs::keep(&self.ws, "image/png", "Before.png", &bytes, false).ok()?);
        }
        let id = asks::open(&self.ws, q).ok()?;
        let q = self.ws.call(Caller::Front, "ask.get", json!({"id":id})).ok()?;
        if q["state"] != "open" {
            return asks::wait(&self.ws, &id, over).map(|a| (id, a));
        }
        let card = view(&q);
        for chat in self.chats.lock().unwrap().clone() {
            chat.lock().unwrap().show(&q)
        }
        let own = paths::config().map(|c| c.ask).unwrap_or_default();
        let mut child = own.split_first().and_then(|(program, args)| {
            let mut command = unblocked(program);
            command.args(args);
            let (ws, q) = (self.ws.clone(), q.clone());
            // Not as an argument: those can be read by every user of the machine.
            listen(command, Some(card["card"].to_string()), None, move |s| {
                if matches!(s.as_str(), "yes" | "no") {
                    let _ = answer(&ws, &q, &s);
                }
            })
        });
        let said = asks::wait(&self.ws, &id, over);
        if let Some(child) = child.take() {
            stop(child)
        }
        for chat in self.chats.lock().unwrap().clone() {
            chat.lock().unwrap().withdraw(Some(&id))
        }
        if let Some(file) = card["card"]["picture"].as_str() {
            let _ = fs::remove_file(file);
        }
        said.map(|a| (id, a))
    }
}
fn answer(ws: &Arc<Workspace>, q: &Value, choice: &str) -> Result<()> {
    ws.call(Caller::Front, "ask.answer", json!({"id":q["id"],"hash":q["hash"],"choice":choice})).map(drop).map_err(|e| e.message)
}

enum Signal {
    Change,
    Number(u64, u32),
    Said(u64, String),
}
fn desktop(ws: Arc<Workspace>, tx: mpsc::Sender<Signal>, rx: mpsc::Receiver<Signal>) {
    let mut generation = 0;
    let mut number = None;
    let mut shown = None;
    let mut child = None;
    let mut q = Value::Null;
    let mut retry = None;
    // Questions whose notification he has had and put away. They wait in the panel, and no notification brings them back.
    let mut up: Vec<Value> = vec![];
    let mut had: Vec<Value> = vec![];
    loop {
        match retry.map_or_else(|| rx.recv().ok(), |after| rx.recv_timeout(after).ok()) {
            Some(Signal::Number(n, id)) => {
                if generation == n {
                    number = Some(id);
                }
                continue;
            }
            Some(Signal::Said(n, _)) if n != generation => continue,
            Some(Signal::Said(_, s)) => {
                // Without a number there was no desktop to show it.
                if number.take().is_some() {
                    had.append(&mut up);
                }
                shown = None;
                if let Some(c) = child.take() {
                    stop(c)
                }
                if s == "review" || s == "default" {
                    thread::spawn(review);
                } else if s == "no" {
                    let _ = answer(&ws, &q, &s);
                }
                // Neither expiry nor dismissal is an answer.
                retry = Some(Duration::from_secs(4));
                continue;
            }
            _ => {}
        }
        let mut all = open(&ws);
        if paths::config().is_ok_and(|c| !c.ask.is_empty()) {
            all.retain(|q| q["job"].is_null());
        }
        let state = ws.call(Caller::Front, "desk.state", json!({}));
        let quiet = state.as_ref().is_ok_and(|s| s["quiet"] == true);
        retry = (!all.is_empty() && state.is_ok()).then_some(Duration::from_secs(2));
        had.retain(|id| all.iter().any(|q| q["id"] == *id));
        if quiet || all.iter().all(|q| had.contains(&q["id"])) {
            if let Some(c) = child.take() {
                stop(c);
            }
            // Not every notify-send takes its notification along when it ends, and this one stays until somebody does.
            if let Some(id) = number.take() {
                take_back(id);
            }
            generation += 1;
            shown = None;
            continue;
        }
        let summary = (all[0]["hash"].clone(), all.len());
        if shown.as_ref() == Some(&summary) {
            continue;
        }
        shown = Some(summary);
        generation += 1;
        if let Some(c) = child.take() {
            stop(c)
        }
        let count = format!("{} waiting", all.len());
        up = all.iter().map(|q| q["id"].clone()).collect();
        // The one he hasn't had yet is the news.
        q = all.remove(all.iter().position(|q| !had.contains(&q["id"])).unwrap_or(0));
        // Some notify-send versions buffer --print-id until the action arrives.
        let mut command = if let Some(buf) = paths::which("stdbuf") {
            let mut c = unblocked(buf);
            c.args(["-oL", "notify-send"]);
            c
        } else {
            unblocked("notify-send")
        };
        if let Some(id) = number.take() {
            command.arg(format!("--replace-id={id}"));
        }
        command.args(["--print-id", "--app-name=bloodline", "--expire-time=0", "--action=default=Review", "--action=review=Review"]);
        if q["choices"].as_array().is_some_and(|a| a.iter().any(|c| c["key"] == "no" && c["danger"] == false)) {
            command.arg("--action=no=No");
        }
        let title = headline(&q).replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
        command.args(["--", &count, &title]);
        let tx = tx.clone();
        child = listen(command, None, Some((tx.clone(), generation)), move |line| {
            let _ = tx.send(Signal::Said(generation, line));
        });
        if child.is_none() {
            shown = None;
            retry = Some(Duration::from_secs(10));
        }
    }
}

fn take_back(id: u32) {
    let mut c = unblocked("busctl");
    c.args(["--user", "call", "org.freedesktop.Notifications", "/org/freedesktop/Notifications", "org.freedesktop.Notifications"]);
    c.args(["CloseNotification", "u", &id.to_string()]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    if let Ok(mut child) = c.spawn() {
        thread::spawn(move || child.wait());
    }
}

fn review() {
    let run = |mut c: Command| c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
    if let Ok(config) = paths::config()
        && let Some((program, args)) = config.review.split_first()
    {
        let mut c = unblocked(program);
        c.args(args);
        if run(c) {
            return;
        }
    }
    in_terminal(&["approve"]);
}
/// Opens one of his terminals with this program in it, and waits until that has ended or gone its own way.
pub fn in_terminal(words: &[&str]) -> bool {
    let run = |mut c: Command| c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success());
    let Ok(bin) = std::env::current_exe() else { return false };
    for terminal in ["xdg-terminal-exec", "x-terminal-emulator", "ghostty", "alacritty", "kitty"] {
        if let Some(path) = paths::which(terminal) {
            let mut c = unblocked(path);
            if !matches!(terminal, "xdg-terminal-exec" | "kitty") {
                c.arg("-e");
            }
            c.arg(&bin).args(words);
            if run(c) {
                return true;
            }
        }
    }
    false
}

fn listen(
    mut command: Command,
    input: Option<String>,
    number: Option<(mpsc::Sender<Signal>, u64)>,
    send: impl FnOnce(String) + Send + 'static,
) -> Option<Child> {
    // A killed daemon cannot take its old notifications back itself.
    #[cfg(target_os = "linux")]
    unsafe {
        command.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGINT);
            Ok(())
        });
    }
    let stdin = if input.is_some() { Stdio::piped() } else { Stdio::null() };
    let mut c = command.process_group(0).stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    if let (Some(text), Some(mut to)) = (input, c.stdin.take()) {
        thread::spawn(move || to.write_all(text.as_bytes()));
    }
    let output = c.stdout.take()?;
    thread::spawn(move || {
        let mut line = String::new();
        let mut reader = BufReader::new(output);
        let _ = reader.read_line(&mut line);
        if let Some((tx, n)) = number
            && let Ok(id) = line.trim().parse()
        {
            let _ = tx.send(Signal::Number(n, id));
            line.clear();
            let _ = reader.read_line(&mut line);
        }
        send(line.trim().into())
    });
    Some(c)
}
fn stop(mut child: Child) {
    let group = -(child.id() as i32);
    unsafe { libc::kill(group, libc::SIGINT) };
    thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        unsafe { libc::kill(group, libc::SIGKILL) };
        let _ = child.wait();
    });
}
fn unblocked(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    unsafe {
        command.pre_exec(|| {
            let mut none = std::mem::zeroed();
            libc::sigemptyset(&mut none);
            // A background launcher may have ignored SIGINT as well as blocked it.
            libc::signal(libc::SIGINT, libc::SIG_DFL);
            libc::sigprocmask(libc::SIG_SETMASK, &none, std::ptr::null_mut());
            Ok(())
        })
    };
    command
}

/// A terminal can also be the fallback when the deck isn't installed.
/// Don't carry a key typed on an earlier question into a new approval.
pub fn pick(q: &Value) -> Result<Option<String>> {
    let choices = q["choices"].as_array().ok_or("Open this question in the panel.")?;
    let yes = q["card"]["yes"].as_str();
    let binary = choices.len() == 2 && yes.is_some() && q["card"]["no"].is_string();
    if !binary {
        for (i, c) in choices.iter().enumerate() {
            println!("{}. {}", i + 1, plain(c["label"].as_str().unwrap_or_default()));
        }
        if let Some(choice) = q["default"]["choice"].as_str() {
            println!("If unanswered: {} at {} (Unix time).", plain(choice), q["default"]["at"]);
        }
    }
    thread::sleep(Duration::from_millis(400));
    unsafe {
        libc::tcflush(0, libc::TCIFLUSH);
    }
    if binary {
        print!("{}? [y/n, Enter to leave it open] ", yes.unwrap_or_default())
    } else {
        print!("Choose a number, or Enter to leave it open: ")
    }
    let _ = std::io::stdout().flush();
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).map_err(|e| e.to_string())?;
    Ok(if binary {
        match line.trim().to_lowercase().as_str() {
            "y" | "yes" => Some("yes".into()),
            "n" | "no" => Some("no".into()),
            _ => None,
        }
    } else {
        line.trim().parse::<usize>().ok().and_then(|n| choices.get(n.checked_sub(1)?)?["key"].as_str().map(String::from))
    })
}
