//! Questions only the user can answer. An agent can't answer them with a tool: they show on the desktop, in the chat of an app that
//! puts such questions to its user, and in `bloodline approve`. The first answer counts.
use crate::jobs::now;
use crate::paths::{self, Result};
use serde::Serialize;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};
use std::{fs, thread};

/// Then nobody is coming.
pub const LONGEST: Duration = Duration::from_secs(12 * 3600);

#[derive(Serialize, Clone)]
pub struct Card {
    pub title: String,
    pub text: String,
    pub yes: String,
    pub no: String,
    pub picture: Option<PathBuf>,
}
struct Open {
    id: String,
    job: String,
    since: f64,
    card: Card,
    answer: mpsc::Sender<bool>,
    /// The request in each chat that shows it.
    shown: Vec<(u64, String)>,
}
pub type Out = Arc<Mutex<UnixStream>>;
struct Chat {
    number: u64,
    jobs: Vec<String>,
    out: Out,
}
#[derive(Default)]
struct All {
    open: Vec<Open>,
    chats: Vec<Chat>,
    last: u64,
}
#[derive(Default)]
pub struct Asks(Mutex<All>);

fn send(out: &Out, message: Value) {
    let _ = out.lock().unwrap().write_all((message.to_string() + "\n").as_bytes());
}
fn show(open: &mut Open, chat: &Chat) {
    let request = format!("ask-{}", paths::random());
    let c = &open.card;
    let picture = c.picture.as_ref().map(|p| format!("\n\nPicture: {}", p.display())).unwrap_or_default();
    // The number keeps "always allow" in a chat from answering another question with the same words.
    let message = format!("{}\n\n{}{picture}\n\nApprove means \"{}\". Request {}", c.title, c.text, c.yes, open.id);
    let schema = json!({ "type": "object", "properties": {} });
    let params = json!({ "message": message, "requestedSchema": schema });
    send(&chat.out, json!({ "jsonrpc": "2.0", "id": request, "method": "elicitation/create", "params": params }));
    open.shown.push((chat.number, request));
}
fn withdraw(chats: &[Chat], number: u64, request: &str) {
    if let Some(chat) = chats.iter().find(|c| c.number == number) {
        let params = json!({ "requestId": request, "reason": "It was answered elsewhere, or is no longer needed." });
        send(&chat.out, json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": params }));
    }
}

/// While it lives, questions of these jobs show in the chat behind this connection.
pub struct InChat<'a>(&'a Asks, u64);
impl Drop for InChat<'_> {
    fn drop(&mut self) {
        let mut all = self.0.0.lock().unwrap();
        let All { open, chats, .. } = &mut *all;
        for ask in open {
            for (number, request) in ask.shown.extract_if(.., |(number, _)| *number == self.1) {
                withdraw(chats, number, &request)
            }
        }
        chats.retain(|c| c.number != self.1);
    }
}

impl Asks {
    pub fn in_chat(&self, jobs: Vec<String>, out: &Out) -> InChat<'_> {
        let mut all = self.0.lock().unwrap();
        all.last += 1;
        let chat = Chat { number: all.last, jobs, out: out.clone() };
        all.open.iter_mut().filter(|a| chat.jobs.contains(&a.job)).for_each(|ask| show(ask, &chat));
        let number = chat.number;
        all.chats.push(chat);
        InChat(self, number)
    }
    /// Whether a chat shows a question of this job right now.
    pub fn shows(&self, job: &str) -> bool {
        self.0.lock().unwrap().open.iter().any(|a| a.job == job && !a.shown.is_empty())
    }
    /// An answer from a chat. One that can't show questions says "cancel", which leaves the other ways open.
    pub fn heard(&self, request: &str, result: &Value) {
        let mut all = self.0.lock().unwrap();
        for ask in &mut all.open {
            let had = ask.shown.len();
            ask.shown.retain(|(_, r)| r != request);
            if ask.shown.len() < had && ["accept", "decline"].iter().any(|a| result["action"] == *a) {
                let _ = ask.answer.send(result["action"] == "accept");
            }
        }
    }
    pub fn list(&self) -> Value {
        let all = self.0.lock().unwrap();
        all.open.iter().map(|a| json!({ "id": a.id, "job": a.job, "seconds": (now() - a.since) as u64, "card": a.card })).collect()
    }
    pub fn answer(&self, id: &str, yes: bool) -> Result<()> {
        let all = self.0.lock().unwrap();
        let ask = all.open.iter().find(|a| a.id == id).ok_or("That question is no longer open.")?;
        ask.answer.send(yes).map_err(|_| "That question is no longer open.".into())
    }
    /// None when `over` came true, or nobody answered.
    pub fn ask(&self, job: &str, mut card: Card, picture: Option<Vec<u8>>, over: impl Fn() -> bool) -> Option<bool> {
        let id = format!("q{}", &paths::random()[..8]);
        let dir = paths::state().join("asks");
        if let Some(data) = picture {
            let file = dir.join(&id).with_extension("png");
            card.picture = paths::private_dir(&dir).and_then(|_| paths::write_private(&file, &data)).ok().map(|_| file);
        }
        let (answer, answers) = mpsc::channel();
        {
            let mut all = self.0.lock().unwrap();
            let All { open, chats, .. } = &mut *all;
            let mut ask = Open { id: id.clone(), job: job.into(), since: now(), card: card.clone(), answer: answer.clone(), shown: vec![] };
            chats.iter().filter(|c| c.jobs.iter().any(|j| j == job)).for_each(|chat| show(&mut ask, chat));
            open.push(ask);
        }
        let end = Instant::now() + LONGEST;
        let said = thread::scope(|s| {
            let (closed, close) = mpsc::channel::<()>();
            let on = &card;
            s.spawn(move || desktop(on, &answer, &close));
            let mut said = None;
            while said.is_none() && !over() && Instant::now() < end {
                said = answers.recv_timeout(Duration::from_millis(100)).ok();
            }
            drop(closed);
            said
        });
        let mut all = self.0.lock().unwrap();
        let All { open, chats, .. } = &mut *all;
        for ask in open.extract_if(.., |a| a.id == id) {
            ask.shown.iter().for_each(|(number, request)| withdraw(chats, *number, request))
        }
        drop(all);
        if let Some(file) = &card.picture {
            let _ = fs::remove_file(file);
        }
        said
    }
}

/// Asks with a notification, or with the user's own command, until there is an answer or `close` closes.
fn desktop(card: &Card, answer: &mpsc::Sender<bool>, close: &mpsc::Receiver<()>) {
    let own = paths::config().map(|c| c.ask).unwrap_or_default();
    loop {
        let mut command = match own.split_first() {
            Some((program, args)) => {
                let mut command = unblocked(program);
                command.args(args).arg(json!(card).to_string());
                command
            }
            None => {
                let Some(notify) = paths::which("notify-send") else { return };
                let plain = |t: &str| t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
                let mut command = unblocked(notify);
                command.args(["--app-name=bloodline", "--urgency=critical", "--expire-time=0"]);
                command.arg(format!("--action=yes={}", card.yes)).arg(format!("--action=no={}", card.no));
                if let Some(picture) = &card.picture {
                    command.arg("--action=look=Look").arg(format!("--icon={}", picture.display()));
                }
                command.arg("--").arg(&card.title).arg(plain(&card.text));
                command
            }
        };
        match said(&mut command, close).as_deref() {
            Some(said @ ("yes" | "no")) => {
                let _ = answer.send(said == "yes");
                return;
            }
            Some("look") => {
                // It opens because the user asked for it. The question then comes back.
                if let (Some(open), Some(picture)) = (paths::which("xdg-open").or_else(|| paths::which("open")), &card.picture) {
                    let mut open = unblocked(open);
                    let quiet = open.arg(picture).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
                    if let Ok(mut child) = quiet {
                        thread::spawn(move || child.wait());
                    }
                }
            }
            _ => return,
        }
    }
}
/// The daemon takes SIGINT and SIGTERM in one thread and blocks them elsewhere, which what it starts would inherit.
fn unblocked(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    unsafe {
        command.pre_exec(|| {
            let mut none = std::mem::zeroed();
            libc::sigemptyset(&mut none);
            libc::sigprocmask(libc::SIG_SETMASK, &none, std::ptr::null_mut());
            Ok(())
        })
    };
    command
}
/// The first line a command prints. When `close` closes it is interrupted, on which notify-send takes its notification back.
fn said(command: &mut Command, close: &mpsc::Receiver<()>) -> Option<String> {
    let mut child = command.process_group(0).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut lines = BufReader::new(child.stdout.take()?).lines();
    let group = -(child.id() as i32);
    let (heard, hear) = mpsc::channel();
    thread::spawn(move || heard.send(lines.next().and_then(|l| l.ok())));
    let line = loop {
        if let Ok(line) = hear.recv_timeout(Duration::from_millis(100)) {
            break line;
        }
        if close.try_recv() == Err(mpsc::TryRecvError::Disconnected) {
            unsafe { libc::kill(group, libc::SIGINT) };
            thread::sleep(Duration::from_millis(300));
            unsafe { libc::kill(group, libc::SIGKILL) };
            break None;
        }
    };
    let _ = child.wait();
    line.map(|l| l.trim().to_string())
}
