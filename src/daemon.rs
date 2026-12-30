//! One per user. Holds the threads' sessions, their jobs and the browsers, and puts away what is idle.
use crate::ask::{Asks, Out};
use crate::jobs::{Job, Record, Slots, seconds};
use crate::markdown::{self, Page};
use crate::mcp;
use crate::paths::{self, Result};
use crate::script::{self, Outcome, Picture, Script};
use crate::session::{Engines, Session};
use crate::workspace::Workspace;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::os::fd::AsRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, Once, mpsc};
use std::time::{Duration, Instant, SystemTime};
use std::{env, fs, mem, process, thread};

struct Thread {
    session: Mutex<Session>,
    used: Mutex<Instant>,
    unsaved: AtomicBool,
}
pub struct Daemon {
    engines: Engines,
    threads: Mutex<HashMap<String, Arc<Thread>>>,
    jobs: Mutex<HashMap<String, Arc<Job>>>,
    pub asks: Arc<Asks>,
    pub workspace: Arc<Workspace>,
    background: Slots,
    reading: Slots,
    pages: Mutex<HashMap<String, (Instant, Arc<Read>)>>,
    calls: Mutex<Calls>,
    leaving: AtomicBool,
    left: Once,
    nudge: mpsc::Sender<()>,
    /// Threads whose page he has in his own hands. Their agents wait.
    pub(crate) hands: Mutex<HashSet<String>>,
}
/// Tool calls under way, and when the last one came.
struct Calls {
    open: usize,
    last: Instant,
}
struct Read {
    page: Page,
    chrome: Option<String>,
}
/// The answer to a tool call.
#[derive(Default)]
pub struct Answer {
    pub text: String,
    pub images: Vec<Picture>,
    pub failed: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RunArgs {
    code: String,
    #[serde(default)]
    background: bool,
    tab: Option<String>,
    wait: Option<f64>,
    limit: Option<f64>,
    max: Option<usize>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JobArgs {
    action: String,
    id: Option<String>,
    wait: Option<f64>,
    max: Option<usize>,
    #[serde(default)]
    all: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadArgs {
    urls: Vec<String>,
    selector: Option<String>,
    #[serde(default)]
    main: bool,
    #[serde(default)]
    offset: usize,
    max: Option<usize>,
}
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct SessionArgs {
    action: Option<String>,
    engine: Option<String>,
    login: Option<String>,
    read_only: Option<bool>,
    #[serde(default)]
    close: bool,
}

impl Daemon {
    fn with(workspace: Arc<Workspace>) -> (Arc<Daemon>, mpsc::Receiver<()>) {
        let (nudge, nudges) = mpsc::channel();
        let daemon = Daemon {
            engines: Engines::default(),
            threads: Mutex::default(),
            jobs: Mutex::default(),
            asks: Arc::new(Asks::new(workspace.clone())),
            workspace,
            background: Slots::default(),
            reading: Slots::default(),
            pages: Mutex::default(),
            calls: Mutex::new(Calls { open: 0, last: Instant::now() }),
            leaving: AtomicBool::new(false),
            left: Once::new(),
            nudge,
            hands: Mutex::default(),
        };
        (Arc::new(daemon), nudges)
    }
    #[cfg(test)]
    pub fn of(workspace: Arc<Workspace>) -> Arc<Daemon> {
        Daemon::with(workspace).0
    }
    /// `chat` is there when the caller's app puts questions to its user.
    pub fn tool(self: &Arc<Self>, name: &str, args: Value, thread: &str, chat: Option<&Out>) -> Result<Answer> {
        {
            // Under the lock, so that `leave_if_idle` sees either this call or none.
            let mut calls = self.calls.lock().unwrap();
            if self.leaving() {
                return Err("The bloodline daemon is stopping. Try again.".into());
            }
            *calls = Calls { open: calls.open + 1, last: Instant::now() };
        }
        let answer = self.answer(name, args, thread, chat);
        self.calls.lock().unwrap().open -= 1;
        answer
    }
    fn answer(self: &Arc<Self>, name: &str, args: Value, thread: &str, chat: Option<&Out>) -> Result<Answer> {
        fn parse<T: serde::de::DeserializeOwned>(args: Value) -> Result<T> {
            serde_json::from_value(args).map_err(|e| e.to_string())
        }
        match name {
            _ if name != "job" && crate::workspace::parts::asks::paused() => Err("Agents are paused.".into()),
            "run" | "exec" => self.run(thread, parse(args)?, chat),
            "job" => self.job(thread, parse(args)?, chat),
            "read" if args.get("action").is_none() => self.read(thread, parse(args)?),
            "session" if args.get("action").is_none() || matches!(args["action"].as_str(), Some("stop" | "resume")) => {
                self.session(thread, parse(args)?)
            }
            _ => mcp::control(self, name, args, thread),
        }
    }
    fn thread(&self, key: &str) -> Arc<Thread> {
        let mut threads = self.threads.lock().unwrap();
        let thread = threads.entry(key.into()).or_insert_with(|| {
            Arc::new(Thread { session: Mutex::new(Session::load(key)), used: Mutex::new(Instant::now()), unsaved: AtomicBool::new(false) })
        });
        *thread.used.lock().unwrap() = Instant::now();
        thread.clone()
    }
    pub(crate) fn jobs_of(&self, key: &str) -> Vec<Arc<Job>> {
        self.jobs.lock().unwrap().values().filter(|j| j.thread == key).cloned().collect()
    }

    // ---- what he looks at
    /// The page a thread works on, without waking it or keeping it awake.
    pub fn page_of(&self, key: &str) -> Option<(Arc<crate::browser::Browser>, crate::session::Tab)> {
        let thread = self.threads.lock().unwrap().get(key)?.clone();
        let s = thread.session.lock().unwrap();
        let tab = s.tabs.get("main").or_else(|| s.tabs.values().next())?.clone();
        (s.engine() == "chrome").then_some(())?;
        Some((s.browser()?, tab))
    }
    /// Every thread's browser: open, or put away with its addresses. For the panel.
    pub fn sessions(&self) -> Vec<Value> {
        let open: Vec<_> = self.threads.lock().unwrap().iter().map(|(k, t)| (k.clone(), t.clone())).collect();
        let mut all = Vec::new();
        for (key, t) in open {
            let idle = t.used.lock().unwrap().elapsed().as_secs();
            // One that is held is at work this moment.
            let Ok(s) = t.session.try_lock() else {
                all.push(json!({"thread":key,"open":true,"idle":0}));
                continue;
            };
            if s.is_open() {
                all.push(json!({"thread":key,"open":true,"idle":idle,"engine":s.engine(),"login":s.saved.login.as_ref().map(|l| &l.name),"tabs":s.addresses()}))
            }
        }
        for name in files("threads") {
            let file = paths::state().join("threads").join(name);
            let Some(v) = crate::workspace::parts::logins::vault::read(&file).ok().and_then(|t| serde_json::from_slice::<Value>(&t).ok())
            else {
                continue;
            };
            if all.iter().any(|s| s["thread"] == v["key"]) || v["tabs"].as_object().is_none_or(|t| t.is_empty()) {
                continue;
            }
            let idle = file.metadata().and_then(|m| m.modified()).ok().and_then(|at| at.elapsed().ok()).map(|d| d.as_secs());
            all.push(json!({"thread":v["key"],"open":false,"idle":idle,"engine":v["engine"],"login":v["login"]["name"],"tabs":v["tabs"]}))
        }
        all
    }
    /// What a job is or was, without giving out its result.
    pub fn job_seen(&self, id: &str) -> Option<Value> {
        if let Some(j) = self.jobs.lock().unwrap().get(id) {
            let state = if j.asking.load(Relaxed) { "asking" } else { "running" };
            return Some(json!({"id":id,"thread":j.thread,"state":state,"text":""}));
        }
        let r = Record::load(id)?;
        Some(json!({"id":id,"thread":r.thread,"state":r.status(),"ended":r.ended,"text":r.show(20_000).ok()?}))
    }
    pub fn undo<T>(&self, key: &str, account: &str, work: impl FnOnce() -> T) -> Result<T> {
        crate::session::review(&self.thread(key).session, account, work)
    }
    pub fn taken(&self, key: &str) -> bool {
        self.hands.lock().unwrap().contains(key)
    }
    /// Puts the page in a window of his, and keeps the agent off it until he hands it back.
    pub fn take(&self, key: &str) -> Result<bool> {
        if self.jobs_of(key).iter().any(|j| j.asking.load(Relaxed)) {
            return Err("It waits for your answer to a question. Answer that first.".into());
        }
        if !self.hands.lock().unwrap().insert(key.into()) {
            return Err("You have it already, in a window called Take over.".into());
        }
        let taken = (|| {
            let end = Instant::now() + Duration::from_secs(10);
            while self.jobs_of(key).iter().any(|j| j.runs()) {
                if Instant::now() > end {
                    return Err("It is in the middle of a step on this page. Try again in a moment.".into());
                }
                thread::sleep(Duration::from_millis(50))
            }
            let (browser, tab) = self.page_of(key).ok_or("It has no page open in a browser of its own.")?;
            let thread = self.thread(key);
            browser.take_over(&tab, || {
                // With the mouse alone he can sign in too, so it doesn't matter what he does there.
                let his = crate::session::others(&browser, &tab) && {
                    let mut s = thread.session.lock().unwrap();
                    !s.saved.his && s.now_his(&tab).is_err()
                };
                his || crate::workspace::parts::asks::paused() || !browser.alive() || !browser.has_page(&tab.target)
            })
        })();
        self.hands.lock().unwrap().remove(key);
        taken
    }

    // ---- run and job
    fn run(self: &Arc<Self>, key: &str, args: RunArgs, chat: Option<&Out>) -> Result<Answer> {
        if args.code.trim().is_empty() {
            return Err("\"code\" is needed.".into());
        }
        let tab = (!args.background).then(|| args.tab.unwrap_or_else(|| "main".into()));
        let limit = args.limit.unwrap_or(if args.background { 1800.0 } else { 600.0 });
        let events = mpsc::channel();
        let job = Arc::new(Job::new(key, &args.code, tab, limit, events.0.clone()));
        {
            let mut jobs = self.jobs.lock().unwrap();
            if let Some(other) = jobs.values().find(|j| j.thread == key && j.tab.is_some() && j.tab == job.tab && !j.ended()) {
                return Err(format!(
                    "Tab \"{}\" is busy with job {}. Wait for it, cancel it, or pass another \"tab\".",
                    job.tab.as_ref().unwrap(),
                    other.show()
                ));
            }
            if crate::workspace::parts::asks::paused() {
                return Err("Agents are paused.".into());
            }
            jobs.insert(job.id.clone(), job.clone());
        }
        let (daemon, mine, code) = (self.clone(), job.clone(), args.code);
        thread::Builder::new()
            .stack_size(4 << 20)
            .spawn(move || {
                let work = || {
                    let mut waited = false;
                    let begun = loop {
                        // Under the lock, so that he and a job never both have the page.
                        let hands = daemon.hands.lock().unwrap();
                        if mine.ended() || !hands.contains(&mine.thread) {
                            break mine.begin();
                        }
                        drop(hands);
                        waited = true;
                        thread::sleep(Duration::from_millis(200));
                    };
                    if waited {
                        mine.log.lock().unwrap().push("The user had this page in their own hands. Look at it again.".into());
                    }
                    if begun {
                        mine.end(daemon.execute(&mine, code, events))
                    }
                };
                if mine.tab.is_none() {
                    daemon.background.with(paths::config().map_or(1, |c| c.max_jobs), || mine.ended(), work);
                } else {
                    work()
                }
                daemon.jobs.lock().unwrap().remove(&mine.id);
                let _ = daemon.nudge.send(());
            })
            .map_err(|e| e.to_string())?;
        // A job with a free place shows as running.
        let wait = if args.background { Duration::from_millis(5) } else { seconds(args.wait.unwrap_or(45.0)) };
        let _chat = chat.filter(|_| !args.background).map(|out| self.asks.in_chat(vec![job.id.clone()], out));
        self.told(self.wait(&job, wait), args.max, true)
    }
    /// A question in the chat is part of this call, so it lasts until that is answered.
    fn wait(&self, job: &Job, limit: Duration) -> std::result::Result<Arc<Record>, String> {
        let mut result = job.wait(limit);
        while result.is_err() && self.asks.shows(&job.id) {
            result = job.wait(Duration::from_millis(500));
            if result.is_err() && !self.asks.shows(&job.id) {
                result = job.wait(limit)
            }
        }
        result
    }
    fn execute(&self, job: &Job, code: String, events: script::Events) -> Outcome {
        let thread = self.thread(&job.thread);
        let script = Script {
            code,
            tab: job.tab.clone(),
            cancelled: job.cancelled.clone(),
            end: Arc::new(Mutex::new(Instant::now() + seconds(job.limit))),
            job: job.id.clone(),
            thread: job.thread.clone(),
            asking: job.asking.clone(),
            asks: self.asks.clone(),
            log: job.log.clone(),
        };
        let mut out = crate::session::run(&script, &thread.session, &self.engines, events);
        if out.stopped
            && !job.cancelled.load(Relaxed)
            && let Some(e) = &mut out.error
        {
            *e += &format!(" It reached its limit of {} s.", job.limit)
        }
        thread.unsaved.store(true, Relaxed);
        *thread.used.lock().unwrap() = Instant::now();
        out
    }
    fn told(&self, result: std::result::Result<Arc<Record>, String>, max: Option<usize>, pictures: bool) -> Result<Answer> {
        Ok(match result {
            Ok(r) => {
                let text = r.show(max.unwrap_or(9000))?;
                if pictures {
                    r.told()
                }
                Answer { text, images: if pictures { r.images.clone() } else { Vec::new() }, failed: r.error.is_some() }
            }
            Err(text) => Answer { text, ..Default::default() },
        })
    }
    pub fn close_session(&self, key: &str) -> Result<()> {
        self.session(key, SessionArgs { close: true, ..Default::default() }).map(drop)
    }
    pub fn use_once(&self, key: &str, window: &crate::session::Guest, url: &str) -> Result<()> {
        self.thread(key).session.lock().unwrap().once(window, url)
    }
    pub fn pin_login(&self, key: &str, generation: String) {
        self.thread(key).session.lock().unwrap().approved = Some(generation);
    }
    pub fn signed_in(&self, name: &str) -> Vec<String> {
        self.idle_for(0.)
            .into_iter()
            .filter(|(_, t)| t.session.lock().unwrap().saved.login.as_ref().is_some_and(|l| l.name == name))
            .map(|(key, _)| key)
            .collect()
    }
    /// Whether the site showed this session a sign-in page although it has a saved sign-in.
    pub fn signed_out(&self, key: &str) -> bool {
        self.thread(key).session.lock().unwrap().saved.login.as_ref().is_some_and(|l| l.out)
    }
    pub fn lock_sessions(&self) {
        let threads = self.threads.lock().unwrap().clone();
        for (key, t) in threads {
            let mut s = t.session.lock().unwrap();
            if s.private() {
                self.jobs_of(&key).iter().for_each(|j| self.cancel(j));
                s.close();
                *s = Session::load(&key);
            }
        }
    }
    pub fn pause(&self) {
        let jobs: Vec<_> = self.jobs.lock().unwrap().values().cloned().collect();
        jobs.iter().for_each(|j| self.cancel(j));
        self.engines.stop();
    }
    fn cancel(&self, job: &Job) {
        job.cancel();
        crate::session::wake();
        crate::workspace::parts::asks::moved();
        if job.ended() {
            self.jobs.lock().unwrap().remove(&job.id);
            self.background.look();
        }
    }
    fn job(&self, key: &str, args: JobArgs, chat: Option<&Out>) -> Result<Answer> {
        let running = |id: &str| self.jobs.lock().unwrap().get(id).cloned();
        let find = |id: &str, wait: Duration| match running(id) {
            Some(job) => Ok(self.wait(&job, wait)),
            None => Record::load(id).map(|r| Ok(Arc::new(r))).ok_or_else(|| format!("There is no job \"{id}\".")),
        };
        let mut all = Vec::new();
        match args.action.as_str() {
            "wait" => {
                let until = Instant::now() + seconds(args.wait.unwrap_or(45.0));
                let left = || until.saturating_duration_since(Instant::now());
                if let Some(id) = args.id {
                    let _chat = chat.map(|out| self.asks.in_chat(vec![id.clone()], out));
                    all.push(self.told(find(&id, left())?, args.max, true)?)
                } else {
                    // Those that ended before anyone waited for them count too.
                    let live = self.jobs_of(key);
                    let ended = records().filter(|r| r.thread == key && !r.told && !live.iter().any(|j| j.id == r.id));
                    for r in ended.collect::<Vec<_>>() {
                        all.push(self.told(Ok(Arc::new(r)), args.max, true)?)
                    }
                    let _chat = chat.map(|out| self.asks.in_chat(live.iter().map(|j| j.id.clone()).collect(), out));
                    for job in live {
                        all.push(self.told(self.wait(&job, left()), args.max, true)?)
                    }
                    if all.is_empty() {
                        return Ok(Answer {
                            text: "No job is running, and every result was given out. \"list\" shows them again.".into(),
                            ..Default::default()
                        });
                    }
                }
            }
            "cancel" => {
                let id = args.id.ok_or("\"id\" is needed.")?;
                if let Some(job) = running(&id) {
                    self.cancel(&job)
                }
                all.push(Answer { failed: false, ..self.told(find(&id, Duration::from_secs(8))?, args.max, true)? });
            }
            "list" => {
                let live: Vec<_> = self.jobs.lock().unwrap().values().filter(|j| args.all || j.thread == key).cloned().collect();
                let mut old: Vec<_> = records().filter(|r| r.background && (args.all || r.thread == key)).collect();
                old.sort_by(|a, b| b.ended.total_cmp(&a.ended));
                let results = live.iter().map(|j| j.wait(Duration::ZERO)).chain(old.into_iter().take(10).map(|r| Ok(Arc::new(r))));
                for r in results {
                    all.push(Answer { failed: false, ..self.told(r, Some(args.max.unwrap_or(150)), false)? })
                }
            }
            _ => return Err("The action is \"list\", \"wait\" or \"cancel\".".into()),
        }
        if all.is_empty() {
            return Ok(Answer { text: "No jobs.".into(), ..Default::default() });
        }
        let text = all.iter().map(|a| a.text.as_str()).collect::<Vec<_>>().join("\n\n");
        Ok(Answer { text, failed: all.iter().any(|a| a.failed), images: all.into_iter().flat_map(|a| a.images).collect() })
    }

    // ---- read
    fn read(&self, thread: &str, args: ReadArgs) -> Result<Answer> {
        if !(1..=20).contains(&args.urls.len()) {
            return Err("Give 1 to 20 addresses.".into());
        }
        let one = |url: &str| self.read_one(thread, url, &args).map_err(|e| format!("# {url}\nError: {e}"));
        let pages: Vec<_> = thread::scope(|s| {
            let all: Vec<_> = args.urls.iter().map(|url| s.spawn(|| one(url))).collect();
            all.into_iter().map(|t| t.join().unwrap()).collect()
        });
        Ok(Answer {
            failed: pages.iter().all(|p| p.is_err()),
            text: pages.into_iter().map(|p| p.unwrap_or_else(|e| e)).collect::<Vec<_>>().join("\n\n---\n\n"),
            images: Vec::new(),
        })
    }
    fn read_one(&self, thread: &str, url: &str, args: &ReadArgs) -> Result<String> {
        let local = ["localhost", "127.", "[::1]"].iter().any(|l| url.starts_with(l));
        let url = if url.contains("://")
            || (url.contains(':') && !local && !url.split(':').nth(1).unwrap().starts_with(|c: char| c.is_ascii_digit()))
        {
            url.to_string()
        } else {
            format!("{}{url}", if local { "http://" } else { "https://" })
        };
        if !["http://", "https://"].iter().any(|s| url.to_ascii_lowercase().starts_with(s)) {
            return Err("read takes http and https addresses.".into());
        }
        let key = json!([thread, url, args.selector, args.main]).to_string();
        // Going on in a page doesn't load it again.
        let kept = if args.offset > 0 { self.pages.lock().unwrap().get(&key).map(|(_, p)| p.clone()) } else { None };
        let read = match kept {
            Some(read) => read,
            None => {
                let read = self.reading.with(paths::config()?.max_reads, || false, || self.load(&url, args));
                let read = Arc::new(read.expect("nobody cancels a read")?);
                let mut pages = self.pages.lock().unwrap();
                pages.retain(|_, (at, _)| at.elapsed() < Duration::from_secs(300));
                if pages.len() >= 100 {
                    let oldest = pages.iter().min_by_key(|(_, (at, _))| *at).map(|(key, _)| key.clone());
                    oldest.and_then(|key| pages.remove(&key));
                }
                pages.insert(key, (Instant::now(), read.clone()));
                read
            }
        };
        let page = &read.page;
        let max = args.max.unwrap_or(8000);
        let rest: String = page.content.chars().skip(args.offset).collect();
        let mut end = rest.char_indices().nth(max).map_or(rest.len(), |(i, _)| i);
        if end < rest.len()
            && let Some(line) = rest[..end].rfind('\n')
            && line > end / 2
        {
            end = line
        }
        let mut out = format!("# {}\n{}", if page.title.is_empty() { &page.url } else { &page.title }, page.url);
        if page.status >= 400 {
            out += &format!(" (status {})", page.status)
        }
        if let Some(why) = &read.chrome {
            out += &format!(" (read with Chrome: {why})")
        }
        out += &format!("\n\n{}", &rest[..end]);
        if end < rest.len() {
            out += &format!(
                "\n\n… {} more characters: read this address again with offset {}",
                rest[end..].chars().count(),
                args.offset + rest[..end].chars().count()
            )
        }
        Ok(out)
    }
    /// With Blood, and with Chrome where Blood is refused or finds next to nothing.
    fn load(&self, url: &str, args: &ReadArgs) -> Result<Read> {
        if crate::workspace::parts::asks::paused() {
            return Err("Agents are paused.".into());
        }
        let first = markdown::fetch(url, args.selector.as_deref(), args.main);
        let why = match &first {
            Err(e) => e.clone(),
            Ok(p) if [403, 406, 429, 503].contains(&p.status) => format!("status {}", p.status),
            Ok(p) if p.status < 400 && args.selector.is_none() && p.content.len() < if p.unsettled { 1500 } else { 150 } => {
                "almost no text".into()
            }
            Ok(_) => return Ok(Read { page: first?, chrome: None }),
        };
        match (first, self.load_with_chrome(url, args)) {
            // A page is better than a refusal, and more text better than less.
            (Ok(first), Ok(second)) if (second.status < 400, second.content.len()) <= (first.status < 400, first.content.len()) => {
                Ok(Read { page: first, chrome: None })
            }
            (_, Ok(second)) => Ok(Read { page: second, chrome: Some(why) }),
            (Ok(first), Err(_)) => Ok(Read { page: first, chrome: None }),
            (Err(_), Err(e)) => Err(format!("Blood Browser: {why}. Chrome: {e}")),
        }
    }
    fn load_with_chrome(&self, url: &str, args: &ReadArgs) -> Result<Page> {
        let mut session = Session::load(&format!("read-{}", paths::random()));
        session.saved.engine = "chrome".into();
        let session = Mutex::new(session);
        let code = format!(
            "const r = await page.goto({}); await sleep(300); console.log(JSON.stringify({{ url: page.url(), status: r.status(), title: await page.title(), content: await md({}) }}))",
            json!(url),
            json!({ "selector": args.selector, "main": args.main })
        );
        let script = Script {
            code,
            tab: None,
            cancelled: Arc::default(),
            end: Arc::new(Mutex::new(Instant::now() + Duration::from_secs(40))),
            job: String::new(),
            thread: String::new(),
            asking: Arc::default(),
            asks: self.asks.clone(),
            log: Arc::default(),
        };
        let out = script::run(&script, &session, &self.engines, mpsc::channel());
        session.into_inner().unwrap().close();
        if let Some(e) = out.error {
            return Err(e.lines().next().unwrap_or_default().into());
        }
        serde_json::from_str(&out.text).map_err(|e| e.to_string())
    }

    // ---- session, status and stop
    fn session(&self, key: &str, args: SessionArgs) -> Result<Answer> {
        let thread = self.thread(key);
        if args.close || args.action.as_deref() == Some("stop") {
            self.jobs_of(key).iter().for_each(|j| {
                self.cancel(j);
                let _ = j.wait(Duration::from_secs(8));
            })
        }
        let mut s = thread.session.lock().unwrap();
        if args.action.as_deref() == Some("stop") {
            s.save()?;
            s.close();
            return Ok(Answer { text: "Session stopped and saved.".into(), ..Default::default() });
        }
        if args.action.as_deref() == Some("resume") {
            s.open(&self.engines)?;
        }
        if args.close {
            s.forget();
            return Ok(Answer { text: "Session closed. Its pages, cookies and saved state are gone.".into(), ..Default::default() });
        }
        // Asked for what it is already: closing its pages for that would only lose them, and what he allowed on them.
        let as_is = args.engine.as_ref().is_none_or(|e| *e == s.saved.engine) && args.read_only.is_none_or(|r| r == s.saved.read_only);
        if args.login.is_some() || !as_is {
            let busy: Vec<_> = self.jobs_of(key).iter().map(|j| j.id.clone()).collect();
            if !busy.is_empty() {
                return Err(format!("Wait for or cancel these jobs first: {}", busy.join(", ")));
            }
            if let Some(engine) = &args.engine {
                if !["blood", "chrome"].contains(&engine.as_str()) {
                    return Err("The engine is \"blood\" or \"chrome\".".into());
                }
                self.engines.get(engine)?;
            }
            s.save()?;
            s.close();
            if let Some(name) = &args.login {
                s.use_login(name)?
            }
            if let Some(engine) = args.engine {
                s.saved.engine = engine
            }
            if let Some(read_only) = args.read_only {
                s.saved.read_only = read_only
            }
            s.save()?;
        }
        let mut out = vec![format!("Engine: {}{}", s.saved.engine, if s.read_only() { ", read-only" } else { "" })];
        out.extend(
            s.saved.login.iter().map(|l| format!("Signed in with: {}{}", l.name, if l.out { " (it seems to have ended)" } else { "" })),
        );
        out.extend(s.addresses().iter().map(|(name, url)| format!("Tab {name}: {url}")));
        let logins: Vec<_> = files("logins").filter_map(|f| f.strip_suffix(".json").map(String::from)).collect();
        if !logins.is_empty() {
            out.push(format!("Saved logins: {}", logins.join(", ")))
        }
        let secrets: Vec<_> = paths::config()?.secrets.iter().map(|(name, s)| format!("{name} ({})", s.origin)).collect();
        if !secrets.is_empty() {
            out.push(format!("Secrets: {}", secrets.join(", ")))
        }
        Ok(Answer { text: out.join("\n"), ..Default::default() })
    }
    pub fn status(&self) -> Value {
        let threads: Vec<_> = self.threads.lock().unwrap().iter().map(|(k, t)| (k.clone(), t.clone())).collect();
        let open: Vec<_> = threads.iter().filter(|(_, t)| t.session.lock().unwrap().is_open()).map(|(k, _)| k).collect();
        json!({ "version": env!("CARGO_PKG_VERSION"), "pid": process::id(), "engines": self.engines.running(), "threads": open, "saved": files("threads").count(), "running": self.jobs.lock().unwrap().len(), "memoryMb": memory(), "state": paths::state() })
    }
    pub fn leaving(&self) -> bool {
        self.leaving.load(Relaxed)
    }
    pub(crate) fn running(&self) -> usize {
        self.jobs.lock().unwrap().len()
    }
    /// True when nothing is under way. From then on no call is taken.
    pub fn leave_if_idle(&self) -> bool {
        let calls = self.calls.lock().unwrap();
        let idle = calls.open == 0 && self.running() == 0 && self.workspace.close();
        if idle {
            self.leaving.store(true, Relaxed)
        }
        idle
    }
    /// Saves everything and leaves the socket, so that the next caller starts a new daemon. Whoever asks second waits too.
    pub fn stop(&self) {
        self.leaving.store(true, Relaxed);
        self.left.call_once(|| {
            // So that front ends that come from now on wait for the next daemon.
            if let Ok(front) = crate::workspace::socket() {
                let _ = fs::remove_file(front);
            }
            let jobs: Vec<_> = self.jobs.lock().unwrap().values().cloned().collect();
            jobs.iter().for_each(|j| self.cancel(j));
            jobs.iter().for_each(|j| {
                let _ = j.wait(Duration::from_secs(3));
            });
            for (key, t) in self.idle_for(0.0) {
                if let Err(e) = t.session.lock().unwrap().save() {
                    eprintln!("{key} was not saved: {e}")
                }
            }
            self.engines.stop();
            crate::workspace::parts::desk::crash::ended();
            if let Ok(socket) = paths::socket() {
                let _ = fs::remove_file(socket.with_extension("front"));
                let _ = fs::remove_file(socket);
            }
        });
    }

    // ---- putting idle things away
    fn keep_house(&self, nudges: mpsc::Receiver<()>) {
        let every = || paths::config().map_or(30.0, |c| f64::min(30.0, (c.idle_minutes * 15.0).min(1.0 + c.spare_seconds / 4.0)));
        let mut last = Instant::now();
        loop {
            let threads: Vec<_> = self.threads.lock().unwrap().iter().map(|(k, t)| (k.clone(), t.clone())).collect();
            let waiting = threads.iter().any(|(_, t)| t.unsaved.load(Relaxed));
            drop(threads);
            // A second after a job its page has usually set its cookies.
            let _ = nudges.recv_timeout(seconds(if waiting { 1.0 } else { every() }));
            let mut saved = false;
            for (key, t) in self.idle_for(1.0) {
                if t.unsaved.load(Relaxed)
                    && let Some(mut s) = self.quiet(&key, &t)
                {
                    t.unsaved.store(false, Relaxed);
                    saved = true;
                    if let Err(e) = s.save() {
                        eprintln!("{key} was not saved: {e}")
                    }
                }
            }
            if saved {
                give_back()
            }
            if last.elapsed().as_secs_f64() < every() {
                continue;
            }
            last = Instant::now();
            if let Ok(config) = paths::config() {
                self.sweep(&config)
            }
        }
    }
    /// Threads unused for so long, the longest first.
    fn idle_for(&self, seconds: f64) -> Vec<(String, Arc<Thread>)> {
        let mut idle: Vec<_> = self
            .threads
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, t)| t.used.lock().unwrap().elapsed().as_secs_f64() >= seconds)
            .map(|(k, t)| (k.clone(), t.clone()))
            .collect();
        idle.sort_by_key(|(_, t)| *t.used.lock().unwrap());
        idle
    }
    /// Its session, unless a job is using it.
    fn quiet<'a>(&self, key: &str, thread: &'a Thread) -> Option<std::sync::MutexGuard<'a, Session>> {
        let session = thread.session.try_lock().ok()?;
        self.jobs_of(key).is_empty().then_some(session)
    }
    fn put_away(&self, key: &str, thread: &Thread) {
        let Some(mut s) = self.quiet(key, thread) else { return };
        if !s.is_open() {
            return;
        }
        match s.save() {
            Ok(()) => s.close(),
            Err(e) => eprintln!("{key} was not put away: {e}"),
        }
        thread.unsaved.store(false, Relaxed);
    }
    fn sweep(&self, config: &paths::Config) {
        for (key, t) in self.idle_for(config.idle_minutes * 60.0) {
            self.put_away(&key, &t)
        }
        // Pages keep what they allocate until they close, above all in Blood.
        for (key, t) in self.idle_for(config.spare_seconds) {
            if memory() <= config.memory_mb {
                break;
            }
            self.put_away(&key, &t);
        }
        // With the map locked, nobody can take hold of a thread that only the map has.
        let day = Duration::from_secs(86_400);
        self.threads.lock().unwrap().retain(|_, t| {
            Arc::strong_count(t) > 1
                || t.session.try_lock().is_ok_and(|s| s.is_open() || s.unsealed && t.used.lock().unwrap().elapsed() < day)
        });
        self.engines.stop_unused();
        let done = self.threads.lock().unwrap().is_empty()
            && self.running() == 0
            && !self.workspace.busy()
            && self.calls.lock().unwrap().last.elapsed() > Duration::from_secs(600)
            && self.leave_if_idle();
        // A new version was put in the place of this one. Whoever connects next starts it.
        let old = env::current_exe().is_ok_and(|me| me.to_string_lossy().ends_with(" (deleted)")) && self.leave_if_idle();
        if done || old || !paths::socket().is_ok_and(|s| s.exists()) {
            self.stop();
            process::exit(0)
        }
    }
}

fn records() -> impl Iterator<Item = Record> {
    files("jobs").filter_map(|f| Record::load(f.strip_suffix(".json")?))
}
fn files(dir: &str) -> impl Iterator<Item = String> {
    fs::read_dir(paths::state().join(dir)).into_iter().flatten().flatten().filter_map(|f| f.file_name().into_string().ok())
}
/// glibc keeps what the jobs freed until it is asked.
fn give_back() {
    #[cfg(target_env = "gnu")]
    unsafe {
        libc::malloc_trim(0)
    };
}
/// Of this process and all it started, in MB.
pub(crate) fn memory() -> u64 {
    let Ok(out) = process::Command::new("ps").args(["-A", "-o", "pid=,ppid=,rss="]).output() else { return 0 };
    let text = String::from_utf8_lossy(&out.stdout);
    let rows: Vec<[u64; 3]> =
        text.lines().filter_map(|l| l.split_whitespace().map(|n| n.parse().ok()).collect::<Option<Vec<_>>>()?.try_into().ok()).collect();
    let mut tree = vec![process::id() as u64];
    let mut i = 0;
    while i < tree.len() {
        let parent = tree[i];
        tree.extend(rows.iter().filter(|r| r[1] == parent).map(|r| r[0]));
        i += 1;
    }
    // Linux can tell which pages are shared, so that they count once.
    let shared = |pid| {
        fs::read_to_string(format!("/proc/{pid}/smaps_rollup"))
            .ok()?
            .lines()
            .find_map(|l| l.strip_prefix("Pss:")?.split_whitespace().next()?.parse::<u64>().ok())
    };
    rows.iter().filter(|r| tree.contains(&r[0])).map(|r| shared(r[0]).unwrap_or(r[2])).sum::<u64>() / 1024
}
fn tidy(days: u64) {
    let old = SystemTime::now() - Duration::from_secs(days * 86400);
    for dir in ["jobs", "threads"] {
        for name in files(dir) {
            let file = paths::state().join(dir).join(name);
            if file.metadata().and_then(|m| m.modified()).is_ok_and(|at| at < old) {
                let _ = fs::remove_file(file);
            }
        }
    }
}

pub fn serve() -> Result<()> {
    for dir in ["", "threads", "jobs", "logins"] {
        paths::private_dir(&paths::state().join(dir))?
    }
    let _ = fs::remove_dir_all(paths::state().join("asks")); // of a daemon that was killed
    let socket = paths::socket()?;
    // Whoever holds the lock is the daemon. The one before may still be ending.
    let lock = fs::File::create(paths::state().join("daemon.lock")).map_err(|e| e.to_string())?;
    for i in 0.. {
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            break;
        }
        if i > 500 || UnixStream::connect(&socket).is_ok() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(20));
    }
    // Taken by one thread below, so that being told to end saves the sessions first. Must come before any other thread.
    let signals = unsafe {
        let mut set = mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGTERM);
        libc::sigaddset(&mut set, libc::SIGINT);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
        set
    };
    let (daemon, nudges) = Daemon::with(Workspace::open()?);
    let on = daemon.clone();
    thread::spawn(move || {
        unsafe { libc::sigwait(&signals, &mut 0) };
        on.stop();
        process::exit(0);
    });
    let _ = fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).map_err(|e| format!("{}: {e}", socket.display()))?;
    daemon.workspace.clone().serve(&daemon)?;
    let on = daemon.clone();
    thread::spawn(move || on.keep_house(nudges));
    thread::spawn(|| {
        loop {
            if let Ok(config) = paths::config() {
                tidy(config.keep_days)
            }
            thread::sleep(Duration::from_secs(6 * 3600));
        }
    });
    for caller in listener.incoming().flatten() {
        let on = daemon.clone();
        thread::spawn(move || mcp::serve(caller, on));
    }
    Ok(())
}
