//! A browser we started, spoken to in the DevTools protocol over a socket pair. No port is open, so nobody else can reach it.
use crate::paths::{self, Result};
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
use std::sync::{Arc, Mutex, mpsc};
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
pub struct Browser {
    child: Mutex<Child>,
    out: mpsc::Sender<String>,
    next: AtomicU64,
    waiting: Mutex<HashMap<u64, Waiting>>,
    /// The last request a read-only page was refused, by DevTools session.
    pub refused: Mutex<HashMap<String, String>>,
    /// DevTools sessions whose pages are all empty, whatever their address.
    pub blank: Mutex<HashSet<String>>,
    /// Frames on their way to another page. A tab's main frame has the tab's own id.
    moving: Mutex<HashSet<String>>,
    alive: AtomicBool,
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
        Browser::start(command)
    }
    /// `window` shows it, with that profile. Otherwise it is headless and keeps nothing.
    pub fn chrome(profile: &std::path::Path, window: Option<&str>) -> Result<Arc<Browser>> {
        let mut command = Command::new(paths::chrome()?);
        command
            .args(["--remote-debugging-pipe", "--no-first-run", "--no-default-browser-check", "--window-size=1280,800"])
            .arg(format!("--user-data-dir={}", profile.display()));
        match window {
            Some(url) => command.arg(url),
            None => command.args([
                "--headless=new",
                "--disable-gpu",
                "--mute-audio",
                "--disable-extensions",
                "--disable-background-networking",
                "--no-startup-window",
            ]),
        };
        Browser::start(command)
    }
    fn start(mut command: Command) -> Result<Arc<Browser>> {
        let (ours, theirs) = UnixStream::pair().map_err(|e| e.to_string())?;
        let fd = theirs.as_raw_fd();
        // The protocol's fixed places are 3 for its input and 4 for its output.
        unsafe {
            command.pre_exec(move || {
                let high = libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 10);
                if high < 0 || libc::dup2(high, 3) < 0 || libc::dup2(high, 4) < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
            })
        };
        let child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("{}: {e}", command.get_program().display()))?;
        drop(theirs);
        let (out, queue) = mpsc::channel::<String>();
        let browser = Arc::new(Browser {
            child: Mutex::new(child),
            out,
            next: AtomicU64::new(1),
            waiting: Mutex::default(),
            refused: Mutex::default(),
            blank: Mutex::default(),
            moving: Mutex::default(),
            alive: AtomicBool::new(true),
        });
        let mut writer = ours.try_clone().map_err(|e| e.to_string())?;
        thread::spawn(move || {
            for message in queue {
                if writer.write_all(message.as_bytes()).is_err() {
                    break;
                }
            }
        });
        let reader = browser.clone();
        thread::spawn(move || reader.read(ours));
        browser.call(None, "Browser.getVersion", json!({}), Duration::from_secs(15)).inspect_err(|_| browser.stop())?;
        Ok(browser)
    }

    fn read(&self, from: UnixStream) {
        let mut from = BufReader::with_capacity(1 << 16, from);
        let mut buffer = Vec::new();
        while let Ok(1..) = from.read_until(0, &mut buffer) {
            buffer.pop();
            if let Ok(message) = serde_json::from_slice::<Message>(&buffer) {
                self.take(message)
            }
            buffer.clear();
            buffer.shrink_to(1 << 20);
        }
        self.alive.store(false, Relaxed);
        self.fail(|_| true, "The browser stopped. The session goes on from its last saved cookies and addresses.");
        let _ = self.child.lock().unwrap().wait();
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
        let session = m.session.as_deref();
        let params = || serde_json::from_str::<Value>(m.params.map_or("{}", |p| p.get())).unwrap_or_default();
        match m.method.as_deref() {
            // Only read-only and empty pages ask.
            Some("Fetch.requestPaused") => {
                let p = params();
                if session.is_some_and(|s| self.blank.lock().unwrap().contains(s)) {
                    return self.tell(session, "Fetch.fulfillRequest", json!({ "requestId": p["requestId"], "responseCode": 200 }));
                }
                let method = p["request"]["method"].as_str().unwrap_or_default();
                if ["GET", "HEAD", "OPTIONS"].contains(&method) {
                    return self.tell(session, "Fetch.continueRequest", json!({ "requestId": p["requestId"] }));
                }
                let url: String = p["request"]["url"].as_str().unwrap_or_default().chars().take(100).collect();
                self.refused.lock().unwrap().insert(session.unwrap_or_default().into(), format!("{method} {url}"));
                self.tell(session, "Fetch.failRequest", json!({ "requestId": p["requestId"], "errorReason": "BlockedByClient" }));
            }
            Some("Page.javascriptDialogOpening") => {
                let accept = ["alert", "beforeunload"].contains(&params()["type"].as_str().unwrap_or_default());
                self.tell(session, "Page.handleJavaScriptDialog", json!({ "accept": accept }));
            }
            Some("Page.frameStartedLoading") => {
                self.moving.lock().unwrap().extend(params()["frameId"].as_str().map(String::from));
            }
            Some("Page.frameNavigated") => {
                self.moving.lock().unwrap().remove(params()["frame"]["id"].as_str().unwrap_or_default());
            }
            Some("Page.frameStoppedLoading") => {
                self.moving.lock().unwrap().remove(params()["frameId"].as_str().unwrap_or_default());
            }
            Some("Target.detachedFromTarget") => {
                let gone = params()["sessionId"].as_str().map(String::from);
                self.fail(|w| w.session == gone, "The page closed or crashed.");
            }
            Some("Inspector.targetCrashed") => self.fail(|w| w.session.as_deref() == session, "The page crashed."),
            _ => {}
        }
    }
    fn fail(&self, which: impl Fn(&Waiting) -> bool, why: &str) {
        for (_, w) in self.waiting.lock().unwrap().extract_if(|_, w| which(w)) {
            let _ = w.to.send(Event::Reply { token: w.token, body: Err(why.into()) });
        }
    }

    pub fn moving(&self, target: &str) -> bool {
        self.moving.lock().unwrap().contains(target)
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
        let session = session.map(|s| format!(",\"sessionId\":\"{s}\"")).unwrap_or_default();
        let _ = self.out.send(format!("{{\"id\":{id},\"method\":\"{method}\",\"params\":{params}{session}}}\0"));
    }
    fn tell(&self, session: Option<&str>, method: &str, params: Value) {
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
        serde_json::from_str(self.call_raw(session, method, params, timeout)?.get()).map_err(|e| e.to_string())
    }
    /// The reading thread holds on to the browser, so it doesn't stop by being dropped.
    pub fn stop(&self) {
        let _ = self.child.lock().unwrap().kill();
    }
}
