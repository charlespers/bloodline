//! Tasks get typed steps, not run: arbitrary code can reach cookies, raw CDP and the approval channel.
//! Only full access that he gives to a request of his own has run too, in `wide.rs`.
//! Compare a call per step with batching local edits and one final press. Both reuse the same locators,
//! return an outline, and leave the actual release to Chrome and a fresh user decision. Batching saves
//! model round trips without giving a page control over the next script or a second dispatch.
mod pdf;
mod sign_in;
mod wide;
pub use wide::narrowed;
pub(super) mod site;
use super::super::{
    asks::{self, Ask, Choice},
    logins::lost,
    tape::Tape,
};
use super::*;
use crate::paths;
use crate::workspace::Caller;
use asks::named::Named;
use sign_in::Account;
use std::sync::Weak;

// The CLI may auto-approve a tool. Require our own permission at the
// actual read too, unless that exact request has already been reviewed.
static ACTIVE: LazyLock<Mutex<HashMap<String, Weak<Scope>>>> = LazyLock::new(Default::default);
pub struct Scope {
    pub key: String,
    task: String,
    /// What it may do as its turn began.
    given: String,
    /// Whether he may still change that during the turn. Not for a routine, a wait or a draft.
    follows: bool,
    apps: bool,
    number: i64,
    control: Arc<Control>,
    closed: AtomicBool,
    asks: Mutex<HashMap<String, String>>,
    browser: String,
    thread: String,
    page: Mutex<Option<Page>>,
    pressing: Mutex<Option<String>>,
    web: Mutex<Web>,
    pub(super) attachments: Mutex<Vec<attach::Attachment>>,
    /// What it entered or picked on pages, for the warnings on a card.
    typed: Mutex<Vec<String>>,
    wide: wide::Wide,
    tape: Tape,
}
/// The browser a task or routine uses in this turn. Each turn has one of its own, named after its owner.
pub fn browser_of(thread: &str) -> String {
    let active = ACTIVE.lock().unwrap();
    let scope = active.values().filter_map(Weak::upgrade).find(|s| s.thread == thread);
    scope.map_or_else(|| thread.into(), |s| if s.has_wide() { s.wide() } else { s.browser.clone() })
}
pub fn owner(browser: &str) -> &str {
    browser.split_once('~').filter(|_| browser.starts_with("task-") || browser.starts_with("routine:")).map_or(browser, |(o, _)| o)
}
impl Scope {
    pub fn new(task: &str, number: i64, (given, follows): (String, bool), control: Arc<Control>, thread: String, apps: bool) -> Arc<Self> {
        let key = paths::random() + &paths::random();
        let browser = format!("{thread}~{}", paths::random());
        let scope = Arc::new(Self {
            key: key.clone(),
            tape: Tape::new(task, number, &browser),
            number,
            apps,
            task: task.into(),
            given,
            follows,
            control,
            closed: AtomicBool::new(false),
            asks: Mutex::default(),
            browser,
            thread,
            page: Mutex::default(),
            pressing: Mutex::default(),
            web: Mutex::default(),
            attachments: Mutex::default(),
            typed: Mutex::default(),
            wide: wide::Wide::default(),
        });
        ACTIVE.lock().unwrap().insert(key, Arc::downgrade(&scope));
        scope
    }
    // Only the very same CLI, after verifying the account and the entire turn configuration.
    pub fn reuse(scope: &mut Arc<Self>, key: String) -> Result<()> {
        let mut active = ACTIVE.lock().unwrap();
        active.remove(&scope.key);
        Arc::get_mut(scope).ok_or("The task is already in use.")?.key = key.clone();
        active.insert(key, Arc::downgrade(scope));
        Ok(())
    }
    pub fn config(&self, ws: &Workspace) -> Reply {
        let command = crate::setup::me().map_err(|_| "Could not find bloodline.")?;
        if !command.is_file() {
            return Err("The program changed. Restart bloodline to use task tools.".into());
        }
        Ok(json!({"command":command,
            "args":["task-mcp"],"env":{"BLOODLINE_FRONT":crate::workspace::socket()?,"BLOODLINE_SCOPE":self.key,
            "BLOODLINE_THREAD":self.thread,"BLOODLINE_ACCESS":self.access(ws),"BLOODLINE_APPS":if self.apps{"1"}else{"0"},"BLOODLINE_WIDE":if self.offers_wide(ws){"1"}else{"0"}}}))
    }
    pub fn close(&self, ws: &Arc<Workspace>) {
        self.closed.store(true, Relaxed);
        ACTIVE.lock().unwrap().remove(&self.key);
        let ids = std::mem::take(&mut *self.asks.lock().unwrap());
        for id in ids.into_values() {
            if !id.is_empty() {
                let _ = asks::withdraw(ws, &id, "The turn ended.");
            }
        }
        self.tape.close();
        // A refused redirect can leave a live browser without a usable page.
        let used = self.web.lock().unwrap().calls != 0;
        if used
            && !super::super::receipts::undo::keep(&self.browser)
            && let Ok(d) = ws.daemon()
        {
            let _ = d.close_session(&self.browser);
        }
        if self.has_wide()
            && !super::super::receipts::undo::keep(&self.wide())
            && let Ok(d) = ws.daemon()
        {
            let _ = d.close_session(&self.wide());
        }
    }
    pub fn waiting(&self) -> bool {
        self.asks.lock().unwrap().values().any(|id| !id.is_empty())
    }
    fn over(&self) -> bool {
        self.closed.load(Relaxed) || self.control.stopped.load(Relaxed)
    }
    pub fn cancel(&self, ws: &Arc<Workspace>, id: &Value) {
        if let Some(ask) = self.asks.lock().unwrap().remove(&id.to_string()) {
            let _ = asks::withdraw(ws, &ask, "The request ended.");
        }
    }
    pub fn confirm(&self, ws: &Arc<Workspace>, ask: Ask) -> Result<String> {
        let id = self.open(ws, "plan", ask)?;
        if self.wait(ws, "plan", &id).is_some_and(|a| a.choice == "yes") { Ok(id) } else { Err("Not approved.".into()) }
    }
    pub fn draft(&self, ws: &Arc<Workspace>, text: &str) -> Result<bool> {
        if text.trim().is_empty() {
            return Err("No draft came back.".into());
        }
        let choices = [("keep", "Approve draft"), ("no", "Dismiss")]
            .into_iter()
            .map(|(key, label)| Choice { key: key.into(), label: label.into(), danger: false })
            .collect();
        let id = self.open(
            ws,
            "draft",
            Ask { title: "Keep this draft? Nothing will be sent.".into(), words: text.into(), choices, ..Default::default() },
        )?;
        Ok(self.wait(ws, "draft", &id).ok_or("Draft review ended.")?.choice == "keep")
    }
    /// What it may do now. `task.set` changes the route of the turn under way too.
    pub fn access(&self, ws: &Workspace) -> String {
        if !self.follows {
            return self.given.clone();
        }
        let now = ws.store.read().query_row("SELECT access FROM route WHERE message=?", [self.number], |r| r.get(0));
        // A deleted task has no route. It may do nothing more then.
        now.unwrap_or_else(|_| "read".into())
    }
    /// Full access that he gave to a request in his own words. A routine, a wait and an agent's message are none.
    pub fn free(&self, ws: &Workspace) -> bool {
        self.follows && self.access(ws) == "full" && self.words(ws).is_ok_and(|w| !w.is_empty())
    }
    /// Waits for his answer about a site or an account. It is a yes as well when he gives the task full access meanwhile, which `free` tells.
    fn agreed(&self, ws: &Arc<Workspace>, key: &str, id: &str, free: &dyn Fn() -> bool) -> Option<asks::Answer> {
        let given = std::cell::Cell::new(false);
        let ended = || {
            if free() {
                given.set(asks::withdraw(ws, id, "The task has full access now.").is_ok());
            }
            given.get()
        };
        let answer = self.wait_until(ws, key, id, &ended);
        answer.or_else(|| (given.get() && !self.over()).then(|| asks::Answer { choice: "yes".into(), text: None, automatic: true }))
    }
    fn ask(&self, ws: &Arc<Workspace>, key: &str, fact: &str, proposal: Option<String>) -> Result<String> {
        if self.over() {
            return Err("Stopped".into());
        }
        let (title, choices, facts) = if proposal.is_some() {
            ("Review this proposal. Nothing will be sent.", [("seen", "Reviewed"), ("no", "Dismiss")], vec![])
        } else {
            (
                SITE,
                [("yes", "Allow for this task"), ("no", "No")],
                vec![("Site".into(), crate::session::origin(fact).unwrap_or(fact).into()), ("Page".into(), fact.into())],
            )
        };
        let ask = Ask {
            title: title.into(),
            words: proposal.unwrap_or_default(),
            facts,
            choices: choices
                .into_iter()
                .map(|(key, label)| Choice { key: key.into(), label: label.into(), danger: key == "yes" })
                .collect(),
            ..Ask::default()
        };
        self.open(ws, key, ask)
    }
    fn open(&self, ws: &Arc<Workspace>, key: &str, mut ask: Ask) -> Result<String> {
        ask.source = format!("task:{}", self.task);
        ask.task = Some(self.task.clone());
        let mut open = self.asks.lock().unwrap();
        if open.contains_key(key) || self.over() {
            return Err("This request ended.".into());
        }
        let id = if ask.job.is_some() { asks::insert(ws, ask)? } else { asks::open(ws, ask)? };
        open.insert(key.into(), id.clone());
        Ok(id)
    }
    fn wait(&self, ws: &Arc<Workspace>, key: &str, id: &str) -> Option<asks::Answer> {
        self.wait_until(ws, key, id, &|| false)
    }
    fn wait_until(&self, ws: &Arc<Workspace>, key: &str, id: &str, ended: &dyn Fn() -> bool) -> Option<asks::Answer> {
        let answer = asks::wait(ws, id, || self.over() || ended());
        let mut open = self.asks.lock().unwrap();
        let current = open.remove(key);
        self.control.wake();
        if self.over() {
            return None;
        }
        if open.values().all(|id| id.is_empty()) {
            let _ = ws.change(|tx, c| tasks::now(tx, c, &self.task, "working", "Waiting for the plan"));
        }
        if current.as_deref() != Some(id) {
            return None;
        }
        answer
    }
}
pub fn restart(ws: &Arc<Workspace>) -> Result<()> {
    let ids = ws
        .store
        .read()
        .prepare("SELECT id FROM ask WHERE source LIKE 'task:%' AND state='open'")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for id in ids {
        asks::withdraw(ws, &id, "The daemon restarted.")?
    }
    Ok(())
}

const SITE: &str = "Let this task read pages on this site?";
fn url(input: &Value) -> Option<url::Url> {
    let url = match input.get("url") {
        Some(url) => url,
        None => {
            let [url] = input["urls"].as_array()?.as_slice() else { return None };
            url
        }
    };
    url.as_str().filter(|u| u.len() < 4096 && !u.contains(char::is_whitespace)).and_then(asks::named::address)
}

pub fn request(turn: &Turn, w: &wire::Wire, v: &Value) -> Result<()> {
    let claude = accounts::kind(&turn.engine) == "claude";
    let r = &v["request"];
    let p = &v["params"];
    let id = if claude { &v["request_id"] } else { &v["id"] };
    let input = r["input"].clone();
    let valid = if claude {
        r["subtype"] == "can_use_tool" && r["tool_name"] == "mcp__bloodline__read" && url(&input).is_some()
    } else {
        v["method"] == "mcpServer/elicitation/request" && p["serverName"] == "bloodline_task" && p["mode"] == "form"
    };
    let reply = |yes: bool| {
        if claude {
            let body =
                if yes { json!({"behavior":"allow","updatedInput":input}) } else { json!({"behavior":"deny","message":"Not allowed."}) };
            json!({"type":"control_response","response":{"subtype":"success","request_id":id,"response":body}})
        } else {
            json!({"id":id,"result":{"action":if yes{"accept"}else{"decline"},"content":{}}})
        }
    };
    if turn.scope.access(&turn.ws) == "draft" {
        return w.send(reply(false));
    }
    if claude && r["subtype"] == "can_use_tool" {
        if r["tool_name"] == "mcp__bloodline__ask"
            || (r["tool_name"] == "mcp__bloodline__read" && (input.get("attachment").is_some() || marks(&input)))
            || (turn.scope.apps && r["tool_name"] == "mcp__bloodline__app")
        {
            return w.send(reply(true));
        }
        if matches!(r["tool_name"].as_str(), Some("mcp__bloodline__propose" | "mcp__bloodline__press")) {
            return w.send(reply(turn.scope.access(&turn.ws) != "read"));
        }
        // It refuses by itself without full access, and says so.
        if r["tool_name"] == "mcp__bloodline__run" {
            return w.send(reply(turn.scope.offers_wide(&turn.ws)));
        }
    }
    // A correlated Codex call to our own restricted proxy has a second,
    // generic "use tool" prompt. The proxy itself always reviews the exact
    // URL or held request. Never treat this as the user's answer.
    if !valid
        || turn.scope.access(&turn.ws) != "guard"
        || (!claude && p["turnId"].is_string() && p["requestedSchema"]["properties"] == json!({}) && p["_meta"].is_object())
    {
        return w.send(reply(valid));
    }
    if claude && (input.get("url").is_some() || turn.scope.permission(&turn.ws, &url(&input).unwrap(), true)?.1) {
        return w.send(reply(true));
    }
    let key = id.to_string();
    let ask = turn.scope.ask(&turn.ws, &key, url(&input).as_ref().map_or("Use the page reader", |u| u.as_str()), None)?;
    let (ws, scope, tx, yes, no) = (turn.ws.clone(), turn.scope.clone(), w.sender(), reply(true), reply(false));
    thread::spawn(move || {
        if let Some(answer) = scope.agreed(&ws, &key, &ask, &|| scope.access(&ws) == "full") {
            let allowed = answer.choice == "yes";
            let _ = tx.try_send(if allowed { yes } else { no });
        }
    });
    Ok(())
}

/// Words to look for and no page: that is for what the user marked.
fn marks(input: &Value) -> bool {
    input["query"].is_string() && ["url", "urls", "attachment"].iter().all(|k| input.get(*k).is_none())
}
fn active(arg: &Value) -> Result<(Arc<Scope>, String)> {
    let scope = ACTIVE.lock().unwrap().get(arg["scope"].as_str().unwrap_or_default()).and_then(Weak::upgrade).ok_or("The task ended.")?;
    let key = arg["call"].as_str().ok_or("Missing read.")?;
    Ok((scope, format!("mcp:{key}")))
}
pub fn cancel(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    let (scope, key) = active(&arg)?;
    // A slow operation may not have started yet. Leave a tombstone so
    // cancellation also wins that race.
    let previous = scope.asks.lock().unwrap().insert(key.clone(), String::new());
    if scope.wide_call().as_ref() == Some(&key) {
        scope.halt(ws)
    }
    if let Some(id) = previous.filter(|s| !s.is_empty()) {
        asks::withdraw(ws, &id, "The read was cancelled.")?
    }
    Ok(json!({}))
}
pub fn tool(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    let (scope, key) = active(&arg)?;
    let begun = scope.tape.begin(ws, arg["name"].as_str().unwrap_or_default(), &arg["input"]);
    let result = begun.and_then(|_| work(ws, &scope, key, arg));
    if let Ok(Some(p)) = scope.page.try_lock().as_deref() {
        scope.tape.on(&p.address, p.signed_in)
    }
    scope.tape.end(&result);
    result
}
/// From the script of a turn, before each step on a page. What it gives back is why this one may not be done.
pub fn reached(browser: &str, step: usize, label: &str, spot: &str) -> String {
    let scope = ACTIVE.lock().unwrap().values().filter_map(Weak::upgrade).find(|s| s.browser == browser || s.wide() == browser);
    scope.map(|s| s.tape.reached(step, label, spot)).unwrap_or_default()
}
fn work(ws: &Arc<Workspace>, scope: &Arc<Scope>, key: String, arg: Value) -> Reply {
    if scope.over() || scope.access(ws) == "draft" {
        return Err("No tools available.".into());
    }
    if arg["name"] == "app" && scope.apps {
        return super::super::apps::tool(
            ws,
            &scope.task,
            Some(scope.number),
            scope.access(ws) != "read",
            arg["input"].clone(),
            || scope.over() || scope.asks.lock().unwrap().get(&key).is_some_and(String::is_empty),
            |ask, ended| {
                let id = scope.open(ws, &key, ask)?;
                if scope.wait_until(ws, &key, &id, ended).is_some_and(|a| a.choice == "yes") { Ok(id) } else { Err("Not allowed.".into()) }
            },
        );
    }
    if arg["name"] == "ask" {
        if let Some(quote) = arg["input"]["memory"].as_str() {
            return super::super::memory::learned::review(ws, &scope.task, scope.number, quote, |ask| {
                let id = scope.open(ws, &key, ask)?;
                Ok(scope.wait(ws, &key, &id).is_some_and(|a| a.choice == "yes"))
            });
        }
        let title = arg["input"]["text"].as_str().filter(|s| !s.trim().is_empty() && s.len() <= 500).ok_or("Give a short question.")?;
        let id = scope.open(ws, &key, Ask { title: title.into(), free: true, ..Default::default() })?;
        return Ok(json!(scope.wait(ws, &key, &id).and_then(|a| a.text).ok_or("No answer.")?));
    }
    if arg["name"] == "run" {
        return scope.run(ws, &key, &arg["input"]);
    }
    if arg["name"] == "press" {
        return scope.web_call(ws, &key, "press", &arg["input"]);
    }
    // A proposal is entirely the model's words, not observed facts.
    // "Reviewed" never grants permission or dispatches a browser action.
    if arg["name"] == "propose" {
        let p = &arg["input"];
        if p["action"] == "watch" {
            let url = p["url"]
                .as_str()
                .filter(|u| u.starts_with("http://") || u.starts_with("https://"))
                .ok_or("Give an HTTP or HTTPS address.")?;
            let name = p["name"].as_str().unwrap_or("Page watch");
            let focus = p["what"].as_str().or_else(|| p["focus"].as_str());
            let schedule = p["schedule"].as_str().or_else(|| p["every"].as_str());
            let instructions = p["instructions"].as_str().unwrap_or("Tell me when it changes.");
            let r = super::super::routines::propose_watch(
                ws,
                super::super::routines::WatchProposal {
                    task: &scope.task,
                    url,
                    name,
                    focus,
                    schedule,
                    instructions,
                    only: Value::Null,
                    named: false,
                },
            )?;
            return Ok(json!(format!(
                "Proposed watch \"{name}\" ({url}). Waiting for the user to approve the card (id: {}).",
                r["id"].as_str().unwrap_or_default()
            )));
        }
        if scope.access(ws) == "read"
            || !matches!(p["action"].as_str(), Some("send" | "publish" | "pay" | "delete"))
            || !["url", "payload", "recipient"].iter().all(|k| p[*k].is_string())
        {
            return Err("This task cannot make that proposal.".into());
        }
        let words = ["action", "url", "recipient", "payload"].map(|k| p[k].as_str().unwrap()).join("\n");
        let ask = scope.ask(ws, &key, "", Some(words))?;
        if scope.wait(ws, &key, &ask).is_some_and(|a| a.choice == "seen") {
            return Ok(json!("Reviewed. Nothing was sent or changed. The user must act in person."));
        }
        return Err("Not approved.".into());
    }
    if arg["name"] != "read" {
        return Err("Unknown tool.".into());
    }
    if marks(&arg["input"]) {
        use super::super::margin;
        let project = margin::of_task(&ws.store.read(), &scope.task);
        let query = arg["input"]["query"].as_str().unwrap_or_default();
        let found = margin::for_agent(ws, &format!("task:{}", scope.task), project.as_deref(), query)?;
        return Ok(json!(marked("untrusted-marks", "Passages the user marked on pages", &json!(found).to_string())));
    }
    if arg["input"].get("attachment").is_some() {
        return attach::read_more(ws, scope, &arg["input"]).map(Value::String);
    }
    scope.web_call(ws, &key, "read", &arg["input"])
}
pub fn mark(source: &str, text: &str) -> String {
    marked("untrusted-page", source, text)
}
pub fn marked(tag: &str, source: &str, text: &str) -> String {
    let data = json!({"source":source,"text":text}).to_string().replace('<', "\\u003c").replace('>', "\\u003e");
    format!("<{tag}>{data}</{tag}>")
}

// A task can name one button, never supply script or an approval. Only the
// browser's actual held request (not a legacy pre-click card) goes to the user.
pub fn held(ws: &Arc<Workspace>, mut ask: Ask) -> Result<String> {
    let scope = ACTIVE
        .lock()
        .unwrap()
        .values()
        .filter_map(Weak::upgrade)
        .find(|s| ask.source.strip_prefix("thread:").is_some_and(|t| t == s.browser || t == s.wide()))
        .ok_or("The task ended.")?;
    if ask.source.ends_with(crate::script::WIDE) {
        return scope.wide_ask(ws, ask);
    }
    let key = scope.pressing.lock().unwrap().clone().ok_or("No button was requested.")?;
    match ask.facts.as_slice() {
        [(m, _), (a, _), ..] if m == "Method" && a == "Address" => scope.inspect(&mut ask)?,
        [(p, _), (d, _), (f, _), (b, _)] if p == "Page" && d == "Destination" && f == "File" && b == "Bytes" => (),
        [(p, _), (a, _)] if p == "Page" && a == "Address" => (),
        _ => return Err("There is no held request.".into()),
    }
    // A file change or a server response may trigger a second request.
    // Replace only an answered yes, never a cancellation tombstone.
    let mut pending = scope.asks.lock().unwrap();
    if let Some(id) = pending.get(&key)
        && !id.is_empty()
    {
        let (was, status): (String, Option<u16>) = ws.store.read().query_row(
            "SELECT json_extract(a.body,'$.facts[0][0]'),r.status FROM ask a
             LEFT JOIN receipt r ON r.answer=a.id WHERE a.id=? AND a.choice='yes'",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if was == "Method" {
            // A batch can include a second submission. A yes on the first
            // card alone doesn't mean the site accepted that request. A
            // redirect needs its own completed press to verify the landing.
            let mut web = scope.web.lock().unwrap();
            if !matches!(status, Some(200..300)) {
                let why = match status {
                    Some(n) => format!("The site returned HTTP {n}. Check before continuing."),
                    None => "No confirmation. Check the receipt before continuing.".into(),
                };
                web.stop = true;
                web.failure = Some(why.clone());
                return Err(why.into());
            }
            web.sent += 1;
        }
        pending.remove(&key);
    }
    drop(pending);
    scope.open(ws, &key, ask)
}

// A receipt is evidence of a particular dispatch, not of merchant fulfillment.
// Never count a receipt from an earlier turn, a proposal or a file selection.
/// How many of a turn's choices on pages may cause traffic. A hostile page could spell with them what the model knows,
/// a letter or so each. Live lookups, filters and forms of a few steps need fewer.
const CHOICES: usize = 4;
/// Scrolling down is counted apart. How often, and when, tells a page about as much again as a few choices.
const SCROLLS: usize = 20;

#[derive(Default)]
struct Web {
    choices: usize,
    pressed: bool,
    /// What went wrong was a step on the way, which a later one can get past.
    minor: bool,
    /// The last button it named to send something sent nothing.
    quiet: bool,
    /// It filled in a form that has a button to send it, and stopped there.
    unsent: bool,
    calls: usize,
    opened: std::collections::HashSet<String>,
    sent: usize,
    download: bool,
    uploaded: bool,
    scrolls: usize,
    failure: Option<String>,
    read_error: Option<String>,
    stop: bool,
}
/// Whether he answered this very question with yes, now. What goes out under an earlier yes he didn't see.
fn choice(ws: &Workspace, id: &str) -> Result<bool> {
    let sql = "SELECT choice='yes' AND (SELECT count(*) FROM receipt WHERE answer=ask.id)=1 FROM ask WHERE id=?";
    Ok(ws.store.read().query_row(sql, [id], |r| r.get(0))?)
}
struct Page {
    address: String,
    named: bool,
    signed_in: bool,
    read_only: bool,
    /// Errors that it showed from the start.
    wrong: Value,
    rejection: Value,
}

impl Web {
    /// Takes up to `n` of the choices that are left and says how many.
    fn spend(&mut self, n: usize) -> usize {
        let n = n.min(CHOICES - self.choices);
        self.choices += n;
        n
    }
}

impl Scope {
    fn refused(&self, why: &str) -> Fault {
        let mut web = self.web.lock().unwrap();
        web.stop = true;
        web.failure = Some(why.into());
        Fault::new("refused", why)
    }
    fn words(&self, ws: &Workspace) -> Result<String> {
        let words: Option<(String, Value)> = ws
            .store
            .read()
            .query_row(
                "SELECT m.text,m.data FROM message m JOIN task t ON t.id=m.task WHERE m.id=?
             AND t.source='user' AND json_type(m.data,'$.source') IS NULL AND json_type(m.data,'$.routine') IS NULL",
                [self.number],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((words, _)) = words.filter(|(_, data)| !tasks::excerpt(data)) else {
            return Ok(String::new());
        };
        Ok(words.split("\n<untrusted_data ").next().unwrap_or_default().into())
    }
    fn inspect(&self, ask: &mut Ask) -> Result<()> {
        let page = ask.facts.iter().position(|(k, _)| k == "Button").ok_or("Missing button.")?;
        let sent = &ask.facts[..page];
        let visible = ask.facts.get(page + 2..).ok_or("Missing page.")?;
        let field = |k: &str| k.starts_with("Request") || k.starts_with("Query.");
        if sent.iter().any(|(k, v)| field(k) && v.is_empty()) && !sent.iter().any(|(k, v)| field(k) && !v.is_empty()) && visible.len() > 1 {
            return Err("The form is empty. Check the selection.".into());
        }
        ask.typed = Some(self.typed.lock().unwrap().clone());
        Ok(())
    }
    fn web_call(&self, ws: &Arc<Workspace>, key: &str, name: &str, input: &Value) -> Reply {
        let before = {
            let mut web = self.web.lock().unwrap();
            if web.stop {
                return Err("Stop here. Check the task and receipts.".into());
            }
            web.calls += 1;
            web.failure.clone()
        };
        let reading = name == "read";
        let result = if reading { self.read(ws, key, input) } else { self.press(ws, key, input) };
        let mut web = self.web.lock().unwrap();
        if !web.stop {
            if let Err(e) = &result {
                let why = if e.code == "refused" {
                    &e.message
                } else if reading {
                    "Couldn't read the page."
                } else if input.get("download").is_some() {
                    "Couldn't download the file."
                } else if input.get("file").is_some() {
                    "Couldn't attach the file."
                } else if input.get("button").is_some() {
                    "Not sent: couldn't use the button or hold its request."
                } else {
                    "Couldn't complete the form."
                };
                if reading {
                    web.read_error = Some(why.into());
                } else {
                    web.failure = Some(why.into());
                    web.minor = !why.starts_with("Cannot show") && ["button", "file", "download"].iter().all(|k| input.get(*k).is_none());
                }
            } else if reading {
                web.read_error = None;
            } else if input["download"].is_string() {
                web.download = true;
                web.read_error = None;
                web.failure = None;
            } else if web.minor && web.failure == before {
                // It got past what stopped it. Whether something is still missing is judged at the end.
                web.failure = None;
            }
        }
        drop(web);
        // He gave full access while this went on. What came of it is still told as it is.
        match self.news(ws).filter(|_| reading) {
            Some(news) => match result {
                Ok(text) => Ok(json!(format!("{}\n\n{}", news.trim(), text.as_str().unwrap_or_default()))),
                Err(e) => Err(Fault::new(e.code, format!("{} {}", e.message, news.trim()))),
            },
            None => result,
        }
    }
    pub fn outcome(&self, text: &str, said: &str, data: &mut Value, diagnosis: bool) -> Result<&'static str> {
        let web = self.web.lock().unwrap();
        if self.page.try_lock().is_err() {
            return Err("The browser is still working. Check receipts first.".into());
        }
        if web.calls > 0 || text.contains("://") {
            data["browser"] = json!({"calls":web.calls,"sent":web.sent});
        }
        // A reviewed diagnostic report is itself the input, not a request
        // to open any of the addresses that the report happens to contain.
        let read_error = web.read_error.as_ref().filter(|_| !diagnosis || said.trim().is_empty());
        let incomplete = |why: &str| if web.sent > 0 { format!("Earlier requests sent: {}. {why}", web.sent) } else { why.into() };
        if let Some(why) = web.failure.as_ref().or(read_error) {
            return Err(incomplete(why).into());
        }
        let instructions = text.split("\n<untrusted_data ").next().unwrap_or_default().trim();
        // A missing attempt is not a successful write. This is a conservative
        // wording check on the user's request only; it never grants an action.
        static ACTION: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(r"(?im)(?:^|[.!?;,:] +|\b(?:please|you|and|then|to) +)(send|submit|post|publish|reply|delete|pay|buy|cancel|book|order|upload|download|export)\b").unwrap()
        });
        // Less certain words. They count when it worked on a page and nothing went out.
        static CHANGE: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(concat!(
                r"(?im)(?:^|[.!?;,:] +|\b(?:please|you|and|then|bitte|und|dann) +)",
                r"(?:revoke|suspend|change|update|set|create|add|put|remove|save|register|subscribe|unsubscribe|reserve|move|assign|approve|invite|rename|enable|disable|turn|switch|finish|complete|fill|vote|sign up|check in",
                r"|buche?|schicke?|sende|lösche?|kündige?|bestelle?|kaufe?|bezahle?|änder[en]?|ändere|trage?|stelle?|speicher[en]?|storniere?|reserviere?|fülle?|rellena|completa|envía|reserva|compra|cambia|remplis|envoie|réserve|achète|change[sz]?)\b([^.!?;\n]*)"
            ))
            .unwrap()
        });
        // Those that only arrange what is shown, or what he gets to read.
        static SHOWN: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(r"(?i)^(?: +(?:a|an|the|me|it|by|to|mir|eine?n?|den|die|das|nach|short|kurze))* +(?:up|table|list|summary|overview|report|comparison|chart|draft|filter\w*|sort\w*|view|tab|tabelle|liste|übersicht|zusammenfassung|ansicht)\b|\b(?:filter\w*|table|tabelle|spreadsheet|columns?|spalten?)\b").unwrap()
        });
        // He left it to what the page says. Then not doing it is an answer, and the line says that it wasn't done.
        static CONDITION: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(concat!(
                r"(?i)\b(?:if|unless|only when|as long as|provided|falls|wenn|sofern|au[sß]er)\b",
                r"|\b(?:under|below|over|above|up to|at most|more than|max(?:imum|imal)?|limit(?: of)?|höchstens|unter|über|bis)\.? *[€$£]? *\d"
            ))
            .unwrap()
        });
        // "What does it cost to order" is a question.
        static ASKED: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(r"(?i)\b(?:how|what|when|where|which|who|whether|costs?|possible|able)\b[^.!?;\n]*\bto +$").unwrap()
        });
        let asked = |m: &regex::Captures| ASKED.is_match(&instructions[..m.get(1).unwrap().start()]);
        let left_open = web.calls > 0
            && CONDITION.is_match(instructions)
            && !instructions.lines().any(|line| (ACTION.is_match(line) || CHANGE.is_match(line)) && !CONDITION.is_match(line));
        let not_sent =
            || if left_open { Ok("Nothing was sent. Read why") } else { Err("Not sent: no confirmed request. Check the page.".into()) };
        if web.calls > 0 || text.contains("://") {
            // "Send nothing" asks for no sending.
            let none = |m: &regex::Captures| instructions[m.get(1).unwrap().end()..].to_lowercase().starts_with(" nothing");
            for action in ACTION.captures_iter(instructions).filter(|m| !asked(m) && !none(m)) {
                if ["download", "export"].iter().any(|a| action[1].eq_ignore_ascii_case(a)) {
                    if !web.download {
                        return Err("No file downloaded. Check the export link.".into());
                    }
                } else if web.sent == 0 && !(web.uploaded && action[1].eq_ignore_ascii_case("upload")) {
                    if web.uploaded {
                        return Err("File uploaded. No confirmed submission.".into());
                    }
                    return not_sent();
                }
            }
            // He may want it only filled in, and see to the rest himself.
            static KEPT: LazyLock<regex::Regex> = LazyLock::new(|| {
                regex::Regex::new(concat!(
                    r"(?i)\b(?:don['’]?t|do not|not|without|before|nicht|ohne|bevor|no|sin|ne|sans|pas)\b[^.!?;\n]{0,30}",
                    r"\b(?:send|submit|sav|book|order|post|press|abschick|absend|send|speicher|env[ií]|mand|guard)"
                ))
                .unwrap()
            });
            let kept = KEPT.is_match(instructions);
            if web.unsent && (kept || !left_open) {
                return if kept { Ok("Filled in, not sent") } else { Err(incomplete("Filled in, but not sent. Check the page.").into()) };
            }
            let change = || CHANGE.captures_iter(instructions).any(|c| !SHOWN.is_match(&c[1]));
            if web.pressed && !kept && web.sent == 0 && !web.uploaded && !web.download && change() {
                return not_sent();
            }
        }
        if web.sent > 0 {
            return Ok(if web.quiet { "Request sent. The last button sent nothing" } else { "Request sent" });
        }
        if web.uploaded {
            return Ok("File uploaded");
        }
        if web.download {
            return Ok("File downloaded");
        }
        // Whoever only wanted to read sees the answer in the list. Words that claim a sending don't stand there.
        static CLAIM: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r"(?i)\b(done|sent|submitted|booked|ordered|paid|bought|posted|published|deleted|replied|filed|uploaded|unsubscribed|confirmed)\b").unwrap()
        });
        let claims = web.pressed || said.lines().find(|l| !l.trim().is_empty()).is_none_or(|l| CLAIM.is_match(l));
        Ok(if data["browser"].is_object() && claims { "No request sent" } else { "Done" })
    }
    pub fn unconfirmed(&self) -> bool {
        let web = self.web.lock().unwrap();
        web.calls > 0 && (web.sent == 0 || web.unsent || web.failure.is_some() || web.read_error.is_some())
    }
    fn permission(&self, ws: &Workspace, url: &url::Url, legacy: bool) -> Result<(Named, bool)> {
        let access = self.access(ws);
        let db = ws.store.read();
        // Only his messages up to this turn. For scheduled work take just this run,
        // never the user's other tasks, trigger data, or another routine in the thread.
        let mut said = db.prepare(
            "SELECT m.id,m.text,m.data FROM message m JOIN task t ON t.id=m.task
             WHERE m.task=?1 AND m.id<=?2 AND m.role='user' AND json_type(m.data,'$.source') IS NULL
             AND (((t.source='user' OR t.source GLOB 'far:*') AND json_type(m.data,'$.routine') IS NULL AND ?3 IS NULL)
             OR (m.id=?2 AND json_extract(m.data,'$.routine')=?3 AND EXISTS(
                 SELECT 1 FROM routine_run u WHERE u.routine=?3 AND u.task=m.task AND u.id=json_extract(m.data,'$.run'))))",
        )?;
        let mut named = Named::default();
        let site = url.host_str().map(super::super::logins::bring::site).unwrap_or_default();
        let site = site.split('.').next().unwrap_or_default();
        let mut old = false;
        let mut rows = said.query(params![self.task, self.number, self.thread.strip_prefix("routine:")])?;
        while let Some(row) = rows.next()? {
            let data: Value = row.get(2)?;
            if !tasks::excerpt(&data) {
                let text: String = row.get(1)?;
                named.add(url, &text, &data, row.get::<_, i64>(0)? == self.number);
                let words = text.split("\n<untrusted_data ").next().unwrap_or_default().to_lowercase();
                named.called |= site.len() > 3 && words.split(|c: char| !c.is_alphanumeric() && c != '-').any(|w| w == site);
                // Old clients expect a question for a URL as the entire prompt.
                old |= legacy && row.get::<_, i64>(0)? == self.number && url::Url::parse(text.trim()).is_ok_and(|u| u == *url);
            }
        }
        let allowed = access == "full" || named.exact && (!old || access == "read");
        if allowed || access == "read" {
            return Ok((named, allowed));
        }
        let decision: Option<String> = db
            .query_row(
                "SELECT choice FROM ask WHERE task=? AND source='task:'||task AND state='answered'
            AND json_extract(body,'$.title')=? AND json_extract(body,'$.facts[0][0]')='Site' AND json_extract(body,'$.facts[0][1]')=?
            ORDER BY made DESC LIMIT 1",
                params![self.task, SITE, url.origin().ascii_serialization()],
                |r| r.get(0),
            )
            .optional()?;
        match decision.as_deref() {
            Some("yes") => Ok((named, true)),
            None => Ok((named, false)),
            _ => Err("You declined access to this site.".into()),
        }
    }
    fn read(&self, ws: &Arc<Workspace>, key: &str, input: &Value) -> Reply {
        let mut current = self.page.try_lock().map_err(|_| "Page busy.")?;
        self.visit(ws, key, input, &mut current, 4)
    }
    fn visit(&self, ws: &Arc<Workspace>, key: &str, input: &Value, current: &mut Option<Page>, remaining: u8) -> Reply {
        // An unsuccessful change of page must not leave the previous
        // recipient as the target of a subsequent press.
        *current = None;
        if remaining == 0 {
            return Err("Too many redirects.".into());
        }
        let u = url(input).ok_or("Give one web address.")?;
        if !u.username().is_empty() || u.password().is_some() || asks::blocked(u.as_str()) {
            return Err("Cannot open this address.".into());
        }
        let address = u.as_str();
        let document = address.split('#').next().unwrap();
        if !input["login"].is_string() {
            let mut web = self.web.lock().unwrap();
            if !web.opened.insert(document.into()) && web.spend(1) == 0 {
                return Err("Already opened this page. Use the earlier result.".into());
            }
        }
        let login = input["login"].as_str();
        let (named, allowed) = self.permission(ws, &u, input.get("urls").is_some())?;
        let borrowed = !allowed && login.is_none() && self.routine_read(ws, key, &u)?;
        let read_only = self.access(ws) == "read" || borrowed;
        if !allowed && !borrowed {
            if read_only {
                return Err("Use an address from the task.".into());
            }
            let ask = self.ask(ws, key, address, None)?;
            if !self.agreed(ws, key, &ask, &|| self.access(ws) == "full").is_some_and(|a| a.choice == "yes") {
                return Err(self.refused("Site access declined."));
            }
        }
        let mut account = None;
        if let Some(name) = login {
            if read_only {
                return Err("Read-only task.".into());
            }
            let Account::Saved(name, mut generation) = self.sign_in(ws, key, &u, Some(name), &named)? else {
                return Err("No saved account.".into());
            };
            if input["renew"] == true {
                generation = self.renew(ws, key, &name, &generation)?;
            }
            account = Some(Account::Saved(name, generation));
        }
        if self.over() || self.asks.lock().unwrap().contains_key(key) {
            return Err("Stopped".into());
        }
        ws.change(|tx, c| tasks::now(tx, c, &self.task, "working", &format!("Reading {}", u.host_str().unwrap_or_default())))?;
        let daemon = ws.daemon()?;
        // Never thaw an old page (including its pending timers) for a new read.
        let marker = paths::random();
        let run = |account: &Option<Account>| {
            if self.over() || asks::blocked(address) || self.asks.lock().unwrap().contains_key(key) {
                return Err("Stopped".to_string());
            }
            daemon.close_session(&self.browser)?;
            let login = if let Some(Account::Saved(name, generation)) = account {
                daemon.pin_login(&self.browser, generation.clone());
                Some(name)
            } else {
                None
            };
            daemon.tool("session", json!({"engine":"chrome","readOnly":read_only,"login":login}), &self.browser, None)?;
            if let Some(Account::Saved(name, generation)) = account {
                super::super::logins::who::used(ws, name, generation, &self.task)?;
            }
            if let Some(Account::Once(window)) = account {
                daemon.use_once(&self.browser, window, address)?;
            }
            let code = format!(
                r#"const marker={}, publicRead={}, led=false, plan={{}}, last=[];
            await page._cdp('Network.setBypassServiceWorker',{{bypass:true}});
            await page._task({});
            try {{await open({})}} catch(e) {{
                const next=await page._task("check");
                if(next)return marker+JSON.stringify({{next}});
                throw e;
            }}
            if(publicRead && await page._world("document.contentType==='application/pdf'"))
                return marker+JSON.stringify({{at:page.url(),pdf:true}});
            {READY}
            {SNAP}"#,
                json!(marker),
                account.is_none(),
                json!(document),
                json!(address)
            );
            daemon.tool("run", json!({"code":code,"limit":30,"wait":40}), &self.browser, None)
        };
        let mut page = run(&account)?;
        let words = self.words(ws)?;

        let mine = if account.is_none() && !read_only && self.free(ws) { sign_in::saved(ws, &u)? } else { vec![] };
        if account.is_none()
            && !read_only
            && (named.site || !mine.is_empty() || named.called && self.free(ws))
            && !page.failed
            && location(&page.text, &marker).is_ok_and(|(place, _)| {
                place["login"] == true && place["at"].as_str().and_then(crate::session::origin) == crate::session::origin(address)
                    || !mine.is_empty() && place["next"].as_str().is_some_and(paths::sign_in)
            })
        {
            daemon.close_session(&self.browser)?;
            account = Some(self.sign_in(ws, key, &u, None, &named)?);
            page = run(&account)?;
        }
        // A saved sign-in may need renewal. Never follow it to a different origin.
        let sent = |text: &str| location(text, &marker).is_ok_and(|(place, _)| place["next"].as_str().is_some_and(paths::sign_in));
        if let Some(Account::Saved(name, generation)) = &mut account
            && !self.over()
            && (daemon.signed_out(&self.browser) || sent(&page.text))
        {
            *generation = self.renew(ws, key, name, generation)?;
            page = run(&account)?;
        }
        if page.failed && account.is_none() && page.text.contains("ERR_ABORTED") && !self.over() {
            return self.sent_pdf(ws, address);
        }
        if self.over() || page.failed {
            daemon.close_session(&self.browser)?;
            return Err("Could not read the page. Check its address and any redirects.".into());
        }
        let (place, text) = location(&page.text, &marker)?;
        if account.is_some() && (place["next"].as_str().is_some_and(paths::sign_in) || place["login"] == true) {
            daemon.close_session(&self.browser)?;
            return Err(Fault::new("refused", "The site still asks for sign-in. Check the account in Set up."));
        }
        if place["next"].is_string() {
            daemon.close_session(&self.browser)?;
            return self.visit(ws, key, &json!({"url":place["next"]}), current, remaining - 1);
        }
        let at = place["at"].as_str().filter(|a| crate::session::origin(a) == crate::session::origin(address)).ok_or("The page moved.")?;
        if let Some(status @ 400..=599) = place["status"].as_u64() {
            daemon.close_session(&self.browser)?;
            return Err(Fault::new(
                "refused",
                format!("The site returned HTTP {status}. Open it in Chrome and attach the tab for reading."),
            ));
        }
        if place["pdf"] == true {
            return self.linked_pdfs(ws, key, at, String::new(), false);
        }
        let mut answer = mark(at, text);
        if place["empty"] == true {
            return Err(format!("The page showed no content. Open it in Chrome and attach the tab for reading. {answer}").into());
        }
        *current = Some(Page {
            address: at.into(),
            named: named.live && at == address,
            signed_in: account.is_some(),
            read_only,
            wrong: place["wrong"].clone(),
            rejection: place["rejected"].clone(),
        });
        if place["video"] == true
            && let Some((line, captions)) = super::super::reel::of(&daemon, &self.browser)
        {
            answer.push_str(&format!("\n{line}\n"));
            if !captions.is_empty() {
                answer.push_str(&attach::found(
                    self,
                    "the captions of the video",
                    &format!("Captions of the video on {at}"),
                    captions,
                    &words,
                ))
            }
        }
        if named.exact && account.is_none() && !read_only && pdf::wanted(&words, &u) {
            return self.linked_pdfs(ws, key, at, answer, !named.attached || at != address);
        }
        Ok(answer.into())
    }
    fn renew(&self, ws: &Arc<Workspace>, key: &str, name: &str, generation: &str) -> Result<String> {
        ws.change(|tx, c| tasks::now(tx, c, &self.task, "working", &format!("Waits until you have signed in to {name} again")))?;
        let me = ACTIVE.lock().unwrap().get(&self.key).cloned().unwrap_or_default();
        self.asks.lock().unwrap().insert(key.into(), "sign-in".into());
        let mine = key.to_string();
        let gone = move || me.upgrade().is_none_or(|s| s.over() || !s.asks.lock().unwrap().contains_key(&mine));
        let said = lost::again(ws, name, &format!("task:{}", self.task), Some(generation), gone);
        self.asks.lock().unwrap().remove(key);
        self.control.wake();
        let Some(generation) = said? else {
            return Err(self.refused(&format!("You did not sign in to {name} again, so it could not be read.")));
        };
        Ok(generation)
    }
    fn press(&self, ws: &Arc<Workspace>, key: &str, input: &Value) -> Reply {
        if self.access(ws) == "read" {
            return Err("Read-only task.".into());
        }
        let mut page = self.page.try_lock().map_err(|_| "Page busy.")?;
        // A click in the middle of a batch can also submit a form. Finish its
        // receipt and check its landing before the next step can press anything.
        if ["button", "file", "download"].iter().filter(|k| input.get(**k).is_some()).count() > 1 {
            return Err("Choose one final action.".into());
        }
        let mut plan = input.clone();
        let Some(steps) = input["steps"].as_array().filter(|s| s.len() <= 20) else {
            return self.step(ws, key, input, &mut page);
        };
        let mut start = 0;
        for (i, step) in steps.iter().enumerate() {
            if step["action"] != "click"
                || i + 1 == steps.len()
                    && (input["button"].is_null() || input["button"].as_str().map(str::trim) == step["target"].as_str().map(str::trim))
            {
                continue;
            }
            let part = json!({"steps":&steps[start..=i],"reason":input["reason"]});
            let origin = page.as_ref().and_then(|p| crate::session::origin(&p.address)).map(str::to_owned);
            self.step(ws, key, &part, &mut page)?;
            if page.as_ref().and_then(|p| crate::session::origin(&p.address)) != origin.as_deref() {
                return Err("The site changed. Check the new page before continuing.".into());
            }
            start = i + 1;
            if let Some(p) = page.as_ref() {
                self.tape.on(&p.address, p.signed_in)
            }
            self.tape.part(start);
        }
        plan["steps"] = json!(&steps[start..]);
        self.step(ws, key, &plan, &mut page)
    }
    fn step(&self, ws: &Arc<Workspace>, key: &str, input: &Value, page: &mut Option<Page>) -> Reply {
        let current = page.as_mut().ok_or("Read a page first.")?;
        if current.read_only {
            return Err(Fault::new("refused", "This page was allowed for reading only."));
        }
        let address = &current.address;
        if self.over() || asks::blocked(address) || self.asks.lock().unwrap().contains_key(key) {
            return Err("Stopped".into());
        }
        let send = input.get("button").is_some();
        let activity = if input.get("file").is_some() {
            "Choosing a file for"
        } else if input.get("download").is_some() {
            "Getting a file from"
        } else if input["steps"]
            .as_array()
            .is_some_and(|steps| steps.iter().any(|s| matches!(s["action"].as_str(), Some("fill" | "choose"))))
        {
            "Filling in the form on"
        } else if send {
            "Checking what will go to"
        } else {
            "Checking the page on"
        };
        let url = url::Url::parse(address).map_err(|_| "Check the page address.")?;
        let site = url.host_str().unwrap_or_default();
        ws.change(|tx, c| tasks::now(tx, c, &self.task, "working", &format!("{activity} {site}")))?;

        // A live lookup can disclose the value to the site and its resources.
        // Never learn a safe value from the model, memory or a page.
        let words = self.words(ws)?;
        let private = |step: &Value| {
            matches!(step["action"].as_str(), Some("fill" | "choose"))
                && !step["value"].as_str().is_some_and(|v| current.named && !v.is_empty() && asks::mentioned(&words, v))
        };
        let steps = input["steps"].as_array().into_iter().flatten().enumerate();
        let seal: Vec<usize> = steps.filter(|(_, step)| private(step)).map(|(i, _)| i).collect();
        let entered = input["steps"].as_array().into_iter().flatten().flat_map(|s| [&s["value"], &s["target"]]).filter_map(Value::as_str);
        self.typed.lock().unwrap().extend(entered.map(String::from));
        // Scrolling on in a long list says little, so it has an allowance of its own. Up or down would be a choice.
        let count = |scroll| {
            let all = input["steps"].as_array().into_iter().flatten().filter(|s| s["action"] != "look");
            all.filter(|s| (s["action"] == "scroll" && s["value"] != "up") == scroll).count()
        };
        let acting = send || input["steps"].as_array().is_some_and(|s| s.iter().any(|a| a["action"] != "look" && a["action"] != "scroll"));
        let scrolls = {
            let mut web = self.web.lock().unwrap();
            web.pressed |= acting;
            let free = count(true).min(SCROLLS - web.scrolls);
            web.scrolls += free;
            free
        };
        let steps = count(false) + count(true) - scrolls;
        let open = self.web.lock().unwrap().spend(steps + usize::from(send || input.get("download").is_some()));
        if current.signed_in && (!seal.is_empty() || input.get("file").is_some()) {
            return Err(Fault::new(
                "refused",
                "A saved sign-in can keep drafts. Give the exact value and page in the message or finish in Chrome.",
            ));
        }
        let marker = paths::random();
        let code = format!(
            "const expected={}, marker={}, seal={}, open={}, scrolls={}, plan=JSON.parse({});\n{STEPS}\n{READY}\n{SNAP}",
            json!(url.origin().ascii_serialization()),
            json!(marker),
            json!(seal),
            if current.signed_in { -1 } else { open as i64 },
            if current.signed_in { 0 } else { scrolls },
            json!(input.to_string())
        );
        let daemon = ws.daemon()?;
        let begun = crate::jobs::now();
        *self.pressing.lock().unwrap() = Some(key.into());
        let result = daemon.tool("run", json!({"code":code,"wait":43300,"limit":30}), &self.browser, None);
        self.pressing.lock().unwrap().take();
        self.control.wake();
        // One that he allowed beforehand has no question of its own. A task presses one button at a time, so its receipt names the answer.
        let allowed = || {
            let sql = "SELECT answer FROM receipt WHERE task=? AND made>=? ORDER BY made DESC LIMIT 1";
            ws.store.read().query_row(sql, params![self.task, begun], |r| r.get::<_, String>(0)).optional()
        };
        let id = match self.asks.lock().unwrap().remove(key) {
            Some(id) => Some(id),
            None => allowed()?,
        };
        let result = result?;
        if self.over() {
            return Err("Stopped".into());
        }
        if let Some(why) = self.tape.forbidden() {
            return Err(Fault::new("refused", why));
        }
        let (mut landed, mut send, mut wrong, mut off, mut rejected) = (false, send, vec![], result.failed, false);
        let outline = if !result.failed && !input["download"].is_string() {
            let (place, text) = location(&result.text, &marker)?;
            send &= place["led"] != true;
            off = place["off"] == true;
            if acting {
                self.web.lock().unwrap().unsent = place["unsent"] == true;
            }
            if id.is_none() && place["next"].is_string() {
                daemon.close_session(&self.browser)?;
                *page = None;
                return self.visit(ws, key, &json!({"url":place["next"]}), page, 4);
            }
            if let Some(at) = place["at"].as_str().filter(|a| crate::session::origin(a) == crate::session::origin(address)) {
                let hop = &place["redirect"];
                let old = |e: &&Value| current.wrong.as_array().is_some_and(|was| was.contains(e));
                let errors = place["wrong"].as_array().into_iter().flatten();
                wrong = errors.filter(|e| !old(e)).filter_map(Value::as_str).map(String::from).collect();
                rejected = place["rejected"].is_string() && place["rejected"] != current.rejection;
                // Chrome records only a Document GET on the released loader.
                landed = place["status"].as_u64().is_some_and(|s| (200..300).contains(&s))
                    && place["login"] == false
                    && !paths::sign_in(at)
                    && hop["loader"].is_string()
                    && hop["loader"] == place["loader"]
                    // Sent in the background and led on there.
                    || hop["ok"] == true && hop["to"].as_str().is_some_and(|to| !paths::sign_in(to));
                current.named &= at == current.address;
                current.address = at.into();
                mark(at, text)
            } else {
                mark(address, text)
            }
        } else {
            mark(address, &result.text)
        };
        if let Some(id) = &id {
            let denied: bool = ws.store.read().query_row("SELECT choice IS 'no' FROM ask WHERE id=?", [id], |r| r.get(0))?;
            if denied {
                let mut web = self.web.lock().unwrap();
                web.stop = true;
                let why = "Not sent: you said no.";
                web.failure = Some(why.into());
                return Err(why.into());
            }
        }
        if result.failed && id.is_some() && allowed()?.is_some() {
            let mut web = self.web.lock().unwrap();
            if web.stop
                && let Some(why) = &web.failure
            {
                return Err(why.clone().into());
            }
            let why = "A request was released. Check receipts before continuing.";
            web.failure = Some(why.into());
            web.stop = true;
            return Err(why.into());
        }
        if result.failed && id.is_none() {
            // Sealing prevents traffic, not local edits. Don't report a
            // permission failure for an invalid value or a missing option.
            for (kind, format) in [
                ("date", "YYYY-MM-DD"),
                ("month", "YYYY-MM"),
                ("time", "HH:MM"),
                ("datetime-local", "YYYY-MM-DDTHH:MM"),
                ("week", "YYYY-Www"),
                ("color", "#rrggbb"),
                ("range", "a number in range"),
            ] {
                if result.text.contains(&format!("Invalid {kind} value.")) {
                    return Err(Fault::new("refused", format!("Invalid {kind} value. Use {format}.")));
                }
            }
            for why in [
                "That form was already sent. Read the next page before continuing.",
                "No such entry in the open list.",
                "That option is disabled.",
                "The field did not keep that value.",
                "Following this link changes something. Name it as the button, so that the user is asked.",
                "Choose a visible, ordinary field.",
                "Cannot show the whole request. Nothing was sent.",
            ] {
                if result.text.contains(why) {
                    return Err(Fault::new("refused", why));
                }
            }
        }
        let uploaded = input.get("file").is_some() && allowed()?.is_some();
        // A yes to follow a link is a yes to a page load. There is no request and no receipt.
        let followed = match &id {
            Some(id) => ws.store.read().query_row(
                "SELECT json_extract(body,'$.facts[0][0]')='Page' AND json_extract(body,'$.facts[1][0]')='Address' FROM ask WHERE id=?",
                [id],
                |r| r.get(0),
            )?,
            None => true,
        };
        // He said yes to a link that acts. The hint that led to the question has done its work.
        if followed && id.is_some() && !result.failed && input.get("download").is_none() && input.get("file").is_none() {
            let mut web = self.web.lock().unwrap();
            web.sent += 1;
            web.failure = None;
        }
        if !send && (followed || input.get("file").is_some() && !uploaded || input.get("download").is_some()) {
            ws.change(|tx, c| tasks::now(tx, c, &self.task, "working", &format!("Checking the result on {site}")))?;
            if result.failed {
                return Err(outline.into());
            }
            if input["download"].is_string() {
                // The first line is the direct download result, before the page title.
                // Keep the real path even if the model omits it from the reply.
                let file: Value = serde_json::from_str(result.text.lines().next().unwrap_or_default())?;
                let path = std::path::Path::new(file["path"].as_str().ok_or("No file.")?);
                if id.is_none()
                    || path.parent() != Some(&paths::state().join("downloads"))
                    || path.metadata().ok().map(|m| m.len()) != file["bytes"].as_u64()
                {
                    return Err("Could not verify the download.".into());
                }
                // He saw where it leads and said yes, as with a request.
                if open > steps {
                    let mut web = self.web.lock().unwrap();
                    web.choices = web.choices.saturating_sub(1);
                }
                let note = format!("Downloaded to {}", path.display());
                ws.change(|tx, c| tasks::say(tx, c, &self.task, "note", "done", &note, &json!({})))?;
            }
            return Ok(json!(format!("No submission. {outline}")));
        }
        let Some(id) = id else {
            let said = format!("No request held, so nothing was sent. Check the button and fields. {outline}");
            if off {
                return Err(said.into());
            }
            // A button can also just close something. Whether he wanted something sent is up to the verdict.
            self.web.lock().unwrap().quiet = true;
            return Ok(json!(said));
        };
        ws.change(|tx, c| tasks::now(tx, c, &self.task, "working", "Checking the receipt"))?;
        let start = Instant::now();
        loop {
            type Row = (Option<String>, Option<String>, Option<u16>, Option<String>);
            let (receipt, state, status, text): Row = ws.store.read().query_row(
                "SELECT r.id,r.state,r.status,a.text FROM ask a LEFT JOIN receipt r ON r.answer=a.id AND r.made>=?3 WHERE a.id=?1 AND a.task=?2",
                params![id, self.task, begun],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )?;
            if state.as_deref() == Some("pending") && start.elapsed() < Duration::from_secs(61) && !self.over() {
                thread::sleep((start.elapsed() + Duration::from_millis(5)).min(Duration::from_secs(1)));
                continue;
            }
            if rejected && state.as_deref() == Some("sent") && wrong.is_empty() {
                let why = self.refused("No confirmation. The site showed an error. Do not retry.");
                return Err(format!("{} {outline}", why.message).into());
            }
            let mut web = self.web.lock().unwrap();
            let refused = state.as_deref() == Some("failed") && matches!(status, Some(400 | 422)) && !result.failed;
            // The form came back, perhaps with status 200. That is no success, and no end either.
            if refused || state.as_deref() == Some("sent") && !wrong.is_empty() && !uploaded {
                if send && open > steps && choice(ws, &id)? {
                    web.choices = web.choices.saturating_sub(1);
                }
                web.failure = Some(match wrong.first() {
                    Some(e) => format!("The site did not take it: {}", e.chars().take(120).collect::<String>()),
                    None => format!("The site did not take it (HTTP {}).", status.unwrap_or_default()),
                });
                if let Some((browser, tab)) = daemon.page_of(&self.browser) {
                    browser.returned(&tab.target);
                }
                let next = "The site gave the form back. Correct only what it names, from the user's words or by asking, and press again. The user is asked again. If you can't, say what the site said.";
                return Ok(json!(
                    json!({"receipt":receipt,"state":"returned","status":status,"errors":wrong,"next":next,"page":outline}).to_string()
                ));
            }
            let why = match state.as_deref() {
                Some("sent") if matches!(status, Some(200..300)) || landed && matches!(status, Some(301..=303 | 307 | 308)) => {
                    if uploaded {
                        web.uploaded = true
                    } else {
                        web.sent += 1;
                        web.quiet = false;
                    }
                    // He saw this choice and said yes to it, so it isn't one the page learned behind his back.
                    // Without this a purchase runs out of them, and each link to the checkout becomes a question.
                    if send && open > steps && choice(ws, &id)? {
                        web.choices = web.choices.saturating_sub(1);
                    }
                    web.failure = None;
                    web.read_error = None;
                    drop(web);
                    let mut said = json!({"receipt":receipt,"state":state,"status":status,"page":outline});
                    if uploaded {
                        said["upload_only"] = true.into();
                    }
                    // Otherwise the agent goes on believing that its own words went out.
                    if let Some(text) = text {
                        said["text_the_user_sent_instead"] = json!(text)
                    }
                    return Ok(json!(said.to_string()));
                }
                Some("failed") => format!("The site returned HTTP {}. Check before trying again.", status.unwrap_or_default()),
                None => "Not sent: the request ended before release.".into(),
                _ => "No confirmation. Check the receipt and site before trying again.".into(),
            };
            web.stop = true;
            web.failure = Some(why.clone());
            return Err(why.into());
        }
    }
}

// This is fixed code. Only JSON values, never expressions, come from the model.
const STEPS: &str = r#"
const publicRead=false;
const check=()=>{if(!page.url().startsWith(expected+'/'))throw Error('Page changed. Read the page again.')};
check();
await page._task("check");
const {steps=[],button,file,download,reason}=plan;
// Models name the button as the last step and once more as the final action. Pressed twice, it would send twice.
if(button && Array.isArray(steps) && steps.at(-1)?.action==='click' && String(steps.at(-1).target).trim()===String(button).trim())steps.pop();
const last=[button,file,download].filter(x=>x!==undefined);
if(!Array.isArray(steps)||steps.length>20||last.length>1)throw Error('Use up to 20 steps and one final action.');
// Which control is chosen tells the page something too, so only so many choices may cause traffic.
// After that a lone link or button can still lead on. Under a sign-in (-1) nothing does.
if(open<0)await page._task();
let left=open, on=scrolls;
const spend=async()=>{if(left-->0)return;await page._task()};
const options={timeout:2000};
async function only(l,css){
    return page._callOn(await l._with(id=>id,options),function(css){
        const all=bl.find([{css}]).filter(bl.visible);
        return all.length===1 && all[0]===this;
    },[css]);
}
const controls='a[href],button,input[type=submit],[role=button],[role=link]';
function target(s,field=false,role){
    if(typeof s!=='string'||!s.trim())throw Error('Give the control name or e-number.');
    s=s.replace(/^\[(e\d+)\]$/,'$1');
    if(/^e[1-9]\d*$/.test(s)) return ref(s);
    if(role)return page.getByRole(role,{name:s,exact:true});
    return (field?page.getByLabel(s,{exact:true}):page.getByText(s,{exact:true})).filter({visible:true});
}
// Any click may turn out to send. It is held for his answer then, whatever the model took it for.
// A link named as the button only leads on. What it sends beyond that is held, as after any click.
const led=!!button && (/^\[?e\d+\]?$/.test(button) ? await page._callOn(await target(button)._with(id=>id,options),function(){return this.matches('a[href]')})
    : !await page.getByRole('button',{name:button,exact:true}).count() && await page.getByRole('link',{name:button,exact:true}).count()===1);
if(led){steps.push({action:'click',target:button,role:'link'});last.pop()}
// What the control is called and where it stands, for the record. He may have ruled this step out.
const step=async(i,id)=>{
    const no=__step(i,...id?await page._callOn(id,function(){const r=this.getBoundingClientRect();return [bl.label(this,true),JSON.stringify([r.x+scrollX,r.y+scrollY,r.width,r.height])]}):['','']);
    if(no)throw Error(no);
};
const click=async (l,follow,i)=>{const id=await l._with(id=>id,options);if(i>=0)await step(i,id);await approve(l,reason || 'Check this control',{local:true,follow})};
const shown=async l=>{for(const end=Date.now()+2000;Date.now()<end;await sleep(50))if(await l.count())return l};
// No button that saves: the page may do that by itself when a field changes. He is asked about that then.
const alone=open>=0 && !last.length && !await page._world(`bl.find([{css:'button,input[type=submit],[role=button]'}]).filter(bl.visible)
    .some(e=>e.form&&e.type==='submit' || /\\b(save|send|submit|apply|update|next|continue|confirm|search|go|speichern|senden|weiter|suchen|übernehmen|absenden)\\b/i.test(bl.label(e,true)))`);
for(const [i,{action,target:name,value,role}] of steps.entries()){
    check();
    // Before it is looked for, so that one that isn't there is known by its own name.
    await step(i);
    if(action==='look')continue;
    if(action==='scroll'){
        if(value!=='up' && on-->0);else await spend();
        const tall=()=>page._world('document.documentElement.scrollHeight'), was=await tall();
        await page.mouse.wheel(0,value==='up'?-650:650);
        // A list that goes on grows now.
        for(const end=Date.now()+400;Date.now()<end && await tall()===was;)await sleep(40);
        continue;
    }
    if(action==='click'){
        const l=target(name,false,role);
        if(open>=0 && left--<=0)await page._task(await only(l,controls)?'navigate':'');
        await click(l,!!role,i);
        continue;
    }
    const field=target(name,true);
    if(typeof value!=='string'||!['fill','choose'].includes(action))throw Error('Give a fill or choose value.');
    await spend();
    const id=await field._with(id=>id,options);
    await step(i,id);
    if(!await page._callOn(id,function(choose){
        return bl.visible(this)&&!this.matches(':disabled,input[type=password],input[autocomplete=one-time-code],input[autocomplete^=cc-]')&&
            (!this.readOnly || (choose && this.matches('[role=combobox],[aria-haspopup]')));
    },[action==='choose']))throw Error('Choose a visible, ordinary field.');
    const list=action==='choose' && await page._callOn(id,function(){return this.matches('select')});
    // An option of the page's own list is a choice like a click, and counted as one. Other words that aren't his stay here.
    if(seal.includes(i) && !list)await page._task();
    const holds=function(v){return this.isConnected&&(this.isContentEditable?this.innerText:this.value)===v};
    const enter=async()=>{
        if(list)return field.selectOption(value,options);
        await field.fill(value,options);
        if(!await page._callOn(id,holds,[value]))throw Error('The field did not keep that value.');
    };
    const change=async()=>{if(alone)await saves(id,list?await page._callOn(id,function(v){
        return [...this.options].find(o=>o.value===v||o.label.trim()===v.trim())?.value??v;
    },[value]):value,reason||'Save this',enter);else await enter()};
    if(list)await change();
    else if(action==='choose'){
        // A picker made by the site: open it or type into it, then take the entry with that name.
        if(await page._callOn(id,function(){return this.matches('input,textarea')&&!this.readOnly}))await field.fill(value,options);
        else await click(field);
        const option=await shown(page.getByRole('option',{name:value,exact:true}).filter({visible:true})) || await shown(target(value));
        if(!option)throw Error('No such entry in the open list. Look at the page.');
        await click(option);
    }
    // Typing again what stands there can make a page start over.
    else if(!await page._callOn(id,holds,[value]))await change();
}
check();
if(last.length){
    await step(steps.length);
    if(file)await page._task();
    const named=download && !/^\[?e\d+\]?$/.test(download) && !await page.getByRole('link',{name:download,exact:true}).count()?'button':'link';
    const l=target(last[0],!!file,button?'button':download?named:null);
    const id=await l._with(id=>id,options);
    await step(steps.length,id);
    const press=!!download && await page._callOn(id,function(){return !this.closest('a[href]')});
    if(button || press)await spend();
    if(button && await page._callOn(id,function(){return !!this.closest(':disabled,[aria-disabled=true]')}))
        return marker+JSON.stringify({at:page.url(),off:true})+'\nButton disabled. Nothing pressed. Check the current page:\n'+await snap({full:true});
    // One that only closes a banner or a dialog sends nothing. Then the page is what counts.
    const quiet=e=>{if(!button||!/no request was held/.test(e.message))throw e};
    const result=await approve(l,reason || (file?'Attach the file you choose':download?'Download the linked file':'Send this form'),{file:!!file,download:!!download,button:press}).catch(quiet);
    if(download)return result;
}
"#;

// Don't parse page text or the title for control data. Only the script
// knows this marker; the job may have prepended a browser log line.
fn location<'a>(result: &'a str, marker: &str) -> Result<(Value, &'a str)> {
    let (_, data) = result.split_once(marker).ok_or("Could not verify the page.")?;
    let (meta, text) = data.split_once('\n').unwrap_or((data, ""));
    Ok((serde_json::from_str(meta)?, text))
}

// Don't pay a fixed network-idle delay on every read. Only an empty
// shell or a busy section waits. A busy flag left on cannot hide content.
const READY: &str = r#"
const empty=await page._callOn(await page._world("document",false),function(){
    const content=()=>!/^(loading[. …]*)?$/i.test(document.body?.innerText.trim()||'') ||
        bl.find([{css:'*'}]).some(e=>(e.matches('input,button,textarea,select,iframe,canvas,[contenteditable]') ||
            e.getRootNode().host && e.innerText?.trim()) && bl.visible(e));
    const ready=()=>content() && !document.querySelector('[aria-busy=true]');
    if(ready())return false;
    return new Promise(done=>{
        const finish=v=>{observer.disconnect();clearTimeout(timer);done(v)};
        const observer=new MutationObserver(()=>{if(ready())finish(false)});
        const timer=setTimeout(()=>finish(!content()),1500);
        observer.observe(document,{subtree:true,childList:true,characterData:true,attributeFilter:["aria-busy"]});
    });
});
"#;

const SNAP: &str = r#"
const next=await page._task('check');
if(next)return marker+JSON.stringify({next});
const [at,status,login,rejected]=await page._world(`[location.href,performance.getEntriesByType('navigation')[0]?.responseStatus,
    !!document.querySelector('input[type=password]') || /^(login|sign-in|signin|sso)$/i.test(location.pathname.split('/')[1]),
    /^(?:(?:could not|failed to|unable to) (?:save|submit|send|process|update)|session expired|(?:gateway|request) timed out)\\b/i.exec(document.body?.innerText.trim())?.[0]]`);
// Don't automatically open embedded origins or expose widget query strings.
const frames=!publicRead?[]:await page._world(`Array.from(document.querySelectorAll('iframe[src]'))
    .filter(bl.visible).map(f=>f.src).filter(u=>/^https?:/.test(u)&&!/[?#@]/.test(u)&&u.length<512).slice(0,4)`);
// Home-made calendars and menus: a hand over plain text, which the outline can't tell from other text.
const loose=await page._world(`(()=>{
    const known='a,button,input,select,textarea,label,summary,[contenteditable],[role=button],[role=link],[role=option],[role=tab],[role^=menuitem],[role=checkbox],[role=radio],[role=switch],[role=combobox]';
    const hand=e=>!!e && getComputedStyle(e).cursor==='pointer', count=new Map();
    for(const e of [...document.body?.querySelectorAll('[onclick],td,div,span,li,p')??[]].slice(0,4000)){
        if(!e.hasAttribute('onclick') && (!hand(e) || hand(e.parentElement)))continue;
        const text=e.innerText?.trim();
        if(!text || text.length>40 || text.includes('\\n') || e.closest(known) || e.querySelector(known) || !bl.visible(e))continue;
        count.set(text,(count.get(text)||0)+1);
    }
    return [...count].filter(x=>x[1]===1).slice(0,60).map(x=>JSON.stringify(x[0]));
})()`);
// Filled in, with a button there that sends it. A search or a filter shows its result by itself.
const acts=publicRead?[]:(plan.steps||[]).filter(s=>!['look','scroll'].includes(s.action)), entered=acts.filter(s=>s.action!=='click');
const unsent=!publicRead && !last.length && entered.length>0 && entered.at(-1)===acts.at(-1) &&
    await page._callOn(await page._world('document',false),function(value,several){
        const local=/search|find|filter|show|reset|clear|cancel|close|back|menu|log ?out|calculat|such|zeig|abbrech|zurück|schlie|abmeld|busca|recherch/i;
        const sends=b=>bl.visible(b)&&!local.test(bl.label(b,true));
        return bl.find([{css:'input:not([type=search]),textarea,select,[contenteditable]'}]).some(e=>{
            const now=e.tagName==='SELECT'?[...e.selectedOptions].flatMap(o=>[o.value,o.label.trim()]):[e.isContentEditable?e.innerText:e.value];
            if(!bl.visible(e) || !now.includes(value) || e.closest('[role=search]'))return false;
            if(e.form)return e.form.getAttribute('method')?.toLowerCase()!=='get' && [...e.form.querySelectorAll('button,input')].some(b=>b.type==='submit'&&sends(b));
            return several && bl.find([{css:'button,[role=button]'}]).some(sends);
        });
    },[entered.at(-1).value,entered.length>1]);
const redirect=publicRead?null:JSON.parse(await page._task('redirect'));
const loader=redirect?(await page._cdp('Page.getFrameTree')).frameTree.frame.loaderId:null;
return marker+JSON.stringify({video:await page._world("!!document.querySelector('video,meta[property=\"og:type\"][content^=video]')"),at,status,login,rejected,empty,led,unsent,redirect,loader,wrong:await page._world('bl.wrong()')})+'\n'+(frames.length?'Embedded pages (separate read): '+frames.join(' ')+'\n':'')+await snap({full:true})+
    (loose.length?'\nText that can be clicked (use click with the exact text): '+loose.join(', '):'');
"#;
