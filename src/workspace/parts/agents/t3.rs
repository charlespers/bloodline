//! t3 thread send can start a NEW turn if the user already answered. Use the user's
//! orchestration socket instead: every decision names its exact runtime request.
//! t3 auth session issue --scope orchestration:read --scope orchestration:operate --label bloodline --token-only |
//!   secret-tool store --label=Bloodline service bloodline-t3 port 3773
//! bloodline ws t3.connect '{"port":3773}'   (0 disconnects)
use super::super::asks::{self, Ask, Kind};
use super::terminal::{choice, questions};
use crate::workspace::hub::Line;
use crate::{
    paths,
    workspace::{Caller, Fault, Hold, Reply, Workspace},
};
use rusqlite::params;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io::{ErrorKind, Read};
use std::net::{Ipv4Addr, TcpStream};
use std::os::{fd::AsRawFd, unix::net::UnixStream};
use std::process::Command;
use std::sync::{
    Arc, Mutex, OnceLock,
    mpsc::{self, Receiver, Sender},
};
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket, client::IntoClientRequest};

type Socket = WebSocket<TcpStream>;
type Result<T> = std::result::Result<T, Fault>;
const TIME: Duration = Duration::from_secs(4);
const LOST: &str = "Lost the T3 Code connection. Check pending answers there.";
const SETUP: &str = "Store a T3 session with secret-tool under service bloodline-t3 and port, then run t3.connect.";
struct Link {
    port: u16,
    env: String,
    descriptor: Option<Value>,
}
static LINKS: OnceLock<Sender<Link>> = OnceLock::new();
/// What he asked of a thread, for the one connection to send, and where the answer goes.
static ORDERS: Mutex<Vec<(Value, Sender<Result<()>>)>> = Mutex::new(Vec::new());

/// Where his T3 Code shows a thread.
pub fn address(ws: &Workspace, thread: &str) -> Result<String> {
    let (port, env): (u16, String) = ws.store.read().query_row("SELECT port,env FROM t3_link", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let plain = |s: &str| s.bytes().all(|b| b.is_ascii_alphanumeric() || b"._~:-".contains(&b));
    if port == 0 || !plain(&env) || !plain(thread) {
        return Err(LOST.into());
    }
    Ok(format!("http://127.0.0.1:{port}/{env}/{thread}"))
}
pub fn order(ws: &Arc<Workspace>, mut command: Value) -> Reply {
    if status(ws, Caller::Front, Value::Null)?["state"] != "connected" {
        return Err(Fault::new("blocked", "T3 Code isn’t connected, or is a version this can’t steer. Do it there."));
    }
    command["commandId"] = json!(format!("bloodline:{}", paths::random()));
    let id = command["commandId"].clone();
    let (to, from) = mpsc::channel();
    ORDERS.lock().unwrap().push((command, to));
    ws.hub.live("t3", json!({"order":true}));
    let done = from.recv_timeout(TIME * 3);
    // One that was never taken must not go off when the connection comes back.
    ORDERS.lock().unwrap().retain(|(command, _)| command["commandId"] != id);
    done.map_err(|_| LOST)??;
    Ok(json!({}))
}

pub fn status(ws: &Arc<Workspace>, _: Caller, _: Value) -> Reply {
    Ok(ws.store.read().query_row("SELECT port,state,why FROM t3_link", [], |r| {
        Ok(json!({
            "port":r.get::<_,u16>(0)?,"state":r.get::<_,String>(1)?,"why":r.get::<_,String>(2)?
        }))
    })?)
}
fn report(ws: &Workspace, state: &str, why: &str) -> Result<()> {
    ws.change(|tx, changes| {
        if tx.execute("UPDATE t3_link SET state=?1,why=?2 WHERE state IS NOT ?1 OR why IS NOT ?2", params![state, why])? != 0 {
            changes.add("threads", "t3", "t3", json!({"state":state,"why":why}));
        }
        Ok(())
    })
}
fn output(cmd: &mut Command, why: &str) -> Result<Vec<u8>> {
    let start = Instant::now();
    paths::output(cmd, || start.elapsed() > TIME)
        .ok()
        .filter(|o| o.status.success())
        .map(|o| o.stdout)
        .ok_or_else(|| why.to_string().into())
}
fn descriptor(port: u16) -> Reply {
    let url = format!("http://127.0.0.1:{port}/.well-known/t3/environment");
    let bytes = output(
        Command::new("curl").args(["-qfsS", "--noproxy", "*", "--max-filesize", "65536", &url]),
        "Start T3 Code and check its port.",
    )?;
    let d: Value = serde_json::from_slice(&bytes)?;
    if d["orchestrationProtocolVersion"] != 2 || d["environmentId"].as_str().is_none_or(str::is_empty) {
        return Err("Unknown T3 Code protocol. Open T3 Code to see its threads.".into());
    }
    Ok(d)
}
pub fn connect(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err("Only the user can connect T3 Code.".into());
    }
    let port = arg["port"].as_u64().and_then(|n| u16::try_from(n).ok()).ok_or("Give the T3 Code port, or 0 to disconnect.")?;
    let descriptor = (port != 0).then(|| descriptor(port)).transpose()?;
    let env = descriptor.as_ref().and_then(|d| d["environmentId"].as_str()).unwrap_or_default().to_owned();
    ws.change(|tx, changes| {
        tx.execute("UPDATE t3_link SET port=?,env=?,state='changing',why=''", params![port, env])?;
        changes.add("threads", "t3", "t3", json!({"state":"changing","port":port}));
        Ok(())
    })?;
    LINKS.get().ok_or(LOST)?.send(Link { port, env, descriptor }).map_err(|_| LOST)?;
    ws.hub.live("t3", json!({"changed":true}));
    status(ws, caller, arg)
}
pub fn start(ws: &Arc<Workspace>) {
    let Ok(mut link) =
        ws.store.read().query_row("SELECT port,env FROM t3_link", [], |r| Ok(Link { port: r.get(0)?, env: r.get(1)?, descriptor: None }))
    else {
        return;
    };
    let (to, from) = mpsc::channel();
    if LINKS.set(to).is_err() {
        return;
    }
    let ws = ws.clone();
    std::thread::spawn(move || {
        loop {
            clear(&ws);
            if link.port == 0 {
                let _ = report(&ws, "off", "");
                let Ok(next) = from.recv() else { return };
                link = next;
                continue;
            }
            match run(&ws, &mut link, &from) {
                Ok(next) => link = next,
                Err(e) => {
                    clear(&ws);
                    let _ = report(&ws, "offline", &e.message);
                    if let Ok(next) = from.recv_timeout(Duration::from_secs(15)) {
                        link = next;
                    }
                }
            }
        }
    });
}
fn clear(ws: &Arc<Workspace>) {
    if let Ok(Value::Array(open)) = ws.call(Caller::Front, "ask.list", json!({})) {
        for q in open {
            if q["source"].as_str().is_some_and(|s| s.starts_with("t3:"))
                && let Some(id) = q["id"].as_str()
            {
                let _ = asks::withdraw(ws, id, LOST);
            }
        }
    }
    let _ = ws.change(|tx, changes| {
        let mut rows = tx.prepare("DELETE FROM agent WHERE id GLOB 't3:*' RETURNING id")?;
        for id in rows.query_map([], |r| r.get::<_, String>(0))? {
            changes.add("threads", "thread", &id?, Value::Null);
        }
        Ok(())
    });
}

fn socket(port: u16) -> Result<Socket> {
    let auth = output(Command::new("secret-tool").args(["lookup", "service", "bloodline-t3", "port", &port.to_string()]), SETUP)?;
    let value = std::str::from_utf8(&auth).map_err(|_| SETUP)?.trim();
    if value.is_empty() {
        return Err(SETUP.into());
    }
    let mut request = format!("ws://127.0.0.1:{port}/ws?orchestrationProtocol=2").into_client_request().map_err(|_| LOST)?;
    request.headers_mut().insert("authorization", format!("Bearer {value}").parse().map_err(|_| SETUP)?);
    let stream = TcpStream::connect_timeout(&(Ipv4Addr::LOCALHOST, port).into(), TIME).map_err(|_| LOST)?;
    stream.set_read_timeout(Some(TIME)).map_err(|_| LOST)?;
    stream.set_write_timeout(Some(TIME)).map_err(|_| LOST)?;
    tungstenite::client(request, stream).map(|p| p.0).map_err(|_| "Check the T3 session and its read and operate scopes.".into())
}
fn send(s: &mut Socket, body: Value) -> Result<()> {
    s.send(Message::text(body.to_string())).map_err(|_| LOST.into())
}
fn request(s: &mut Socket, id: &str, tag: &str, payload: Value) -> Result<()> {
    send(s, json!({"_tag":"Request","id":id,"tag":format!("orchestration.{tag}"),"payload":payload,"headers":[]}))
}

struct Pending {
    cards: Vec<(String, Value)>,
    fingerprint: String,
    sent: bool,
    _hold: Hold,
}
impl Pending {
    fn withdraw(self, ws: &Arc<Workspace>) {
        for (id, _) in self.cards {
            let _ = asks::withdraw(ws, &id, "The request changed in T3 Code.");
        }
    }
    fn response(&self, ws: &Arc<Workspace>) -> Result<Option<Value>> {
        let mut answers = json!({});
        for (id, question) in &self.cards {
            let card = ws.call(Caller::Front, "ask.get", json!({"id":id}))?;
            if card["state"] != "answered" {
                return Ok(None);
            }
            let key = card["choice"].as_str().unwrap_or_default();
            if question.is_null() {
                return Ok(match key {
                    "yes" => Some(json!({"decision":"accept"})),
                    "no" => Some(json!({"decision":"decline"})),
                    _ => None,
                });
            }
            let option = key.parse::<usize>().ok().map(|n| &question["options"][n]);
            let text = card["text"].as_str().or_else(|| option.and_then(|v| v.get("value").unwrap_or(&v["label"]).as_str())).ok_or(LOST)?;
            let id = question["id"].as_str().ok_or(LOST)?;
            answers[id] = if question["multiSelect"] == true { json!([text]) } else { json!(text) };
        }
        Ok(Some(json!({"answers":answers})))
    }
}
fn cards(source: &str, kind: &str, item: &Value) -> Vec<(Ask, Value)> {
    let raw = item.to_string();
    if raw.len() > 16000 || crate::hooks::sensitive(&raw) {
        return vec![];
    }
    if kind == "user_input" && item["type"] == "user_input_request" {
        let mut ids = HashSet::new();
        let Some(batch) = questions(source, item) else { return vec![] };
        let mut out = vec![];
        for (mut ask, q) in batch.into_iter().zip(item["questions"].as_array().unwrap()) {
            if q["id"].as_str().is_none_or(|id| !ids.insert(id)) || q["minSelections"].as_u64().unwrap_or(1) > 1 {
                return vec![];
            }
            ask.free = q["allowCustomAnswer"] != false;
            if q["multiSelect"] == true {
                ask.words =
                    format!("Choose one here, or use T3 Code for several.\n{}", ask.words.lines().skip(1).collect::<Vec<_>>().join("\n"));
            }
            out.push((ask, q.clone()));
        }
        return out;
    }
    if !matches!(kind, "command" | "file-read" | "file-change" | "permission" | "mcp-elicitation")
        || item["type"] != "approval_request"
        || item["requestKind"] != kind
        || item["prompt"].as_str().is_none_or(str::is_empty)
    {
        return vec![];
    }
    let mut ask = Ask {
        kind: Kind::Act,
        source: source.into(),
        title: format!("Allow this T3 Code {kind} once?"),
        words: item["prompt"].as_str().unwrap().into(),
        ..Ask::default()
    };
    for (field, label) in [("reason", "Reason"), ("pushHooks", "Push hooks"), ("options", "Choices")] {
        if !item[field].is_null() {
            ask.facts.push((label.into(), item[field].to_string()));
        }
    }
    for (decision, key, label) in [("accept", "yes", "Allow once"), ("decline", "no", "Deny")] {
        if item["options"].as_array().is_none_or(|a| a.iter().any(|o| o["decision"] == decision && o["scope"].is_null())) {
            ask.choices.push(choice(key, label, key == "yes"));
        }
    }
    if ask.choices.is_empty() { vec![] } else { vec![(ask, Value::Null)] }
}

#[derive(Default)]
struct Shell {
    projects: HashMap<String, String>,
    // Only the newest projection of each thread may open cards.
    fetching: HashMap<String, (String, Instant)>,
    pending: HashMap<String, HashMap<String, Pending>>,
    sending: HashMap<String, Instant>,
    ordered: HashMap<String, Sender<Result<()>>>,
}
impl Shell {
    fn change(&mut self, ws: &Arc<Workspace>, s: &mut Socket, e: &Value, known: bool) -> Result<()> {
        match e["kind"].as_str() {
            Some("snapshot") => {
                let snapshot = &e["snapshot"];
                for p in snapshot["projects"].as_array().ok_or(LOST)? {
                    self.project(p);
                }
                for t in snapshot["threads"].as_array().ok_or(LOST)? {
                    self.thread(ws, s, t, known)?;
                }
            }
            Some("project.updated") => self.project(&e["project"]),
            Some("thread.updated") if e["location"] == "active" => self.thread(ws, s, &e["thread"], known)?,
            Some("thread.updated" | "thread.removed") => {
                let id = e["threadId"].as_str().or(e["thread"]["id"].as_str()).ok_or(LOST)?;
                self.close(ws, id);
                let source = format!("t3:{id}");
                ws.change(|tx, changes| {
                    tx.execute("DELETE FROM agent WHERE id=?", [&source])?;
                    changes.add("threads", "thread", &source, Value::Null);
                    Ok(())
                })?;
            }
            _ => {}
        }
        Ok(())
    }
    fn project(&mut self, p: &Value) {
        if let (Some(id), Some(path)) = (p["id"].as_str(), p["workspaceRoot"].as_str()) {
            self.projects.insert(id.into(), path.into());
        }
    }
    fn close(&mut self, ws: &Arc<Workspace>, id: &str) {
        self.fetching.remove(id);
        if let Some(requests) = self.pending.remove(id) {
            for card in requests.into_values() {
                card.withdraw(ws);
            }
        }
    }
    fn thread(&mut self, ws: &Arc<Workspace>, s: &mut Socket, t: &Value, known: bool) -> Result<()> {
        let id = t["id"].as_str().ok_or(LOST)?;
        let folder =
            t["worktreePath"].as_str().or_else(|| self.projects.get(t["projectId"].as_str()?).map(String::as_str)).unwrap_or_default();
        let pending = !t["pendingRuntimeRequest"].is_null();
        let (state, line) = if pending {
            ("asking", "Waiting for you in T3 Code")
        } else {
            match t["status"].as_str() {
                Some("running" | "preparing" | "starting") => ("working", "Working"),
                Some("waiting") => ("working", "Waiting in T3 Code"),
                Some("queued") => ("queued", "Queued"),
                Some("completed") => ("done", "Finished"),
                Some("interrupted" | "cancelled" | "rolled_back") => ("stopped", "Stopped"),
                Some("failed") => ("failed", "Failed"),
                _ => ("idle", "Ready"),
            }
        };
        let latest = t["latestVisibleMessage"]["text"].as_str().unwrap_or_default();
        let line = if pending || latest.trim().is_empty() { line.into() } else { format!("{line}: {latest}") };
        super::update(ws, &format!("t3:{id}"), t["title"].as_str().unwrap_or_default(), folder, state, &line, None)?;
        if t["latestVisibleMessage"]["role"] != "user" {
            super::page::event(ws, &format!("t3:{id}"), folder, "T3", latest)?;
        }
        // Open cards mask the underlying state. Set it before withdrawing the
        // last card so a reader never sees "asking" with a finished turn.
        if !pending || t["pendingRuntimeRequest"]["userOnly"] == true {
            self.close(ws, id);
        } else if known {
            let key = paths::random();
            request(s, &key, "getThreadProjection", json!({"threadId":id,"fields":["runtimeRequests","turnItems"]}))?;
            self.fetching.insert(id.into(), (key, Instant::now()));
        }
        Ok(())
    }
    fn projection(&mut self, ws: &Arc<Workspace>, id: &str, p: &Value) -> Result<()> {
        if p["thread"]["id"] != id {
            return Err(LOST.into());
        }
        let source = format!("t3:{id}");
        let mut old = self.pending.remove(id).unwrap_or_default();
        let mut live = HashMap::new();
        for r in p["runtimeRequests"].as_array().ok_or(LOST)? {
            if r["status"] != "pending" || !matches!(r["responseCapability"]["type"].as_str(), Some("live" | "message")) {
                continue;
            }
            let key = r["id"].as_str().ok_or(LOST)?;
            let Some(item) = p["turnItems"].as_array().ok_or(LOST)?.iter().find(|i| i["requestId"] == key) else { continue };
            let fingerprint = paths::key(&format!("{r}{item}"));
            if let Some(current) = old.remove(key) {
                if current.fingerprint == fingerprint {
                    live.insert(key.into(), current);
                    continue;
                }
                current.withdraw(ws);
            }
            let mut opened = vec![];
            for (ask, q) in cards(&source, r["kind"].as_str().unwrap_or_default(), item) {
                opened.push((asks::open(ws, ask)?, q));
            }
            if !opened.is_empty() {
                live.insert(key.into(), Pending { cards: opened, fingerprint, sent: false, _hold: ws.hold("T3 question") });
            }
        }
        for card in old.into_values() {
            card.withdraw(ws);
        }
        if !live.is_empty() {
            self.pending.insert(id.into(), live);
        }
        Ok(())
    }
    fn answers(&mut self, ws: &Arc<Workspace>, s: &mut Socket) -> Result<()> {
        for (id, requests) in &mut self.pending {
            if self.fetching.contains_key(id) {
                continue;
            }
            for (key, pending) in requests {
                if !pending.sent
                    && let Some(mut cmd) = pending.response(ws)?
                {
                    let tag = paths::random();
                    cmd["type"] = json!("runtime-request.respond");
                    cmd["commandId"] = json!(format!("bloodline:{tag}"));
                    cmd["threadId"] = json!(id);
                    cmd["requestId"] = json!(key);
                    request(s, &tag, "dispatchCommand", cmd)?;
                    pending.sent = true;
                    self.sending.insert(tag, Instant::now());
                }
            }
        }
        Ok(())
    }
}
fn run(ws: &Arc<Workspace>, link: &mut Link, from: &Receiver<Link>) -> Result<Link> {
    let d = match link.descriptor.take() {
        Some(d) => d,
        None => descriptor(link.port)?,
    };
    if d["environmentId"] != link.env {
        return Err("The T3 Code environment changed. Connect again.".into());
    }
    let known = d["serverVersion"] == "0.1.18";
    let mut s = socket(link.port)?;
    let (to, from_hub) = UnixStream::pair().map_err(|_| LOST)?;
    let line = Line::new(to);
    ws.hub.watch(&line, vec!["asks".into(), "t3".into()]);
    let result = listen(ws, &mut s, from_hub, from, known);
    ws.hub.forget(&line);
    result
}

// Drain any frames tungstenite already buffered before waiting for either socket.
// A changed card wakes this one connection, not a timer for every question.
fn listen(ws: &Arc<Workspace>, s: &mut Socket, mut changes: UnixStream, from: &Receiver<Link>, known: bool) -> Result<Link> {
    s.get_ref().set_read_timeout(Some(Duration::from_millis(1))).map_err(|_| LOST)?;
    request(s, "1", "subscribeShell", json!({}))?;
    let mut shell = Shell::default();
    let mut heard = Instant::now();
    let mut ping = heard;
    let mut ready = false;
    loop {
        if let Ok(next) = from.try_recv() {
            return Ok(next);
        }
        if ready {
            for (command, to) in std::mem::take(&mut *ORDERS.lock().unwrap()) {
                if let Some(r) = command["messageId"].as_str().and_then(|v| v.strip_prefix("bloodline-page:"))
                    && (!known || !super::page::ready(ws, r))
                {
                    let _ = to.send(Err("Not sent. Check the thread and page again.".into()));
                    continue;
                }
                let tag = paths::random();
                request(s, &tag, "dispatchCommand", command)?;
                shell.ordered.insert(tag, to);
            }
        }
        if heard.elapsed() > Duration::from_secs(if ready { 45 } else { 10 })
            || shell.fetching.values().any(|(_, t)| t.elapsed() > TIME * 3)
            || shell.sending.values().any(|t| t.elapsed() > TIME * 3)
        {
            return Err(LOST.into());
        }
        if ping.elapsed() > Duration::from_secs(15) {
            send(s, json!({"_tag":"Ping"}))?;
            ping = Instant::now();
        }
        match s.read() {
            Ok(Message::Text(text)) => {
                heard = Instant::now();
                let m: Value = serde_json::from_str(&text).map_err(|_| LOST)?;
                let key = m["requestId"].as_str().unwrap_or_default();
                if m["_tag"] == "Chunk" && key == "1" {
                    send(s, json!({"_tag":"Ack","requestId":"1"}))?;
                    for e in m["values"].as_array().ok_or(LOST)? {
                        shell.change(ws, s, e, known)?;
                        if !ready {
                            if known {
                                report(ws, "connected", "")?;
                            } else {
                                report(ws, "read-only", "Unknown T3 Code version. Answer there.")?;
                            }
                            ready = true;
                        }
                    }
                } else if m["_tag"] == "Exit"
                    && let Some(to) = shell.ordered.remove(key)
                {
                    // T3 Code may refuse it. The connection is fine all the same.
                    let done = m["exit"]["_tag"] == "Success";
                    let _ = to.send(done.then_some(()).ok_or("T3 Code didn’t take it. Look at the thread there.".into()));
                } else if m["_tag"] == "Exit" {
                    if key == "1" || m["exit"]["_tag"] != "Success" {
                        return Err(LOST.into());
                    }
                    shell.sending.remove(key);
                    if let Some(id) = shell.fetching.iter().find(|(_, v)| v.0 == key).map(|(k, _)| k.clone()) {
                        shell.fetching.remove(&id);
                        shell.projection(ws, &id, &m["exit"]["value"])?;
                        shell.answers(ws, s)?;
                    }
                }
            }
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                let mut fds =
                    [s.get_ref().as_raw_fd(), changes.as_raw_fd()].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
                let wait = if ready && shell.fetching.is_empty() && shell.sending.is_empty() { 15000 } else { 1000 };
                // Both descriptors stay open for the duration of poll.
                if unsafe { libc::poll(fds.as_mut_ptr(), 2, wait) } < 0 {
                    return Err(LOST.into());
                }
                if fds[1].revents != 0 {
                    if changes.read(&mut [0; 16384]).map_err(|_| LOST)? == 0 {
                        return Err(LOST.into());
                    }
                    if let Ok(next) = from.try_recv() {
                        return Ok(next);
                    }
                    shell.answers(ws, s)?;
                }
            }
            Ok(Message::Ping(_) | Message::Pong(_)) => {}
            _ => return Err(LOST.into()),
        }
    }
}

pub(super) fn nudge(ws: &Arc<Workspace>, key: &str, text: &str, receipt: Option<&str>) -> Reply {
    let id = receipt.map(|r| format!("bloodline-page:{r}")).unwrap_or_else(|| format!("bloodline:{}", paths::random()));
    order(
        ws,
        json!({"type":"message.dispatch","threadId":key,"createdBy":"user","creationSource":"web","messageId":id,
                "text":text,"attachments":[],"deliveryIntent":"auto","dispatchMode":{"type":"start_immediately"}}),
    )
}
