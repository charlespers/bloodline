//! Every agent's browser at once, small, and one of them large and in his hands. Pictures are made only of what is in sight: a page
//! that watches "wall:KEY" or "wall-open:KEY" and has said so with wall.look. With nobody there no thread runs.
use crate::browser::Browser;
use crate::daemon::Daemon;
use crate::session::{SOON, Tab, origin};
use crate::workspace::parts::{asks, desk, engines};
use crate::workspace::{Caller, Fault, Module, Op, Reply, Workspace, args};
use rusqlite::OptionalExtension;
use serde::Deserialize;
use serde_json::{Value, json};
use std::cell::Cell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const MODULE: Module = Module {
    name: "wall",
    migrations: &[],
    ops: &[
        ("wall.list", Op::Slow(list)),
        ("wall.steps", Op::Read(steps)),
        ("wall.look", Op::Slow(look)),
        ("wall.take", Op::Slow(take)),
        ("wall.hand", Op::Read(hand)),
        ("wall.cancel", Op::Slow(cancel)),
    ],
    start: |_| {},
};
type Result<T> = std::result::Result<T, String>;
const SMALL: Duration = Duration::from_secs(1);
const LARGE: Duration = Duration::from_millis(250);
/// While he has it, as fast as the page gives them.
const HAND: Duration = Duration::from_millis(15);
/// How long he may look elsewhere, for a code in his mail, before the agent has its page back.
const AWAY: Duration = Duration::from_secs(600);

fn front(caller: Caller) -> std::result::Result<(), Fault> {
    if caller == Caller::Front { Ok(()) } else { Err(Fault::new("forbidden", "Only the user looks at another agent's page.")) }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Which {
    /// As in wall.list.
    key: String,
}

// ---- who is there
type Steps = VecDeque<(f64, String)>;
/// The last steps of each: what it was asked to do, never what it typed.
static STEPS: LazyLock<Mutex<HashMap<String, Steps>>> = LazyLock::new(Mutex::default);
/// Of an agent that has its browser from us. A task says itself what it does.
pub fn step(key: &str, code: &str) {
    if !key.contains('~') {
        does(key.into(), words(code))
    }
}
pub fn does(key: String, words: String) {
    let mut all = STEPS.lock().unwrap();
    if all.len() >= 200 && !all.contains_key(&key) {
        let oldest = all.iter().min_by(|a, b| a.1.back().map(|s| s.0).partial_cmp(&b.1.back().map(|s| s.0)).unwrap());
        oldest.map(|(k, _)| k.clone()).and_then(|k| all.remove(&k));
    }
    let mine = all.entry(key).or_default();
    if mine.back().is_some_and(|(_, last)| *last == words) {
        return;
    }
    if mine.len() == 12 {
        mine.pop_front();
    }
    mine.push_back((crate::jobs::now(), words));
}
/// He had something forgotten. The steps say what was looked at too, and are only the last twelve.
pub fn forget() {
    STEPS.lock().unwrap().clear()
}
/// One sentence for a piece of an agent's code. What it types may be a secret, so only names of places and buttons are taken from it.
fn words(code: &str) -> String {
    // The first text in quotes after `at`, up to the end of that call.
    let quoted = |at: usize| {
        let rest = &code[at..];
        let start = rest.find(['\'', '"', '`'])?;
        if rest.find([')', ';']).is_some_and(|end| end < start) {
            return None;
        }
        let mark = rest[start..].chars().next()?;
        let text = &rest[start + 1..];
        let text: String = text[..text.find(mark)?].chars().filter(|c| !c.is_control()).take(60).collect();
        (!text.is_empty() && !text.contains("${")).then_some(text)
    };
    // The name of what it acts on stands before the call, as in getByRole('button',{name:'Buy'}).click().
    let named = |at: usize| {
        let line = code[..at].rfind(['\n', ';']).map_or(0, |i| i + 1);
        ["name:", "getByText(", "getByLabel(", "getByPlaceholder("]
            .iter()
            .find_map(|k| code[line..at].rfind(k).and_then(|i| quoted(line + i + k.len())))
    };
    let mut said: Vec<String> = Vec::new();
    for (at, _) in code.match_indices('(') {
        let start = code[..at].rfind(|c: char| !c.is_alphanumeric()).map_or(0, |i| i + 1);
        let on = |verb: &str| named(start).map_or_else(|| format!("{verb} something"), |n| format!("{verb} “{n}”"));
        let one = match &code[start..at] {
            "goto" | "open" => {
                let place = quoted(at).filter(|u| u.starts_with("http"));
                place.map_or("Opens a page".into(), |u| {
                    format!("Opens {}", origin(&u).and_then(|o| o.split_once("://")).map_or("a page", |o| o.1))
                })
            }
            "click" | "dblclick" | "tap" => on("Presses"),
            "fill" | "type" | "pressSequentially" => on("Fills in"),
            "selectOption" | "check" | "uncheck" => on("Chooses in"),
            "fillSecret" | "signIn" => "Signs in".into(),
            "approve" => "Asks for your yes".into(),
            "snap" | "md" | "innerText" | "textContent" | "content" => "Reads the page".into(),
            "screenshot" => "Takes a picture".into(),
            "waitForSelector" | "waitForURL" | "waitForText" | "sleep" => "Pauses".into(),
            _ => continue,
        };
        if !said.contains(&one) {
            said.push(one)
        }
        if said.len() == 3 {
            break;
        }
    }
    if said.is_empty() { "Runs a script on the page".into() } else { said.join(", ") }
}
#[test]
fn a_step_says_where_and_what_but_never_what_was_typed() {
    let code = "await page.goto('https://shop.example/a?token=abc');\nawait page.getByLabel('Password').fill('hunter2');\nawait page.getByRole('button',{name:'Sign in'}).click()";
    assert_eq!(words(code), "Opens shop.example, Fills in “Password”, Presses “Sign in”");
    assert_eq!(words("await page.locator('#pw').fill('hunter2')"), "Fills in something");
    assert_eq!(words("const x = 'é'; fill('hunter2'); goto(`${u}`)"), "Fills in something, Opens a page");
    assert_eq!(words("1+1"), "Runs a script on the page");
    assert_eq!(words("return snap()"), "Reads the page");
}

/// Everyone with a page open, and every task at work without one.
fn list(ws: &Arc<Workspace>, caller: Caller, _: Value) -> Reply {
    front(caller)?;
    let daemon = ws.daemon()?;
    let mut tasks: HashMap<String, (String, Option<f64>)> = HashMap::new();
    {
        let db = ws.store.read();
        // A routine keeps one browser over all its runs, in its own name.
        let mut q = db.prepare(
            "SELECT t.id,(SELECT routine FROM routine_run r WHERE r.task=t.id AND r.status='running' ORDER BY r.rowid DESC LIMIT 1),
             (SELECT max(at) FROM message m WHERE m.task=t.id AND m.role='user') FROM task t WHERE t.state IN ('working','asking','stuck','queued') AND NOT archived",
        )?;
        for row in q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get(2)?)))? {
            let (task, routine, since) = row?;
            tasks.insert(routine.map_or_else(|| format!("task-{task}"), |r| format!("routine:{r}")), (task, since));
        }
    }
    let hands = HANDS
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, h)| !h.over)
        .map(|(k, h)| (k.clone(), if h.page.is_some() { "yours" } else { "waits" }))
        .collect::<HashMap<_, _>>();
    let steps = STEPS.lock().unwrap();
    let mut had = HashSet::new();
    let mut all = Vec::new();
    // Each turn of a task has a browser of its own. One that is kept from a turn before is not what it works in.
    let open = daemon.open_pages().into_iter().filter(|(k, ..)| engines::browser_of(engines::owner(k)) == *k);
    let open = open.map(|(k, idle, login)| (engines::owner(&k).to_string(), Some(idle), login)).collect::<Vec<_>>();
    for (key, idle, login) in open.into_iter().chain(tasks.keys().map(|k| (k.clone(), None, None))) {
        if !had.insert(key.clone()) {
            continue;
        }
        let last = steps.get(&key).and_then(|s| s.back());
        let busy = daemon.jobs_of(&engines::browser_of(&key)).iter().any(|j| j.runs());
        let (task, since) = tasks.get(&key).cloned().map_or((None, last.map(|s| s.0)), |(t, since)| (Some(t), since));
        all.push(json!({"key":key,"page":idle.is_some(),"idle":if busy { Some(0) } else { idle },"busy":busy,"task":task,"since":since,
            "step":last.map(|s| &s.1),"login":login,"hand":hands.get(&key)}));
    }
    Ok(Value::Array(all))
}
fn steps(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    front(caller)?;
    let Which { key } = args(arg)?;
    let task = key.strip_prefix("routine:").map(|routine| {
        let sql = "SELECT 'task-'||task FROM routine_run WHERE routine=? AND status='running' ORDER BY rowid DESC LIMIT 1";
        ws.store.read().query_row(sql, [routine], |r| r.get::<_, String>(0)).optional()
    });
    let key = task.transpose()?.flatten().unwrap_or(key);
    let steps = STEPS.lock().unwrap();
    Ok(steps.get(&key).into_iter().flatten().rev().map(|(at, text)| json!({"at":at,"text":text})).collect())
}

// ---- the pictures
/// By scope, those that are followed and what they showed last, for one who comes to it later.
static EYES: LazyLock<Mutex<HashMap<String, Value>>> = LazyLock::new(Mutex::default);
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Look {
    #[serde(default)]
    keys: Vec<String>,
    open: Option<String>,
}
/// Watch "wall:KEY" first, or "wall-open:KEY" for the large one, and then say here which came into sight.
fn look(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    front(caller)?;
    let a: Look = args(arg)?;
    if a.keys.len() > 200 {
        return Err(Fault::new("arguments", "That is more than can be in sight."));
    }
    for (key, large) in a.keys.into_iter().map(|k| (k, false)).chain(a.open.map(|k| (k, true))) {
        let scope = format!("{}:{key}", if large { "wall-open" } else { "wall" });
        if !ws.hub.watched(&scope) {
            continue;
        }
        let mut eyes = EYES.lock().unwrap();
        if let Some(last) = eyes.get(&scope) {
            if !last.is_null() {
                ws.hub.live(&scope, last.clone())
            }
            continue;
        }
        eyes.insert(scope.clone(), Value::Null);
        let ws = ws.clone();
        thread::spawn(move || {
            loop {
                follow(&ws, &key, &scope, large);
                // Under the lock, so that one who comes now either finds this at work or starts another.
                let mut eyes = EYES.lock().unwrap();
                if !ws.hub.watched(&scope) || ws.daemon().is_err() {
                    eyes.remove(&scope);
                    return;
                }
            }
        });
    }
    Ok(json!({}))
}
fn show(ws: &Workspace, scope: &str, what: Value) {
    let mut eyes = EYES.lock().unwrap();
    if let Some(last) = eyes.get_mut(scope)
        && *last != what
    {
        ws.hub.live(scope, what.clone());
        *last = what
    }
}
fn follow(ws: &Arc<Workspace>, key: &str, scope: &str, large: bool) {
    let watched = || ws.hub.watched(scope);
    while watched() {
        let Ok(daemon) = ws.daemon() else { return };
        let Some((browser, tab)) = daemon.any_page_of(&engines::browser_of(key)) else {
            show(ws, scope, json!({"why":"none"}));
            thread::sleep(SMALL);
            continue;
        };
        drop(daemon);
        let seen = Eye::open(browser, tab).and_then(|eye| if large { eye.large(ws, scope, key) } else { eye.small(ws, scope) });
        if watched() {
            // The page went. Or it doesn't answer: Chrome keeps every question from a page whose next one is held for his yes, so
            // whether a sign-in is on it can't be known then.
            if seen.is_err() && EYES.lock().unwrap().get(scope).is_some_and(|last| last["picture"].is_null()) {
                show(ws, scope, json!({"why":"busy"}))
            }
            thread::sleep(LARGE)
        }
    }
}
/// A DevTools session of its own on a page, so that nothing another one does with the page is disturbed.
struct Eye {
    browser: Arc<Browser>,
    target: String,
    session: String,
    frames: Receiver<Value>,
}
impl Drop for Eye {
    fn drop(&mut self) {
        let _ = self.browser.call(None, "Target.detachFromTarget", json!({"sessionId":self.session}), SOON);
        self.browser.unmirror(&self.session);
    }
}
impl Eye {
    fn open(browser: Arc<Browser>, tab: Tab) -> Result<Eye> {
        let on = browser.call(None, "Target.attachToTarget", json!({"targetId":tab.target,"flatten":true}), SOON)?;
        let session = on["sessionId"].as_str().ok_or("The page is gone.")?.to_string();
        let frames = browser.mirror(&session);
        Ok(Eye { browser, target: tab.target, session, frames })
    }
    fn small(&self, ws: &Workspace, scope: &str) -> Result<()> {
        let mut last = Value::Null;
        let mut before = sight(&self.browser, &self.target, &self.session)?;
        while ws.hub.watched(scope) {
            if before.private {
                show(ws, scope, json!({"why":"private","url":before.url}));
                last = Value::Null;
                thread::sleep(SMALL);
                before = sight(&self.browser, &self.target, &self.session)?;
                continue;
            }
            let Some(frame) =
                self.frame(json!({"format":"jpeg","quality":50,"maxWidth":480,"maxHeight":480}), &last, || ws.hub.watched(scope))?
            else {
                continue;
            };
            let after = sight(&self.browser, &self.target, &self.session)?;
            // Between two pages a picture can be of the one before, where something was typed.
            let safe = !after.private && after.documents == before.documents;
            before = after;
            if safe {
                if frame["data"] != last {
                    last = frame["data"].clone();
                    self.show(ws, scope, &frame, &before.url)
                }
                thread::sleep(SMALL)
            }
        }
        Ok(())
    }
    /// He asked for this one, so it is shown whatever is on it.
    fn large(&self, ws: &Workspace, scope: &str, key: &str) -> Result<()> {
        let mut last = Value::Null;
        while ws.hub.watched(scope) {
            let how = json!({"format":"jpeg","quality":70,"maxWidth":1280,"maxHeight":1280});
            let Some(frame) = self.frame(how, &last, || ws.hub.watched(scope))? else { continue };
            if frame["data"] != last {
                last = frame["data"].clone();
                let info = self.browser.call(None, "Target.getTargetInfo", json!({"targetId":self.target}), SOON)?;
                self.show(ws, scope, &frame, info["targetInfo"]["url"].as_str().unwrap_or_default());
            }
            thread::sleep(if HANDS.lock().unwrap().get(key).is_some_and(|h| h.page.is_some()) { HAND } else { LARGE });
        }
        Ok(())
    }
    fn show(&self, ws: &Workspace, scope: &str, frame: &Value, url: &str) {
        // A frame may say that the page is half as large as it is, and his clicks go by this size.
        let page = self.browser.call(Some(&self.session), "Page.getLayoutMetrics", json!({}), Duration::from_secs(2)).unwrap_or_default();
        let (size, said) = (&page["cssLayoutViewport"], &frame["metadata"]);
        let side = |real: &str, told: &str| if size[real].is_number() { size[real].clone() } else { said[told].clone() };
        let url = url.split(['?', '#']).next();
        show(
            ws,
            scope,
            json!({"picture":frame["data"],"w":side("clientWidth","deviceWidth"),"h":side("clientHeight","deviceHeight"),"url":url}),
        );
    }
    /// The page as it is now, or once it differs from `last`. Chrome copies every frame of a page that moves for as long as a cast is
    /// on, taken or not, so it is on only until there is a new picture. On a page that stands still it costs nothing to leave it on.
    fn frame(&self, how: Value, last: &Value, wanted: impl Fn() -> bool) -> Result<Option<Value>> {
        while self.frames.try_recv().is_ok() {}
        self.browser.call(Some(&self.session), "Page.startScreencast", how, SOON)?;
        let mut first = true;
        let got = loop {
            match self.frames.recv_timeout(Duration::from_secs(5)) {
                Ok(frame) => {
                    self.browser.shown(&Tab { target: self.target.clone(), session: self.session.clone() }, &frame);
                    if frame["data"] != *last || !first {
                        break Some(frame);
                    }
                    first = false;
                }
                Err(RecvTimeoutError::Timeout) if wanted() => {}
                Err(RecvTimeoutError::Timeout) => break None,
                Err(RecvTimeoutError::Disconnected) => return Err("The page closed.".into()),
            }
        };
        self.browser.call(Some(&self.session), "Page.stopScreencast", json!({}), SOON)?;
        Ok(got)
    }
}

/// What a page is, and whether it asks for something that belongs to him alone.
struct Sight {
    documents: String,
    private: bool,
    url: String,
}
/// A sign-in, a password, a code or a card: a field for it that can be seen, or a card's number in any field. Runs in a world of its
/// own. What a page hides in a closed shadow root can't be read, so there it counts as private while the cursor is in it.
const PRIVATE: &str = r#"(() => {
  const roots = r => [r, ...[...r.querySelectorAll(':not(a,b,i,br,li,ul,ol,td,th,tr,img,svg,input,button,option,label,script,style,link,meta)')].flatMap(e => e.shadowRoot ? roots(e.shadowRoot) : [])]
  const card = v => { const d = (v || '').replace(/[ -]/g, ''); return /^\d{13,19}$/.test(d) && [...d].reverse().reduce((n, c, i) => n + (i % 2 ? (c * 2 > 9 ? c * 2 - 9 : c * 2) : +c), 0) % 10 === 0 }
  const named = /passw|passcode|card.?(num|no\b)|credit.?card|\bcv[vc]|security.?code|one.?time|\botp\b/i
  const his = e => e.type === 'password' || /cc-|one-time-code|password|username|webauthn/.test(e.autocomplete || '') || named.test([e.name, e.id, e.placeholder, e.getAttribute('aria-label'), ...[...e.labels || []].map(l => l.textContent)].join('\n')) || card(e.value ?? e.textContent)
  let at = document.activeElement
  while (at?.shadowRoot?.activeElement) at = at.shadowRoot.activeElement
  if (at?.tagName.includes('-') && !at.shadowRoot) return true
  return roots(document).some(r => [...r.querySelectorAll('input:not([type=hidden],[type=submit],[type=button],[type=checkbox],[type=radio],[type=search]),textarea,[contenteditable]')].some(e => e.checkVisibility() && his(e)))
})()"#;
fn sight(browser: &Browser, target: &str, session: &str) -> Result<Sight> {
    let soon = Duration::from_secs(2);
    let mut all = Sight { documents: String::new(), private: false, url: String::new() };
    // A frame of another site runs apart from the page, as the field for a card in many shops does.
    for part in std::iter::once(session.to_string()).chain(browser.parts(target)) {
        let tree = browser.call(Some(&part), "Page.getFrameTree", json!({}), soon)?;
        let mut frames = vec![&tree["frameTree"]];
        while let Some(f) = frames.pop() {
            frames.extend(f["childFrames"].as_array().into_iter().flatten());
            if all.documents.is_empty() {
                all.url = f["frame"]["url"].as_str().unwrap_or_default().into();
            }
            all.documents += f["frame"]["loaderId"].as_str().unwrap_or_default();
            if all.private {
                continue;
            }
            let world = json!({"frameId":f["frame"]["id"],"worldName":"bloodline-wall"});
            let world = browser.call(Some(&part), "Page.createIsolatedWorld", world, soon)?;
            let ask = json!({"expression":PRIVATE,"contextId":world["executionContextId"],"returnByValue":true});
            let said = browser.call(Some(&part), "Runtime.evaluate", ask, soon)?;
            all.private = said["result"]["value"].as_bool().ok_or("The page can't be checked.")?;
        }
    }
    Ok(all)
}

// ---- in his hands
struct Held {
    /// None while the agent finishes its step.
    page: Option<(Arc<Browser>, Tab)>,
    over: bool,
}
static HANDS: LazyLock<Mutex<HashMap<String, Held>>> = LazyLock::new(Mutex::default);
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Take {
    key: String,
    #[serde(default)]
    back: bool,
}
/// Answers at once. He has the page when "wall-open:KEY" says so, which is when the agent has finished the step it is in.
fn take(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    front(caller)?;
    let a: Take = args(arg)?;
    if a.back {
        if let Some(h) = HANDS.lock().unwrap().get_mut(&a.key) {
            h.over = true;
            if let Some((browser, tab)) = h.page.take() {
                browser.hand_back(&tab);
            }
        }
        return Ok(json!({}));
    }
    let daemon = ws.daemon()?;
    let own = engines::browser_of(&a.key);
    daemon.any_page_of(&own).ok_or(Fault::new("missing", "It has no page open in a browser of its own."))?;
    if HANDS.lock().unwrap().contains_key(&a.key) {
        return Err("You have this page already.".into());
    }
    if daemon.jobs_of(&own).iter().any(|j| j.asking.load(Relaxed)) {
        return Err("It waits for your answer to a question. Answer that first.".into());
    }
    let hand = Hand::new(ws, &a.key, &own)?;
    let ws = ws.clone();
    thread::spawn(move || {
        while daemon.jobs_of(&own).iter().any(|j| j.runs()) {
            if hand.over() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        if let Some((browser, tab)) = daemon.any_page_of(&own) {
            hand.hold(&ws, &daemon, browser, tab, || false);
        }
    });
    Ok(json!({}))
}
/// The agent asked him to, and he said yes. True once he has handed it back.
pub fn lend(ws: &Arc<Workspace>, own: &str, browser: Arc<Browser>, tab: Tab, over: impl Fn() -> bool) -> Result<bool> {
    let (daemon, key) = (ws.daemon()?, engines::owner(own));
    let hand = Hand::new(ws, key, own)?;
    // Where he said yes the panel goes there. Said elsewhere, it has to come to him.
    let (scope, name, shown) = (format!("wall-open:{key}"), key.to_string(), ws.clone());
    thread::spawn(move || {
        thread::sleep(Duration::from_secs(3));
        if HANDS.lock().unwrap().contains_key(&name) && !shown.hub.watched(&scope) {
            let _ = desk::open::open(Some(&format!("agents:{name}")));
        }
    });
    Ok(hand.hold(ws, &daemon, browser, tab, over))
}
/// A page on its way to him, his, or on its way back. Dropped, the agent has it again.
struct Hand {
    ws: Arc<Workspace>,
    key: String,
    own: String,
    seen: Cell<Instant>,
    _hold: crate::workspace::Hold,
}
impl Hand {
    fn new(ws: &Arc<Workspace>, key: &str, own: &str) -> Result<Hand> {
        let _hold = ws.hold("page in his hands");
        if !ws.daemon()?.hands.lock().unwrap().insert(own.into()) {
            return Err("You have this page already.".into());
        }
        HANDS.lock().unwrap().insert(key.into(), Held { page: None, over: false });
        Ok(Hand { ws: ws.clone(), key: key.into(), own: own.into(), seen: Cell::new(Instant::now()), _hold })
    }
    fn over(&self) -> bool {
        if self.ws.hub.watched(&format!("wall-open:{}", self.key)) {
            self.seen.set(Instant::now())
        }
        asks::paused()
            || self.ws.daemon().is_err()
            || self.seen.get().elapsed() > AWAY
            || HANDS.lock().unwrap().get(&self.key).is_none_or(|h| h.over)
    }
    fn hold(&self, ws: &Workspace, daemon: &Daemon, browser: Arc<Browser>, tab: Tab, over: impl Fn() -> bool) -> bool {
        // His before he can touch it. One that can't be marked as his isn't given to him.
        let safe = || daemon.in_his_hands(&self.own, &browser, &tab).is_ok();
        if safe() {
            if let Some(h) = HANDS.lock().unwrap().get_mut(&self.key).filter(|h| !h.over) {
                h.page = Some((browser.clone(), tab.clone()))
            }
            ws.hub.live(&format!("wall-open:{}", self.key), json!({"hand":"yours"}));
        }
        // An idle page is put away, but not from under his hands: asking whose it is keeps it awake.
        while safe() && !self.over() && !over() && browser.alive() && browser.has_page(&tab.target) {
            thread::sleep(Duration::from_millis(200));
        }
        HANDS.lock().unwrap().get(&self.key).is_some_and(|h| h.over)
    }
}
impl Drop for Hand {
    fn drop(&mut self) {
        if let Some((browser, tab)) = HANDS.lock().unwrap().remove(&self.key).and_then(|h| h.page) {
            browser.hand_back(&tab);
        }
        if let Ok(daemon) = self.ws.daemon() {
            daemon.hands.lock().unwrap().remove(&self.own);
        }
        self.ws.hub.live(&format!("wall-open:{}", self.key), json!({"hand":null}));
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Doing {
    key: String,
    does: Vec<Deed>,
}
/// Something he did on the large picture. Places are in the page's own pixels, `mods` as in DevTools: Alt 1, Ctrl 2, Meta 4, Shift 8.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "lowercase", tag = "do")]
enum Deed {
    Move { x: f64, y: f64, buttons: u8 },
    Press { x: f64, y: f64, button: Button, count: u8, mods: u8 },
    Release { x: f64, y: f64, button: Button, count: u8, mods: u8 },
    Wheel { x: f64, y: f64, dx: f64, dy: f64 },
    Key { key: String, code: String, number: u16, mods: u8 },
    Text { text: String },
}
#[derive(Deserialize, serde::Serialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Button {
    Left,
    Middle,
    Right,
}
/// Answered on the connection it came by, so that everything stays in order.
fn hand(_: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    front(caller)?;
    let a: Doing = args(arg)?;
    let hands = HANDS.lock().unwrap();
    let page = hands.get(&a.key).and_then(|h| h.page.as_ref());
    let (browser, tab) = page.ok_or(Fault::new("stale", "You don't have this page now."))?;
    if asks::paused() {
        return Err(Fault::new("paused", "Agents are paused."));
    }
    let mouse = |kind: &str, x: f64, y: f64, more: Value| {
        let mut all = json!({"type":kind,"x":x,"y":y});
        all.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        browser.by_him(tab, "Input.dispatchMouseEvent", all, matches!(kind, "mousePressed" | "mouseReleased"))
    };
    for deed in a.does {
        match deed {
            Deed::Move { x, y, buttons } => {
                mouse("mouseMoved", x, y, json!({"button":if buttons & 1 == 1 { "left" } else { "none" },"buttons":buttons}))
            }
            Deed::Press { x, y, button, count, mods } => {
                mouse("mousePressed", x, y, json!({"button":button,"clickCount":count,"modifiers":mods}))
            }
            Deed::Release { x, y, button, count, mods } => {
                mouse("mouseReleased", x, y, json!({"button":button,"clickCount":count,"modifiers":mods}))
            }
            Deed::Wheel { x, y, dx, dy } => mouse("mouseWheel", x, y, json!({"deltaX":dx,"deltaY":dy})),
            Deed::Text { text } => browser.by_him(tab, "Input.insertText", json!({"text":text}), true),
            Deed::Key { key, code, number, mods } => {
                let mut down = json!({"type":"rawKeyDown","key":key,"code":code,"windowsVirtualKeyCode":number,"modifiers":mods});
                let text = if key == "Enter" { Some("\r") } else { Some(key.as_str()).filter(|k| k.chars().count() == 1) };
                if let Some(text) = text.filter(|_| mods & 7 == 0) {
                    (down["type"], down["text"]) = ("keyDown".into(), text.into())
                }
                // Without a window Chrome has no menu that would do these.
                let edit = [("a", "selectAll"), ("x", "cut"), ("z", "undo")].iter().find(|(k, _)| mods == 2 && key.eq_ignore_ascii_case(k));
                if let Some((_, name)) = edit {
                    down["commands"] = json!([name])
                }
                browser.by_him(tab, "Input.dispatchKeyEvent", down, true);
                let up = json!({"type":"keyUp","key":key,"code":code,"windowsVirtualKeyCode":number,"modifiers":mods});
                browser.by_him(tab, "Input.dispatchKeyEvent", up, true);
            }
        }
    }
    Ok(json!({}))
}
/// Ends the step an agent is in, and nothing else of it.
fn cancel(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    front(caller)?;
    let Which { key } = args(arg)?;
    let (daemon, own) = (ws.daemon()?, engines::browser_of(&key));
    let jobs = daemon.jobs_of(&own);
    for job in &jobs {
        daemon.tool("job", json!({"action":"cancel","id":job.id}), &own, None)?;
    }
    Ok(json!({"stopped":jobs.len()}))
}
#[test]
fn an_agent_sees_no_other_and_has_no_hands() {
    let (_turn, _home) = crate::paths::own_home();
    let ws = Workspace::open().unwrap();
    for (name, _) in MODULE.ops {
        let said = ws.call(Caller::Agent, name, json!({"key":"one","does":[{"do":"text","text":"x"}]}));
        assert_eq!(said.unwrap_err().code, "forbidden", "{name}");
    }
    let nobody = ws.call(Caller::Front, "wall.hand", json!({"key":"one","does":[{"do":"text","text":"x"}]}));
    assert_eq!(nobody.unwrap_err().code, "stale", "he has it only once he took it");
}
