//! Don't let a child that stops reading block its worker, or one slow task
//! block the reader shared by every Codex conversation.
use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::time::{Duration, Instant};

pub struct Inbox {
    pub events: Receiver<Value>,
    // A controller must not keep the channel open after a CLI crash.
    wake: std::sync::Weak<SyncSender<Value>>,
}
pub const LOST: &str = "Lost contact with the plan. Check your network and the conversation before sending again.";

#[derive(Default)]
struct Routes {
    replies: HashMap<String, SyncSender<Value>>,
    threads: HashMap<String, Arc<SyncSender<Value>>>,
    closed: bool,
}
pub struct Wire {
    child: Child,
    out: SyncSender<Value>,
    routes: Arc<Mutex<Routes>>,
}
impl Drop for Wire {
    fn drop(&mut self) {
        unsafe {
            libc::kill(-(self.child.id() as i32), libc::SIGKILL);
        }
        let _ = self.child.wait();
    }
}

impl Wire {
    pub fn open(c: Command) -> Result<Self> {
        Self::watching(c, None)
    }
    pub fn watching(mut c: Command, bell: Option<SyncSender<()>>) -> Result<Self> {
        let tool = c.get_program().to_string_lossy().into_owned();
        // On Linux the parent-death signal follows the *spawning thread*.
        // Use the long-lived pipe writer, not a task worker (Codex is
        // shared and Claude can stay warm after a turn). Its launcher
        // needs a catchable signal to pass on to the underlying CLI.
        #[cfg(target_os = "linux")]
        unsafe {
            let parent = libc::getpid();
            c.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 || libc::getppid() != parent {
                    return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
                }
                Ok(())
            });
        }
        let (out, requests) = mpsc::sync_channel::<Value>(64);
        let (ready, opened) = mpsc::sync_channel(0);
        thread::spawn(move || {
            let Ok(mut child) = c.process_group(0).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else {
                return;
            };
            let mut input = child.stdin.take().unwrap();
            if let Err(mut e) = ready.send(child) {
                let _ = e.0.kill();
                let _ = e.0.wait();
                return;
            }
            for v in requests {
                if writeln!(input, "{v}").is_err() {
                    break;
                }
            }
        });
        let mut child = opened.recv().map_err(|_| format!("Could not start {tool}. Check that it is installed, then reconnect."))?;
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let routes = Arc::new(Mutex::new(Routes::default()));
        let map = routes.clone();
        let refuse = out.clone();
        thread::spawn(move || {
            let mut line = String::new();
            loop {
                line.clear();
                if (&mut output).take(8 * 1024 * 1024).read_line(&mut line).is_err() || !line.ends_with('\n') {
                    break;
                }
                let Ok(v) = serde_json::from_str::<Value>(&line) else { break };
                let mut r = map.lock().unwrap();
                if v["method"].is_null()
                    && let Some(id) = v["id"].as_str()
                {
                    if let Some(to) = r.replies.remove(id) {
                        let _ = to.try_send(v);
                    }
                } else {
                    if let Some(bell) = &bell {
                        if v["method"] == "changed" {
                            let _ = bell.try_send(());
                        }
                        continue;
                    }
                    if v["method"] == "account/rateLimits/updated" {
                        for to in r.threads.values() {
                            let _ = to.try_send(v.clone());
                        }
                        continue;
                    }
                    let key = v["params"]["threadId"].as_str().unwrap_or_default();
                    let key = key.to_owned();
                    if key.is_empty()
                        && let Some(to) = r.threads.get("").cloned()
                    {
                        drop(r);
                        if to.send(v).is_err() {
                            break;
                        }
                        continue;
                    }
                    let undelivered = if let Some(to) = r.threads.get(&key) {
                        match to.try_send(v) {
                            Ok(()) => continue,
                            Err(mpsc::TrySendError::Full(v) | mpsc::TrySendError::Disconnected(v)) => {
                                r.threads.remove(&key);
                                v
                            }
                        }
                    } else {
                        v
                    };
                    if undelivered["method"].is_string() && !undelivered["id"].is_null() {
                        let _ = refuse.try_send(json!({"id":undelivered["id"],"error":{"code":-32601,"message":"No active request."}}));
                    }
                }
            }
            *map.lock().unwrap() = Routes { closed: true, ..Default::default() };
            if let Some(bell) = bell {
                let _ = bell.try_send(());
            }
        });
        Ok(Self { child, out, routes })
    }
    pub fn terminate(&self) {
        *self.routes.lock().unwrap() = Routes { closed: true, ..Default::default() };
        unsafe {
            libc::kill(-(self.child.id() as i32), libc::SIGKILL);
        }
    }
    pub fn closed(&self) -> bool {
        self.routes.lock().unwrap().closed
    }
    pub fn sender(&self) -> SyncSender<Value> {
        self.out.clone()
    }
    pub fn send(&self, v: Value) -> Result<()> {
        self.out.try_send(v).map_err(|_| LOST.into())
    }
    pub fn listen(&self, id: &str) -> Result<Inbox> {
        let (tx, rx) = mpsc::sync_channel(512);
        let mut r = self.routes.lock().unwrap();
        if r.closed || r.threads.contains_key(id) {
            return Err(LOST.into());
        }
        let tx = Arc::new(tx);
        let wake = Arc::downgrade(&tx);
        r.threads.insert(id.into(), tx);
        Ok(Inbox { events: rx, wake })
    }
    pub fn forget(&self, id: &str) {
        self.routes.lock().unwrap().threads.remove(id);
    }
    pub fn rpc(&self, method: &str, params: Value) -> Reply {
        self.call(method, params, false, None)
    }
    pub fn acp(&self, method: &str, params: Value) -> Reply {
        self.call(method, params, true, None)
    }
    pub fn call(&self, method: &str, params: Value, acp: bool, permit: Option<&dyn Fn() -> bool>) -> Reply {
        let id = crate::paths::random();
        let (tx, rx) = mpsc::sync_channel(1);
        {
            let mut r = self.routes.lock().unwrap();
            if r.closed {
                return Err(LOST.into());
            }
            r.replies.insert(id.clone(), tx);
        }
        let mut request = json!({"method":method,"id":id,"params":params});
        if acp {
            request["jsonrpc"] = json!("2.0");
        }
        // Pause and site/app revocation must win if committed before release.
        // Never hold the fence while waiting for the server.
        let sent = if let Some(permit) = permit {
            let _guard = super::super::asks::DISPATCH.lock().unwrap();
            if permit() { self.send(request) } else { Err("The request ended.".into()) }
        } else {
            self.send(request)
        };
        let result = sent.and_then(|_| {
            let timeout = if method == "turn/interrupt" { 2 } else { 20 };
            let mut v = rx.recv_timeout(Duration::from_secs(timeout)).map_err(|e| {
                // A wedged server must not consume a buffered turn/start
                // after we told the user the request failed.
                if e == mpsc::RecvTimeoutError::Timeout && matches!(method, "turn/start" | "turn/steer" | "mcpServer/tool/call") {
                    self.terminate()
                }
                LOST
            })?;
            if method == "turn/steer"
                && v["error"]["message"].as_str().is_some_and(|m| {
                    let m = m.to_ascii_lowercase();
                    m.starts_with("no active turn") || m.starts_with("expected active turn") || m.starts_with("turn is not active")
                })
            {
                return Err(Fault::new("stale", "That turn has ended."));
            }
            if method == "thread/resume"
                && v["error"]["code"] == -32600
                && v["error"]["message"].as_str().is_some_and(|s| s.contains("is closing; retry thread/resume"))
            {
                return Err(Fault::new("closing", "Codex is still closing the last turn. Try again in a moment."));
            }
            if let Some(error) = v.get("error") {
                if !acp && (error["code"] == -32601 || method == "initialize") {
                    return Err(plans::startup("codex"));
                }
                if method == "account/read" {
                    let why = error["message"].as_str().unwrap_or_default().to_ascii_lowercase();
                    if ["unauthorized", "sign in", "not logged in", "401"].iter().any(|s| why.contains(s)) {
                        return Err(plans::expired());
                    }
                    // The desktop translates this refusal without exposing the server's details.
                    return Err(Fault::new("network", "The plan refused account/read."));
                }
                return Err(match method {
                    "thread/resume" => "Codex could not reopen this conversation. Check the original sign-in or start a new task.",
                    "turn/start" => "Codex could not start the reply. Check your network and the conversation before trying again.",
                    "model/list" => "Codex could not list models. Check your network and reconnect.",
                    _ => "The plan could not complete the request. Check the connection and the conversation.",
                }
                .into());
            }
            Ok(v["result"].take())
        });
        self.routes.lock().unwrap().replies.remove(&id);
        result
    }
}
pub fn receive(turn: &mut Turn, rx: &Inbox, mut steer: impl FnMut(&mut Turn, i64, String) -> Result<()>) -> Reply {
    *turn.control.wake.lock().unwrap() = rx.wake.clone();
    let idle = Duration::from_secs(180);
    let mut start = Instant::now();
    loop {
        turn.check()?;
        turn.flush()?;
        for (n, text) in turn.corrections()? {
            turn.check()?;
            steer(turn, n, text)?;
        }
        // No polling during model thinking or a long human decision.
        // Only unflushed output, a run budget or the idle limit needs a timer.
        if turn.scope.waiting() {
            start = Instant::now()
        }
        let mut wait = idle.saturating_sub(start.elapsed());
        if let Some(end) = turn.run.deadline {
            wait = wait.min(end.saturating_duration_since(Instant::now()))
        }
        let s = &turn.stream;
        if !s.hidden && s.message.is_some() && s.saved != s.text.len() {
            wait = wait.min(if s.sent != s.text.len() {
                Duration::from_millis(50)
            } else {
                s.checkpoint.map_or(Duration::ZERO, |t| Duration::from_secs(1).saturating_sub(t.elapsed()))
            });
        }
        match rx.events.recv_timeout(wait) {
            Ok(Value::Null) => start = Instant::now(),
            Ok(v) => return Ok(v),
            Err(mpsc::RecvTimeoutError::Timeout) if start.elapsed() < idle || turn.scope.waiting() => (),
            _ => return Err(LOST.into()),
        }
    }
}
