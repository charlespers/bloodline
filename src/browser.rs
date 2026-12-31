//! Browsers we started. DevTools over a socket pair, or Firefox BiDi over loopback.
//! A borrowed Chrome also has a separate, filtered client session.
mod bidi;
#[path = "cdp/bridge.rs"]
pub mod cdp;
mod jar;
pub mod light;
mod ready;
mod undo;
use crate::paths::{self, Result};
use crate::workspace::parts::{asks, calm};
use serde::Deserialize;
use serde_json::{Value, json, value::RawValue};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

/// What reaches a running script.
pub enum Event {
    Reply { token: u64, body: Result<Box<RawValue>> },
    Cancel,
}
struct Waiting {
    to: mpsc::Sender<Event>,
    token: u64,
    session: Option<String>,
}
type Arrival = (std::sync::Weak<mpsc::Sender<Event>>, u64);
pub struct Browser {
    pub cdp: std::sync::OnceLock<cdp::Bridge>,
    bidi: Option<bidi::Bridge>,
    child: Mutex<Child>,
    gates: Mutex<Gates>,
    mirrors: Mutex<HashMap<String, mpsc::Sender<Value>>>,
    out: mpsc::Sender<String>,
    next: AtomicU64,
    waiting: Mutex<HashMap<u64, Waiting>>,
    /// Counts what was blocked, without query strings or form values.
    refused: Mutex<HashMap<String, Refused>>,
    /// DevTools sessions whose pages are all empty, whatever their address.
    pub blank: Mutex<HashSet<String>>,
    pub errors: Mutex<HashMap<String, bool>>,
    pub sources: Mutex<HashMap<String, String>>,
    pub qa: std::sync::OnceLock<crate::workspace::parts::qa::Log>,
    /// Frames on their way to another page. A tab's main frame has the tab's own id.
    moving: Mutex<HashMap<String, Vec<Arrival>>>,
    pending: ready::Pending,
    tops: calm::Tops,
    alive: AtomicBool,
    /// Chrome can hold a request for a question. In Blood what isn't a read is refused.
    pub holds: bool,
    /// Pages that were open before `guard` are being announced.
    catching: AtomicBool,
}

#[derive(Deserialize)]
struct Message<'a> {
    id: Option<u64>,
    #[serde(borrow)]
    method: Option<Cow<'a, str>>,
    #[serde(borrow, rename = "sessionId")]
    session: Option<Cow<'a, str>>,
    #[serde(borrow)]
    params: Option<&'a RawValue>,
    #[serde(borrow)]
    result: Option<&'a RawValue>,
    error: Option<Failure>,
}
#[derive(Deserialize)]
struct Failure {
    message: String,
}

type Window = (String, std::sync::Weak<Browser>);
static WINDOWS: Mutex<Vec<Window>> = Mutex::new(Vec::new());
pub fn close_windows(name: Option<&str>) {
    for b in WINDOWS.lock().unwrap().extract_if(.., |(n, _)| name.is_none_or(|a| a == n)).filter_map(|(_, b)| b.upgrade()) {
        b.stop()
    }
}
impl Browser {
    pub fn blood() -> Result<Arc<Browser>> {
        let mut command = Command::new(paths::blood()?);
        command.args([
            "serve",
            "--cdp",
            "--remote-debugging-pipe",
            "--no-first-page",
            "--window-size=1280,800",
            "--allow-private-networks",
        ]);
        // With a token set, Blood refuses pages local files.
        command.env("BLOOD_BROWSER_TOKEN", paths::random());
        crate::session::room::headless(&mut command);
        let browser = Browser::start(command, false)?;
        browser.guard().inspect_err(|_| browser.stop())?;
        Ok(browser)
    }
    /// `window` shows it, with that profile. Otherwise it is headless and keeps nothing.
    pub fn chrome(profile: &std::path::Path, window: Option<&str>, login: &str) -> Result<Arc<Browser>> {
        let mut command = Command::new(paths::chrome()?);
        command
            .args(["--remote-debugging-pipe", "--no-first-run", "--no-default-browser-check", "--window-size=1280,800"])
            // Also those a policy installs, such as our own panel. They are for his Chrome.
            .arg("--disable-extensions")
            .arg(format!("--user-data-dir={}", profile.display()));
        match window {
            Some(url) => command.arg(url),
            None => {
                crate::session::room::headless(&mut command);
                command.args([
                    "--headless=new",
                    "--disable-gpu",
                    "--mute-audio",
                    "--disable-background-networking",
                    // Built-in extensions can start hidden pages even with --disable-extensions.
                    "--disable-component-extensions-with-background-pages",
                    "--no-startup-window",
                    // Otherwise every context runs built-in extensions and renders a separate address bar popup.
                    "--disable-component-extensions-with-background-pages",
                    // Chrome sends a background fetch itself, where nothing can hold it. A sandboxed frame with a process of its own
                    // runs before we hear of it.
                    "--disable-features=BackgroundFetch,IsolateSandboxedIframes,WebUIOmniboxPopup",
                ])
            }
        };
        let browser = Browser::start(command, true)?;
        if window.is_some() {
            let mut list = WINDOWS.lock().unwrap();
            list.retain(|(_, b)| b.strong_count() > 0);
            list.push((login.into(), Arc::downgrade(&browser)));
        } else {
            browser.guard().inspect_err(|_| browser.stop())?;
        }
        Ok(browser)
    }
    /// Without a window, a page or the network. It opens a copy of a profile to say what is in it.
    pub fn keeper(program: &std::path::Path, profile: &std::path::Path) -> Result<Arc<Browser>> {
        let mut command = Command::new(program);
        command
            .args(["--headless=new", "--remote-debugging-pipe", "--no-first-run", "--no-startup-window", "--disable-gpu"])
            .args(["--disable-extensions", "--disable-background-networking", "--disable-component-update", "--disable-sync"])
            .args(["--host-resolver-rules=MAP * ~NOTFOUND"])
            .arg(format!("--user-data-dir={}", profile.display()));
        Browser::start(command, true)
    }
    pub fn deny_downloads(&self, context: &str) -> Result<()> {
        let options = json!({"browserContextId":context,"behavior":"deny","eventsEnabled":true});
        self.call(None, "Browser.setDownloadBehavior", options, crate::session::SOON).map(drop)
    }
    /// Every page and worker is announced and waits until what it sends comes by us.
    pub fn guard(&self) -> Result<()> {
        self.catching.store(true, Relaxed);
        let kinds = ["page", "service_worker", "shared_worker", "iframe"].map(|t| json!({ "type": t }));
        let all = json!({"autoAttach":true,"waitForDebuggerOnStart":true,"flatten":true,"filter":kinds});
        let done = self.call(None, "Target.setAutoAttach", all, Duration::from_secs(5)).map(drop);
        self.catching.store(false, Relaxed);
        done
    }
    // Linux ties the child to its launching thread, not just the daemon.
    // Always start on the writer thread, for both pipes and Unix sockets.
    fn spawn(command: &mut Command) -> Result<Child> {
        #[cfg(target_os = "linux")]
        unsafe {
            let parent = libc::getpid();
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 || libc::getppid() != parent {
                    return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
                }
                Ok(())
            });
        }
        command
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("{}: {e}", command.get_program().display()))
    }
    fn start(mut command: Command, holds: bool) -> Result<Arc<Browser>> {
        if asks::paused() {
            return Err("Agents are paused.".into());
        }
        let (ours, theirs) = UnixStream::pair().map_err(|e| e.to_string())?;
        let fd = theirs.as_raw_fd();
        // When its pipe closes, Chrome lets go of what it held for a question: a beacon then arrives without a yes. So it keeps an
        // end of the pipe itself, never sees it close, and is killed with us.
        #[cfg(target_os = "linux")]
        let keep = ours.as_raw_fd();
        // The protocol's fixed places are 3 for its input and 4 for its output.
        unsafe {
            command.pre_exec(move || {
                let high = libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 10);
                #[cfg(target_os = "linux")]
                if libc::fcntl(keep, libc::F_DUPFD, 10) < 0 {
                    return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
                }
                if high < 0 || libc::dup2(high, 3) < 0 || libc::dup2(high, 4) < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
            })
        };
        let (out, queue) = mpsc::channel::<String>();
        let mut writer = ours.try_clone().map_err(|e| e.to_string())?;
        let (started, start) = mpsc::channel();
        // It dies with the thread that started it, so that is the one that lasts as long as the pipe.
        thread::spawn(move || {
            let _ = started.send(Self::spawn(&mut command));
            drop((command, theirs));
            for message in queue {
                if writer.write_all(message.as_bytes()).is_err() {
                    break;
                }
            }
        });
        let child = start.recv().map_err(|_| "The browser did not start.")??;
        let browser = Self::connected(child, out, holds, None);
        let reader = browser.clone();
        thread::spawn(move || reader.read(ours));
        browser.call(None, "Browser.getVersion", json!({}), Duration::from_secs(15)).inspect_err(|_| browser.stop())?;
        Ok(browser)
    }
    fn connected(child: Child, out: mpsc::Sender<String>, holds: bool, bidi: Option<bidi::Bridge>) -> Arc<Self> {
        Arc::new(Browser {
            cdp: Default::default(),
            bidi,
            child: Mutex::new(child),
            gates: Mutex::default(),
            mirrors: Mutex::default(),
            out,
            next: AtomicU64::new(1),
            waiting: Mutex::default(),
            refused: Mutex::default(),
            blank: Mutex::default(),
            sources: Mutex::default(),
            errors: Mutex::default(),
            qa: Default::default(),
            moving: Mutex::default(),
            pending: ready::Pending::default(),
            tops: Mutex::default(),
            alive: AtomicBool::new(true),
            holds,
            catching: AtomicBool::new(false),
        })
    }
    fn read(&self, from: UnixStream) {
        let mut from = BufReader::with_capacity(1 << 16, from);
        let mut buffer = Vec::new();
        while let Ok(1..) = from.read_until(0, &mut buffer) {
            buffer.pop();
            if let Ok(message) = serde_json::from_slice::<Message>(&buffer)
                && !self.cdp.get().is_some_and(|c| c.route(&message, &buffer))
            {
                self.take(message)
            }
            buffer.clear();
            buffer.shrink_to(1 << 20);
        }
        self.disconnected();
    }
    fn disconnected(&self) {
        self.alive.store(false, Relaxed);
        self.gates.lock().unwrap().receipts.clear();
        crate::workspace::parts::asks::moved();
        self.fail(|_| true, "The browser stopped. The session goes on from its last saved cookies and addresses.");
        self.stop();
    }
    fn take(&self, m: Message) {
        if let Some(id) = m.id {
            let Some(w) = self.waiting.lock().unwrap().remove(&id) else { return };
            let body = match (m.error, m.result) {
                (Some(e), _) => Err(e.message),
                (_, Some(r)) => Ok(r.to_owned()),
                _ => Ok(RawValue::from_string("{}".into()).unwrap()),
            };
            let _ = w.to.send(Event::Reply { token: w.token, body });
            return;
        }
        self.pending.take(&m);
        let session = m.session.as_deref();
        if let (Some(log), Some(s), Some(method), Some(data)) = (self.qa.get(), session, m.method.as_deref(), m.params) {
            log.event(s, method, data);
        }
        let params = || serde_json::from_str::<Value>(m.params.map_or("{}", |p| p.get())).unwrap_or_default();
        match m.method.as_deref() {
            Some("Runtime.exceptionThrown") => {
                if let Some(error) = self.errors.lock().unwrap().get_mut(session.unwrap_or_default()) {
                    *error = true;
                }
            }
            Some("Page.screencastFrame") => {
                if let Some(dest) = self.mirrors.lock().unwrap().get(session.unwrap_or_default()) {
                    let _ = dest.send(params());
                }
            }
            Some("Browser.downloadWillBegin" | "Browser.downloadProgress") => {
                let event = params();
                for stream in self.gates.lock().unwrap().downloads.values() {
                    let _ = stream.send(event.clone());
                }
            }
            Some("Target.attachedToTarget") => self.watch(session, &params()),
            Some(event @ ("Network.responseReceived" | "Network.requestWillBeSent")) => {
                if event == "Network.responseReceived" && !self.gates.lock().unwrap().tasks.is_empty() {
                    self.gates.lock().unwrap().reply(session.unwrap_or_default(), &params());
                }
                let (wait, hop) = {
                    let g = self.gates.lock().unwrap();
                    (!g.receipts.is_empty(), g.tasks.values().any(|t| t.hop))
                };
                if hop {
                    // Rails and others send a form in the background and are led to its page there. That page is the answer.
                    let p = params();
                    let mut g = self.gates.lock().unwrap();
                    if let Some(status) = p["response"]["status"].as_f64()
                        && let Some((id, task)) = g.tasks.iter_mut().find(|(_, t)| t.hop && p["requestId"] == t.released)
                    {
                        task.hop = false;
                        let ok = (200.0..300.0).contains(&status);
                        task.redirect = Some(json!({"to":p["response"]["url"],"ok":ok}));
                        if ok {
                            let id = id.clone();
                            g.listen(&id);
                        }
                    }
                }
                if wait {
                    let p = params();
                    if let Some(status) = p["response"]["status"].as_f64().or_else(|| p["redirectResponse"]["status"].as_f64()) {
                        let key = (session.unwrap_or_default().to_string(), p["requestId"].as_str().unwrap_or_default().to_string());
                        let mut g = self.gates.lock().unwrap();
                        if let Some(expect) = g.receipts.remove(&key) {
                            if expect.tx.send(status as u16).is_ok() {
                                g.blocked.remove(&expect.endpoint);
                                // Arm one more hold, not a release, for a short chain
                                // started by this response. Never replay a redirect.
                                let (id, previous) = &expect.endpoint;
                                // The URL alone cannot tell a return to the same form
                                // from an unrelated redirect in the background.
                                if p["type"] == "Document"
                                    && p["request"]["method"] == "GET"
                                    && let Some(task) = g.tasks.get_mut(id)
                                    && p["frameId"] == task.target
                                    && p["loaderId"] == key.1
                                {
                                    // The next customer's reply must not go to this one's form again.
                                    if task.sealed {
                                        task.submitted.insert(previous.clone());
                                    }
                                    task.redirect = Some(json!({"to":p["request"]["url"],"loader":key.1}));
                                }
                                if (300..400).contains(&(status as u16))
                                    && matches!(p["type"].as_str(), Some("Fetch" | "XHR"))
                                    && p["request"]["method"] == "GET"
                                    && let Some(task) = g.tasks.get_mut(id)
                                    && p["requestId"] == task.released
                                {
                                    (task.after, task.hop) = (None, true);
                                    task.previous = Some(previous.clone());
                                }
                                if (200..300).contains(&(status as u16))
                                    && matches!(p["type"].as_str(), Some("Fetch" | "XHR"))
                                    && let Some(task) = g.tasks.get_mut(id)
                                    && task.after.as_ref() == Some(&key.1)
                                {
                                    task.after = None;
                                    task.previous = Some(previous.clone());
                                    g.listen(id);
                                }
                            }
                            let _ = expect.report.send((status as u16, undo::headers(&p, status as u16)));
                        }
                    }
                }
            }
            Some("Network.responseReceivedExtraInfo") => {
                let mut g = self.gates.lock().unwrap();
                let context = g.targets.get(session.unwrap_or_default()).map(|p| p.context.clone()).unwrap_or_default();
                if let Some(TaskPage { jar: Some(jar), origin, .. }) = g.tasks.get_mut(&context) {
                    let p = params();
                    let set = p["headers"].as_object().into_iter().flatten().filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"));
                    set.filter_map(|(_, v)| v.as_str()).flat_map(str::lines).for_each(|line| jar::take(jar, origin, line));
                }
            }
            Some("Network.loadingFinished") => {
                let mut g = self.gates.lock().unwrap();
                if !g.graphql.is_empty()
                    && let Some(tx) =
                        g.graphql.remove(&(session.unwrap_or_default().into(), params()["requestId"].as_str().unwrap_or_default().into()))
                {
                    let _ = tx.send(());
                }
            }
            Some("Network.loadingFailed") => self.lost(session.unwrap_or_default(), params()["requestId"].as_str()),
            Some(
                method @ ("Network.webSocketCreated"
                | "Network.webSocketClosed"
                | "Network.webTransportCreated"
                | "Network.webTransportClosed"),
            ) => {
                let mut gates = self.gates.lock().unwrap();
                let p = params();
                let id = p["requestId"].as_str().or(p["transportId"].as_str()).unwrap_or_default();
                let key = (session.unwrap_or_default().to_string(), id.to_string());
                if method.ends_with("Created") {
                    gates.sockets.insert(key);
                } else {
                    gates.sockets.remove(&key);
                }
            }
            Some("Fetch.requestPaused") => {
                let mut p = params();
                if p.is_null()
                    && let Some(binary) = m.params.and_then(|v| crate::session::upload::binary(v.get()))
                {
                    let allowed = self.gates.lock().unwrap().tasks.values().any(|t| t.file.is_some() && binary["frameId"] == t.target);
                    if !allowed || binary["resourceType"] != "Document" || binary["request"]["method"] != "POST" {
                        return self.tell(session, "Fetch.failRequest", json!({"requestId":binary["requestId"],"errorReason":"Aborted"}));
                    }
                    p = binary;
                }
                let tab = session.map(|s| self.gates.lock().unwrap().targets.get(s).map_or(s.to_string(), |t| t.tab.clone()));
                if calm::noise(&self.tops, &tab.unwrap_or_default(), &p) {
                    return self.tell(session, "Fetch.failRequest", json!({"requestId":p["requestId"],"errorReason":"BlockedByClient"}));
                }
                if session.is_some_and(|s| self.intercept(s, &p)) {
                    return;
                }
                if session.is_some_and(|s| self.blank.lock().unwrap().contains(s)) {
                    return self.tell(session, "Fetch.fulfillRequest", json!({ "requestId": p["requestId"], "responseCode": 200 }));
                }
                let url = p["request"]["url"].as_str().unwrap_or_default();
                if session.is_some_and(|s| self.gates.lock().unwrap().by_hand(s)) && !asks::paused() && !asks::blocked(url) {
                    return self.tell(session, "Fetch.continueRequest", json!({ "requestId": p["requestId"] }));
                }
                let unlisted = p["resourceType"] == "Document"
                    && self.sources.lock().unwrap().get(session.unwrap_or_default()).is_some_and(|u| u != url);
                if !unlisted && !asks::paused() && !asks::blocked(url) && plain_read(&p["request"]) {
                    return self.tell(session, "Fetch.continueRequest", json!({ "requestId": p["requestId"] }));
                }
                let page = p["request"]["headers"]["Referer"].as_str().unwrap_or_default();
                self.held_back(session.unwrap_or_default(), &p, page);
                self.tell(session, "Fetch.failRequest", json!({ "requestId": p["requestId"], "errorReason": "BlockedByClient" }));
            }
            Some("Page.javascriptDialogOpening") => {
                let accept = ["alert", "beforeunload"].contains(&params()["type"].as_str().unwrap_or_default());
                self.tell(session, "Page.handleJavaScriptDialog", json!({ "accept": accept }));
            }
            // Fetch calls GET forms and ordinary links "Document". Only Chrome,
            // not the page's description of the button, can tell them apart.
            Some("Page.frameRequestedNavigation") => {
                let p = params();
                if let Some(task) = self.gates.lock().unwrap().tasks.values_mut().find(|t| p["frameId"] == t.target) {
                    task.navigation = match p["reason"].as_str() {
                        Some("anchorClick" | "scriptInitiated" | "reload") => p["url"].as_str().map(String::from),
                        _ => None,
                    };
                }
            }
            Some("Page.frameStartedLoading") => {
                if let Some(id) = params()["frameId"].as_str() {
                    self.moving.lock().unwrap().entry(id.into()).or_default();
                }
            }
            Some("Page.frameNavigated") => {
                let p = params();
                let frame = p["frame"]["id"].as_str().unwrap_or_default();
                calm::went(&self.tops, session.unwrap_or_default(), &p["frame"]);
                self.arrived(frame);
                let mut g = self.gates.lock().unwrap();
                if g.stopped.get(frame) == Some(&true) {
                    g.stopped.remove(frame);
                    let context = g.targets.values().find(|p| p.tab == frame).map(|p| p.context.clone()).unwrap_or_default();
                    if !g.active.contains_key(&context) {
                        self.fence(&mut g, &context, false);
                    }
                }
            }
            Some("Page.frameStoppedLoading") => {
                self.arrived(params()["frameId"].as_str().unwrap_or_default());
            }
            Some("Target.detachedFromTarget") => {
                let gone = params()["sessionId"].as_str().map(String::from);
                if let Some(s) = &gone {
                    self.blank.lock().unwrap().remove(s);
                    self.mirrors.lock().unwrap().remove(s);
                    self.sources.lock().unwrap().remove(s);
                    calm::left(&self.tops, s);
                    self.lost(s, None)
                }
                self.fail(|w| w.session == gone, "The page closed or crashed.");
            }
            Some("Inspector.targetCrashed") => {
                self.lost(session.unwrap_or_default(), None);
                self.fail(|w| w.session.as_deref() == session, "The page crashed.")
            }
            _ => {}
        }
    }
    fn fail(&self, which: impl Fn(&Waiting) -> bool, why: &str) {
        for (_, w) in self.waiting.lock().unwrap().extract_if(|_, w| which(w)) {
            let _ = w.to.send(Event::Reply { token: w.token, body: Err(why.into()) });
        }
    }

    // Subscribe under the same lock as the check. A cancelled run
    // doesn't leave a live channel on a page that never arrives.
    pub fn landing(&self, target: &str, to: &Arc<mpsc::Sender<Event>>, token: u64) -> bool {
        let mut moving = self.moving.lock().unwrap();
        let Some(list) = moving.get_mut(target) else { return false };
        list.retain(|(to, _)| to.strong_count() > 0);
        list.push((Arc::downgrade(to), token));
        true
    }
    pub fn moving(&self, target: &str) -> bool {
        self.moving.lock().unwrap().contains_key(target)
    }
    fn arrived(&self, target: &str) {
        if let Some(list) = self.moving.lock().unwrap().remove(target) {
            for (to, token) in list {
                if let Some(to) = to.upgrade() {
                    let _ = to.send(Event::Reply { token, body: Ok(RawValue::from_string("true".into()).unwrap()) });
                }
            }
        }
    }
    /// `at` is the session, or the page where Chrome attached us with another one.
    fn held_back(&self, at: &str, p: &Value, page: &str) {
        let (method, url) = (p["request"]["method"].as_str().unwrap_or_default(), p["request"]["url"].as_str().unwrap_or_default());
        let mut all = self.refused.lock().unwrap();
        let r = all.entry(at.into()).or_insert_with(|| Refused { method: method.into(), count: 0, lists: vec![] });
        r.count += 1;
        let asked = matches!(p["resourceType"].as_str(), Some("Fetch" | "XHR")) && method != "GET" && !chatter(url) && own_site(page, url);
        let path: String = url.split(['?', '#']).next().unwrap_or_default().chars().take(120).collect();
        let what = format!("{method} {path}");
        if asked && r.lists.len() < 3 && !r.lists.contains(&what) {
            r.lists.push(what)
        }
    }
    /// What was refused since this was last asked, and which of it the page may have wanted for a list.
    pub fn refusal(&self, session: &str, page: &str) -> Option<(String, Vec<String>)> {
        let mut all = self.refused.lock().unwrap();
        let r = all.remove(session).or(all.remove(page))?;
        let words = if r.count == 1 { r.method } else { format!("{} and {} more requests", r.method, r.count - 1) };
        Some((words, r.lists))
    }
    pub fn alive(&self) -> bool {
        self.alive.load(Relaxed)
    }
    /// Sends, and has the answer delivered to `to` with `token`.
    pub fn ask(&self, session: Option<&str>, method: &str, params: &str, to: &mpsc::Sender<Event>, token: u64) {
        let id = self.next.fetch_add(1, Relaxed);
        self.waiting.lock().unwrap().insert(id, Waiting { to: to.clone(), token, session: session.map(String::from) });
        self.post(id, session, method, params);
        if !self.alive() {
            self.fail(|_| true, "The browser stopped.")
        }
    }
    fn post(&self, id: u64, session: Option<&str>, method: &str, params: &str) {
        if let Some(bridge) = &self.bidi {
            return bridge.post(self, id, session.unwrap_or_default(), method, params);
        }
        let session = session.map(|s| format!(",\"sessionId\":\"{s}\"")).unwrap_or_default();
        let _ = self.out.send(format!("{{\"id\":{id},\"method\":\"{method}\",\"params\":{params}{session}}}\0"));
    }
    pub fn tell(&self, session: Option<&str>, method: &str, params: Value) {
        self.post(self.next.fetch_add(1, Relaxed), session, method, &params.to_string());
    }
    pub fn call_raw(&self, session: Option<&str>, method: &str, params: Value, timeout: Duration) -> Result<Box<RawValue>> {
        self.call_until(session, method, params, timeout, || false)
    }
    /// The same, for something slow that is no longer wanted when `over` comes true.
    pub fn call_until(
        &self,
        session: Option<&str>,
        method: &str,
        params: Value,
        timeout: Duration,
        over: impl Fn() -> bool,
    ) -> Result<Box<RawValue>> {
        let (to, from) = mpsc::channel();
        self.ask(session, method, &params.to_string(), &to, 0);
        let end = Instant::now() + timeout;
        while !over() && Instant::now() < end {
            if let Ok(Event::Reply { body, .. }) = from.recv_timeout(timeout.min(Duration::from_millis(100))) {
                return body;
            }
        }
        Err(format!("The browser did not answer {method} in time."))
    }
    pub fn call(&self, session: Option<&str>, method: &str, params: Value, timeout: Duration) -> Result<Value> {
        if self.holds && self.bidi.is_none() && matches!(method, "Target.closeTarget" | "Target.disposeBrowserContext") {
            self.hush(&params);
        }
        serde_json::from_str(self.call_raw(session, method, params, timeout)?.get()).map_err(|e| e.to_string())
    }
    /// The reading thread holds on to the browser, so it doesn't stop by being dropped.
    pub fn stop(&self) {
        if let Some(c) = self.cdp.get() {
            c.end();
        }
        let mut child = self.child.lock().unwrap();
        if child.try_wait().is_ok_and(|s| s.is_none()) {
            // Stop the network service too, before deleting its profile.
            unsafe {
                libc::kill(-(child.id() as i32), libc::SIGKILL);
            }
            let _ = child.wait();
        }
    }
}
// One armed press per browser context. A worker can outlive its page, so refusals
// belong to the context, not to a tab or a single DevTools session.
#[derive(Default)]
struct Gates {
    downloads: HashMap<String, mpsc::Sender<Value>>,
    /// By the session that Chrome attached us with.
    targets: HashMap<String, Place>,
    /// Tabs he said no to, and whether the agent is leaving the page. Until it has left, nothing goes out from there.
    stopped: HashMap<String, bool>,
    active: HashMap<String, Option<mpsc::SyncSender<Held>>>,
    prechecked: HashSet<String>,
    fenced: HashSet<String>,
    /// Signed-out sessions of an agent: their pages send what they like, as in any browser. `drafts` overrules it.
    free: HashSet<String>,
    /// Where a button was pressed for him, until the page is another.
    pressed: HashSet<String>,
    drafts: HashSet<String>,
    undo: HashMap<String, String>,
    /// What may still go to a site to sign in there: its page, and a user name or password he saved for it.
    enter: HashMap<String, Vec<(String, zeroize::Zeroizing<String>)>>,
    tasks: HashMap<String, TaskPage>,
    blocked: HashSet<(String, String)>,
    receipts: HashMap<(String, String), Expect>,
    queries: HashSet<String>,
    graphql: HashMap<(String, String), mpsc::Sender<()>>,
    pending: HashMap<(String, String), Arc<AtomicBool>>,
    sockets: HashSet<(String, String)>,
    /// The page he has in his own hands, by its tab and its session, and when he last clicked or typed there.
    hands: HashMap<String, Instant>,
}
impl Gates {
    fn listen(&mut self, id: &str) {
        let (tx, rx) = mpsc::sync_channel(1);
        self.tasks.get_mut(id).unwrap().follow = Some(rx);
        self.active.insert(id.into(), Some(tx));
    }
    fn by_hand(&self, who: &str) -> bool {
        self.hands.get(who).is_some_and(|at| at.elapsed() < Duration::from_secs(5))
    }
}
/// Many sites ask for a list with a POST. The agent has to know that it was refused, or it takes the page for empty.
struct Refused {
    method: String,
    count: u64,
    lists: Vec<String>,
}
/// What pages report by themselves, by the last part of the address.
fn chatter(url: &str) -> bool {
    let last = url.split('?').next().unwrap_or("").trim_end_matches('/').rsplit('/').next();
    matches!(last, Some("analytics" | "telemetry" | "autosave" | "seen" | "mark-seen" | "track"))
}
/// Whether an address is of the page's own site. Many sign in at another host of theirs.
fn own_site(page: &str, url: &str) -> bool {
    use crate::workspace::parts::logins::bring::site;
    let (Ok(a), Ok(b)) = (url::Url::parse(page), url::Url::parse(url)) else { return false };
    let of = |u: &url::Url| u.host_str().map(site);
    a.origin() == b.origin() || a.scheme() == "https" && b.scheme() == "https" && of(&a).is_some() && of(&a) == of(&b)
}
/// Whether a request carries what was just entered.
fn holds(body: &str, value: &str, same: bool) -> bool {
    let escaped = serde_json::to_string(value).unwrap_or_default();
    let form: String = url::form_urlencoded::byte_serialize(value.as_bytes()).collect();
    // One or two letters are in every request. Then it has to be one to the site itself.
    if value.chars().count() < 3 { same } else { [value, escaped.trim_matches('"'), &form].iter().any(|v| body.contains(v)) }
}
// A task starts in a fresh context. Sealing it is one-way, even across scripts.
// Only a held request or a reviewed direct download can leave after that.
#[derive(Default)]
struct TaskPage {
    /// The session and number of the site's last answers.
    replies: Vec<(String, String)>,
    document: String,
    target: String,
    origin: String,
    navigation: Option<String>,
    follow: Option<mpsc::Receiver<Held>>,
    after: Option<String>,
    redirect: Option<Value>,
    file: Option<crate::session::upload::File>,
    previous: Option<String>,
    submitted: HashSet<String>,
    next: String,
    sealed: bool,
    /// The cookies from before the first private input, and those the site set since.
    jar: Option<Vec<Value>>,
    released: String,
    /// The page as it was last loaded, and whether it may be once more, now that something was sent.
    at: String,
    again: bool,
    hop: bool,
    navigate: bool,
    /// A button that should lead to a file was pressed: "", and then the address it went to.
    lead: Option<String>,
    /// What was typed into a page that may save it by itself.
    saves: Option<String>,
    read_only: bool,
    local_only: bool,
}
#[derive(Clone, Default)]
struct Place {
    context: String,
    target: String,
    /// The tab it is part of. A shared or service worker has none.
    tab: String,
    /// The first of the tabs that opened each other.
    family: String,
    worker: bool,
}
impl Gates {
    /// Keeps in mind what the site itself answered to a task's page: the page and what its scripts brought in.
    fn reply(&mut self, session: &str, p: &Value) {
        let (r, id) = (&p["response"], p["requestId"].as_str().unwrap_or_default());
        let text = r["mimeType"].as_str().is_some_and(|m| m.contains("html") || m.contains("json"));
        if text
            && matches!(p["type"].as_str(), Some("Document" | "Fetch" | "XHR"))
            && let Some(task) = self.targets.get(session).and_then(|place| self.tasks.get_mut(&place.context))
            && crate::session::origin(r["url"].as_str().unwrap_or_default()) == Some(task.origin.as_str())
        {
            if task.replies.len() == 8 {
                task.replies.remove(0);
            }
            task.replies.push((session.into(), id.into()));
        }
    }
    fn is_stopped(&self, p: &Place) -> bool {
        !self.stopped.is_empty()
            && (self.stopped.contains_key(&p.tab)
                || p.tab.is_empty() && self.targets.values().any(|o| o.context == p.context && self.stopped.contains_key(&o.tab)))
    }
    fn stop(&mut self, tab: &str) {
        let Some((family, context)) = self.targets.values().find(|p| p.tab == tab).map(|p| (p.family.clone(), p.context.clone())) else {
            return;
        };
        // A no holds for the session, also for a page it comes back to.
        self.drafts.insert(context);
        self.stopped.extend(self.targets.values().filter(|p| p.family == family && !p.tab.is_empty()).map(|p| (p.tab.clone(), false)));
    }
}
type Report = mpsc::Sender<(u16, Value)>;
struct Expect {
    tx: mpsc::Sender<u16>,
    report: Report,
    endpoint: (String, String),
}
pub struct Held {
    pub context: String,
    /// Where the button is.
    pub tab: String,
    pub headers: String,
    /// All of its headers, for the card.
    pub extra: Value,
    pub session: String,
    pub id: String,
    pub network: String,
    pub method: String,
    pub url: String,
    pub body: Option<String>,
    upload: Option<(crate::session::upload::File, Value)>,
    pub edited_form: Option<String>,
    pub mime: String,
    pub gone: Arc<AtomicBool>,
}
/// Sites ask their own server for a list with a POST too. Refused, they say that there is nothing: Gmail finds no mail.
/// A path says nothing about an unknown site. These are the big ones, by exact host, and only what is known to read:
/// what Gmail sends or files goes through `/i/s`, and a Slack message through `chat.postMessage`.
fn known_read(url: &str) -> bool {
    static READS: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"^https://(?:",
            r"mail\.google\.com/sync/u/\d+/i/(?:bv|fd)",
            r"|calendar\.google\.com/calendar/u/\d+/sync\.(?:prefetcheventrange|fetcheventrange)",
            r"|drivefrontend-pa\.clients6\.google\.com/(?:v1/[A-Za-z]+:list",
            r"|\$rpc/google\.internal\.apps\.drive\.driveway\.v1\.DriveFrontendService/(?:Search|List|Get|BatchGet)[A-Za-z]*)",
            r"|[a-z0-9-]+(?:\.enterprise)?\.slack\.com/api/(?:api\.features|api\.getFlannelHttpUrl|bots\.info|activity\.feed|emoji\.list",
            r"|client\.(?:init|boot|userBoot|counts|channels|extras|shouldReload)",
            r"|conversations\.(?:view|history|replies|info|genericInfo|members|list)|experiments\.getByUser|features\.access\.policies\.list",
            r"|files\.(?:info|list)|search\.(?:messages|files|all|modules(?:\.[a-z]+)?)|team\.info|users\.(?:info|list|prefs\.get|channelSections\.list))",
            r"|edgeapi\.slack\.com/cache/[A-Z0-9]+(?:/[A-Z0-9]+)?/(?:users|channels)/(?:info|list|search)",
            r")$"
        ))
        .unwrap()
    });
    READS.is_match(url.split('?').next().unwrap_or_default())
}
#[test]
fn a_known_site_may_ask_for_its_lists_and_nothing_else() {
    for yes in [
        "https://mail.google.com/sync/u/1/i/bv?hl=en&c=3",
        "https://calendar.google.com/calendar/u/0/sync.fetcheventrange",
        "https://acme.slack.com/api/conversations.history?_x_id=1",
        "https://drivefrontend-pa.clients6.google.com/$rpc/google.internal.apps.drive.driveway.v1.DriveFrontendService/SearchItems",
    ] {
        assert!(known_read(yes), "{yes}");
    }
    for no in [
        "https://mail.google.com/sync/u/1/i/s?hl=en",
        "https://mail.google.com.evil.example/sync/u/1/i/bv",
        "https://evil.example/https://mail.google.com/sync/u/1/i/bv",
        "http://mail.google.com/sync/u/1/i/bv",
        "https://mail.google.com/sync/u/1/i/bv/../s",
        "https://calendar.google.com/calendar/u/0/sync.sync",
        "https://acme.slack.com/api/chat.postMessage",
        "https://acme.slack.com/api/conversations.mark",
        "https://slack.com.evil.example/api/users.list",
        "https://drivefrontend-pa.clients6.google.com/$rpc/google.internal.apps.drive.driveway.v1.DriveFrontendService/DeleteItems",
    ] {
        assert!(!known_read(no), "{no}");
    }
}
fn read_query(url: &str, body: &str) -> bool {
    if known_read(url) {
        return true;
    }
    if !url.split('?').next().unwrap_or("").trim_end_matches('/').ends_with("/graphql") {
        return false;
    }
    // A JSON map loses duplicate keys. The server might use the other query.
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Query {
        query: String,
        #[serde(rename = "variables")]
        _variables: Option<Value>,
        #[serde(rename = "operationName")]
        _name: Option<String>,
    }
    let Ok(q) = serde_json::from_str::<Query>(body) else { return false };
    let q = q.query.trim_start();
    (q.starts_with('{') || q.starts_with("query ") || q.starts_with("query{") || q.starts_with("query("))
        && !q.contains("mutation")
        && !q.contains("subscription")
}
fn overrides(r: &Value) -> bool {
    r["headers"].as_object().is_some_and(|m| {
        m.keys().any(|k| k.to_ascii_lowercase().contains("method") && !k.eq_ignore_ascii_case("access-control-request-method"))
    })
}
fn plain_read(r: &Value) -> bool {
    matches!(r["method"].as_str(), Some("GET" | "HEAD" | "OPTIONS")) && r["hasPostData"] != true && !overrides(r)
}
fn endpoint(method: &str, url: &str) -> String {
    format!("{} {}", method, url.split('?').next().unwrap_or(""))
}

impl Browser {
    // Chrome can overwrite even "uniquified" names. Only a completed GUID from
    // this exact frame and URL leaves quarantine. Never open the file.
    pub fn download(&self, tab: &crate::session::Tab, url: &str, over: impl Fn() -> bool) -> Result<Value> {
        use crate::session::SOON;
        let dir = paths::state().join("downloads");
        paths::private_dir(&dir)?;
        let temp = paths::TempDir(dir.join(paths::random()));
        paths::private_dir(&temp.0)?;
        let (tx, rx) = mpsc::channel();
        let context = {
            let mut g = self.gates.lock().unwrap();
            let id = g.targets.values().find(|p| p.target == tab.target).ok_or("No Chrome page.")?.context.clone();
            if g.downloads.contains_key(&id) {
                return Err("Wait for the previous download in this session.".into());
            }
            if let Some(task) = g.tasks.get_mut(&id) {
                task.document = url.into();
            }
            // He said yes to this one, whatever he refused on the page before.
            g.stopped.entry(tab.target.clone()).and_modify(|leaving| *leaving = true);
            g.downloads.insert(id.clone(), tx);
            id
        };
        let result = (|| {
            self.call(
                None,
                "Browser.setDownloadBehavior",
                json!({"browserContextId":context,"behavior":"allowAndName","downloadPath":temp.0,"eventsEnabled":true}),
                SOON,
            )?;
            if over() || asks::paused() || asks::blocked(url) {
                return Err("Download blocked.".into());
            }
            let nav = self.call_until(Some(&tab.session), "Page.navigate", json!({"url":url}), SOON, &over)?;
            let nav: Value = serde_json::from_str(nav.get()).map_err(|e| e.to_string())?;
            if self.bidi.is_some() {
                return self.fox_file(&temp.0, &nav, url, &rx, over);
            }
            if nav["isDownload"] != true {
                return Err("No file. The link opened a page.".into());
            }
            let end = Instant::now() + Duration::from_secs(60);
            let mut file = None;
            while !over() && self.alive() && Instant::now() < end {
                let Ok(p) = rx.recv_timeout(Duration::from_millis(100)) else { continue };
                let Some(guid) = p["guid"].as_str() else { continue };
                if p["frameId"] == tab.target && p["url"] == url && file.is_none() {
                    file = Some((paths::safe_name(guid)?.to_string(), p["suggestedFilename"].clone()));
                }
                let Some((id, name)) = &file else { continue };
                if guid != id {
                    continue;
                }
                if p["state"] == "canceled" {
                    break;
                }
                if p["state"] == "completed" {
                    let from = temp.0.join(id);
                    let meta = from.symlink_metadata().map_err(|e| e.to_string())?;
                    if !meta.is_file() || p["receivedBytes"].as_f64() != Some(meta.len() as f64) {
                        break;
                    }
                    let path = dir.join(id);
                    std::fs::rename(from, &path).map_err(|e| e.to_string())?;
                    return Ok(json!({"source":url,"name":name,"bytes":meta.len(),"path":path}));
                }
            }
            if let Some((guid, _)) = file {
                self.tell(None, "Browser.cancelDownload", json!({"browserContextId":context,"guid":guid}));
            }
            Err("Download interrupted or incomplete. No file released.".into())
        })();
        let _ = self.call(
            None,
            "Browser.setDownloadBehavior",
            json!({"browserContextId":context,"behavior":"deny","eventsEnabled":true}),
            SOON,
        );
        let mut g = self.gates.lock().unwrap();
        if let Some(task) = g.tasks.get_mut(&context) {
            task.document.clear();
        }
        g.downloads.remove(&context);
        result
    }

    fn watch(&self, parent: Option<&str>, p: &Value) {
        // A frame can be announced when it runs already. So is a page that we attach to ourselves, but not by another page.
        if p["waitingForDebugger"] != true && parent.is_none() && !self.catching.load(Relaxed) {
            return;
        }
        let Some(s) = p["sessionId"].as_str() else { return };
        let resume = || self.tell(Some(s), "Runtime.runIfWaitingForDebugger", json!({}));
        let info = &p["targetInfo"];
        let text = |k: &str| info[k].as_str().unwrap_or_default().to_string();
        // Blood has one switch for all who look at a page. For our own tabs the session has it, for those a page opens nobody has.
        if self.holds || !info["openerId"].is_null() {
            self.tell(Some(s), "Fetch.enable", json!({}));
        }
        if !self.holds {
            return resume();
        }
        let mut place = Place {
            context: text("browserContextId"),
            target: text("targetId"),
            worker: text("type").ends_with("worker"),
            ..Place::default()
        };
        let mut g = self.gates.lock().unwrap();
        if let Some(parent) = parent.and_then(|s| g.targets.get(s)) {
            (place.tab, place.family) = (parent.tab.clone(), parent.family.clone());
            if place.context.is_empty() {
                place.context = parent.context.clone()
            }
        } else if !place.worker {
            place.tab = place.target.clone();
            let opener = g.targets.values().find(|o| Some(o.target.as_str()) == info["openerId"].as_str());
            place.family = opener.map_or(&place.target, |o| &o.family).clone();
            if opener.is_some_and(|o| g.stopped.contains_key(&o.tab)) {
                g.stopped.insert(place.tab.clone(), false);
            }
        }
        self.tell(Some(s), "Network.enable", json!({"maxPostDataSize":131072}));
        // Neither can be held or fenced, and a browser nobody looks at needs neither.
        let without = "for(const k of ['WebTransport','RTCPeerConnection','webkitRTCPeerConnection'])\
            Object.defineProperty(globalThis,k,{value:undefined,configurable:false,writable:false})";
        if place.worker {
            self.tell(Some(s), "Runtime.evaluate", json!({"expression":without}));
        } else {
            self.tell(Some(s), "Page.enable", json!({}));
            self.tell(Some(s), "Page.addScriptToEvaluateOnNewDocument", json!({"source":without,"runImmediately":true}));
            if place.tab == place.target {
                calm::hide(self, s)
            }
        }
        // An embedded page of another site and a worker run apart from the page, and are only announced there.
        let within = json!({"autoAttach":true,"waitForDebuggerOnStart":true,"flatten":true,"filter":[{"type":"iframe"},{"type":"worker"}]});
        self.tell(Some(s), "Target.setAutoAttach", within);
        if g.fenced.contains(&place.context) || self.cdp.get().is_some() {
            self.sockets(s, false);
        }
        g.targets.insert(s.into(), place);
        drop(g);
        resume()
    }
    /// Chrome can't hold a socket for a question as it does a request. So a press opens none before he has said yes.
    fn sockets(&self, s: &str, open: bool) {
        let rules: &[&str] = if open { &[] } else { &["ws://*:*", "wss://*:*"] };
        let rules: Vec<_> =
            rules.iter().map(|u| json!({"urlPattern":u,"latency":0,"downloadThroughput":-1,"uploadThroughput":-1})).collect();
        self.tell(Some(s), "Network.emulateNetworkConditionsByRule", json!({"offline":!open,"matchedNetworkConditions":rules}));
    }
    fn fence(&self, g: &mut Gates, context: &str, up: bool) {
        if !up && (g.tasks.contains_key(context) || g.targets.values().any(|p| p.context == context && g.stopped.contains_key(&p.tab))) {
            return;
        }
        if if up { g.fenced.insert(context.into()) } else { g.fenced.remove(context) } {
            g.targets.iter().filter(|(_, p)| p.context == context).for_each(|(s, _)| self.sockets(s, !up));
        }
    }
    fn intercept(&self, s: &str, p: &Value) -> bool {
        let mut gates = self.gates.lock().unwrap();
        let Some(place) = gates.targets.get(s).cloned() else { return false };
        let context = place.context.clone();
        if asks::paused() || asks::blocked(p["request"]["url"].as_str().unwrap_or_default()) {
            self.tell(Some(s), "Fetch.failRequest", json!({"requestId":p["requestId"],"errorReason":"Aborted"}));
            return true;
        }
        // His click belongs to this tab and what it opens, never to an unattributed shared or service worker.
        if gates.by_hand(&place.tab) || gates.by_hand(&place.family) {
            self.tell(Some(s), "Fetch.continueRequest", json!({"requestId":p["requestId"]}));
            return true;
        }
        let r = &p["request"];
        let method = r["method"].as_str().unwrap_or_default();
        let url = r["url"].as_str().unwrap_or_default();
        let id = p["requestId"].as_str().unwrap_or_default();
        let pass = || self.tell(Some(s), "Fetch.continueRequest", json!({"requestId":id}));
        let key = (context.clone(), endpoint(method, url));
        let body = r["postData"].as_str();
        let active = gates.active.contains_key(&context);
        let kind = p["resourceType"].as_str().unwrap_or_default();
        let whole = kind == "Document" && p["frameId"] == place.tab.as_str();
        if (!active || self.cdp.get().is_some()) && gates.is_stopped(&place) && !(whole && gates.stopped.get(&place.tab) == Some(&true)) {
            self.tell(Some(s), "Fetch.failRequest", json!({"requestId":id,"errorReason":"Aborted"}));
            return true;
        }
        // While he reads, a page may load what it runs on. "Other" is the script of a worker, or the page's icon.
        let icon = kind == "Other" && r["headers"]["Accept"].as_str().is_some_and(|a| a.starts_with("image/"));
        let runs = matches!(kind, "Script" | "Stylesheet" | "Font") || kind == "Other" && !icon;
        if let Some(link) = self.cdp.get() {
            if link.handled(self, &mut gates, &place, s, p) {
                return true;
            }
        } else if let Some(tab) = gates.undo.get(&context) {
            if !active || tab != &place.target || p["frameId"] != *tab || !whole && !matches!(kind, "Fetch" | "XHR") {
                self.tell(Some(s), "Fetch.failRequest", json!({"requestId":id,"errorReason":"Aborted"}));
                return true;
            }
        } else if let Some(task) = gates.tasks.get_mut(&context) {
            let top = kind == "Document" && p["frameId"] == task.target && place.target == task.target;
            let same = crate::session::origin(url) == Some(task.origin.as_str());
            if task.local_only && !same {
                self.tell(Some(s), "Fetch.failRequest", json!({"requestId":id,"errorReason":"Aborted"}));
                return true;
            }
            if top && method == "GET" && task.lead.as_deref() == Some("") {
                task.lead = Some(url.into());
                self.tell(Some(s), "Fetch.failRequest", json!({"requestId":id,"errorReason":"Aborted"}));
                return true;
            }
            // Where the site leads after a request he released. The address is the site's own, and what the page wrote stays behind.
            // Or the page as it was, once more.
            let led = p["redirectedRequestId"].is_string() && p["networkId"] == task.released && (top || matches!(kind, "Fetch" | "XHR"));
            let anew = top && url == task.at && task.again;
            if same
                && method == "GET"
                && task.sealed
                && (led || anew)
                && let Some(jar) = &task.jar
            {
                task.again &= !anew;
                if top {
                    task.at = url.into();
                }
                let headers = jar::headers(&r["headers"], jar, &task.origin, url);
                self.tell(Some(s), "Fetch.continueRequest", json!({"requestId":id,"headers":headers}));
                return true;
            }
            let direct = top && method == "GET" && url == task.document;
            let move_page = top
                && method == "GET"
                && !task.sealed
                && (p["redirectedRequestId"].is_string() || (!task.read_only && task.navigation.take().as_deref() == Some(url)));
            if move_page && !same {
                // Refuse the hop before it leaves. A new read will check site
                // access and won't carry a login, opener, referrer or window.name.
                task.next = url.into();
                self.tell(Some(s), "Fetch.failRequest", json!({"requestId":id,"errorReason":"Aborted"}));
                return true;
            }
            // Refusing background requests is safe even if a site uses the
            // path for something else. Never use a path to authorize a write.
            let background = !top && chatter(url);
            let reads = !task.sealed
                && (!task.navigate || move_page)
                && !background
                && if method == "POST" {
                    !task.read_only && same && matches!(kind, "Fetch" | "XHR") && !overrides(r) && read_query(url, body.unwrap_or_default())
                } else {
                    plain_read(r) && (method != "GET" || move_page || !matches!(kind, "Document" | "Other"))
                };
            if direct || reads {
                if direct {
                    task.document.clear();
                }
                if top {
                    task.at = url.into();
                }
                match &task.jar {
                    // A file he said yes to. What the page wrote into its cookies stays behind.
                    Some(jar) if task.sealed => {
                        let headers = jar::headers(&r["headers"], jar, &task.origin, url);
                        self.tell(Some(s), "Fetch.continueRequest", json!({"requestId":id,"headers":headers}))
                    }
                    _ => pass(),
                }
                return true;
            }
            // Only what holds the new value is a save. Counting visitors and the like goes on being refused.
            let other = task.saves.as_ref().is_some_and(|v| top || method == "GET" || !holds(body.unwrap_or_default(), v, same));
            let again = other || task.previous.as_ref() == Some(&key.1);
            if !active || again || !(top || matches!(kind, "Fetch" | "XHR") && (!background || task.saves.is_some())) {
                if !active && !task.sealed && place.target == place.tab {
                    self.held_back(&place.tab, p, &task.origin);
                }
                self.tell(Some(s), "Fetch.failRequest", json!({"requestId":id,"errorReason":"Aborted"}));
                return true;
            }
        } else {
            if method == "GET" && whole && !active {
                gates.pressed.remove(&context);
                self.fence(&mut gates, &context, false);
            }
            if !active
                && gates.free.contains(&context)
                && !gates.drafts.contains(&context)
                && !gates.fenced.contains(&context)
                && (method == "PATCH" || !gates.pressed.contains(&context))
                && !gates.blocked.contains(&key)
            {
                pass();
                return true;
            }
            if self.bidi.is_none() && method == "POST" && !overrides(r) && read_query(url, body.unwrap_or_default()) {
                if active {
                    gates.queries.insert(context);
                }
                pass();
                return true;
            }
            // He saved it so that agents sign in with it. This one request, to the site it is for, needs no second yes.
            if !active
                && method == "POST"
                && matches!(kind, "Document" | "Fetch" | "XHR")
                && let Some(all) = gates.enter.get_mut(&context)
                && let before = all.len()
                && let () = all.retain(|(page, v)| !(own_site(page, url) && holds(body.unwrap_or_default(), v, false)))
                && all.len() < before
            {
                pass();
                return true;
            }
            let free = !active || gates.prechecked.contains(&context) || runs;
            if plain_read(r) && (method == "OPTIONS" || free && !gates.blocked.contains(&key)) {
                pass();
                return true;
            }
        }
        // A picture is seldom what a press is for, so it is no question. It could still carry a message, so it doesn't go either.
        if icon || matches!(kind, "Image" | "Media") {
            self.tell(Some(s), "Fetch.failRequest", json!({"requestId":id,"errorReason":"Aborted"}));
            return true;
        }
        if let Some(tx) = gates.active.get_mut(&context).and_then(Option::take) {
            // A second request (including redirects) cannot ride on the first yes.
            let network = p["networkId"].as_str().unwrap_or_default().to_string();
            let mime = r["headers"]
                .as_object()
                .and_then(|h| h.iter().find(|(k, _)| k.eq_ignore_ascii_case("content-type")))
                .and_then(|(_, v)| v.as_str())
                .unwrap_or_default()
                .to_string();
            let body = body.filter(|v| v.len() <= 65536).map(String::from).or_else(|| (r["hasPostData"] != true).then(String::new));
            let upload = if whole && method == "POST" && mime.starts_with("multipart/form-data") {
                gates.tasks.get_mut(&context).and_then(|t| t.file.take()).map(|file| (file, r["postDataEntries"].clone()))
            } else {
                None
            };
            let gone = Arc::default();
            let held = Held {
                context: context.clone(),
                tab: place.tab.clone(),
                headers: paths::key(&r["headers"].to_string()),
                extra: r["headers"].clone(),
                session: s.into(),
                id: id.into(),
                network: network.clone(),
                method: method.into(),
                url: url.into(),
                body,
                upload,
                edited_form: None,
                mime,
                gone: Arc::clone(&gone),
            };
            gates.blocked.insert(key);
            if tx.try_send(held).is_ok() {
                gates.pending.insert((s.into(), network), gone);
                return true;
            }
        }
        gates.blocked.insert((context, endpoint(method, url)));
        self.tell(Some(s), "Fetch.failRequest", json!({"requestId":id,"errorReason":"Aborted"}));
        true
    }
    fn lost(&self, s: &str, network: Option<&str>) {
        self.pending.remove(s, network);
        let mut g = self.gates.lock().unwrap();
        if network.is_none() {
            if let Some(Place { context, target, tab, .. }) = g.targets.remove(s) {
                if target == tab {
                    g.stopped.remove(&tab);
                }
                if !g.targets.values().any(|p| p.context == context) {
                    g.blocked.retain(|(c, _)| c != &context);
                    g.fenced.remove(&context);
                    g.drafts.remove(&context);
                    g.pressed.remove(&context);
                    g.undo.remove(&context);
                    g.enter.remove(&context);
                    g.tasks.remove(&context);
                    g.active.remove(&context);
                }
            }
            g.sockets.retain(|(session, _)| session != s);
            asks::moved();
        }
        g.graphql.retain(|(session, n), _| session != s || network.is_some_and(|id| id != n));
        g.receipts.retain(|(session, n), _| session != s || network.is_some_and(|id| id != n));
        for (_, gone) in g.pending.extract_if(|(session, n), _| session == s && network.is_none_or(|id| n == id)) {
            gone.store(true, Relaxed);
            crate::workspace::parts::asks::moved();
        }
    }
    pub fn draft(&self, target: &str) -> Result<()> {
        let mut g = self.gates.lock().unwrap();
        let id = g.targets.values().find(|p| p.target == target).ok_or("The page closed.")?.context.clone();
        if g.active.contains_key(&id) || asks::paused() {
            return Err("Wait for the current action to finish.".into());
        }
        g.drafts.insert(id);
        Ok(())
    }
    pub fn upload(&self, target: &str, file: crate::session::upload::File) -> Result<()> {
        let mut g = self.gates.lock().unwrap();
        let id = g.targets.values().find(|p| p.target == target).ok_or("The page closed.")?.context.clone();
        if g.active.contains_key(&id) {
            return Err("Another request is waiting.".into());
        }
        let task = g.tasks.get_mut(&id).filter(|t| t.target == target && t.sealed).ok_or("Choose a file again.")?;
        task.file = Some(file);
        g.listen(&id);
        Ok(())
    }
    /// Chrome releases paused requests at teardown. Stop scripts and drain refusals before closing even a single tab.
    /// Don't navigate away: that fires fetchLater.
    fn hush(&self, closing: &Value) {
        let pages: Vec<String> = {
            let g = self.gates.lock().unwrap();
            let closing = |p: &Place| !p.worker && (closing["targetId"] == p.tab || closing["browserContextId"] == p.context);
            g.targets.iter().filter(|(_, p)| closing(p)).map(|(s, _)| s.clone()).collect()
        };
        for s in &pages {
            let soon = Duration::from_secs(2);
            let _ = self.call_raw(Some(s), "Emulation.setScriptExecutionDisabled", json!({"value":true}), soon);
            let _ = self.call_raw(Some(s), "Page.setWebLifecycleState", json!({"state":"frozen"}), soon);
        }
        // The renderer can answer before Chrome has finished failing a keepalive request.
        let until = Instant::now() + Duration::from_millis(250);
        while Instant::now() < until && self.pending.requests.lock().unwrap().keys().any(|(s, _)| pages.contains(s)) {
            thread::sleep(Duration::from_millis(5));
        }
    }
    fn jar(&self, context: &str) -> Result<Vec<Value>> {
        let mut v = self.call(None, "Storage.getCookies", json!({"browserContextId":context}), crate::session::SOON)?;
        serde_json::from_value(v["cookies"].take()).map_err(|e| e.to_string())
    }
    pub fn task(&self, target: &str, address: &str, read_only: bool) -> Result<String> {
        self.page_access(target, address, read_only, false)
    }
    pub fn page_access(&self, target: &str, address: &str, read_only: bool, local_only: bool) -> Result<String> {
        let mut g = self.gates.lock().unwrap();
        let id = g.targets.values().find(|p| p.target == target).ok_or("The page closed.")?.context.clone();
        if address == "navigate" {
            let task = g.tasks.get_mut(&id).filter(|t| t.target == target).ok_or("Read a fresh page.")?;
            task.navigate = true;
            return Ok(String::new());
        }
        if address == "lead" || address.starts_with("save:") {
            let task = g.tasks.get_mut(&id).filter(|t| t.target == target && !t.read_only).ok_or("Read a fresh page.")?;
            if let Some(value) = address.strip_prefix("save:") {
                task.saves = Some(value.into());
                task.previous = None;
                g.listen(&id);
            } else {
                task.lead = Some(String::new());
            }
            return Ok(String::new());
        }
        if address == "unsave" {
            let held = g.tasks.get_mut(&id).and_then(|t| {
                t.saves = None;
                t.follow.take()
            });
            g.active.remove(&id);
            if let Some(h) = held.and_then(|rx| rx.try_recv().ok()) {
                g.pending.remove(&(h.session.clone(), h.network.clone()));
                self.tell(Some(&h.session), "Fetch.failRequest", json!({"requestId":h.id,"errorReason":"Aborted"}));
            }
            return Ok(String::new());
        }
        if address == "led" || address == "unlead" {
            let task = g.tasks.get_mut(&id).ok_or("Read a fresh page.")?;
            let led = task.lead.clone().unwrap_or_default();
            if !led.is_empty() || address == "unlead" {
                task.lead = None;
            }
            return Ok(led);
        }
        if address == "redirect" || address == "follow" {
            let end = std::time::Instant::now() + Duration::from_secs(3);
            while g.tasks.get(&id).is_some_and(|t| t.hop) && std::time::Instant::now() < end {
                drop(g);
                std::thread::sleep(Duration::from_millis(10));
                g = self.gates.lock().unwrap();
            }
            if let Some(task) = g.tasks.get_mut(&id) {
                task.hop = false;
            }
        }
        if address == "follow" {
            let task = g.tasks.get_mut(&id).ok_or("Read a fresh page.")?;
            task.after = None;
            return Ok(task.follow.is_some().to_string());
        }
        if address == "redirect" {
            let task = g.tasks.get_mut(&id).filter(|t| t.target == target).ok_or("Read a fresh page.")?;
            return Ok(task.redirect.take().unwrap_or_default().to_string());
        }
        if address == "check" {
            let task = g.tasks.get_mut(&id).filter(|t| t.target == target).ok_or("Read a fresh page.")?;
            return Ok(std::mem::take(&mut task.next));
        }
        if address.is_empty() != g.tasks.contains_key(&id) {
            return Err("Use a fresh task page.".into());
        }
        self.fence(&mut g, &id, true);
        if let Some(task) = g.tasks.get_mut(&id) {
            task.sealed = true;
            if task.jar.is_none() {
                drop(g);
                let jar = self.jar(&id)?;
                self.gates.lock().unwrap().tasks.get_mut(&id).ok_or("The page closed.")?.jar = Some(jar);
            }
        } else {
            let origin = crate::session::origin(address).ok_or("Give a web address.")?;
            g.tasks.insert(
                id,
                TaskPage {
                    document: address.into(),
                    target: target.into(),
                    origin: origin.into(),
                    read_only,
                    local_only,
                    ..Default::default()
                },
            );
        }
        Ok(String::new())
    }
    pub fn task_site(&self, target: &str) -> Option<String> {
        self.gates.lock().unwrap().tasks.values().find(|t| t.target == target).map(|t| t.origin.clone())
    }
    /// The last texts the site of a task's page gave it, as they came. Chrome doesn't say while it holds the request of a click.
    pub fn replies(&self, target: &str) -> Vec<String> {
        let all = self.gates.lock().unwrap().tasks.values().find(|t| t.target == target).map(|t| t.replies.clone()).unwrap_or_default();
        all.iter()
            .filter_map(|(s, id)| self.call(Some(s), "Network.getResponseBody", json!({"requestId":id}), Duration::from_secs(1)).ok())
            .filter_map(|v| {
                let body = v["body"].as_str()?;
                if v["base64Encoded"] != true {
                    return Some(body.into());
                }
                crate::script::decode(body).ok().map(|b| String::from_utf8_lossy(&b).into_owned())
            })
            .collect()
    }
    /// The site gave the form back: he may be asked about it once more.
    pub fn returned(&self, target: &str) {
        if let Some(task) = self.gates.lock().unwrap().tasks.values_mut().find(|t| t.target == target) {
            task.submitted.clear();
            task.previous = None;
        }
    }
    pub fn begin(&self, context: &str, free: bool) {
        let mut g = self.gates.lock().unwrap();
        if free {
            g.free.insert(context.into())
        } else {
            g.free.remove(context)
        };
        if !g.active.contains_key(context) && !g.tasks.contains_key(context) {
            self.fence(&mut g, context, false);
        }
    }
    /// The session is signed in, or may only read: from here on it sends nothing without a yes.
    pub fn strict(&self, target: &str) {
        let mut g = self.gates.lock().unwrap();
        if let Some(context) = g.targets.values().find(|p| p.target == target).map(|p| p.context.clone()) {
            g.drafts.insert(context);
        }
    }
    /// One request that carries `value` may go to the site of `page`, to sign in there.
    pub fn enter(&self, target: &str, page: &str, value: &str) {
        let mut g = self.gates.lock().unwrap();
        // Something short is in many requests by chance.
        if value.chars().count() > 4
            && let Some(context) = g.targets.values().find(|p| p.target == target).map(|p| p.context.clone())
        {
            let all = g.enter.entry(context).or_default();
            all.retain(|(_, v)| v.as_str() != value);
            all.push((page.into(), value.to_owned().into()));
        }
    }
    /// The agent goes elsewhere with this tab, after a no too.
    pub fn leave(&self, target: &str) {
        let mut g = self.gates.lock().unwrap();
        if let Some(id) = g.targets.values().find(|p| p.target == target).map(|p| p.context.clone()) {
            g.undo.remove(&id);
        }
        g.stopped.entry(target.into()).and_modify(|leaving| *leaving = true);
    }
    pub fn has_page(&self, target: &str) -> bool {
        self.gates.lock().unwrap().targets.values().any(|p| p.target == target)
    }
    /// Whether a press there could speak through a socket that is open: a page reaches the workers, frames and other tabs of its session.
    pub fn has_socket(&self, target: &str) -> bool {
        let g = self.gates.lock().unwrap();
        let Some(here) = g.targets.values().find(|p| p.target == target) else { return false };
        g.sockets.iter().any(|(s, _)| g.targets.get(s).is_some_and(|p| p.context == here.context))
    }
    /// Dispatch input here: waiting for the JS click to settle would deadlock
    /// on a form navigation, which cannot finish until we answer Fetch.
    pub fn press(&self, session: &str, target: &str, at: &Value, legacy: bool, world: Option<&Value>) -> Result<Option<Held>> {
        let (tx, rx) = mpsc::sync_channel(1);
        let (context, local, link) = {
            let mut g = self.gates.lock().unwrap();
            let page = g.targets.values().find(|p| p.target == target).ok_or("This page cannot hold requests. Nothing was pressed.")?;
            let context = page.context.clone();
            if at["follow"] == true {
                let pending = g.tasks.get_mut(&context).and_then(|task| task.follow.take()).ok_or("No follow-up request.")?;
                drop(g);
                // A page that saves by itself waits a moment for the next letter.
                let next = self.receive(context.clone(), target, pending, true, at["saves"] == true)?;
                if let Some(task) = self.gates.lock().unwrap().tasks.get_mut(&context) {
                    task.saves = None;
                }
                return match next {
                    Some(h) if h.method == "GET" && h.extra.get("Upgrade-Insecure-Requests").is_some() => self.onward(target, h),
                    next => Ok(next),
                };
            }
            if g.active.contains_key(&context) {
                return Err("Another press is waiting in this session.".into());
            }
            if legacy {
                g.prechecked.insert(context.clone());
            } else {
                self.fence(&mut g, &context, true);
            }
            if let Some(task) = g.tasks.get_mut(&context) {
                task.previous = None;
                task.redirect = None;
            }
            g.queries.remove(&context);
            g.pressed.insert(context.clone());
            g.active.insert(context.clone(), Some(tx));
            let task = g.tasks.get(&context);
            let local = at["local"] == true && task.is_some();
            // A link on a page that is closed always comes to the gate, on a busy machine a little later.
            let link = at["link"].is_string() && task.is_some_and(|t| t.sealed);
            (context, local, link)
        };
        let mouse = |kind: &str| json!({"type":kind,"x":at["x"],"y":at["y"],"button":"left","clickCount":1,"buttons":if kind=="mousePressed"{1}else{0}});
        // Hover can replace the button, open a menu or even send a request.
        // Keep it behind the same gate as the press. Check the original node
        // in its isolated world *after* Chrome has dispatched the move.
        let timeout = Duration::from_secs(3);
        let check = r#"function({steps,x,y,before,hidden}) {
            if (!this.isConnected || (!steps[0]?.ref && bl.one(steps) !== this)) return false;
            // What comes back from Firefox has another order, and null for what isn't there.
            const flat = o => JSON.stringify(Object.entries(o).filter(([, v]) => v != null).sort(([a], [b]) => a < b ? -1 : 1));
            if (before && flat(bl.facts(this)) !== flat(JSON.parse(before))) return false;
            const now = bl.aim.call(this,true,false);
            return now.x === x && now.y === y && now.hidden === hidden;
        }"#;
        // Chrome won't deliver a hover on a hidden opener until mouse
        // down. Send no move in that case, and still check the target.
        let hovered = at["hidden"] == true || self.call(Some(session), "Input.dispatchMouseEvent", mouse("mouseMoved"), timeout).is_ok();
        let (method, args) = match world {
            Some(id) => ("Runtime.evaluate", json!({"contextId":id,"expression":"checkShow()","returnByValue":true})),
            None => (
                "Runtime.callFunctionOn",
                json!({"objectId":at["pinned"],"functionDeclaration":check,"arguments":[{"value":at}],"returnByValue":true}),
            ),
        };
        if !hovered || !self.call(Some(session), method, args, timeout).is_ok_and(|r| r["result"]["value"] == true) {
            let mut g = self.gates.lock().unwrap();
            g.active.remove(&context);
            g.prechecked.remove(&context);
            g.queries.remove(&context);
            g.stop(target);
            if let Ok(h) = rx.try_recv() {
                g.pending.remove(&(h.session.clone(), h.network));
                self.tell(Some(&h.session), "Fetch.failRequest", json!({"requestId":h.id,"errorReason":"Aborted"}));
            }
            return Err("The page changed. Nothing was pressed. Open it again to continue.".into());
        }
        for kind in ["mousePressed", "mouseReleased"] {
            self.tell(Some(session), "Input.dispatchMouseEvent", mouse(kind));
        }
        let mut held = self.receive(context, target, rx, local, legacy || link)?;
        if let Some(h) = &mut held
            && let Some((file, entries)) = h.upload.take()
        {
            h.body = file.manifest(&h.url, &h.mime, &entries);
        }
        if let Some(h) = &held
            && let Some(task) = self.gates.lock().unwrap().tasks.get_mut(&h.context)
        {
            task.after = Some(h.network.clone());
        }
        Ok(held)
    }
    /// The page goes on by itself after what he released. An address that the site named in its answer is opened:
    /// "thank you" pages are reached so. One that the page made up may hold what was typed, so he is asked.
    fn onward(&self, target: &str, h: Held) -> Result<Option<Held>> {
        // Chrome doesn't show the answer while it holds the page, so that is let go first.
        self.tell(Some(&h.session), "Fetch.failRequest", json!({"requestId":h.id,"errorReason":"Aborted"}));
        let site = self.task_site(target).unwrap_or_default();
        let named = h.url.strip_prefix(&site).filter(|p| p.starts_with('/')).is_some_and(|path| {
            self.replies(target).last().is_some_and(|r| {
                let r = r.replace("\\/", "/");
                r.contains(&format!("{path}\"")) || r.contains(&format!("{path}'"))
            })
        });
        let (tx, rx) = mpsc::sync_channel(1);
        let named = {
            let mut g = self.gates.lock().unwrap();
            g.pending.remove(&(h.session.clone(), h.network.clone()));
            g.blocked.remove(&(h.context.clone(), endpoint(&h.method, &h.url)));
            g.active.remove(&h.context);
            let task = g.tasks.get_mut(&h.context).ok_or("Read a fresh page.")?;
            let named = named || task.redirect.as_ref().is_some_and(|r| r["ok"] == true && r["to"] == h.url);
            if named {
                (task.at, task.again) = (h.url.clone(), true);
                task.navigation = Some(h.url.clone());
            } else {
                task.previous = None;
                g.active.insert(h.context.clone(), Some(tx));
            }
            named
        };
        self.moving.lock().unwrap().entry(target.into()).or_default();
        self.tell(Some(&h.session), "Page.navigate", json!({"url":h.url}));
        if named { Ok(None) } else { self.receive(h.context, target, rx, false, false) }
    }
    fn receive(&self, context: String, target: &str, rx: mpsc::Receiver<Held>, local: bool, legacy: bool) -> Result<Option<Held>> {
        // A local task click may turn out to submit. If it doesn't, return the
        // new outline promptly. Later requests still hit the closed gate.
        let mut got = rx.recv_timeout(if local {
            Duration::from_millis(if legacy { 1200 } else { 200 })
        } else if legacy {
            Duration::from_millis(600)
        } else {
            Duration::from_secs(3)
        });
        if got.is_err() {
            let mut g = self.gates.lock().unwrap();
            if let Ok(h) = rx.try_recv() {
                got = Ok(h);
            } else {
                g.active.remove(&context);
                g.prechecked.remove(&context);
                if g.queries.remove(&context) || legacy || local {
                    return Ok(None);
                }
            }
        }
        let h = Held {
            tab: target.into(),
            ..got.map_err(|_| "The button was pressed but no request was held. Check the page before trying again.")?
        };
        let stale =
            self.gates.lock().unwrap().tasks.get(&h.context).is_some_and(|task| task.submitted.contains(&endpoint(&h.method, &h.url)));
        if stale {
            self.finish(&h, None)?;
            return Err("That form was already sent. Read the next page before continuing.".into());
        }
        Ok(Some(h))
    }
    pub fn finish(&self, h: &Held, receipt: Option<(mpsc::Sender<u16>, Report)>) -> Result<()> {
        let sealed = |g: &Gates| g.tasks.get(&h.context).is_some_and(|t| t.jar.is_some());
        let jar = if receipt.is_none() && !sealed(&self.gates.lock().unwrap()) { self.jar(&h.context).ok() } else { None };
        let mut g = self.gates.lock().unwrap();
        g.active.remove(&h.context);
        g.prechecked.remove(&h.context);
        g.pending.remove(&(h.session.clone(), h.network.clone()));
        let fence = asks::DISPATCH.lock().unwrap();
        if receipt.is_none() || h.gone.load(Relaxed) || asks::paused() || asks::blocked(&h.url) {
            // Includes a press discarded for editing. A replacement draft is private.
            if let Some(task) = g.tasks.get_mut(&h.context) {
                task.sealed = true;
                if task.jar.is_none() {
                    task.jar = jar;
                }
            }
            g.stop(&h.tab);
            self.tell(Some(&h.session), "Fetch.failRequest", json!({"requestId":h.id,"errorReason":"Aborted"}));
            return if receipt.is_some() { Err("The request expired. Check the page.".into()) } else { Ok(()) };
        }
        g.stopped.remove(&h.tab);
        // Until a response arrives, a page retry could send a second copy.
        let (tx, report) = receipt.unwrap();
        let graph = (g.tasks.contains_key(&h.context)
            && h.method == "POST"
            && h.url.split('?').next().is_some_and(|url| url.trim_end_matches('/').ends_with("/graphql")))
        .then(|| {
            let (tx, rx) = mpsc::channel();
            g.graphql.insert((h.session.clone(), h.network.clone()), tx);
            rx
        });
        g.receipts.insert(
            (h.session.clone(), h.network.clone()),
            Expect { tx, report, endpoint: (h.context.clone(), endpoint(&h.method, &h.url)) },
        );
        let mut release = json!({"requestId":h.id});
        // Chrome adds cookies after the Fetch pause. A page that saw private
        // input must not smuggle it into an otherwise innocent approved write.
        if let Some(task) = g.tasks.get_mut(&h.context) {
            task.released = h.network.clone();
            task.again = true;
            if let Some(jar) = &task.jar {
                release["headers"] = jar::headers(&h.extra, jar, &task.origin, &h.url);
            }
        }
        drop(g);
        let (tx, rx) = mpsc::channel();
        if let Some(body) = &h.edited_form {
            release["postData"] = json!(crate::workspace::parts::blobs::encode(body.as_bytes()));
        }
        self.ask(Some(&h.session), "Fetch.continueRequest", &release.to_string(), &tx, 0);
        drop(fence);
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Event::Reply { body, .. }) => body.map(drop),
            _ => Err(String::from("No confirmation. Check the site before trying again.")),
        }?;
        // HTTP 200 is a dispatch receipt, not GraphQL success. Check only
        // this reply, locally; never send response data to the model.
        if let Some(done) = graph {
            done.recv_timeout(Duration::from_secs(5)).map_err(|_| "No GraphQL result.")?;
            let v = self.call(Some(&h.session), "Network.getResponseBody", json!({"requestId":h.network}), Duration::from_secs(2))?;
            let raw = v["body"].as_str().unwrap_or_default();
            let data = if v["base64Encoded"] == true { crate::script::decode(raw)? } else { raw.as_bytes().to_vec() };
            let result = serde_json::from_slice::<Value>(&data).unwrap_or_default();
            if !result["data"].is_object() || result.get("errors").is_some() {
                return Err("The site did not confirm the change.".into());
            }
        }
        Ok(())
    }
}

impl Browser {
    pub fn revise(&self, s: &str, target: &str, mut draft: Value) -> Result<Held> {
        // The text is about to change. Check the node and point again, and
        // compare the entire new request with the approved edit before release.
        draft["point"]["before"] = Value::Null;
        let timeout = Duration::from_secs(3);
        let world = self.call(Some(s), "Page.createIsolatedWorld", json!({"frameId":target}), timeout)?;
        let script = r#"({url,point,text,was})=>{
            const same=s=>s.replace(/\r\n?/g,'\n');
            const inputs=Array.from(document.querySelectorAll('textarea,input:not([type]),input[type=text]')).filter(e=>e.clientWidth && e.clientHeight && same(e.value)===same(was));
            if(location.href!==url || inputs.length!==1)return false;
            const field=inputs[0];field.value=text;
            field.dispatchEvent(new Event('input',{bubbles:true}));
            field.dispatchEvent(new Event('change',{bubbles:true}));
            return field.value===same(text) && !!document.elementFromPoint(point.x,point.y)?.closest('button,[role=button],input[type=submit]');
        }"#;
        let result = self.call(
            Some(s),
            "Runtime.evaluate",
            json!({"contextId":world["executionContextId"],"expression":format!("({script})({draft})")}),
            timeout,
        )?;
        if result["result"]["value"] != true {
            return Err("The draft changed. Check the page and ask again.".into());
        }
        self.press(s, target, &draft["point"], false, None)?.ok_or("No edited request.".into())
    }
}

impl Browser {
    /// The pictures that a session of its own on a page asks for.
    pub fn mirror(&self, session: &str) -> mpsc::Receiver<Value> {
        let (tx, rx) = mpsc::channel();
        self.mirrors.lock().unwrap().insert(session.into(), tx);
        rx
    }
    pub fn unmirror(&self, session: &str) {
        self.mirrors.lock().unwrap().remove(session);
    }
    /// The sessions of the frames in a tab that run apart from it.
    pub fn parts(&self, tab: &str) -> Vec<String> {
        let g = self.gates.lock().unwrap();
        g.targets.iter().filter(|(_, p)| p.tab == tab && p.target != tab && !p.worker).map(|(s, _)| s.clone()).collect()
    }
    /// Input of his on a page in his own hands. What he presses or types there needs no yes.
    pub fn by_him(&self, tab: &crate::session::Tab, method: &str, params: Value, acts: bool) {
        if acts {
            self.gates.lock().unwrap().hands.extend([&tab.target, &tab.session].map(|who| (who.clone(), Instant::now())));
        }
        self.tell(Some(&tab.session), method, params)
    }
    pub fn hand_back(&self, tab: &crate::session::Tab) {
        self.gates.lock().unwrap().hands.retain(|who, _| *who != tab.session && *who != tab.target);
    }
    pub fn shown(&self, tab: &crate::session::Tab, frame: &Value) {
        self.tell(Some(&tab.session), "Page.screencastFrameAck", json!({"sessionId":frame["sessionId"]}));
    }
}
