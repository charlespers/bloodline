//! Runs an agent's JavaScript in an engine of its own, which starts in about a millisecond and is gone when the code ends.
use crate::ask::{self, Asks, Card};
use crate::browser::{Browser, Event};
use crate::login;
use crate::outline;
use crate::paths::{self, Result};
use crate::session::{self, Engines, Secrets, Session, Tab};
use rquickjs::{CatchResultExt, Context, Function, Module, Runtime, Value as Js, WriteOptions, prelude::MutFn};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json, value::RawValue};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex, mpsc};
use std::time::{Duration, Instant};

/// page.js, compiled once. Every run needs it, and parsing it took longer than all else in a short run.
static PAGE: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let context = Context::full(&Runtime::new().expect("a JavaScript engine")).expect("a JavaScript engine");
    context.with(|ctx| Module::declare(ctx, "page.js", include_str!("page.js"))?.write(WriteOptions::default())).expect("page.js compiles")
});

pub struct Script {
    pub code: String,
    /// The named tab to use, or a new one that closes afterwards.
    pub tab: Option<String>,
    pub cancelled: Arc<AtomicBool>,
    pub end: Arc<Mutex<Instant>>,
    /// Of the job it runs for, with whether it waits for the user.
    pub job: String,
    pub asking: Arc<AtomicBool>,
    pub asks: Arc<Asks>,
    pub log: Arc<Mutex<Vec<String>>>,
}
impl Script {
    fn over(&self) -> bool {
        self.cancelled.load(Relaxed) || Instant::now() >= self.end()
    }
    fn end(&self) -> Instant {
        *self.end.lock().unwrap()
    }
}
/// In base64.
#[derive(Serialize, Deserialize, Clone)]
pub struct Picture {
    pub data: String,
    pub mime: String,
}
pub type Events = (mpsc::Sender<Event>, mpsc::Receiver<Event>);
#[derive(Default)]
pub struct Outcome {
    pub error: Option<String>,
    pub text: String,
    /// It was cancelled or reached its end.
    pub stopped: bool,
    pub images: Vec<Picture>,
    pub notes: Vec<String>,
    pub place: String,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct End {
    error: Option<String>,
    text: String,
    images: Vec<usize>,
    state: Option<Map<String, Value>>,
    /// It ended on a page to sign in on, though it uses a login.
    out: bool,
    at: Place,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Place {
    url: String,
    title: String,
}
struct Ask {
    id: u64,
    op: String,
    a: String,
    b: String,
    c: String,
}
/// Of what one run logs, and of the pictures it holds.
const MOST_TEXT: usize = 8 << 20;
const MOST_PICTURES: usize = 64 << 20;
const CANCELLED: &str = "This job was cancelled.";

pub fn run(script: &Script, session: &Mutex<Session>, engines: &Engines, events: Events) -> Outcome {
    let mut out = Outcome::default();
    let mut made = Vec::new(); // tabs that end with this run
    let end = attempt(script, session, engines, events, &mut out, &mut made);
    let mut s = session.lock().unwrap();
    match end {
        Ok(end) => {
            out.error = end.error;
            out.text = end.text;
            out.place = [
                end.at.url,
                if end.at.title.is_empty() { String::new() } else { format!("\"{}\"", end.at.title.chars().take(100).collect::<String>()) },
            ]
            .join(" ")
            .trim()
            .into();
        }
        Err(e) => {
            out.stopped = script.over();
            out.error = Some(if out.stopped { CANCELLED.into() } else { e });
            // Whatever it was doing in its tab must not go on.
            if out.stopped
                && let Some(tab) = script.tab.as_ref().and_then(|t| s.tabs.get(t)).cloned()
            {
                s.close_tab(&tab.target)
            }
        }
    }
    if !made.is_empty()
        && let Some(browser) = s.browser()
    {
        made.iter().for_each(|tab| s.keep_storage(tab));
        let popups = session::opened_by(&browser, &made);
        made.iter().map(|t| &t.target).chain(&popups).for_each(|t| s.close_tab(t));
    }
    let mut text = script.log.lock().unwrap().clone();
    text.extend(Some(redact(&s.secrets, &out.text)).filter(|t| !t.is_empty()));
    out.text = text.join("\n");
    out.error = out.error.map(|e| redact(&s.secrets, &e).chars().take(1500).collect());
    if s.engine() == "blood" && out.error.as_ref().is_some_and(|e| e.contains("crashed")) {
        out.notes.push("If this page is too much for Blood Browser, session({engine:\"chrome\"}) moves this session to Chrome.".into())
    }
    if script.tab.is_none() {
        out.place.clear()
    }
    out
}
fn redact(secrets: &Secrets, text: &str) -> String {
    secrets.lock().unwrap().iter().fold(text.into(), |t, (value, name)| t.replace(value, &format!("[{name}]")))
}

fn attempt(
    script: &Script,
    session: &Mutex<Session>,
    engines: &Engines,
    (tx, rx): Events,
    out: &mut Outcome,
    made: &mut Vec<Tab>,
) -> Result<End> {
    let (browser, context_id, tab, reopen, state, secrets) = {
        let mut s = session.lock().unwrap();
        let (browser, id, lost) = s.open(engines)?;
        if lost {
            out.notes.push("The browser restarted, so tabs were reopened from the last saved session.".into())
        }
        let (tab, reopen) = match &script.tab {
            Some(name) => s.tab(name, engines)?,
            None => (s.new_tab(engines)?, None),
        };
        if script.tab.is_none() {
            made.push(tab.clone())
        }
        if let Some(url) = &reopen {
            out.notes.push(format!("This tab was reopened at {url} from the saved session. Unsent form input is gone."))
        }
        (browser, id, tab, reopen, s.saved.state.clone(), s.secrets.clone())
    };
    let setup = {
        let s = session.lock().unwrap();
        let login = s.saved.login.as_ref().map(|l| &l.name);
        let guard = login.is_some() && paths::config()?.guard;
        json!({ "target": tab.target, "session": tab.session, "state": state, "reopen": reopen, "blood": s.engine() == "blood", "login": login, "guard": guard }).to_string()
    };

    let runtime = Runtime::new().map_err(|e| e.to_string())?;
    runtime.set_memory_limit(256 << 20);
    runtime.set_max_stack_size(1 << 20);
    let (cancelled, end) = (script.cancelled.clone(), script.end.clone());
    runtime.set_interrupt_handler(Some(Box::new(move || cancelled.load(Relaxed) || Instant::now() >= *end.lock().unwrap())));
    let context = Context::full(&runtime).map_err(|e| e.to_string())?;
    let asked: Rc<RefCell<Vec<Ask>>> = Rc::default();
    let ended: Rc<RefCell<Option<Result<String>>>> = Rc::default();
    context.with(|ctx| -> Result<()> {
        let queue = asked.clone();
        give(
            &ctx,
            "__ask",
            Function::new(ctx.clone(), move |id: f64, op: String, a: String, b: String, c: String| {
                queue.borrow_mut().push(Ask { id: id as u64, op, a, b, c })
            }),
        )?;
        let (on, id) = (browser.clone(), context_id);
        give(
            &ctx,
            "__tabs",
            Function::new(ctx.clone(), move || {
                session::tabs(&on, &id)
                    .map(|all| Value::from(all.iter().map(told).collect::<Vec<_>>()).to_string())
                    .unwrap_or_else(|_| "[]".into())
            }),
        )?;
        let on = browser.clone();
        give(&ctx, "__url", Function::new(ctx.clone(), move |target: String| session::url_of(&on, &target)))?;
        let on = browser.clone();
        give(&ctx, "__moving", Function::new(ctx.clone(), move |target: String| on.moving(&target)))?;
        let (log, mut room) = (script.log.clone(), MOST_TEXT);
        let say = move |text: String| {
            let had = room;
            room = room.saturating_sub(text.len());
            match (had, room) {
                (0, _) => {}
                (_, 0) => log.lock().unwrap().push(format!("… nothing after the first {} MB was kept", MOST_TEXT >> 20)),
                _ => log.lock().unwrap().push(redact(&secrets, &text)),
            }
        };
        give(&ctx, "__log", Function::new(ctx.clone(), MutFn::from(say)))?;
        let done = ended.clone();
        give(
            &ctx,
            "__end",
            Function::new(ctx.clone(), move |ok: bool, text: String| *done.borrow_mut() = Some(if ok { Ok(text) } else { Err(text) })),
        )?;
        // Safe: these bytes were written by this same engine, in this process.
        unsafe { Module::load(ctx.clone(), &PAGE) }.and_then(|page| page.eval()).catch(&ctx).map_err(|e| e.to_string())?;
        let start: Function = ctx
            .eval("(code, setup) => { __run(code, setup).then(t => __end(true, t), e => __end(false, String(e?.message ?? e))) }")
            .map_err(|e| e.to_string())?;
        start.call::<_, ()>((script.code.as_str(), setup.as_str())).catch(&ctx).map_err(|e| e.to_string())
    })?;

    let work = Work {
        browser: &browser,
        session,
        engines,
        script,
        images: RefCell::default(),
        made: RefCell::new(std::mem::take(made)),
        tab: RefCell::new(tab),
    };
    let answer = |id: u64, result: Result<String>| {
        let (ok, text) = match result {
            Ok(t) => (true, t),
            Err(e) => (false, e),
        };
        context.with(|ctx| {
            let _ = ctx.globals().get::<_, Function>("__answer").and_then(|f| f.call::<_, Js>((id as f64, ok, text)));
        });
    };
    let mut timers: BTreeMap<(Instant, u64), ()> = BTreeMap::new();
    // The question under way, and the time the run had left when it was put. Waiting for the user doesn't count.
    let mut question: Option<(u64, Duration)> = None;
    let result = loop {
        while runtime.is_job_pending() {
            let _ = runtime.execute_pending_job();
        }
        if script.over() {
            break Err(CANCELLED.into());
        }
        if let Some(end) = ended.borrow_mut().take() {
            break end;
        }
        let batch = std::mem::take(&mut *asked.borrow_mut());
        if !batch.is_empty() {
            for ask in batch {
                match ask.op.as_str() {
                    "cdp" => browser.ask(Some(&ask.c), &ask.a, &ask.b, &tx, ask.id),
                    "sleep" => {
                        timers.insert(
                            (Instant::now() + Duration::from_millis(ask.a.parse::<f64>().unwrap_or(0.0).clamp(0.0, 1e9) as u64), ask.id),
                            (),
                        );
                    }
                    "ask" | "signIn" if question.is_some() => answer(ask.id, Err("ask the user one thing at a time".into())),
                    "ask" | "signIn" => match work.question(&ask, tx.clone()) {
                        Ok(()) => {
                            let left = script.end().saturating_duration_since(Instant::now());
                            *script.end.lock().unwrap() = Instant::now() + left + ask::LONGEST * 2;
                            script.asking.store(true, Relaxed);
                            question = Some((ask.id, left));
                        }
                        Err(e) => answer(ask.id, Err(e)),
                    },
                    _ => answer(ask.id, work.op(&ask)),
                }
            }
            continue;
        }
        let now = Instant::now();
        let event = match timers.first_key_value().map(|(k, _)| *k) {
            Some((at, id)) if at <= now => {
                timers.remove(&(at, id));
                answer(id, Ok(String::new()));
                continue;
            }
            next => rx.recv_timeout(next.map_or(script.end(), |(at, _)| at.min(script.end())).saturating_duration_since(now)).ok(),
        };
        if let Some(Event::Reply { token, body }) = event {
            if let Some((_, left)) = question.take_if(|(id, _)| *id == token) {
                *script.end.lock().unwrap() = Instant::now() + left;
                script.asking.store(false, Relaxed);
            }
            answer(token, body.map(|b| b.get().to_string()))
        }
    };
    *made = work.made.take();
    let end: End = serde_json::from_str(&result?).map_err(|e| e.to_string())?;
    let images = work.images.take();
    out.images = end.images.iter().filter_map(|i| images.get(*i).filter(|p| !p.data.is_empty()).cloned()).collect();
    let mut s = session.lock().unwrap();
    if let Some(after) = &end.state {
        // Only what this run changed, as others may have run beside it.
        s.saved.state.retain(|k, _| !state.contains_key(k) || after.contains_key(k));
        for (k, v) in after {
            if state.get(k) != Some(v) {
                s.saved.state.insert(k.clone(), v.clone());
            }
        }
    } else {
        out.notes.push("state holds something that isn't plain data, so its changes were not kept.".into())
    }
    let tab = work.tab.borrow();
    if let Some(what) = browser.refused.lock().unwrap().remove(&tab.session) {
        out.notes.push(format!("Read-only: blocked {what}"))
    }
    s.visited(&end.at.url);
    if let Some(login) = s.saved.login.as_mut().filter(|_| end.out) {
        login.out = true;
        out.notes.push(format!(
            "This looks like a sign-in page. If the login \"{}\" has ended, await signIn() asks the user to renew it.",
            login.name
        ))
    }
    Ok(end)
}

fn give<'js>(ctx: &rquickjs::Ctx<'js>, name: &str, f: rquickjs::Result<Function<'js>>) -> Result<()> {
    f.and_then(|f| ctx.globals().set(name, f)).map_err(|e| e.to_string())
}

/// What scripts ask of us rather than of the page.
struct Work<'a> {
    browser: &'a Arc<Browser>,
    session: &'a Mutex<Session>,
    engines: &'a Engines,
    script: &'a Script,
    images: RefCell<Vec<Picture>>,
    made: RefCell<Vec<Tab>>,
    tab: RefCell<Tab>,
}
#[derive(Deserialize)]
struct Look {
    find: Option<String>,
    #[serde(default)]
    full: bool,
    urls: Option<bool>,
    max: Option<usize>,
    root: Option<i64>,
    frames: Vec<(String, String)>,
}
#[derive(Deserialize)]
struct Question {
    title: String,
    text: String,
    yes: String,
    picture: Option<usize>,
}
#[derive(Deserialize)]
struct Shot {
    data: String,
}
#[derive(Deserialize)]
struct Part {
    url: String,
    selector: Option<String>,
    #[serde(default)]
    main: bool,
}
impl Work<'_> {
    /// Puts a question to the user, and sends the answer to the script when there is one.
    fn question(&self, ask: &Ask, tx: mpsc::Sender<Event>) -> Result<()> {
        let (asks, job, cancelled, id) = (self.script.asks.clone(), self.script.job.clone(), self.script.cancelled.clone(), ask.id);
        let secrets = self.session.lock().unwrap().secrets.clone();
        let work: Box<dyn FnOnce() -> Result<Option<bool>> + Send> = if ask.op == "ask" {
            let q: Question = serde_json::from_str(&ask.a).map_err(|e| e.to_string())?;
            let picture = q.picture.and_then(|i| self.images.borrow().get(i).and_then(|p| decode(&p.data).ok()));
            let card = Card { title: q.title, text: redact(&secrets, &q.text), yes: q.yes, no: "No".into(), picture: None };
            Box::new(move || Ok(asks.ask(&job, card, picture, || cancelled.load(Relaxed))))
        } else {
            let (name, url) = (ask.a.clone(), ask.b.clone());
            paths::safe_name(&name)?;
            Box::new(move || {
                let card =
                    |title: String, text: String, yes: &str| Card { title, text, yes: yes.into(), no: "Not now".into(), picture: None };
                let site = session::origin(&url).unwrap_or(&url).to_string();
                let text = format!("An agent needs you to sign in to {site}. A window opens for it, and the login is saved as \"{name}\".");
                let first = card(format!("Sign in to {name}?"), text, "Open the window");
                if asks.ask(&job, first, None, || cancelled.load(Relaxed)) != Some(true) {
                    return Ok(Some(false));
                }
                let window = login::Window::open(&name, &url)?;
                let text = format!("Sign in to {site} in the new window and leave it open. Then choose this.");
                let then = card(format!("Signed in to {name}?"), text, "I'm signed in");
                let done = asks.ask(&job, then, None, || cancelled.load(Relaxed) || !window.browser.alive());
                if done == Some(true) { window.save().map(|_| done) } else { Ok(Some(false)) }
            })
        };
        std::thread::spawn(move || {
            let text = work().map(|said| {
                if said == Some(true) {
                    "\"yes\""
                } else if said.is_some() {
                    "\"no\""
                } else {
                    "\"\""
                }
            });
            let body = text.map(|t| RawValue::from_string(t.into()).unwrap());
            let _ = tx.send(Event::Reply { token: id, body });
        });
        Ok(())
    }
    fn op(&self, ask: &Ask) -> Result<String> {
        let (a, b, c) = (&ask.a, &ask.b, &ask.c);
        match ask.op.as_str() {
            "outline" => self.outline(serde_json::from_str(a).map_err(|e| e.to_string())?, b, c),
            "markdown" => {
                let script = self.script;
                let part: Part = serde_json::from_str(a).map_err(|e| e.to_string())?;
                crate::markdown::convert(b, &part.url, part.selector.as_deref(), part.main, || script.over())
            }
            "screenshot" => {
                let options: Value = serde_json::from_str(a).map_err(|e| e.to_string())?;
                let mime = if options["format"] == "jpeg" { "image/jpeg" } else { "image/png" };
                let shot = self.ask("Page.captureScreenshot", options, c, 30)?;
                let Shot { data } = serde_json::from_str(shot.get()).map_err(|_| "The browser took no picture.")?;
                if !b.is_empty() {
                    std::fs::write(b, decode(&data)?).map_err(|e| format!("{b}: {e}"))?
                }
                let mut images = self.images.borrow_mut();
                let held: usize = images.iter().map(|i| i.data.len()).sum();
                if held + data.len() <= MOST_PICTURES {
                    images.push(Picture { data, mime: mime.into() })
                } else if b.is_empty() {
                    return Err("this run holds too many pictures. Give screenshot() a path for each".into());
                } else {
                    images.push(Picture { data: String::new(), mime: mime.into() })
                }
                Ok((images.len() - 1).to_string())
            }
            "signedIn" => self.session.lock().unwrap().sign_in(a).map(|_| String::new()),
            "newTab" => {
                let mut s = self.session.lock().unwrap();
                let tab = s.new_tab(self.engines)?;
                match (&self.script.tab, a.as_str()) {
                    (Some(name), "main") => {
                        // The old one closes when the page has loaded, or with this run if it's cancelled before that.
                        self.made.borrow_mut().extend(s.tabs.insert(name.clone(), tab.clone()))
                    }
                    _ => self.made.borrow_mut().push(tab.clone()),
                }
                if a == "main" {
                    *self.tab.borrow_mut() = tab.clone()
                }
                Ok(told(&tab).to_string())
            }
            "closeTab" => {
                self.made.borrow_mut().retain(|t| t.target != *a);
                self.session.lock().unwrap().close_tab(a);
                Ok(String::new())
            }
            "secret" => self.secret(a, b),
            other => Err(format!("unknown operation {other}")),
        }
    }

    /// For what can take long.
    fn ask(&self, method: &str, params: Value, session: &str, seconds: u64) -> Result<Box<RawValue>> {
        self.browser.call_until(Some(session), method, params, Duration::from_secs(seconds), || self.script.over())
    }
    fn outline(&self, look: Look, target: &str, session: &str) -> Result<String> {
        let mut lines = Vec::new();
        let page = look.frames.first().map(|f| f.1.clone()).unwrap_or_default();
        for (i, (frame, url)) in look.frames.iter().enumerate() {
            let raw = match look.root {
                Some(node) => self.ask("Accessibility.queryAXTree", json!({ "backendNodeId": node }), session, 15),
                None => self.ask("Accessibility.getFullAXTree", json!({ "frameId": frame }), session, 15),
            };
            // A frame can go, or belong to another site's process.
            let raw = match raw {
                Err(_) if i > 0 => continue,
                r => r?,
            };
            let tree: outline::Tree = serde_json::from_str(raw.get()).map_err(|e| e.to_string())?;
            let part = outline::lines(&tree, session::origin(url).unwrap_or_default(), look.urls.unwrap_or(true));
            if i == 0 {
                lines = part
            } else if !part.is_empty() {
                lines.push(format!("frame {url}"));
                lines.extend(part.into_iter().map(|l| format!(" {l}")));
            }
        }
        let max = look.max.unwrap_or(9000);
        if let Some(text) = &look.find {
            lines = outline::find(&lines, text)
        } else if look.root.is_none() {
            let mut s = self.session.lock().unwrap();
            let before = s.outlines.insert(target.into(), (page.clone(), lines.clone()));
            if let Some((_, before)) = before.filter(|(url, _)| *url == page && !look.full)
                && let Some(changes) = outline::diff(&before, &lines)
            {
                if changes.is_empty() {
                    return Ok("Nothing changed since the last snapshot.".into());
                }
                return Ok(format!(
                    "Changes since the last snapshot (snap({{full:true}}) for all):\n{}",
                    outline::limit(&changes, max, "Use snap({find:\"text\"}).")
                ));
            }
        }
        if lines.is_empty() {
            return Ok(if look.find.is_some() { "No line has that text." } else { "The page has no text or controls yet." }.into());
        }
        Ok(outline::limit(&lines, max, "Narrow it with snap({find:\"text\"}) or snap({selector:\"main\"}), or raise max."))
    }

    fn secret(&self, name: &str, origin: &str) -> Result<String> {
        let config = paths::config()?;
        let secret =
            config.secrets.get(name).ok_or_else(|| format!("There is no secret \"{name}\" in {}.", paths::config_file().display()))?;
        let local =
            ["http://localhost", "http://127.0.0.1"].iter().any(|l| secret.origin == *l || secret.origin.starts_with(&format!("{l}:")));
        if secret.origin != origin || !(secret.origin.starts_with("https://") || local) {
            return Err(format!("the secret \"{name}\" is for {}, and this field is on {origin}. It was not filled in", secret.origin));
        }
        let (program, args) = secret.command.split_first().ok_or_else(|| format!("The secret \"{name}\" has no command."))?;
        // It may be asking someone to unlock a keyring who isn't there.
        let (script, end) = (self.script, Instant::now() + Duration::from_secs(30));
        let got = paths::output(Command::new(program).args(args), || script.over() || Instant::now() > end);
        let failed = || format!("The command for the secret \"{name}\" failed.");
        let got = got.ok().filter(|o| o.status.success()).ok_or_else(failed)?;
        let value = String::from_utf8(got.stdout).map_err(|_| "The secret isn't text.")?.trim_end_matches(['\r', '\n']).to_string();
        if value.is_empty() {
            return Err(format!("The secret \"{name}\" is empty."));
        }
        self.session.lock().unwrap().secrets.lock().unwrap().push((value.clone(), name.into()));
        Ok(value)
    }
}
fn told(tab: &Tab) -> Value {
    json!({ "target": tab.target, "session": tab.session })
}

pub fn decode(base64: &str) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(base64.len() / 4 * 3);
    let (mut bits, mut held) = (0u32, 0);
    for b in base64.bytes().filter(|b| *b != b'=') {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err("not base64".into()),
        };
        bits = bits << 6 | v as u32;
        held += 6;
        if held >= 8 {
            held -= 8;
            out.push((bits >> held) as u8);
        }
    }
    Ok(out)
}
