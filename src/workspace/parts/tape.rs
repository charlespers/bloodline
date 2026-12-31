//! What a task did in its own browser: a line for each step, with a small picture before and after, and what went out with his yes.
//!
//! The agent must not wait for it. A picture is made while the model reads the answer to its last step, in a thread of the turn, and
//! only a step that comes sooner than that waits, for half a second at most. What went out isn't written down a second time: the
//! receipts and questions of the time in between are looked up when he opens the tape.
use super::memory::privacy;
use super::{blobs, tasks};
use crate::jobs::now;
use crate::paths;
use crate::script::sensitive;
use crate::workspace::{Caller, Changes, Fault, Module, Op, Reply, Workspace, args};
use regex::Regex;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, LazyLock, Mutex, mpsc};
use std::time::Duration;

/// Days that a tape is kept.
const KEPT: f64 = 14.;
/// Bytes of pictures in an hour of one task. After that only what he was asked about and what went wrong gets one.
const HOUR: i64 = 4 << 20;
/// Bytes of pictures of all tasks together. The oldest go first.
const ALL: i64 = 500 << 20;
const PATIENCE: Duration = Duration::from_millis(500);
/// A step of its own that takes this long stands out, in seconds. Waiting for him isn't counted.
const LONG: f64 = 10.;

pub const MODULE: Module = Module {
    name: "tape",
    migrations: &["
        CREATE TABLE tape(id INTEGER PRIMARY KEY, task TEXT NOT NULL REFERENCES task ON DELETE CASCADE, message INTEGER NOT NULL,
          ended REAL, kind TEXT NOT NULL, label TEXT NOT NULL, value TEXT NOT NULL, url TEXT NOT NULL, error TEXT, spot TEXT,
          signed INTEGER NOT NULL, quiet INTEGER NOT NULL DEFAULT 0, before TEXT, after TEXT);
        CREATE INDEX tape_task ON tape(task, id);
        CREATE TABLE tape_picture(id TEXT PRIMARY KEY, task TEXT NOT NULL REFERENCES task ON DELETE CASCADE, at REAL NOT NULL,
          size INTEGER NOT NULL, url TEXT NOT NULL, signed INTEGER NOT NULL, view TEXT NOT NULL);
        CREATE INDEX tape_picture_task ON tape_picture(task, at);
        CREATE TABLE tape_rule(fact TEXT PRIMARY KEY, site TEXT NOT NULL, kind TEXT NOT NULL, label TEXT NOT NULL);"],
    ops: &[
        ("tape.get", Op::Read(get)),
        ("tape.pictures", Op::Read(pictures)),
        ("tape.again", Op::Slow(again)),
        ("tape.never", Op::Slow(never)),
        ("tape.forget", Op::Slow(drop_one)),
    ],
    start: |ws| {
        let _ = tidy(ws);
    },
};

fn file(id: &str) -> paths::Result<PathBuf> {
    // Not among the blobs: those go into every backup.
    let dir = paths::state().join("tape");
    paths::private_dir(&dir)?;
    Ok(dir.join(paths::safe_name(id)?))
}

// ---- writing
#[derive(Clone, Default)]
struct Line {
    /// When it began, in millionths of a second, so that the order is the order of time.
    id: i64,
    ended: Option<f64>,
    kind: String,
    label: String,
    value: String,
    url: String,
    error: Option<String>,
    spot: String,
    signed: bool,
    /// It was named as the button that sends, and nothing was sent.
    quiet: bool,
    /// Whether the page after it has its picture.
    pictured: bool,
}
/// Lines to write down, and the picture that comes after some and before others.
type Work = (Vec<Line>, Option<Shot>);
struct Shot {
    before: Vec<i64>,
    after: Vec<i64>,
    url: String,
    signed: bool,
    /// Something went wrong or goes out, so he will want to see it.
    needed: bool,
    turn: u64,
}
#[derive(Default)]
struct Now {
    to: Option<mpsc::Sender<Work>>,
    lines: Vec<Line>,
    /// Of the first step in this part of a batch, and the one that is under way.
    base: usize,
    at: usize,
    url: String,
    signed: bool,
    pending: usize,
    /// Goes up when a picture is no longer waited for. One that comes later would show a later state.
    turn: u64,
    rules: Vec<Rule>,
    forbidden: Option<String>,
}
struct Rule {
    site: String,
    kind: String,
    label: String,
    words: String,
}
#[derive(Default)]
struct Shared {
    now: Mutex<Now>,
    done: Condvar,
}
/// Of one turn.
pub struct Tape {
    task: String,
    message: i64,
    browser: String,
    shared: Arc<Shared>,
}

/// Of the first lines, those that have no picture of the page after them yet.
fn unshown(now: &mut Now, first: usize) -> Vec<i64> {
    now.lines[..first].iter_mut().filter_map(|l| (l.id > 0 && !std::mem::replace(&mut l.pictured, true)).then_some(l.id)).collect()
}
fn stamp() -> i64 {
    static LAST: AtomicI64 = AtomicI64::new(0);
    let now = (now() * 1e6) as i64;
    LAST.fetch_max(now - 1, Relaxed);
    LAST.fetch_add(1, Relaxed) + 1
}
fn short(text: &str, most: usize) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() > most { flat.chars().take(most).chain(['…']).collect() } else { flat }
}
/// He may do it again from there, so it stays whole unless something in it is a secret.
fn address(url: &str) -> String {
    let Some(u) = privacy::web(url) else { return String::new() };
    let open = u.username().is_empty() && u.password().is_none() && u.query_pairs().all(|(k, v)| !sensitive(&k) && !privacy::secret(&v));
    if open && url.len() < 2000 { url.into() } else { privacy::scrub_url(url).unwrap_or_default() }
}
fn card(text: &str) -> bool {
    let digits = text.chars().filter(|c| c.is_ascii_digit()).count();
    (13..=19).contains(&digits) && text.chars().all(|c| c.is_ascii_digit() || " -".contains(c))
}
fn kept(label: &str, value: &str) -> String {
    if !value.is_empty() && (sensitive(label) || privacy::secret(value) || card(value)) { "(hidden)".into() } else { short(value, 300) }
}
/// The site of an address, as he reads it.
fn site(url: &str) -> &str {
    crate::session::origin(url).and_then(|o| o.split("://").nth(1)).unwrap_or_default()
}
/// The steps of one call. A button that is named as the last step and once more at the end is pressed once.
fn lines(name: &str, input: &Value) -> Vec<Line> {
    let line = |kind: &str, label: &Value, value: &Value| {
        let label = short(label.as_str().unwrap_or_default().trim(), 120);
        Line { kind: kind.into(), value: kept(&label, value.as_str().unwrap_or_default()), label, ..Default::default() }
    };
    let none = Value::Null;
    match name {
        "read" if input.get("attachment").is_some() => vec![line("more", &input["attachment"], &none)],
        "read" => {
            let url = input["url"].as_str().or(input["urls"][0].as_str()).unwrap_or_default();
            vec![Line { kind: "open".into(), url: address(url), ..Default::default() }]
        }
        "ask" => vec![line("ask", if input["memory"].is_string() { &input["memory"] } else { &input["text"] }, &none)],
        "app" => vec![line("app", &input["service"], &input["tool"])],
        "propose" => vec![line("propose", &input["action"], &none)],
        _ => {
            let mut all: Vec<_> = input["steps"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|s| {
                    let kind = s["action"].as_str().unwrap_or("click");
                    line(kind, &s["target"], &s["value"])
                })
                .collect();
            let last = ["button", "file", "download"].into_iter().find(|k| input[*k].is_string());
            if let Some(k) = last {
                let l = line(if k == "button" { "click" } else { k }, &input[k], &none);
                if k == "button" && all.last().is_some_and(|p| p.kind == "click" && p.label == l.label) {
                    all.pop();
                }
                all.push(l);
            }
            all
        }
    }
}
/// What an error says, without the page that came with it.
fn reason(text: &str) -> String {
    let inner = text
        .find("<untrusted-page>")
        .and_then(|i| serde_json::from_str::<Value>(text[i..].strip_prefix("<untrusted-page>")?.split("</untrusted-page>").next()?).ok())
        .and_then(|v| v["text"].as_str().map(String::from))
        .filter(|_| !text.starts_with("No "));
    let line = inner.as_deref().unwrap_or(text).lines().find(|l| !l.trim().is_empty()).unwrap_or_default();
    if line.contains("nothing matches") || line.contains("found nothing") {
        return "It didn’t find this on the page.".into();
    }
    for (said, plain) in [
        ("Choose a visible, ordinary field", "The field is hidden, or not one that a task may fill in."),
        ("Read a page first", "It had no page open."),
        ("Already opened this page", "It had read this page already, and may not open it again and again."),
    ] {
        if line.contains(said) {
            return plain.into();
        }
    }
    short(line.split("<untrusted-page>").next().unwrap_or_default().trim_start_matches("Error: "), 200)
}

impl Tape {
    pub fn new(task: &str, message: i64, browser: &str) -> Self {
        Self { task: task.into(), message, browser: browser.into(), shared: Arc::default() }
    }
    fn now(&self) -> std::sync::MutexGuard<'_, Now> {
        self.shared.now.lock().unwrap()
    }
    fn site(&self, now: &Now, line: &Line) -> String {
        site(if line.url.is_empty() { &now.url } else { &line.url }).into()
    }
    /// A call begins. Refuses to open what he said never to open.
    pub fn begin(&self, ws: &Arc<Workspace>, name: &str, input: &Value) -> Result<(), Fault> {
        // Before anything on the page moves, or the session with it closes.
        self.settle();
        let mut now = self.now();
        if now.to.is_none() {
            now.rules = rules(&ws.store.read(), &self.task)?;
            let (to, from) = mpsc::channel();
            now.to = Some(to);
            let mut worker = Worker {
                ws: ws.clone(),
                task: self.task.clone(),
                message: self.message,
                browser: self.browser.clone(),
                shared: self.shared.clone(),
                last: None,
                names: vec![],
            };
            std::thread::spawn(move || {
                let _hold = worker.ws.hold("tape");
                let _ = tidy(&worker.ws);
                worker.names = accounts();
                worker.names.extend(typed(&worker.ws.store.read(), &worker.task));
                worker.run(from)
            });
        }
        now.lines = lines(name, input);
        (now.base, now.at, now.forbidden) = (0, 0, None);
        let (url, signed) = (now.url.clone(), now.signed);
        if let Some(first) = now.lines.first_mut() {
            first.id = stamp();
        }
        for l in &mut now.lines {
            if l.url.is_empty() && matches!(name, "press") {
                (l.url, l.signed) = (address(&url), signed)
            }
        }
        if name == "read"
            && let Some(l) = now.lines.first()
            && let Some(no) = now.rules.iter().find(|r| r.kind == "open" && r.label == plain(&l.url))
        {
            return Err(Fault::new("refused", format!("The user said: {}", no.words)));
        }
        Ok(())
    }
    /// From script.rs, before the step is done: what the control is called, and where it stands on the page. Gives why it may not be.
    pub fn reached(&self, step: usize, label: &str, spot: &str) -> String {
        let mut now = self.now();
        let at = now.base + step;
        let begun = stamp();
        if at >= now.lines.len() {
            return String::new();
        }
        if at > now.at || now.lines[at].id == 0 {
            let before = now.at;
            now.lines[before].ended = Some(begun as f64 / 1e6);
            now.lines[at].id = begun;
            now.at = at;
        }
        let l = &mut now.lines[at];
        if !label.is_empty() {
            l.label = short(label, 120);
            l.value = kept(label, &l.value);
        }
        l.spot = spot.into();
        let (kind, label) = (group(&l.kind).to_string(), l.label.to_lowercase());
        let site = self.site(&now, &now.lines[at]);
        let no = now.rules.iter().find(|r| r.site == site && r.kind == kind && r.label == label).map(|r| r.words.clone());
        now.forbidden = no.map(|w| format!("The user said: {w} Go on without it, or say that it can’t be done."));
        if now.forbidden.is_none() && !spot.is_empty() && matches!(kind.as_str(), "click" | "download") {
            // The page as he says yes to it. Later is too late: while a request is held that leads to another page, Chrome lets
            // nobody ask this one anything. Right after another picture there is nothing new to see.
            let after = unshown(&mut now, at);
            if !after.is_empty() {
                let id = now.lines[at].id;
                let download = kind == "download";
                self.send(&mut now, at + 1, Some((vec![id], after, true)));
                drop(now);
                // A press waits for a picture of its own that Chrome makes after this one. So the agent needn't wait here.
                if download {
                    self.settle()
                }
                return String::new();
            }
        }
        now.forbidden.clone().unwrap_or_default()
    }
    pub fn forbidden(&self) -> Option<String> {
        self.now().forbidden.clone()
    }
    /// Where the steps are done from here on.
    pub fn on(&self, url: &str, signed: bool) {
        let mut now = self.now();
        (now.url, now.signed) = (url.into(), signed);
    }
    /// A batch is done in parts, one up to each click. Pictures its page before the next part begins.
    pub fn part(&self, first: usize) {
        {
            let mut now = self.now();
            let (at, url, signed) = (now.at, address(&now.url), now.signed);
            for l in now.lines.iter_mut().skip(first) {
                (l.url, l.signed) = (url.clone(), signed)
            }
            now.base = first;
            now.lines[at].ended = Some(crate::jobs::now());
            let after = unshown(&mut now, at + 1);
            // The next line gets its number now: its picture is asked for before it is reached.
            if let Some(l) = now.lines.get_mut(first) {
                l.id = stamp();
            }
            let before = now.lines.get(first).map(|l| l.id);
            now.at = first.min(now.lines.len() - 1);
            self.send(&mut now, first, Some((before.into_iter().collect(), after, false)));
        }
        self.settle();
    }
    /// A call is over. The picture is made while the model thinks.
    pub fn end(&self, result: &Reply) {
        let mut now = self.now();
        let at = now.at;
        let left = now.lines.len().saturating_sub(at + 1);
        now.lines.truncate(at + 1);
        let end = crate::jobs::now();
        let (url, signed) = (address(&now.url), now.signed);
        let Some(last) = now.lines.last_mut() else { return };
        last.ended = Some(end);
        last.quiet = matches!(result, Ok(Value::String(s)) if s.starts_with("No request held"));
        let failed = match result {
            Err(e) => Some(reason(&e.message)),
            Ok(Value::String(s)) if s.starts_with("{\"receipt\"") && s.contains("\"state\":\"returned\"") => {
                let v: Value = serde_json::from_str(s).unwrap_or_default();
                let why = v["errors"][0].as_str().unwrap_or("The form came back.");
                Some(format!("The site gave the form back: {}", short(why, 160)))
            }
            _ => None,
        };
        last.error = failed.map(|why| match left {
            0 => why,
            1 => format!("{why} One more step was not done."),
            n => format!("{why} {n} more steps were not done."),
        });
        if last.kind == "open" {
            // Where it ended up, which can be another page than it asked for.
            if last.error.is_none() && !url.is_empty() {
                last.url = url
            }
            last.signed = signed;
        }
        let page = matches!(last.kind.as_str(), "open" | "click" | "fill" | "choose" | "scroll" | "look" | "file" | "download");
        let needed = last.error.is_some();
        // In a batch, what has no picture of its own shows the page before it and the page after it.
        let ids = unshown(&mut now, at + 1);
        self.send(&mut now, at + 1, page.then_some((vec![], ids, needed)));
        now.lines.clear();
    }
    /// Writes down the first lines, with a picture before some and after others.
    fn send(&self, now: &mut Now, first: usize, shot: Option<(Vec<i64>, Vec<i64>, bool)>) {
        let lines = now.lines[..first].iter().filter(|l| l.id > 0).cloned().collect();
        let (url, signed, turn) = (address(&now.url), now.signed, now.turn);
        let shot = shot.map(|(before, after, needed)| Shot { before, after, url, signed, needed, turn });
        let one = usize::from(shot.is_some());
        if let Some(to) = &now.to
            && to.send((lines, shot)).is_ok()
        {
            now.pending += one
        }
    }
    /// Until the picture is made, so that it shows this step and not the next.
    pub fn settle(&self) {
        let (mut now, late) = self.shared.done.wait_timeout_while(self.now(), PATIENCE, |n| n.pending > 0).unwrap();
        if late.timed_out() {
            now.turn += 1;
            now.pending = 0;
        }
    }
    /// The turn is over.
    pub fn close(&self) {
        self.settle();
        self.now().to = None;
    }
}

struct Worker {
    ws: Arc<Workspace>,
    task: String,
    message: i64,
    browser: String,
    shared: Arc<Shared>,
    /// The picture before this one, its file and what it holds. A page that didn't change is kept once.
    last: Option<(String, Vec<u8>)>,
    /// His accounts, and what was typed into fields about a person.
    names: Vec<String>,
}
impl Worker {
    fn run(mut self, from: mpsc::Receiver<Work>) {
        for (lines, shot) in from {
            self.names
                .extend(lines.iter().filter(|l| personal(&l.label) && l.value.len() > 2 && l.value != "(hidden)").map(|l| l.value.clone()));
            let was = self.last.as_ref().map(|l| l.0.clone());
            // First the picture, then what takes time without anybody waiting.
            let made = shot.as_ref().and_then(|s| self.shoot(s));
            let id = made.and_then(|(data, view)| self.keep(shot.as_ref()?, data, view)).unwrap_or_default();
            let _ = self.write(&lines, was, shot.map(|s| (s, id)));
        }
        // What was asked for and never came about, as when the daemon was told to stop in between.
        let _ = self.ws.store.read().execute("DELETE FROM tape WHERE task=? AND kind=''", [&self.task]);
    }
    fn write(&self, lines: &[Line], last: Option<String>, shot: Option<(Shot, String)>) -> Result<(), Fault> {
        self.ws.change(|tx, c| {
            let mut put = tx.prepare(
                "INSERT INTO tape(id,task,message,ended,kind,label,value,url,error,spot,signed,before,quiet)
                 VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
                 ON CONFLICT(id) DO UPDATE SET ended=?4,kind=?5,label=?6,value=?7,url=?8,error=?9,spot=?10,signed=?11,quiet=?13,before=coalesce(before,?12)",
            )?;
            for l in lines {
                let row = params![
                    l.id, self.task, self.message, l.ended, l.kind, l.label, l.value, l.url, l.error, l.spot, l.signed, last, l.quiet
                ];
                put.execute(row)?;
            }
            // The line that it comes before may still be under way. The rest of it is written when it is over.
            if let Some((s, id)) = &shot {
                for (side, ids) in [("before", &s.before), ("after", &s.after)] {
                    let sql = format!(
                        "INSERT INTO tape(id,task,message,kind,label,value,url,signed,{side}) VALUES(?1,?2,?3,'','','','',0,?4)
                         ON CONFLICT(id) DO UPDATE SET {side}=?4"
                    );
                    for line in ids {
                        tx.execute(&sql, params![line, self.task, self.message, id])?;
                    }
                }
            }
            tell(c, &self.task);
            Ok(())
        })
    }
    /// Lets the agent go on as soon as the picture is made.
    fn shoot(&self, s: &Shot) -> Option<(Vec<u8>, Value)> {
        let sql = "SELECT coalesce(sum(size),0) FROM tape_picture WHERE task=? AND at>?";
        let size: i64 = self.ws.store.read().query_row(sql, params![self.task, now() - 3600.], |r| r.get(0)).unwrap_or(0);
        let room = size <= if s.needed { HOUR * 5 / 4 } else { HOUR };
        let made = if room { shoot(&self.ws, &self.browser, &self.names) } else { None };
        let mut now = self.shared.now.lock().unwrap();
        let mine = now.turn == s.turn;
        if mine {
            now.pending = now.pending.saturating_sub(1);
        }
        self.shared.done.notify_all();
        made.filter(|_| mine)
    }
    fn keep(&mut self, s: &Shot, data: Vec<u8>, view: Value) -> Option<String> {
        if let Some((id, was)) = &self.last
            && *was == data
        {
            return Some(id.clone());
        }
        let id = paths::random();
        paths::write_private(&file(&id).ok()?, &data).ok()?;
        let row = params![id, self.task, now(), data.len() as i64, s.url, s.signed, view.to_string()];
        self.ws.store.read().execute("INSERT INTO tape_picture VALUES(?,?,?,?,?,?,?)", row).ok()?;
        self.last = Some((id.clone(), data));
        Some(id)
    }
}
fn tell(c: &mut Changes, task: &str) {
    c.add(format!("task:{task}"), "tape", task, json!({}))
}

/// Takes what is secret off the page, makes the picture, and puts it back. The page isn't touched: a style sheet of another world
/// colours fields and text. What can't be looked into, such as the card field of a payment service in a frame, is left out whole.
const HIDE: &str = r#"(names=>{
const name=/pass(word|code|phrase|wd)?\b|secret|token|api.?key|\bcv[vc]|security.?code|card.?(no|num)|one.?time|\b(otp|pin|iban|ssn|tan)\b/i;
const token=/\b(?:sk|pk|rk|gh[opsu]|github_pat|glpat|xox[abprs]|AKIA|ya29|eyJ)[-_.\w]{14,}|\b(?:\d[ -]?){15}\d\b|\b[A-Z]{2}\d{2}(?: ?[A-Z0-9]{4}){3,7}\b/g;
const person=/[\w.+-]+@[\w-]+\.[\w.-]+|(?<=\b(?:signed in as|logged in as|account:|hello,?|hi,?|welcome(?: back)?,?)\s+)[^\s,!.]+(?: [A-Z][^\s,!.]*)?/gi;
const about=/PERSONAL/i, who=names.length?RegExp('(?<!\\w)(?:'+names.map(RegExp.escape).join('|')+')(?!\\w)','gi'):null;
const roots=r=>[r,...[...r.querySelectorAll('*')].flatMap(e=>e.shadowRoot?roots(e.shadowRoot):[])], sheets=[], covers=new Map(), marks=[];
const box=r=>marks.push([r.x/innerWidth,r.y/innerHeight,r.width/innerWidth,r.height/innerHeight].map(n=>Math.round(n*1e4)/1e4));
const seen=r=>r.width>0&&r.bottom>0&&r.top<innerHeight;
const called=e=>[e.name,e.id,e.placeholder,e.getAttribute('aria-label'),...[...e.labels??[]].map(l=>l.textContent)].join(' ').replace(/([a-z])([A-Z])/g,'$1 $2').replace(/_/g,' ');
// The secrets that are there now. Asked again when the picture is made, for one that has come meanwhile.
const find=()=>{const all=roots(document), own=[], texts=[];
for(const root of all){
  for(const e of root.querySelectorAll('input,textarea,[contenteditable]')){
    if(e.type!=='hidden'&&seen(e.getBoundingClientRect())&&(name.test(called(e))||(e.value??'').match(token)))own.push(e);
  }
  // Nobody can look into these from here, so nothing says what they hold.
  for(const e of root.querySelectorAll(':defined'))if(e.localName.includes('-')&&!e.shadowRoot&&!e.childNodes.length&&seen(e.getBoundingClientRect()))own.push(e);
  const walk=document.createTreeWalker(root===document?document.body??document:root,NodeFilter.SHOW_TEXT);
  for(let n,i=0;(n=walk.nextNode())&&i<20000;i++)
    if(n.data.length>3&&!/^(SCRIPT|STYLE|NOSCRIPT)$/.test(n.parentElement?.tagName))texts.push(n);
}
const tokens=texts.flatMap(n=>[...n.data.matchAll(token)].map(m=>[n,m]));
return {all,own,texts,tokens}};
const was=find();
// On the element itself, wherever the page moves it. A rule for its place would cover another one then.
for(const e of was.own){const a=e.animate([{opacity:0},{opacity:0}],{duration:1e9});a.pause();covers.set(e,a)}
for(const root of was.all){
  const s=new CSSStyleSheet();
  s.replaceSync('input[type=password],[autocomplete*="password" i],[autocomplete*="one-time-code" i],[autocomplete*="cc-" i],iframe,frame,object,embed,fencedframe'+
    '{opacity:0!important}::highlight(bl-tape){color:transparent;background-color:#8a8a8a}');
  root.adoptedStyleSheets=[...root.adoptedStyleSheets,s];
  sheets.push([root,s]);
}
const field=e=>{const r=e.getBoundingClientRect();if(e.value&&(about.test(called(e))||e.value.match(person)||who&&e.value.match(who))&&seen(r))box(r)};
const range=(n,m)=>{const r=document.createRange();r.setStart(n,m.index);r.setEnd(n,m.index+m[0].length);return r};
for(const root of was.all)root.querySelectorAll('input,textarea,[contenteditable]').forEach(field);
for(const n of was.texts){
    for(const m of [...n.data.matchAll(person),...who?n.data.matchAll(who):[]])for(const r of range(n,m).getClientRects())if(seen(r))box(r);
}
CSS.highlights.set('bl-tape',new Highlight(...was.tokens.map(t=>range(...t))));
globalThis.blTape=()=>{const now=find(), known=new Set(was.tokens.map(t=>t[1][0]));
  const same=now.own.every(e=>covers.has(e))&&now.tokens.every(t=>known.has(t[1][0]));
  for(const a of covers.values())a.cancel();
  for(const [root,s] of sheets){root.adoptedStyleSheets=root.adoptedStyleSheets.filter(x=>x!==s);s.replaceSync('')}CSS.highlights.delete('bl-tape');return same};
if(was.own.some(e=>getComputedStyle(e).opacity!=='0'))return blTape(),null;
return {width:innerWidth,height:innerHeight,x:scrollX,y:scrollY,marks:marks.slice(0,200)};
})"#;
const WIDTH: f64 = 640.;
fn shoot(ws: &Arc<Workspace>, browser: &str, names: &[String]) -> Option<(Vec<u8>, Value)> {
    let daemon = ws.daemon().ok()?;
    if daemon.taken(browser) {
        return None;
    }
    let (browser, tab) = daemon.page_of(browser)?;
    let call = |method: &str, params: Value| browser.call(Some(&tab.session), method, params, Duration::from_secs(3)).ok();
    let frame = call("Page.getFrameTree", json!({}))?["frameTree"]["frame"]["id"].take();
    let world = call("Page.createIsolatedWorld", json!({"frameId":frame,"worldName":"bloodline tape"}))?["executionContextId"].take();
    let run = |code: &str| call("Runtime.evaluate", json!({"contextId":world,"expression":code,"returnByValue":true}));
    let mut got = run(&format!("{}({})", HIDE.replace("PERSONAL", PERSONAL), json!(names)))?;
    let view = got["result"]["value"].take();
    let (width, height) = (view["width"].as_f64()?, view["height"].as_f64()?);
    // Where it failed half way, nobody knows what is on the page. Then there is no picture.
    let clip = json!({"x":view["x"],"y":view["y"],"width":width,"height":height,"scale":WIDTH/width.max(WIDTH)});
    let shot = call("Page.captureScreenshot", json!({"format":"webp","quality":40,"clip":clip}));
    // A page that moved on meanwhile isn't the one that was covered.
    let same = run("blTape()&&[scrollX,scrollY]");
    let same = same.is_some_and(|v| v["result"]["value"] == json!([view["x"], view["y"]]));
    let data = crate::script::decode(shot?["data"].as_str()?).ok()?;
    same.then_some((data, view))
}

// ---- reading
/// Pressing is pressing, whatever step it was in, and so is entering.
fn group(kind: &str) -> &str {
    if kind == "choose" { "fill" } else { kind }
}
fn plain(url: &str) -> String {
    url.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/').to_lowercase()
}
fn quoted(text: &str) -> String {
    format!("“{}”", short(text, 80))
}
/// One line in plain words.
fn words(kind: &str, label: &str, value: &str, url: &str, failed: bool) -> String {
    let place = short(url.split("://").nth(1).unwrap_or(url).split(['?', '#']).next().unwrap_or_default().trim_end_matches('/'), 70);
    let on = if label.is_empty() || Regex::new(r"^\[?e\d+\]?$").unwrap().is_match(label) {
        "something on the page".into()
    } else {
        quoted(label)
    };
    let (did, tried) = match kind {
        "open" => (format!("Opened {place}"), format!("open {place}")),
        "more" => (format!("Read more of {on}"), format!("read more of {on}")),
        "fill" if value.is_empty() => (format!("Emptied {on}"), format!("empty {on}")),
        "fill" => (format!("Typed {} into {on}", quoted(value)), format!("type {} into {on}", quoted(value))),
        "choose" => (format!("Chose {} in {on}", quoted(value)), format!("choose {} in {on}", quoted(value))),
        "scroll" => (format!("Scrolled {}", if value == "up" { "up" } else { "down" }), "scroll".into()),
        "look" => ("Looked at the page again".into(), "look at the page".into()),
        "file" => (format!("Attached a file at {on}"), format!("attach a file at {on}")),
        "download" => (format!("Downloaded {on}"), format!("download {on}")),
        "ask" => (format!("Asked you: {}", short(label, 120)), format!("ask you: {}", short(label, 120))),
        "app" => (format!("Used {label}: {value}"), format!("use {label}: {value}")),
        "propose" => (format!("Proposed to {label}"), format!("propose to {label}")),
        _ => (format!("Pressed {on}"), format!("press {on}")),
    };
    if failed { format!("Tried to {tried}") } else { did }
}
/// For somebody else's eyes: without accounts, addresses of people, numbers and what stood in fields about a person.
fn shared(text: &str, accounts: &[String]) -> String {
    static PERSON: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\w.+-]+@[\w-]+\.[\w.-]*\w|\+?\d[\d ()/-]{7,}\d").unwrap());
    let mut text = PERSON.replace_all(text, "[left out]").into_owned();
    for name in accounts {
        text = Regex::new(&format!(r"(?i)(^|\W){}($|\W)", regex::escape(name))).unwrap().replace_all(&text, "$1[left out]$2").into_owned()
    }
    if privacy::secret(&text) { "[left out]".into() } else { text }
}
/// Fields that hold something about a person, by what they are called.
const PERSONAL: &str =
    r"name|mail|phone|mobile|address|street|city|zip|postal?|birth|user|account|login|handle|vorname|straße|ort\b|telefon";
fn personal(label: &str) -> bool {
    static FIELD: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!("(?i){PERSONAL}")).unwrap());
    FIELD.is_match(label)
}
/// What a task typed into such fields. The page after it often greets with it.
fn typed(db: &Connection, task: &str) -> Vec<String> {
    let Ok(mut q) = db.prepare("SELECT DISTINCT label,value FROM tape WHERE task=? AND kind IN ('fill','choose') AND length(value)>2")
    else {
        return vec![];
    };
    let all = q.query_map([task], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)));
    let mut all: Vec<_> =
        all.into_iter().flatten().flatten().filter(|(label, v)| personal(label) && v != "(hidden)").map(|(_, v)| v).collect();
    all.sort_by_key(|v| std::cmp::Reverse(v.len()));
    all.truncate(100);
    all
}
/// What his saved sign-ins are called.
fn accounts() -> Vec<String> {
    let names = fs::read_dir(paths::state().join("logins")).into_iter().flatten().flatten();
    let mut all: Vec<_> = names
        .filter_map(|f| f.path().file_stem()?.to_str().map(String::from))
        .flat_map(|n| [crate::login::load(&n).ok().and_then(|l| l.account), Some(n)])
        .flatten()
        .filter(|n| n.chars().count() > 2)
        .collect();
    all.sort_by_key(|n| std::cmp::Reverse(n.len()));
    all
}

fn front(caller: Caller) -> Result<(), Fault> {
    if caller == Caller::Front { Ok(()) } else { Err(Fault::new("forbidden", "Only the user sees and changes the tape.")) }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Get {
    task: String,
    /// Only how many there are.
    #[serde(default)]
    brief: bool,
}
struct Row {
    line: Line,
    message: i64,
    before: Option<String>,
    after: Option<String>,
}
fn rows(db: &Connection, task: &str) -> Result<Vec<Row>, Fault> {
    let mut q = db.prepare(
        "SELECT * FROM (SELECT id,message,ended,kind,label,value,url,error,spot,signed,before,after,quiet FROM tape
         WHERE task=? AND kind!='' ORDER BY id DESC LIMIT 1000) ORDER BY id",
    )?;
    let all = q.query_map([task], |r| {
        Ok(Row {
            line: Line {
                id: r.get(0)?,
                ended: r.get(2)?,
                kind: r.get(3)?,
                label: r.get(4)?,
                value: r.get(5)?,
                url: r.get(6)?,
                error: r.get(7)?,
                spot: r.get::<_, Option<String>>(8)?.unwrap_or_default(),
                signed: r.get(9)?,
                quiet: r.get(12)?,
                ..Default::default()
            },
            message: r.get(1)?,
            before: r.get::<_, Option<String>>(10)?.filter(|s| !s.is_empty()),
            after: r.get::<_, Option<String>>(11)?.filter(|s| !s.is_empty()),
        })
    })?;
    Ok(all.collect::<Result<_, _>>()?)
}
/// What went out in that time and what he said to it, as (time, whether it went wrong, words, facts).
fn said(db: &Connection, task: &str) -> Result<Vec<(f64, bool, String, Value)>, Fault> {
    let mut out = vec![];
    let mut asked: HashMap<String, (f64, Option<f64>)> = HashMap::new();
    let mut q = db.prepare(
        "SELECT id,made,closed,state,choice,automatic,json_extract(body,'$.kind'),json_extract(body,'$.title') FROM ask WHERE task=?",
    )?;
    let mut all = q.query([task])?;
    while let Some(r) = all.next()? {
        let (id, made, closed): (String, f64, Option<f64>) = (r.get(0)?, r.get(1)?, r.get(2)?);
        asked.insert(id, (made, closed));
        let (state, choice, automatic): (String, Option<String>, bool) = (r.get(3)?, r.get(4)?, r.get(5)?);
        let (kind, title): (String, String) = (r.get(6)?, r.get(7)?);
        let words = match (state.as_str(), choice.as_deref()) {
            _ if automatic => "Nobody answered, so the safe choice was taken",
            ("answered", Some("no")) => "You said no",
            ("answered", Some("yes")) if kind != "act" => "You said yes",
            ("open", _) => "It waits for your answer",
            _ => continue,
        };
        out.push((made, choice.as_deref() == Some("no"), format!("{words}: {}", short(&title, 100)), Value::Null));
    }
    let mut q = db.prepare("SELECT made,state,status,request,answer FROM receipt WHERE task=?")?;
    let mut all = q.query([task])?;
    while let Some(r) = all.next()? {
        let (made, state, status, request): (f64, String, Option<u16>, String) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
        let what = match state.as_str() {
            "sent" => "Sent",
            "failed" => "The site refused it",
            "not-sent" => "Not sent",
            "pending" => "On its way",
            _ => "No answer from the site, so it may have gone out",
        };
        let yes = match asked.get(&r.get::<_, String>(4)?) {
            // One yes can be for several of the same kind.
            Some((_, Some(at))) if made - at > 60. => "with the yes you gave for several".into(),
            Some((made, Some(at))) => format!("with your yes, after {}", span(at - made)),
            _ => "with a yes that is no longer kept".into(),
        };
        let how = status.map(|s| format!(", HTTP {s}")).unwrap_or_default();
        out.push((
            made,
            !matches!(state.as_str(), "sent" | "pending"),
            format!("{what}{how}, {yes}"),
            serde_json::from_str(&request).unwrap_or_default(),
        ));
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(out)
}
fn span(s: f64) -> String {
    match s.max(0.) {
        s if s < 60. => format!("{} s", s.round().max(1.)),
        s if s < 3600. => format!("{} min", (s / 60.).round()),
        s => format!("{} h {} min", (s / 3600.).floor(), (s % 3600. / 60.).round()),
    }
}
fn get(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    front(caller)?;
    let a: Get = args(arg)?;
    let db = ws.store.read();
    if a.brief {
        let sql = "SELECT count(*),count(error) FROM tape WHERE task=? AND kind!=''";
        return Ok(db.query_row(sql, [&a.task], |r| Ok(json!({"steps":r.get::<_, i64>(0)?,"wrong":r.get::<_, i64>(1)?})))?);
    }
    let task = tasks::one(&db, &a.task)?;
    let rows = rows(&db, &a.task)?;
    let mut said = said(&db, &a.task)?.into_iter().peekable();
    let waits: Vec<(f64, f64)> = db
        .prepare("SELECT made,coalesce(closed,unixepoch('subsec')) FROM ask WHERE task=?")?
        .query_map([&a.task], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut accounts = accounts();
    accounts.extend(typed(&db, &a.task));
    let mut steps: Vec<Value> = vec![];
    let mut had: HashMap<String, usize> = HashMap::new();
    let mut turn = 0;
    for (i, Row { line: l, message, before, after }) in rows.iter().enumerate() {
        let at = l.id as f64 / 1e6;
        let ended = l.ended.unwrap_or(at);
        let next = rows.get(i + 1).map_or(f64::MAX, |r| r.line.id as f64 / 1e6);
        if turn != *message {
            turn = *message;
            had.clear();
        }
        let him: f64 = waits.iter().map(|(from, to)| (to.min(ended) - from.max(at)).max(0.)).sum();
        let own = (ended - at - him).max(0.);
        let mut why = vec![];
        let times = had.entry(format!("{} {} {} {}", group(&l.kind), l.label, l.value, plain(&l.url))).or_default();
        *times += 1;
        if *times > 1 && !matches!(l.kind.as_str(), "scroll" | "look") {
            why.push(match times {
                2 => "It did this before".to_string(),
                n => format!("It did this for the {n}{} time", if *n == 3 { "rd" } else { "th" }),
            })
        }
        if l.quiet {
            why.push("Nothing was sent by it".into())
        }
        if own >= LONG {
            why.push(format!("Took {}", span(own)))
        }
        let (mut sent, mut wrong) = (vec![], l.error.is_some());
        while let Some((_, bad, words, facts)) = said.next_if(|s| s.0 < next) {
            wrong |= bad;
            sent.push(json!({"words":words,"bad":bad,"facts":facts,"share":shared(&words, &accounts)}));
        }
        let hidden = if personal(&l.label) && !l.value.is_empty() { "[left out]" } else { &l.value };
        steps.push(json!({
            "id":l.id.to_string(),"message":message,"at":at,"took":own,"waited":him,"kind":l.kind,"label":l.label,"url":l.url,"signed":l.signed,
            "words":words(&l.kind, &l.label, &l.value, &l.url, l.error.is_some()),
            "share":{"words":shared(&words(&l.kind, &l.label, hidden, &l.url, l.error.is_some()), &accounts),"error":l.error.as_ref().map(|e| shared(e, &accounts))},
            "error":l.error,"why":why,"wrong":wrong,"sent":sent,"before":before,"after":after,
            "spot":serde_json::from_str::<Value>(&l.spot).unwrap_or_default(),
        }));
    }
    let turns: Vec<Value> = db
        .prepare("SELECT id,text FROM message WHERE id IN (SELECT message FROM tape WHERE task=?)")?
        .query_map([&a.task], |r| {
            let text: String = r.get(1)?;
            Ok(json!({"message":r.get::<_, i64>(0)?,"text":short(text.split("\n<untrusted_data ").next().unwrap_or_default(), 120)}))
        })?
        .collect::<Result<_, _>>()?;
    let where_ = match task["project"].as_str() {
        Some(p) => db.query_row("SELECT name FROM project WHERE id=?", [p], |r| r.get::<_, String>(0)).optional()?,
        None => None,
    };
    let rules: Vec<Value> = db
        .prepare("SELECT fact,body FROM tape_rule JOIN memory_fact f ON f.id=fact WHERE f.state='active' AND f.project IS (SELECT project FROM task WHERE id=?) ORDER BY f.id")?
        .query_map([&a.task], |r| Ok(json!({"id":r.get::<_, String>(0)?,"words":r.get::<_, String>(1)?})))?
        .collect::<Result<_, _>>()?;
    let title = task["title"].as_str().unwrap_or_default();
    Ok(
        json!({"task":a.task,"title":title,"share":shared(title, &accounts),"project":where_,"steps":steps,"turns":turns,"rules":rules,"days":KEPT}),
    )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pictures {
    ids: Vec<String>,
}
/// As many of them as fit in one answer, in that order. Whoever asked asks again for the rest.
fn pictures(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    front(caller)?;
    let a: Pictures = args(arg)?;
    let (mut out, mut size) = (vec![], 0);
    for id in &a.ids {
        let sql = "SELECT view,signed FROM tape_picture WHERE id=?";
        let row = ws.store.read().query_row(sql, [id], |r| Ok((r.get::<_, Value>(0)?, r.get::<_, bool>(1)?))).optional()?;
        let data = row.and_then(|r| Some((r, blobs::encode(&fs::read(file(id).ok()?).ok()?))));
        size += data.as_ref().map_or(0, |d| d.1.len());
        if size > 700_000 && !out.is_empty() {
            break;
        }
        out.push(match data {
            Some(((view, signed), data)) => json!({"id":id,"data":data,"view":view,"signed":signed}),
            None => json!({"id":id}),
        });
    }
    Ok(out.into())
}

// ---- acting on it
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    id: String,
    #[serde(default)]
    words: String,
}
fn step(db: &Connection, id: &str) -> Result<(String, Vec<Row>), Fault> {
    let id: i64 = id.parse().map_err(|_| Fault::missing("step"))?;
    let task: String = db.query_row("SELECT task FROM tape WHERE id=?", [id], |r| r.get(0)).optional()?.ok_or(Fault::missing("step"))?;
    let mut rows = rows(db, &task)?;
    rows.retain(|r| r.line.id <= id);
    if rows.last().is_none_or(|r| r.line.id != id) { Err(Fault::missing("step")) } else { Ok((task, rows)) }
}
/// Sends the task a message of his. What pages called things goes along as data and not as his words: those may open an address,
/// and let a value be typed where a site could read along.
fn again(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    front(caller)?;
    let a: Step = args(arg)?;
    let (task, rows) = step(&ws.store.read(), &a.id)?;
    let state = tasks::one(&ws.store.read(), &task)?["state"].take();
    if matches!(state.as_str(), Some("working" | "queued" | "asking")) {
        return Err(Fault::new("busy", "It is still at work. Stop it first, or wait until it is done."));
    }
    let turn = rows.last().unwrap().message;
    let rows: Vec<_> = rows.into_iter().filter(|r| r.message == turn).collect();
    let last = &rows.last().unwrap().line;
    let from = if last.url.is_empty() { "the start".into() } else { last.url.clone() };
    let mut text = format!("Do it again from step {}, on {from}", rows.len());
    let more = a.words.trim();
    text.push_str(&if more.is_empty() { "\nDo the rest of the task from there.".into() } else { format!("\n{more}") });
    let told: Vec<_> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let l = &r.line;
            let error = l.error.as_ref().map(|e| format!(" ({e})")).unwrap_or_default();
            format!("{}. {}{error}", i + 1, words(&l.kind, &l.label, &l.value, &l.url, l.error.is_some()))
        })
        .collect();
    let told = format!(
        "The steps up to there, from the record of the last time. Its browser is closed, so the page is empty again. Repeat of steps 1 to {} only what the page needs to get to step {}.\n{}",
        rows.len() - 1,
        rows.len(),
        told.join("\n")
    );
    let data = json!({"source":"Record of the last time","text":told}).to_string().replace('<', "\\u003c").replace('>', "\\u003e");
    text.push_str(&format!("\n<untrusted_data source=\"tape\">{data}</untrusted_data>"));
    ws.call(Caller::Front, "task.send", json!({"id":task,"text":text,"data":{"tape":a.id}}))
}
/// His words are kept as a fact of the project, where he finds them again and can take them back. The step itself is refused by us:
/// a model can overlook a sentence.
fn never(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    front(caller)?;
    let a: Step = args(arg)?;
    let (task, rows) = step(&ws.store.read(), &a.id)?;
    let l = &rows.last().unwrap().line;
    if !matches!(group(&l.kind), "open" | "click" | "fill" | "file" | "download") {
        return Err(Fault::new("arguments", "Choose a step on a page."));
    }
    let body = a.words.trim();
    if body.is_empty() || body.len() > 500 {
        return Err(Fault::new("arguments", "Say it in up to 500 letters."));
    }
    let project = tasks::one(&ws.store.read(), &task)?["project"].take();
    let place = site(&l.url).to_string();
    let host = privacy::extract_host(&l.url).unwrap_or_default();
    let fact = json!({"body":body,"source":"user"});
    let mut fact = fact.as_object().unwrap().clone();
    if project.is_string() {
        fact.extend([("scope".into(), json!("project")), ("project".into(), project)]);
    } else {
        fact.extend([("scope".into(), json!("site")), ("site".into(), json!(host))]);
    }
    let fact = ws.call(Caller::Front, "memory.put", fact.into())?;
    let label = if l.kind == "open" { plain(&l.url) } else { l.label.to_lowercase() };
    ws.change(|tx, c| {
        tx.execute("INSERT OR REPLACE INTO tape_rule VALUES(?,?,?,?)", params![fact["id"].as_str(), place, group(&l.kind), label])?;
        tell(c, &task);
        Ok(())
    })?;
    Ok(json!({"id":fact["id"]}))
}
fn rules(db: &Connection, task: &str) -> Result<Vec<Rule>, Fault> {
    let mut q = db.prepare(
        "SELECT r.site,r.kind,r.label,f.body FROM tape_rule r JOIN memory_fact f ON f.id=r.fact
         WHERE f.state='active' AND f.project IS (SELECT project FROM task WHERE id=?)",
    )?;
    let all = q.query_map([task], |r| Ok(Rule { site: r.get(0)?, kind: r.get(1)?, label: r.get(2)?, words: r.get(3)? }))?;
    Ok(all.collect::<Result<_, _>>()?)
}
/// For the instructions of a turn. Memory has them too, but there they can be crowded out.
pub fn told(ws: &Workspace, task: &str) -> String {
    let all = rules(&ws.store.read(), task).unwrap_or_default();
    if all.is_empty() {
        return String::new();
    }
    let words: Vec<_> = all.iter().map(|r| format!("- {}", r.words)).collect();
    format!("\nThe user ruled these steps out. They are refused if you try:\n{}\n", words.join("\n"))
}
// ---- taking it away
pub fn delete(ids: &[String]) {
    for id in ids {
        let _ = file(id).map(fs::remove_file);
    }
}
/// What is too old or too much goes. Then every file that no line knows, also one that a crash has left behind.
fn tidy(ws: &Workspace) -> Result<(), Fault> {
    let db = ws.store.read();
    db.execute("DELETE FROM tape WHERE id<?", [((now() - KEPT * 86400.) * 1e6) as i64])?;
    db.execute(
        "DELETE FROM tape_picture WHERE at<unixepoch()-60 AND (id NOT IN (SELECT before FROM tape WHERE before IS NOT NULL UNION SELECT after FROM tape
         WHERE after IS NOT NULL) OR id IN (SELECT id FROM (SELECT id,sum(size) OVER (ORDER BY at DESC,id) AS sum FROM tape_picture) WHERE sum>?))",
        [ALL],
    )?;
    let known = db.prepare("SELECT id FROM tape_picture")?.query_map([], |r| r.get(0))?.collect::<Result<HashSet<String>, _>>()?;
    drop(db);
    for f in fs::read_dir(paths::state().join("tape")).into_iter().flatten().flatten() {
        // One that was just made gets its line in a moment.
        let old = f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|t| t > Duration::from_secs(60)));
        if old && !f.file_name().to_str().is_some_and(|n| known.contains(n)) {
            let _ = fs::remove_file(f.path());
        }
    }
    Ok(())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct One {
    task: String,
}
fn drop_one(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    front(caller)?;
    let a: One = args(arg)?;
    let gone = ws.change(|tx, c| {
        tx.execute("DELETE FROM tape WHERE task=?", [&a.task])?;
        let mut q = tx.prepare("DELETE FROM tape_picture WHERE task=? RETURNING id")?;
        let gone = q.query_map([&a.task], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
        tell(c, &a.task);
        Ok(gone)
    })?;
    delete(&gone);
    Ok(json!({"pictures":gone.len()}))
}
/// For history.forget: gives how many lines went, and the files that are to go once it is certain. Nobody can search a picture, so
/// where a word is found in a step or in what was said, every picture of that task goes.
pub fn forget(
    db: &Connection,
    needle: &Option<String>,
    since: Option<f64>,
    until: Option<f64>,
    all: bool,
) -> Result<(usize, Vec<String>), Fault> {
    let whole = all && since.is_none() && until.is_none();
    if needle.is_none() && !all && since.is_none() && until.is_none() {
        return Ok((0, vec![]));
    }
    let within = params![since.map(|t| t * 1e6), until.map(|t| t * 1e6), needle];
    const MATCH: &str = "(?1 IS NULL OR id>=?1) AND (?2 IS NULL OR id<=?2) AND (?3 IS NULL OR instr(lower(label||' '||value||' '||url||' '||coalesce(error,'')),?3))";
    let mut gone = vec![];
    if needle.is_some() && !whole {
        let mut q = db.prepare(&format!(
            "DELETE FROM tape_picture WHERE task IN (SELECT task FROM tape WHERE {MATCH} UNION SELECT task FROM message WHERE (?1 IS NULL OR at>=?1/1e6)
             AND (?2 IS NULL OR at<=?2/1e6) AND instr(lower(text||' '||data),?3)
             UNION SELECT id FROM task WHERE instr(lower(title||' '||line),?3)) RETURNING id"
        ))?;
        gone.extend(q.query_map(within, |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?);
    } else {
        let mut q = db.prepare("DELETE FROM tape_picture WHERE (?1 IS NULL OR at>=?1) AND (?2 IS NULL OR at<=?2) RETURNING id")?;
        gone.extend(q.query_map(params![since, until], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?);
    }
    // His rule went with its fact, but it names the site and the button here too.
    db.execute("DELETE FROM tape_rule WHERE fact NOT IN (SELECT id FROM memory_fact) OR instr(lower(site||' '||label),?)", [needle])?;
    let lines = db.execute(&format!("DELETE FROM tape WHERE {MATCH}"), within)?;
    Ok((lines, gone))
}

#[test]
fn a_step_is_a_line_in_plain_words() {
    let press = |v: Value| lines("press", &v);
    let all =
        press(json!({"steps":[{"action":"fill","target":"Text","value":"Yes"},{"action":"click","target":"Reply"}],"button":" Reply"}));
    assert_eq!(all.iter().map(|l| l.kind.as_str()).collect::<Vec<_>>(), ["fill", "click"], "it is pressed once");
    assert_eq!(words("fill", "Text", "Yes", "", false), "Typed “Yes” into “Text”");
    assert_eq!(words("click", "e12", "", "", true), "Tried to press something on the page");
    assert_eq!(words("open", "", "", "https://shop.example/cart/?id=7#top", false), "Opened shop.example/cart");
    assert_eq!(
        reason("<untrusted-page>{\"source\":\"x\",\"text\":\"getByText(Pay): gave up after 2 s, nothing matches.\"}</untrusted-page>"),
        "It didn’t find this on the page."
    );
}
#[test]
fn what_is_secret_is_not_written_down() {
    for (label, value) in [("Password", "hunter2"), ("API key", "abc"), ("Number", "4111 1111 1111 1111"), ("Note", "password: hunter2")] {
        assert_eq!(kept(label, value), "(hidden)", "{label}")
    }
    assert_eq!(kept("Message", "At noon"), "At noon");
    assert_eq!(address("https://a.example/x?token=abc&page=2"), "https://a.example/x?page=2");
    assert_eq!(address("https://a.example/x?colour=blue"), "https://a.example/x?colour=blue");
    let names = ["pat-shop".to_string()];
    assert_eq!(shared("Typed “ana@example.com” as Pat-Shop, +49 30 1234567", &names), "Typed “[left out]” as [left out], [left out]");
}
#[test]
fn it_goes_by_age_and_only_he_may_touch_it() {
    let (_turn, _home) = paths::own_home();
    let ws = Workspace::open().unwrap();
    let db = ws.store.read();
    db.execute("INSERT INTO task(id,title,made,changed) VALUES('t','Shop',1,1)", []).unwrap();
    let hour_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
    let put = |id: &str| {
        let f = fs::File::create(file(id).unwrap()).unwrap();
        f.set_modified(hour_ago).unwrap()
    };
    // Written, and then the power went.
    put("left");
    for (days, id, size) in [(KEPT + 1., "old", 1), (2., "much", 1), (1., "new", ALL)] {
        let at = now() - days * 86400.;
        put(id);
        db.execute("INSERT INTO tape_picture VALUES(?,'t',?,?,'',0,'{}')", params![id, at, size]).unwrap();
        let sql = "INSERT INTO tape(id,task,message,kind,label,value,url,signed,after) VALUES(?,'t',1,'open','','','',0,?)";
        db.execute(sql, params![(at * 1e6) as i64, id]).unwrap();
    }
    drop(db);
    tidy(&ws).unwrap();
    assert_eq!(["left", "old", "much", "new"].map(|id| file(id).unwrap().exists()), [false, false, false, true]);
    let left = get(&ws, Caller::Front, json!({"task":"t"})).unwrap();
    assert_eq!([&left["steps"][1]["after"], &left["steps"][2]], [&json!("new"), &Value::Null]);
    for (op, arg) in [
        ("get", json!({"task":"t"})),
        ("pictures", json!({"ids":["new"]})),
        ("again", json!({"id":"1"})),
        ("never", json!({"id":"1","words":"x"})),
        ("forget", json!({"task":"t"})),
    ] {
        assert_eq!(ws.call(Caller::Agent, &format!("tape.{op}"), arg).unwrap_err().code, "forbidden", "{op}");
    }
}
