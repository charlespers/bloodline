//! Runs an agent's JavaScript in an engine of its own, which starts in about a millisecond and is gone when the code ends.
use crate::ask::{self, Asks};
use crate::browser::{Browser, Event};
use crate::login;
use crate::outline;
use crate::paths::{self, Result};
use crate::session::{self, Engines, Secrets, Session, Tab};
use crate::workspace::parts::{
    asks::{self, Kind},
    engines,
    logins::{bring, check, human, lost, passwords, who},
    receipts, wall,
};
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
    let source = concat!(include_str!("browser/ready.js"), include_str!("actions.js"), include_str!("page.js"));
    context.with(|ctx| Module::declare(ctx, "page.js", source)?.write(WriteOptions::default())).expect("page.js compiles")
});

pub struct Script {
    pub code: String,
    /// The named tab to use, or a new one that closes afterwards.
    pub tab: Option<String>,
    pub cancelled: Arc<AtomicBool>,
    pub end: Arc<Mutex<Instant>>,
    /// Of the job it runs for, with whether it waits for the user.
    pub job: String,
    pub thread: String,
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
/// Ends the name of the browser a task with full access writes scripts for, as agents in a terminal do.
pub const WIDE: &str = "~wide";
/// Whether a task works on this page in steps only, with every request of the page held to what reading needs.
fn stepwise(thread: &str) -> bool {
    (thread.starts_with("task-") || thread.starts_with("routine:")) && !thread.ends_with(WIDE)
}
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
    s.hide_cookies();
    let mut text = script.log.lock().unwrap().clone();
    text.extend(Some(std::mem::take(&mut out.text)).filter(|t| !t.is_empty()));
    out.text = redact(&s.secrets, &text.join("\n"));
    out.error = out.error.map(|e| redact(&s.secrets, &e).chars().take(1500).collect());
    out.place = redact(&s.secrets, &out.place);
    out.notes.iter_mut().for_each(|n| *n = redact(&s.secrets, n));
    if s.engine() == "blood"
        && out.error.as_ref().is_some_and(|e| ["crashed", "memory limit", "execution timed out"].iter().any(|w| e.contains(w)))
    {
        out.notes.push("If this page is too much for Blood Browser, session({engine:\"chrome\"}) moves this session to Chrome.".into())
    }
    if script.tab.is_none() {
        out.place.clear()
    }
    out
}
/// A secret as it is, and as it looks in an address, in JSON and in the source of a page.
fn forms(value: &str) -> Vec<String> {
    let html = value.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let json = json!(value).to_string();
    let form: String = url::form_urlencoded::byte_serialize(value.as_bytes()).collect();
    let mut all = vec![value.into(), json[1..json.len() - 1].into(), html.replace('"', "&quot;"), html, form.replace('+', "%20"), form];
    all.push(url::Url::parse_with_params("http://x", [("", value)]).map_or(String::new(), |u| u.query().unwrap_or("=")[1..].into()));
    all.sort_by_key(|v: &String| std::cmp::Reverse(v.len()));
    all.dedup();
    all.retain(|v| !v.is_empty());
    all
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
    let (browser, context_id, tab, reopen, state, secrets, free) = {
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
        s.hide_cookies();
        (browser, id, tab, reopen, s.saved.state.clone(), s.secrets.clone(), s.free())
    };
    let task = stepwise(&script.thread);
    if reopen.is_some() && task {
        return Err("The task page closed. Read it again.".into());
    }
    browser.begin(&context_id, free);
    let setup = {
        let s = session.lock().unwrap();
        let login = s.saved.login.as_ref().map(|l| &l.name);
        let guard = (login.is_some() || browser.holds) && paths::config()?.guard;
        if (s.temporary || login.is_some()) && guard && browser.holds {
            browser.draft(&tab.target)?;
        }
        json!({ "target": tab.target, "session": tab.session, "state": state, "reopen": reopen, "blood": s.engine() == "blood", "firefox": s.engine()=="firefox", "login": login, "guard": guard, "task":task, "free": free }).to_string()
    };

    let runtime = Runtime::new().map_err(|e| e.to_string())?;
    runtime.set_memory_limit(256 << 20);
    runtime.set_max_stack_size(1 << 20);
    let (cancelled, end) = (script.cancelled.clone(), script.end.clone());
    runtime.set_interrupt_handler(Some(Box::new(move || cancelled.load(Relaxed) || Instant::now() >= *end.lock().unwrap())));
    let context = Context::full(&runtime).map_err(|e| e.to_string())?;
    let guest: Arc<Mutex<Option<session::Guest>>> = Arc::default();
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
        let (on, id) = (browser.clone(), context_id.clone());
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
        let window = guest.clone();
        give(
            &ctx,
            "__url",
            Function::new(ctx.clone(), move |target: String, session: rquickjs::function::Opt<String>| {
                if session.0.as_deref() == Some("guest")
                    && let Some(g) = window.lock().unwrap().as_ref()
                {
                    return session::url_of(&g.browser, &target);
                }
                session::url_of(&on, &target)
            }),
        )?;
        let requests = browser.clone();
        give(&ctx, "__pending", Function::new(ctx.clone(), move |loader: String| requests.pending(&loader)))?;
        let whose = script.thread.clone();
        let step = move |n: u32, label: String, spot: String| engines::reached(&whose, n as usize, &label, &spot);
        give(&ctx, "__step", Function::new(ctx.clone(), step))?;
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
        guest,
        guest_tab: RefCell::default(),
        fresh: RefCell::default(),
        made: RefCell::new(std::mem::take(made)),
        tab: RefCell::new(tab),
        finished: Arc::default(),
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
    let arrival = Arc::new(tx.clone());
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
                    "secret" | "signIn" | "signedIn" | "guest" | "hold"
                        if session.lock().unwrap().engine() == crate::browser::light::NAME =>
                    {
                        answer(ask.id, Err(crate::browser::light::PUBLIC.into()))
                    }
                    "landing" => {
                        if browser.landing(&ask.a, &arrival, ask.id) {
                            timers.insert((Instant::now() + Duration::from_secs(15), ask.id), ());
                        } else {
                            answer(ask.id, Ok("false".into()));
                        }
                    }
                    "settled" => {
                        browser.begin(&context_id, session.lock().unwrap().free());
                        answer(ask.id, Ok(String::new()));
                    }
                    "cdp" if let Err(e) = allowed(&ask, browser.holds) => answer(ask.id, Err(e)),
                    "cdp" if ask.c == "guest" => {
                        if let Some(tab) = work.guest_tab.borrow().as_ref()
                            && let Some(g) = work.guest.lock().unwrap().as_ref()
                        {
                            g.browser.ask(Some(&tab.session), &ask.a, &ask.b, &tx, ask.id)
                        } else {
                            answer(ask.id, Err("The temporary window closed.".into()))
                        }
                    }
                    "cdp" if ask.c.starts_with("read-") => {
                        let fresh = work.fresh.borrow();
                        if let Some((s, t)) = fresh.get(&ask.c)
                            && let Some(b) = s.browser()
                        {
                            b.ask(Some(&t.session), &ask.a, &ask.b, &tx, ask.id);
                        } else {
                            answer(ask.id, Err("The read tab closed.".into()));
                        }
                    }
                    "cdp" => browser.ask(Some(&ask.c), &ask.a, &ask.b, &tx, ask.id),
                    "sleep" => {
                        timers.insert(
                            (Instant::now() + Duration::from_millis(ask.a.parse::<f64>().unwrap_or(0.0).clamp(0.0, 1e9) as u64), ask.id),
                            (),
                        );
                    }
                    "ask" | "hold" | "attach" | "guest" | "signIn" | "takeOver" if question.is_some() => {
                        answer(ask.id, Err("ask the user one thing at a time".into()))
                    }
                    "takeOver" => {
                        // Freeze this script, including its timers and pending promises.
                        let (to, from) = mpsc::channel();
                        let left = script.end().saturating_duration_since(Instant::now());
                        script.asking.store(true, Relaxed);
                        let result = work.question(&ask, to).and_then(|_| match from.recv() {
                            Ok(Event::Reply { body, .. }) => body.map(|v| v.get().to_string()),
                            _ => Err("The window closed.".into()),
                        });
                        *script.end.lock().unwrap() = Instant::now() + left;
                        script.asking.store(false, Relaxed);
                        answer(ask.id, result);
                    }
                    "ask" | "hold" | "attach" | "guest" | "signIn" => match work.question(&ask, tx.clone()) {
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
    if question.is_some() {
        work.finished.store(true, Relaxed);
        asks::moved();
    }
    for (_, (mut s, _)) in work.fresh.take() {
        s.close()
    }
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
    if let Some((what, lists)) = browser.refusal(&tab.session, &tab.target) {
        if stepwise(&script.thread) {
            if !lists.is_empty() {
                out.notes.push(format!(
                    "Held back {}, as it could change something. If a list here is empty or short, that may be why: say so, and don't call it empty.",
                    lists.join(", ")
                ))
            }
        } else if s.read_only() {
            out.notes.push(format!("Read-only: blocked {what}"))
        } else if s.engine() == "firefox" {
            out.notes.push(format!("Blocked {what}. Use approve for writes."))
        } else {
            out.notes.push(format!("Blocked {what}. Use Chrome and approve for writes."))
        }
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

/// What page.js itself uses. The rest of the protocol could read his files, other threads or let go of what is held.
fn allowed(ask: &Ask, chrome: bool) -> Result<()> {
    const METHODS: &[&str] = &[
        "Accessibility.queryAXTree",
        "DOM.describeNode",
        "DOM.resolveNode",
        "Fetch.disable",
        "Fetch.enable",
        "Input.dispatchKeyEvent",
        "Input.dispatchMouseEvent",
        "Input.insertText",
        "Network.getCookies",
        "Network.setBypassServiceWorker",
        "Page.createIsolatedWorld",
        "Page.getFrameTree",
        "Page.navigate",
        "Page.reload",
        "Runtime.callFunctionOn",
        "Runtime.evaluate",
        "Runtime.releaseObjectGroup",
    ];
    if !METHODS.contains(&ask.a.as_str()) || ask.a.starts_with("Fetch.") && !chrome {
        return Err(format!("{} isn't available here. To attach a file use approve(locator,reason,{{file:true}}).", ask.a));
    }
    let url = serde_json::from_str::<Value>(&ask.b).unwrap_or_default()["url"].as_str().unwrap_or_default().trim().to_ascii_lowercase();
    let web = ["http:", "https:", "about:", "data:", "blob:"].iter().any(|s| url.starts_with(s));
    if ask.a == "Page.navigate" && !web {
        return Err("open takes web addresses, not files of this computer.".into());
    }
    Ok(())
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
    guest: Arc<Mutex<Option<session::Guest>>>,
    guest_tab: RefCell<Option<Tab>>,
    fresh: RefCell<BTreeMap<String, (Session, Tab)>>,
    made: RefCell<Vec<Tab>>,
    tab: RefCell<Tab>,
    finished: Arc<AtomicBool>,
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
    #[serde(default)]
    point: Value,
    #[serde(default)]
    legacy: bool,
    title: String,
    words: String,
    facts: Vec<(String, String)>,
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
        let (asks, job, cancelled, id) = (self.script.asks.clone(), self.script.job.clone(), self.finished.clone(), ask.id);
        let thread = self.script.thread.clone();
        let on = self.browser.clone();
        let browser = self.browser.clone();
        let stopped = self.script.cancelled.clone();
        let target =
            if ask.b.is_empty() || !matches!(ask.op.as_str(), "hold" | "ask") { self.tab.borrow().target.clone() } else { ask.b.clone() };
        let chrome = self.session.lock().unwrap().engine() == "chrome";
        let over =
            move || stopped.load(Relaxed) || cancelled.load(Relaxed) || !browser.alive() || browser.holds && !browser.has_page(&target);
        let secrets = self.session.lock().unwrap().secrets.clone();
        let work: Box<dyn FnOnce() -> Result<Option<bool>> + Send> = if matches!(ask.op.as_str(), "ask" | "hold") {
            let q: Question = serde_json::from_str(&ask.a).map_err(|e| e.to_string())?;
            let picture = q.picture.and_then(|i| self.images.borrow().get(i).and_then(|p| decode(&p.data).ok()));
            let mut card = ask::card(Kind::Act, &redact(&secrets, &q.title), &redact(&secrets, &q.words), &redact(&secrets, &q.yes));
            card.facts = q
                .facts
                .iter()
                .map(|(k, v)| {
                    let v = if sensitive(k) {
                        "(hidden)"
                    } else if k == "Page" {
                        v.split(['?', '#']).next().unwrap_or("")
                    } else {
                        v
                    };
                    (redact(&secrets, k), redact(&secrets, v))
                })
                .collect();
            let pin = self.session.lock().unwrap().saved.login.as_ref().map(|l| (l.name.clone(), l.generation.clone()));
            if pin.is_some() || ask.op == "hold" {
                card.facts.push(("Account".into(), who::caption(&pin)?));
            }
            if ask.op == "hold" {
                if self.session.lock().unwrap().read_only() {
                    return Err("This session is read-only.".into());
                }
                let (target, s) = (ask.b.clone(), ask.c.clone());
                let log = self.script.log.clone();
                Box::new(move || {
                    if over() {
                        return Ok(None);
                    }
                    // A page that is moving on already can't be asked anything until it may.
                    let follow = q.point["follow"] == true;
                    let probe = receipts::undo::Probe::before(&on, &s, &target, &thread, !follow);
                    let task = stepwise(&thread);
                    let mut replies = if task && !follow { on.replies(&target) } else { vec![] };
                    let Some(h) = on.press(&s, &target, &q.point, q.legacy, None)? else {
                        // Most steps of a task send nothing, which is no news.
                        if q.point["local"] != true {
                            log.lock().unwrap().push("No write response. Check the page before repeating this step.".into());
                        }
                        return Ok(Some(true));
                    };
                    if task && follow && h.extra.get("Upgrade-Insecure-Requests").is_none() {
                        replies = on.replies(&target);
                    }
                    let bare = card.clone();
                    let mut own = Own::default();
                    let mut whole = request_card(&mut card, &h, &secrets, &mut own);
                    if task && !whole {
                        // Codes of this site for this site.
                        let same = on.task_site(&target).as_deref() == session::origin(&h.url);
                        own = if same { Own::of(&replies) } else { Own::default() };
                        card = bare;
                        whole = request_card(&mut card, &h, &secrets, &mut own);
                    }
                    // A plain link can still be held when the page is offline.
                    // Label only the matching GET, never a form or a script's POST.
                    if card.facts[0].1 == "GET" && q.point["link"] == h.url {
                        card.title = format!("Open link: {}", card.title);
                        card.choices[0].label = "Open link".into();
                    }
                    if task && !whole {
                        on.finish(&h, None)?;
                        return Err("Cannot show the whole request. Nothing was sent.".into());
                    }
                    let checked = receipts::check(&asks.ws.store.read(), &card.facts);
                    if let Err(e) = checked {
                        on.finish(&h, None)?;
                        return Err(e.message);
                    }
                    let multipart = h.mime.starts_with("multipart/form-data");
                    let offer = if multipart { None } else { offer(&card, &h, &thread, &pin) };
                    let granted = offer.as_ref().and_then(|o| asks::permitted(&asks.ws, &o["fixed"]));
                    // One field of the page has to hold the message, for his words to go in there.
                    let flat = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
                    let message = asks::draft(&card.facts).map(|i| card.facts[i].1.clone()).unwrap_or_default();
                    // What the page showed was kept short.
                    let holds =
                        |v: &str| !v.is_empty() && (flat(&message) == v || v.chars().count() > 290 && flat(&message).starts_with(v));
                    card.editable = !q.legacy
                        // Pressed again it can only be with a button.
                        && !follow
                        && !multipart
                        && q.facts.iter().skip(2).filter(|(_, v)| holds(&flat(v))).count() == 1
                        && asks::edit(card.facts.clone(), "x").is_ok();
                    let form = task && h.method == "POST" && h.mime.starts_with("application/x-www-form-urlencoded");
                    // Pressed again, the page makes its request anew, and what was left out here can't be compared.
                    card.editable &= form || own.left_out.is_empty();
                    card.grant = offer;
                    let facts = card.facts.clone();
                    let gone = || over() || h.gone.load(Relaxed);
                    let answer = if gone() {
                        None
                    } else if let Some(id) = &granted {
                        Some((id.clone(), asks::Answer { choice: "yes".into(), text: None, automatic: false }))
                    } else {
                        asks.question(&thread, &job, card, picture, gone)
                    };
                    let said = answer.as_ref().map(|(_, a)| a.choice == "yes");
                    if let Some((id, a)) = answer
                        && said == Some(true)
                        && !gone()
                    {
                        let (h, facts) = if form && let Some(text) = &a.text {
                            // A form navigation can't be re-pressed. Change only the reviewed message bytes in place.
                            let facts = asks::edit(facts, text).map_err(|e| e.message)?;
                            let mut h = h;
                            h.edited_form = Some(own.back(&facts.iter().find(|(k, _)| k == "Body").ok_or("Missing body.")?.1));
                            (h, facts)
                        } else if let Some(text) = a.text {
                            on.finish(&h, None)?;
                            let facts = asks::edit(facts, &text).map_err(|e| e.message)?;
                            let url = &q.facts.iter().find(|(key, _)| key == "Page").ok_or("No page to edit.")?.1;
                            let draft = json!({"text":text,"was":message,"point":q.point,"url":url});
                            let updated = on.revise(&s, &target, draft)?;
                            if updated.method != h.method
                                || updated.url != h.url
                                || updated.mime != h.mime
                                || updated.headers != h.headers
                                || updated.context != h.context
                                || over()
                                || !facts.iter().any(|(k, v)| k == "Body" && Some(v) == updated.body.as_ref())
                            {
                                on.finish(&updated, None)?;
                                return Err("The request did not match the edit. Nothing was sent.".into());
                            }
                            (updated, facts)
                        } else {
                            (h, facts)
                        };
                        let checked = check::web(said, || over() || h.gone.load(Relaxed)).map_err(crate::workspace::Fault::from);
                        match checked
                            .and_then(|_| Ok(who::caption(&pin)?))
                            .and_then(|_| receipts::named(&asks.ws, &id, &facts, granted.is_some()))
                        {
                            Ok((receipt, tx)) => {
                                // The durable receipt keeps listening even when the script stops waiting.
                                let (report, status) = mpsc::channel();
                                let released = on.finish(&h, Some((tx, report)));
                                let note = match status.recv_timeout(Duration::from_secs(2)) {
                                    Ok((n, headers)) => {
                                        if released.is_ok() && (200..300).contains(&n) && h.method == "POST" && granted.is_none() {
                                            probe.after(&asks.ws, &h, &headers, &receipt, &secrets, &facts);
                                        }
                                        format!("{} reply: HTTP {n}. Check the page for the result.", h.method)
                                    }
                                    Err(_) => "Outcome unknown. Check the receipt and the site before trying again.".into(),
                                };
                                log.lock().unwrap().push(note);
                                released?;
                            }
                            Err(e) => {
                                on.finish(&h, None)?;
                                return Err(e.message);
                            }
                        }
                    } else {
                        on.finish(&h, None)?;
                        if said == Some(true) {
                            return Err("The request ended before it could be sent.".into());
                        }
                    }
                    Ok(said)
                })
            } else {
                Box::new(move || check::web(asks.ask(&thread, &job, card, picture, &over), over))
            }
        } else if ask.op == "guest" {
            let slot = self.guest.clone();
            let url = ask.a.clone();
            let site = session::origin(&url).ok_or("Choose a sign-in site.")?.to_string();
            if slot.lock().unwrap().is_some() || asks::blocked(&url) {
                return Err("Cannot open this temporary window.".into());
            }
            Box::new(move || {
                let q = ask::card(
                    Kind::SignIn,
                    "Open a temporary Chrome window?",
                    &format!("Sign in to {site}. The window closes after this run."),
                    "Open window",
                );
                if asks.ask(&thread, &job, q, None, &over) != Some(true) || over() {
                    return Ok(Some(false));
                }
                let guest = session::Guest::open(&url)?;
                let q = ask::card(
                    Kind::SignIn,
                    "Let the agent read the temporary account?",
                    "Check the account and leave only that page open. Nothing joins the shared login.",
                    "Allow",
                );
                if asks.ask(&thread, &job, q, None, || over() || !guest.browser.alive()) != Some(true) || over() {
                    return Ok(Some(false));
                }
                *slot.lock().unwrap() = Some(guest);
                Ok(Some(true))
            })
        } else if ask.op == "attach" {
            let tab = self.tab.borrow().clone();
            if !chrome || self.session.lock().unwrap().read_only() || on.has_socket(&tab.target) {
                return Err("Use a writable Chrome tab without open sockets.".into());
            }
            let (object, words) = (ask.a.clone(), redact(&secrets, &ask.b));
            Box::new(move || {
                let field = |args: Value| -> Result<Value> {
                    let f = r#"function(before,name,data){
                        if(!this.isConnected || !this.matches('input[type=file]:enabled'))return false;
                        const now=[location.href,(this.form&&Object.getOwnPropertyDescriptor(HTMLFormElement.prototype,'action').get.call(this.form))||location.href,this.name,this.accept];
                        if(!before)return now;
                        if(JSON.stringify(now)!==JSON.stringify(before))return false;
                        const files=new DataTransfer();
                        files.items.add(new File([Uint8Array.fromBase64(data)],name));
                        this.files=files.files;
                        this.dispatchEvent(new Event('input',{bubbles:true}));
                        this.dispatchEvent(new Event('change',{bubbles:true}));
                        return true;
                    }"#;
                    let call = json!({"objectId":object,"functionDeclaration":f,"arguments":args,"returnByValue":true});
                    Ok(on.call(Some(&tab.session), "Runtime.callFunctionOn", call, session::SOON)?["result"]["value"].take())
                };
                let before = field(json!([]))?;
                let url = before[0].as_str().ok_or("Choose a file input.")?;
                let site = session::origin(url).ok_or("No page origin.")?;
                let until = Instant::now() + ask::LONGEST;
                let host = site.split("://").nth(1).unwrap_or(site);
                let Some(path) =
                    asks::file::choose(&asks.ws, &thread, host, || over() || Instant::now() >= until).map_err(|e| e.message)?
                else {
                    return Ok(Some(false));
                };
                let name = path.file_name().and_then(|v| v.to_str()).ok_or("Choose a file.")?;
                let meta = path.symlink_metadata().map_err(|e| e.to_string())?;
                if !meta.is_file() || meta.len() > 16 << 20 {
                    return Err("Choose one regular file up to 16 MB.".into());
                }
                let data = std::fs::read(&path).map_err(|e| e.to_string())?;
                let mut card = ask::card(Kind::Act, "Let the page read this file now?", &words, "Attach");
                card.facts = vec![
                    ("Page".into(), site.into()),
                    ("Destination".into(), before[1].as_str().unwrap_or("").split(['?', '#']).next().unwrap_or("").into()),
                    ("File".into(), name.into()),
                    ("Bytes".into(), data.len().to_string()),
                ];
                if asks.ask(&thread, &job, card, None, &over) != Some(true) || over() || asks::blocked(url) {
                    return Ok(Some(false));
                }
                on.draft(&tab.target)?;
                if stepwise(&thread) {
                    on.upload(&tab.target, session::upload::File::new(&before, name, &data))?;
                }
                let args = json!([{"value":before},{"value":name},{"value":crate::workspace::parts::blobs::encode(&data)}]);
                if field(args)? != true {
                    return Err("The field changed or attachment failed. Check the page.".into());
                }
                Ok(Some(true))
            })
        } else if ask.op == "takeOver" {
            let tab = self.tab.borrow().clone();
            let url = session::url_of(&on, &tab.target);
            let mut q = ask::card(Kind::Takeover, "Take over this page?", &redact(&secrets, &ask.a), "Open the page");
            q.facts = vec![
                ("Site".into(), session::origin(&url).ok_or("Open the site first.")?.into()),
                ("Access".into(), "The agent waits. Then it sees what you leave on the page.".into()),
            ];
            if !matches!(self.session.lock().unwrap().engine(), "chrome" | "blood") {
                return Err("Takeover needs a session in Chrome or Blood.".into());
            }
            Box::new(move || {
                if asks.ask(&thread, &job, q, None, &over) != Some(true) || over() {
                    return Ok(Some(false));
                }
                Ok(Some(wall::lend(&asks.ws, &thread, on, tab, over)?))
            })
        } else {
            let (name, url) = (ask.a.clone(), ask.b.clone());
            paths::safe_name(&name)?;
            let share: Vec<String> = serde_json::from_str(&ask.c).map_err(|_| "Give a list of thread names.")?;
            if share.len() > 20 || share.iter().any(|t| t.is_empty() || t.len() > 256) {
                return Err("Choose up to 20 threads.".into());
            }
            let repair = share.is_empty() && self.session.lock().unwrap().saved.login.as_ref().is_some_and(|l| l.name == name);
            Box::new(move || {
                if repair {
                    return lost::again(&asks.ws, &name, &format!("thread:{thread}"), None, over).map(|s| Some(s.is_some()));
                }
                let card = |title: String, text: String, yes: &str| ask::card(Kind::SignIn, &title, &text, yes);
                let site = session::origin(&url).unwrap_or(&url).to_string();
                let text = format!("An agent needs you to sign in to {site}. A window opens for it, and the login is saved as \"{name}\".");
                let mut from_chrome = None;
                // A name he gave to an account of another kind stays his.
                let free = login::load(&name).map_or(true, |l| l.from.is_some() && l.serves(&site));
                if free && let Some(profile) = bring::offer(&url) {
                    let text = profile.offer();
                    let mut q = card(format!("Let agents use your account on {site}?"), text, "Use it");
                    q.choices.push(asks::Choice { key: "window".into(), label: "Sign in another way".into(), danger: false });
                    q.facts = share.iter().map(|t| ("Replace login in thread".into(), t.clone())).collect();
                    match asks.question(&thread, &job, q, None, &over).filter(|_| !over()).map(|(_, a)| a.choice).as_deref() {
                        Some("yes") => from_chrome = Some(profile),
                        Some("window") => {}
                        _ => return Ok(Some(false)),
                    }
                }
                let window = if let Some(profile) = from_chrome {
                    bring::take(&asks.ws, &name, &url, &profile)?;
                    None
                } else {
                    let mut first = card(format!("Sign in to {name}?"), text, "Open the window");
                    first.facts = share.iter().map(|t| ("Replace login in thread".into(), t.clone())).collect();
                    if !human::offer(&asks, &thread, &job, first, &url, &over)? {
                        return Ok(Some(false));
                    }
                    Some(login::Window::open(&name, &url)?)
                };
                if let Some(window) = window {
                    let text = format!("Sign in to {site} in the new window and leave it open. Then choose this.");
                    let then = card(format!("Signed in to {name}?"), text, "I'm signed in");
                    let done = asks.ask(&thread, &job, then, None, || over() || !window.browser.alive());
                    if done != Some(true) || over() {
                        return Ok(Some(false));
                    }
                    window.save()?;
                }
                for key in share.iter().filter(|t| **t != thread) {
                    asks.ws
                        .daemon()?
                        .tool("session", json!({"login":name,"engine":"chrome"}), key, None)
                        .map_err(|e| format!("Login saved. Sharing stopped at thread {key}: {e}"))?;
                }
                Ok(Some(true))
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
            "frame" => {
                let info = self.browser.call(None, "Target.getTargetInfo", json!({"targetId":a}), session::SOON)?;
                let page = self.browser.call(None, "Target.getTargetInfo", json!({"targetId":self.tab.borrow().target}), session::SOON)?;
                if info["targetInfo"]["type"] != "iframe"
                    || info["targetInfo"]["browserContextId"] != page["targetInfo"]["browserContextId"]
                {
                    return Err("Not an embedded frame in this session.".into());
                }
                let attached = self.browser.call(None, "Target.attachToTarget", json!({"targetId":a,"flatten":true}), session::SOON)?;
                Ok(attached["sessionId"].as_str().ok_or("Could not open the frame.")?.into())
            }
            "unframe" => {
                let _ = self.browser.call(None, "Target.detachFromTarget", json!({"sessionId":a}), session::SOON);
                Ok(String::new())
            }
            "fresh" => {
                if self.fresh.borrow().len() >= 4 || asks::paused() || asks::blocked(b) {
                    return Err("This read is blocked.".into());
                }
                let key = format!("read-{}", paths::random());
                let mut s = Session::load(&key);
                s.saved.engine = a.clone();
                s.saved.read_only = true;
                let tab = s.new_tab(self.engines).inspect_err(|_| s.close())?;
                if let Some(browser) = s.browser() {
                    browser.sources.lock().unwrap().insert(tab.session.clone(), b.clone());
                }
                let info = json!({"session":key,"target":tab.target});
                self.fresh.borrow_mut().insert(key, (s, tab));
                Ok(info.to_string())
            }
            "dispose" => {
                if let Some((mut s, _)) = self.fresh.borrow_mut().remove(a) {
                    s.close()
                }
                Ok(String::new())
            }
            "guestTab" => {
                let tab = self.guest.lock().unwrap().as_ref().ok_or("No temporary window.")?.tab()?;
                let reply = json!({"target":tab.target,"session":"guest"});
                *self.guest_tab.borrow_mut() = Some(tab);
                Ok(reply.to_string())
            }
            "download" => {
                let tab = self.tab.borrow();
                if a != &tab.target || b != &tab.session {
                    return Err("Open the download in this job’s tab.".into());
                }
                self.browser.download(&tab, c, || self.script.over()).map(|v| v.to_string())
            }
            "draft" => {
                if self.session.lock().unwrap().read_only() || self.browser.has_socket(a) {
                    return Err("Cannot isolate this draft. Check for an open socket or read-only session.".into());
                }
                self.browser.draft(a).map(|_| String::new())
            }
            "taskPage" => {
                let mut s = self.session.lock().unwrap();
                s.sealed |= a.is_empty();
                self.browser.page_access(&self.tab.borrow().target, a, s.read_only(), s.temporary || s.saved.login.is_some())
            }
            "socket" => Ok(self.browser.has_socket(a).to_string()),
            "leave" => {
                self.browser.leave(a);
                Ok(String::new())
            }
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
            "signedIn" => {
                self.browser.strict(&self.tab.borrow().target);
                self.session.lock().unwrap().sign_in(a).map(|_| String::new())
            }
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
            "passwords" => {
                let all = passwords::here(a)?;
                // Many sites ask for the user name first, on a page of its own.
                let (target, new) = (self.tab.borrow().target.clone(), self.signs_in());
                let page = session::url_of(self.browser, &target);
                if new && session::origin(&page).is_some() && session::origin(&page) == session::origin(a) && paths::sign_in(&page) {
                    all.as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|e| e["user"].as_str())
                        .for_each(|u| self.browser.enter(&target, &page, u))
                }
                Ok(all.to_string())
            }
            other => Err(format!("unknown operation {other}")),
        }
    }

    /// For what can take long.
    fn ask(&self, method: &str, params: Value, session: &str, seconds: u64) -> Result<Box<RawValue>> {
        self.browser.call_until(Some(session), method, params, Duration::from_secs(seconds), || self.script.over())
    }
    fn outline(&self, look: Look, target: &str, session: &str) -> Result<String> {
        let mut lines = Vec::new();
        let mut stamp = None;
        let task = crate::workspace::parts::owner(&self.script.thread) != self.script.thread;
        let page = look.frames.first().map(|f| f.1.clone()).unwrap_or_default();
        for (i, (frame, url)) in look.frames.iter().enumerate() {
            if i > 0 && (session::origin(&page).is_none() || session::origin(&page) != session::origin(url)) {
                let hint = if task { "not included" } else { "use snap({frame:'iframe'}) to review" };
                lines.push(format!("frame {} ({hint})", session::origin(url).unwrap_or("unknown")));
                continue;
            }
            let raw = match look.root {
                Some(node) => self.ask("Accessibility.queryAXTree", json!({ "backendNodeId": node }), session, 15),
                None => self.ask("Accessibility.getFullAXTree", json!({ "frameId": frame }), session, 15),
            };
            // A frame can go, or belong to another site's process.
            let raw = match raw {
                Err(_) if i > 0 => continue,
                r => r?,
            };
            if look.frames.len() == 1 && look.root.is_none() {
                stamp = Some(outline::stamp(raw.get(), look.urls.unwrap_or(true)));
                if let Some((_, cached, _)) =
                    self.session.lock().unwrap().outlines.get(target).filter(|(at, _, key)| *at == page && *key == stamp)
                {
                    lines = cached.clone();
                    break;
                }
            }
            let tree: outline::Tree = serde_json::from_str(raw.get()).map_err(|e| e.to_string())?;
            let part = outline::lines(&tree, session::origin(url).unwrap_or_default(), look.urls.unwrap_or(true));
            if i == 0 {
                lines = part
            } else if !part.is_empty() {
                lines.push(format!("frame {}", url.split(['?', '#']).next().unwrap_or("")));
                lines.extend(part.into_iter().map(|l| format!(" {l}")));
            }
        }
        let max = look.max.unwrap_or(9000);
        if let Some(text) = &look.find {
            lines = outline::find(&lines, text)
        } else if look.root.is_none() {
            let mut s = self.session.lock().unwrap();
            let before = s.outlines.insert(target.into(), (page.clone(), lines.clone(), stamp));
            if let Some((_, before, _)) = before.filter(|(url, ..)| *url == page && !look.full)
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
        let hint = if task {
            "Partial page. Use visible filters if allowed."
        } else {
            "Narrow it with snap({find:\"text\"}) or snap({selector:\"main\"}), or raise max."
        };
        Ok(outline::limit(&lines, max, hint))
    }

    fn secret(&self, name: &str, origin: &str) -> Result<String> {
        let config = paths::config()?;
        let Some(secret) = config.secrets.get(name) else {
            let missing = || format!("There is no secret \"{name}\". Names for this page: await passwords().");
            let value = passwords::fill(name, origin)?.ok_or_else(missing)?;
            let new = self.signs_in();
            let typed = self.typed(name, &value)?;
            if new {
                self.browser.enter(&self.tab.borrow().target, origin, &value)
            }
            return Ok(typed);
        };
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
        self.typed(name, &value)
    }
    /// Whether nobody is signed in here yet. Where somebody is, a password confirms something, and that he is asked about.
    fn signs_in(&self) -> bool {
        let s = self.session.lock().unwrap();
        !(s.saved.his || s.saved.login.is_some() || s.temporary || s.read_only())
    }
    fn typed(&self, name: &str, value: &str) -> Result<String> {
        // Whoever types a password is signed in as him from then on.
        let mut s = self.session.lock().unwrap();
        s.now_his(&self.tab.borrow())?;
        s.secrets.lock().unwrap().extend(forms(value).into_iter().map(|v| (v, name.into())));
        Ok(value.into())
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

fn unquote(text: &str) -> String {
    let mut bytes = text.bytes();
    let mut v = vec![];
    while let Some(b) = bytes.next() {
        v.push(match b {
            b'+' => b' ',
            b'%' => {
                let mut digit = || bytes.next().and_then(|x| (x as char).to_digit(16));
                let (Some(a), Some(b)) = (digit(), digit()) else { return text.into() };
                (16 * a + b) as u8
            }
            _ => b,
        })
    }
    String::from_utf8(v).unwrap_or_else(|_| text.into())
}
pub(crate) fn sensitive(key: &str) -> bool {
    let k = key.to_ascii_lowercase().replace(['_', '-', ' '], "");
    // What a token is called, and what it may do, is no secret. Whole names only: "csrf_test_name" holds a code.
    let last = k.rsplit('.').next().unwrap_or_default();
    let what = ["token", "apitoken", "accesstoken", "apikey", "accesskey", "secret"].iter().find_map(|x| last.strip_prefix(x));
    if what.is_some_and(|w| matches!(w, "name" | "type" | "scope" | "scopes" | "label" | "description" | "expiry" | "expires")) {
        return false;
    }
    [
        "password",
        "passwd",
        "secret",
        "token",
        "cookie",
        "authorization",
        "cardnumber",
        "cvv",
        "csrf",
        "apikey",
        "passcode",
        "securitycode",
        "accesskey",
        "bearer",
        "sessionid",
        "onetimecode",
        "cardno",
    ]
    .iter()
    .any(|x| k.contains(x))
}
fn fields(key: &str, value: &Value, out: &mut Vec<(String, String)>, own: &mut Own) {
    if out.len() > 256 || key.len() > 1024 {
        if out.len() <= 257 {
            out.push(("Body".into(), "Too many fields to display.".into()));
        }
        return;
    }
    if sensitive(key) {
        let known = value.as_str().is_some_and(|v| own.has(v, v).is_some());
        out.push((key.into(), if known { OWN } else { "(hidden)" }.into()));
        return;
    }
    match value {
        Value::Object(o) => {
            for (k, v) in o {
                fields(&format!("{key}.{k}"), v, out, own)
            }
        }
        Value::Array(a) => {
            for (i, v) in a.iter().enumerate() {
                fields(&format!("{key}[{i}]"), v, out, own)
            }
        }
        _ => out.push((key.into(), value.as_str().map(String::from).unwrap_or_else(|| value.to_string()))),
    }
}
/// How many names a JSON text gives. Read into a map, two that are the same become one.
fn names(json: &str) -> usize {
    let (mut quoted, mut escaped) = (false, false);
    let mut name = |b: u8| {
        quoted ^= b == b'"' && !escaped;
        escaped = b == b'\\' && !escaped;
        b == b':' && !quoted
    };
    json.bytes().filter(|b| name(*b)).count()
}
/// What a card says for a code that came with the page. It is no surprise and nobody can check it by eye.
pub(crate) const OWN: &str = "The site’s own code, unchanged";
/// Nearly every form carries a code against forgery, and its name makes it hidden. A task sends nothing that the card can't show whole,
/// so the code has to be known for what it is: it stands in what the server sent, and the server knows only what he let it. A page that
/// puts words of his into such a field is still refused.
#[derive(Default)]
pub(crate) struct Own {
    values: std::collections::HashSet<String>,
    /// What stands for a code in the body on the card, and the code.
    left_out: Vec<(String, String)>,
}
impl Own {
    /// More would let a page say a lot by which of its codes it sends.
    const MOST: usize = 256;
    fn of(replies: &[String]) -> Self {
        fn walk(v: &Value, all: &mut std::collections::HashSet<String>) {
            match v {
                Value::Object(o) => o.iter().for_each(|(k, v)| match v {
                    Value::String(code) if sensitive(k) => drop(all.insert(code.clone())),
                    _ => walk(v, all),
                }),
                Value::Array(a) => a.iter().for_each(|v| walk(v, all)),
                _ => (),
            }
        }
        // Where sites keep their codes: fields, page heads, attributes and scripts. Always under a name that says so.
        let all = scraper::Selector::parse("*").expect("a fixed selector");
        static SCRIPT: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new(r#"([\w-]{3,40})["']?\]?\s*[:=]\s*["']([^"'\\\s<>]{8,512})["']"#).unwrap());
        let mut values = std::collections::HashSet::new();
        for text in replies {
            if let Ok(v) = serde_json::from_str(text) {
                walk(&v, &mut values);
                continue;
            }
            for e in scraper::Html::parse_document(text).select(&all) {
                let tag = e.value().name();
                if matches!(tag, "input" | "meta") && ["name", "id"].iter().any(|k| e.attr(k).is_some_and(sensitive))
                    // A hidden field without a name is there for the page's script, which gives it one.
                    || tag == "input" && e.attr("type") == Some("hidden") && e.attr("name").is_none()
                {
                    values.extend(e.attr("value").or(e.attr("content")).map(String::from))
                }
                if tag == "script" {
                    let code: String = e.text().collect();
                    values.extend(SCRIPT.captures_iter(&code).filter(|c| sensitive(&c[1])).map(|c| c[2].to_string()))
                }
                values.extend(e.value().attrs().filter(|(k, _)| k.starts_with("data-") && sensitive(k)).map(|(_, v)| v.to_string()))
            }
            values.remove("");
        }
        if values.len() > Self::MOST {
            values.clear()
        }
        Self { values, left_out: vec![] }
    }
    fn has(&mut self, value: &str, raw: &str) -> Option<String> {
        self.values.contains(value).then(|| {
            let name = format!("site-code-{}", self.left_out.len() + 1);
            self.left_out.push((name.clone(), raw.into()));
            name
        })
    }
    /// A body from the card as it has to go out.
    fn back(&self, body: &str) -> String {
        let one = |pair: &str| {
            let (k, v) = pair.split_once('=')?;
            let (_, raw) = self.left_out.iter().find(|(name, _)| name == v).filter(|_| sensitive(&unquote(k)))?;
            Some(format!("{k}={raw}"))
        };
        body.split('&').map(|pair| one(pair).unwrap_or_else(|| pair.into())).collect::<Vec<_>>().join("&")
    }
}
/// Puts the request on the card and says whether all of it can be seen there.
pub(crate) fn request_card(card: &mut asks::Ask, h: &crate::browser::Held, secrets: &Secrets, own: &mut Own) -> bool {
    // Some servers do what this header says and not what the method is.
    let instead = h
        .extra
        .as_object()
        .into_iter()
        .flatten()
        .find(|(k, _)| k.to_ascii_lowercase().starts_with("x-") && k.to_ascii_lowercase().contains("method"));
    let method = instead.and_then(|(_, v)| v.as_str()).map_or(h.method.clone(), |m| format!("{m} by {}", h.method));
    let mut facts = vec![("Method".into(), method), ("Address".into(), h.url.split('?').next().unwrap_or("").into())];
    let private = card.facts.iter().any(|(_, v)| v == "(hidden)");
    let mut pairs = |prefix: &str, s: &str| {
        let mut shown = Vec::new();
        for pair in s.split('&') {
            if facts.len() > 256 {
                facts.push(("Body".into(), "Too many fields to display.".into()));
                break;
            }
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            let key = unquote(k);
            let code = if sensitive(&key) { own.has(&unquote(v), v) } else { None };
            shown.push(code.as_ref().map_or(pair.into(), |code| format!("{k}={code}")));
            let value = match code {
                Some(_) => OWN.into(),
                None if sensitive(&key) => "(hidden)".into(),
                None => unquote(v),
            };
            facts.push((format!("{prefix}.{key}"), value));
        }
        shown.join("&")
    };
    if let Some((_, query)) = h.url.split_once('?').filter(|(_, q)| !q.is_empty()) {
        pairs("Query", query);
    }
    let mut body = h.body.clone();
    let mut twice = false;
    match h.body.as_deref() {
        Some("") => {}
        Some(b) if h.mime.starts_with("application/x-www-form-urlencoded") => body = Some(pairs("Request", b)),
        Some(b) if let Ok(v) = serde_json::from_str::<Value>(b) => {
            fields("Request", &v, &mut facts, own);
            let mut shown = b.to_string();
            for (name, raw) in &own.left_out {
                shown = shown.replace(&json!(raw).to_string(), &json!(name).to_string())
            }
            body = Some(shown);
            twice = names(b) != names(&v.to_string());
        }
        Some(b) if h.mime.starts_with("text/plain") => facts.push(("Request".into(), b.into())),
        _ => facts.push(("Body".into(), "Could not read it. Check the page before sending.".into())),
    }
    if private {
        // A password can be in there in another form. So only what the page itself shows is told, and the names of the rest.
        let open: Vec<_> = card.facts.iter().map(|(_, v)| v).collect();
        for (k, v) in facts.iter_mut().skip(2).filter(|(k, _)| k != "Body") {
            if !v.is_empty() && !open.iter().any(|o| *o == v) {
                *v = if k == "Request" { "Hidden because the page contains private fields." } else { "(hidden)" }.into()
            }
        }
    }
    if let Some(b) = &body
        && !private
        && !b.is_empty()
        && facts.iter().all(|(k, v)| k != "Body" && v != "(hidden)" && redact(secrets, v) == *v)
    {
        facts.push(("Body".into(), b.clone()));
    } else if twice {
        facts.push(("Body".into(), "It names a field twice, so more goes out than you see here.".into()));
    }
    for (name, value) in h.extra.as_object().into_iter().flatten() {
        let header = name.to_ascii_lowercase();
        if (header == "accept"
            && (value == "*/*"
                || value
                    == "text/html,application/xhtml+xml,application/xml;q=0.9,image/jxl,image/avif,image/webp,image/apng,*/*;q=0.8,application/signed-exchange;v=b3;q=0.7"))
            || (header == "upgrade-insecure-requests" && value == "1")
            || (header == "content-type"
                && matches!(value.as_str(), Some("application/x-www-form-urlencoded" | "application/json" | "text/plain;charset=UTF-8")))
        {
            continue;
        }
        if !header.starts_with("sec-")
            && !matches!(
                header.as_str(),
                "user-agent" | "origin" | "referer" | "accept-encoding" | "connection" | "host" | "content-length"
            )
        {
            facts.push((
                format!("Header.{name}"),
                if private || sensitive(name) { "(hidden)".into() } else { value.as_str().unwrap_or("").into() },
            ));
        }
    }
    // The button as the page names it: the act, in words he knows.
    let button = card.facts.iter().find(|(k, _)| k == "Button").map_or("Send", |(_, v)| v).chars().take(60).collect::<String>();
    let site = crate::session::origin(&h.url).and_then(|o| o.split("://").nth(1)).unwrap_or("this site");
    card.title = format!("{button} on {site}?");
    card.choices[0].label = button;
    for (k, v) in &mut facts {
        *k = redact(secrets, k);
        *v = redact(secrets, v);
    }
    let whole = h.body.as_deref() == Some("") || body.is_some() && facts.iter().any(|(k, v)| k == "Body" && Some(v) == body.as_ref());
    facts.append(&mut card.facts);
    card.facts = facts;
    whole
}

// An allowlist, not a search for dangerous words. Unknown fields, including
// duplicate keys, files and Bcc, mean the user must see a fresh question.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Message {
    to: Value,
    text: String,
    thread: Option<Value>,
}
fn offer(q: &asks::Ask, h: &crate::browser::Held, thread: &str, pin: &Option<(String, String)>) -> Option<Value> {
    let origin = session::origin(&h.url)?;
    if h.method != "POST" || !matches!(h.url.strip_prefix(origin)?, "/send" | "/api/send" | "/reply" | "/api/reply") {
        return None;
    }
    let body = h.body.as_ref()?;
    let m: Message = serde_json::from_str(body).ok()?;
    let to = m.to.as_str().or_else(|| m.to.as_array().filter(|a| a.len() == 1)?[0].as_str())?;
    let page = q.facts.iter().position(|(k, _)| k == "Button")?;
    if to.is_empty()
        || m.text.len() > 4000
        || m.thread.as_ref().is_some_and(|v| !v.is_number() && !v.is_string())
        || !q.facts[..page].iter().any(|(k, v)| k == "Body" && v == body)
        || !matches!(q.facts[page].1.as_str(), "Send" | "Reply")
        || q.facts.iter().any(|(k, v)| k == "Amounts shown" || v == "(hidden)" && !k.starts_with("Header."))
    {
        return None;
    }
    // Not the agent's reason: it is never sent, and a model words it anew each time.
    // A visible draft may track the request text, or stay fixed. In the
    // former case both the original and the new draft must match their body.
    let key = |mirror: bool| {
        let fixed: Vec<_> = q
            .facts
            .iter()
            .enumerate()
            .map(|(i, (k, v))| {
                let message = i < page && matches!(k.as_str(), "Request.text" | "Body")
                    || mirror && i > page && k.eq_ignore_ascii_case("text") && *v == m.text;
                (k, (!message).then_some(v))
            })
            .collect();
        // Each page of a task gets a Chrome session of its own. Which sign-in it uses is the "Account" fact.
        paths::key(&json!([crate::workspace::parts::owner(thread), h.headers, h.mime, fixed, m.to, m.thread, pin]).to_string())
    };
    Some(json!({"fixed":[key(false),key(true)],"to":to,"max":10,"except":"text"}))
}
