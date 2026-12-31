//! "Tell me when": he points at something on a page, and hears when it is as he said. A look needs no model and no window, and comes as
//! seldom as the page allows. What moves by itself is no news, and what can't be seen any more is said.
mod place;
mod words;

use super::logins::{bring, vault};
use super::read::{self, Chrome};
use super::routines::nudge;
use super::{asks, blobs};
use crate::login;
use crate::paths;
use crate::workspace::{Caller, Changes, Fault, Module, Op, Reply, Workspace, args};
use place::{Place, Sheet};
use rusqlite::{Connection, Transaction, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;
use std::{fs, thread};
use words::{Kind, When, short};

pub const MODULE: Module = Module {
    name: "eye",
    // `due` is empty while it rests, `fresh` is 1 until he has seen what happened.
    migrations: &["CREATE TABLE eye (id TEXT PRIMARY KEY, due REAL, fresh INTEGER NOT NULL DEFAULT 0, gone REAL, body TEXT NOT NULL);
        CREATE INDEX eye_due ON eye (due) WHERE due IS NOT NULL;"],
    ops: &[
        ("eye.list", Op::Read(list)),
        ("eye.propose", Op::Slow(propose)),
        ("eye.put", Op::Slow(put)),
        ("eye.set", Op::Slow(set)),
        ("eye.look", Op::Slow(again)),
        ("eye.drop", Op::Write(drop_it)),
    ],
    start,
};

/// In whole milliseconds, which come back from the store as they went in.
fn now_secs() -> f64 {
    (super::routines::now_secs() * 1000.).round() / 1000.
}
const HOUR: f64 = 3600.;
const DAY: f64 = 24. * HOUR;
/// How many earlier values are kept.
const PAST: usize = 200;

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
struct Eye {
    id: String,
    name: String,
    title: String,
    url: String,
    place: Place,
    kind: Kind,
    when: When,
    made: f64,
    looked: f64,
    looks: u64,
    /// It is only there once the page's scripts have run.
    drawn: bool,
    /// What stands in its place until those have run.
    blank: String,
    login: Option<String>,
    value: String,
    /// What `when` compares with: from when he asked, or was last told.
    since: String,
    held: bool,
    /// When it was seen to change, what it was then, and the look before that.
    past: Vec<(f64, String, f64)>,
    told: Option<Told>,
    lost: Option<Lost>,
    note: String,
    /// Every line that an area has had, by hash.
    known: Vec<String>,
    etag: String,
    modified: String,
}
#[derive(Serialize, Deserialize, Clone)]
struct Told {
    at: f64,
    text: String,
}
/// Since when it can't be seen, and why.
#[derive(Serialize, Deserialize, Clone)]
struct Lost {
    since: f64,
    code: String,
    why: String,
    looks: u32,
    said: bool,
}

// ---- when to look
impl Eye {
    /// The shortest and the longest time between two looks. What can be gone in an hour is looked at every hour.
    fn pace(&self) -> (f64, f64) {
        let (least, most) = match self.kind {
            Kind::Stock => (600., HOUR),
            Kind::Status => (900., 2. * HOUR),
            Kind::Price | Kind::Number => (900., 4. * HOUR),
            Kind::Area => (1800., 6. * HOUR),
            Kind::Text => (HOUR, 12. * HOUR),
        };
        (if self.drawn { f64::max(least, 1800.) } else { least }, most)
    }
    /// An eighth of the time it usually stays as it is. One that never changed is trusted a little longer each day.
    fn next(&self, now: f64) -> f64 {
        let (least, most) = self.pace();
        let changes: Vec<_> = self.past.iter().skip(1).filter(|p| now - p.0 < 30. * DAY).collect();
        let usual = match changes.first() {
            None => (now - self.made).max(16. * least),
            Some(first) => ((now - first.2) / changes.len() as f64).max(now - self.past.last().unwrap().0),
        };
        let due = now + (usual / 8.).clamp(least, most);
        // Several share one waking of the computer.
        (due / 300.).ceil() * 300.
    }
}

// ---- one look
/// What a look brought: None when the site says nothing is new.
type Seen = Option<String>;
impl Eye {
    fn read(&self, html: &str) -> Result<Seen, Fault> {
        let sheet = Sheet::read(html, self.place.ads);
        let gate = || sheet.lead().try_for_each(read::gate);
        if let Some(value) = sheet.find(&self.place, self.kind, &self.value) {
            // A wall can stand in front of a page that is still there.
            return if sheet.len() < 1500 { gate().map(|_| Some(value)) } else { Ok(Some(value)) };
        }
        gate()?;
        if self.kind == Kind::Text && sheet.has(&self.value) {
            return Ok(Some(self.value.clone()));
        }
        if self.kind == Kind::Stock
            && let Some(value) = sheet.stock(&self.place)
        {
            return Ok(Some(value));
        }
        Err(if sheet.password { Fault::new("sign-in", read::LOGIN) } else { Fault::new("missing", "It isn’t on the page any more.") })
    }
    fn glance(&mut self, chrome: &mut Chrome, fresh: bool) -> Result<Seen, Fault> {
        if asks::blocked(&self.url) {
            return Err(Fault::new("blocked", "You blocked this site."));
        }
        if !self.drawn && self.login.is_none() {
            let (etag, modified) = if fresh { ("", "") } else { (self.etag.as_str(), self.modified.as_str()) };
            let got = read::plain(&self.url, etag, modified)?;
            if got.status == 304 {
                return Ok(None);
            }
            // What refuses a plain look may let a browser in, and what isn't there may come with the page's scripts.
            let scripts = got.body.contains("<script") || matches!(got.status, 403 | 406);
            let first = read::refused(got.status).and_then(|_| {
                if !["html", "xml", "text"].iter().any(|k| got.kind.contains(k)) && !got.kind.is_empty() {
                    return Err(Fault::new("refused", "This isn’t a page with text."));
                }
                self.read(&got.body)
            });
            match first {
                Err(e) if scripts && matches!(e.code, "missing" | "refused" | "sign-in") => (),
                // Not what he sees: it may only hold the place until the page's scripts have the real one.
                Ok(Some(value)) if scripts && self.looks == 1 && self.far(&value) > 0. => {
                    self.blank = value.clone();
                    let shown = self.draw(chrome).ok().flatten().filter(|v| self.far(v) < self.far(&value));
                    if shown.is_none() {
                        self.blank.clear();
                        return Ok(Some(value));
                    }
                    self.drawn = true;
                    return Ok(shown);
                }
                done => {
                    if done.is_ok() {
                        (self.etag, self.modified) = (got.etag, got.modified);
                    }
                    return done;
                }
            }
        }
        let seen = self.draw(chrome)?;
        self.drawn = true;
        (self.etag, self.modified) = Default::default();
        Ok(seen)
    }
    fn draw(&self, chrome: &mut Chrome) -> Result<Seen, Fault> {
        let there =
            |html: &str| Sheet::read(html, self.place.ads).find(&self.place, self.kind, &self.value).is_some_and(|v| v != self.blank);
        let html = chrome.drawn(&self.url, self.login.as_deref(), read::SEEN, there)?;
        self.read(&html)
    }
    /// How far this is from what it says to him: nothing when it is the same.
    fn far(&self, value: &str) -> f64 {
        match self.kind {
            Kind::Price | Kind::Number => words::number(value).zip(words::number(&self.value)).map_or(f64::MAX, |(a, b)| (a - b).abs()),
            Kind::Area => (1. - place::common(&self.value, value) - 0.2).max(0.),
            _ => f64::from(!self.same(value, &self.value)),
        }
    }
    /// Lines of an area that are new, and those that are gone.
    fn news(&self, now: &str) -> (Vec<String>, Vec<String>) {
        let (old, new): (Vec<&str>, Vec<&str>) = (self.value.lines().collect(), now.lines().collect());
        let known = |l: &&&str| self.known.contains(&hash(l));
        // What only moved to another place is not new, and neither is what was there before.
        let came: Vec<_> = new.iter().filter(|l| !old.contains(l) && !known(l)).map(|l| l.to_string()).collect();
        // Something known in the place of what went: they take turns.
        let turns = came.is_empty() && new.iter().any(|l| !old.contains(l) && known(&l));
        (came, old.iter().filter(|l| !turns && !new.contains(l)).map(|l| l.to_string()).collect())
    }
    fn remember(&mut self, text: &str) {
        for line in text.lines().map(hash) {
            if !self.known.contains(&line) {
                self.known.push(line)
            }
        }
        let over = self.known.len().saturating_sub(1500);
        self.known.drain(..over);
    }

    /// Looks, and says so if it is as he asked. `pause` is how long to wait before what seems new is looked at once more.
    fn check(&mut self, chrome: &mut Chrome, pause: f64) {
        let now = now_secs();
        let before = std::mem::replace(&mut self.looked, now);
        self.looks += 1;
        let first = self.looks == 1;
        let again = |me: &mut Self, chrome: &mut Chrome| {
            thread::sleep(crate::jobs::seconds(pause));
            me.glance(chrome, true)
        };
        let mut seen = self.glance(chrome, first);
        let doubt = match &seen {
            Ok(None) => false,
            Ok(Some(v)) if self.kind == Kind::Area => first || self.news(v) != Default::default(),
            Ok(Some(v)) => first || !self.same(v, &self.value),
            Err(e) => !first && e.code == "missing",
        };
        let mut steady = true;
        if doubt {
            let second = again(self, chrome);
            if let (Ok(Some(a)), Ok(Some(b))) = (&seen, &second) {
                steady = self.same(a, b);
            }
            seen = match (self.kind, seen, second) {
                // What differs between two looks at the same moment moves by itself: ads, tips, who is there.
                (Kind::Area, Ok(Some(a)), Ok(Some(b))) => {
                    let (stays, moves): (Vec<&str>, Vec<&str>) =
                        a.lines().chain(b.lines()).partition(|l| [&a, &b].iter().all(|t| t.lines().any(|m| m == *l)));
                    self.remember(&moves.join("\n"));
                    Ok(Some(b.lines().filter(|l| stays.contains(l)).collect::<Vec<_>>().join("\n")))
                }
                (_, _, second) => second,
            };
        }
        match seen {
            Err(e) => self.miss(e, now),
            Ok(value) => {
                if self.lost.take().is_some_and(|l| l.said) {
                    self.told = None
                }
                if let Some(value) = value {
                    self.took(value, now, before, first, steady)
                }
                self.looked = now;
            }
        }
    }
    fn took(&mut self, value: String, now: f64, before: f64, first: bool, steady: bool) {
        if first {
            self.differs(&value);
            self.held = self.when.holds(&value, &value);
            (self.value, self.since) = (value.clone(), value.clone());
            self.past = vec![(now, self.brief(), now)];
            self.remember(&value);
        }
        // "Changes" says nothing about what is different at every look.
        if !steady && self.kind != Kind::Area {
            if self.when == When::Changes {
                return self.miss(
                    Fault::new("moves", "It says something else at every look, so “changes” would never stop. Give it a limit instead."),
                    now,
                );
            }
            if self.same(&value, &self.value) {
                return;
            }
        }
        if first {
            return;
        }
        let (came, went) = if self.kind == Kind::Area { self.news(&value) } else { Default::default() };
        let changed = if self.kind == Kind::Area { !came.is_empty() || !went.is_empty() } else { !self.same(&value, &self.value) };
        let old = std::mem::replace(&mut self.value, value.clone());
        self.remember(&value);
        if changed {
            let shown = if self.kind == Kind::Area { "changed".into() } else { self.brief() };
            // The same two in turn, over and over within a day, are told of once.
            let turns = self.past.iter().filter(|p| now - p.0 < DAY && p.1 == shown).count();
            self.changed(now, shown, before);
            if turns > 1 && self.kind != Kind::Area && self.when == When::Changes {
                self.since = value;
                return;
            }
        }
        let holds = if self.when == When::Changes {
            if self.kind == Kind::Area { changed } else { !self.same(&value, &self.since) }
        } else {
            self.when.holds(&value, &self.since)
        };
        let edge = matches!(self.when, When::Changes | When::Lower);
        let tell = holds && (edge || !self.held);
        self.held = holds && !edge;
        if tell {
            self.since = value.clone();
            let quote = |t: &str| format!("“{}”", short(t, 140));
            let several = |what: &str, all: &[String]| {
                let more = if all.len() > 1 { format!(" and {} more", all.len() - 1) } else { String::new() };
                format!("{what}: {}{more}", quote(&all[0]))
            };
            let text = match self.kind {
                Kind::Area if self.when != When::Changes => self.when.words(self.kind, &value).replacen("when it", "It", 1),
                Kind::Area if came.is_empty() => several("Gone", &went),
                Kind::Area => several("New", &came),
                Kind::Text | Kind::Status if value.len().max(old.len()) > 30 => format!("It says now: {}", quote(&value)),
                _ => format!("{}, was {}", short(&value, 80), short(&old, 60)),
            };
            self.tell(text, now)
        }
    }
    fn changed(&mut self, now: f64, shown: String, before: f64) {
        self.past.push((now, shown, before));
        if self.past.len() > PAST {
            self.past.remove(1);
        }
    }
    fn tell(&mut self, text: String, now: f64) {
        self.told = Some(Told { at: now, text })
    }
    fn miss(&mut self, e: Fault, now: f64) {
        let had = self.lost.take().filter(|l| l.code == e.code || !l.said);
        let mut lost = had.unwrap_or(Lost { since: now, code: String::new(), why: String::new(), looks: 0, said: false });
        (lost.code, lost.why) = (e.code.into(), e.message);
        lost.looks += 1;
        // A site has bad moments, and so has his own network. What he alone can mend is said sooner.
        let enough = match e.code {
            "offline" | "locked" | "failed" | "storage" => now - lost.since > DAY,
            "sign-in" | "blocked" | "moves" => lost.looks >= 2 || self.looks <= 1,
            "missing" | "gone" | "refused" => lost.looks >= 3 || self.looks <= 1,
            _ => lost.looks >= 5 && now - lost.since > 6. * HOUR,
        };
        if enough && !lost.said {
            lost.said = true;
            // A sentence that is gone has changed.
            let text = if self.kind == Kind::Text && e.code == "missing" {
                "The sentence is gone from the page.".into()
            } else {
                lost.why.clone()
            };
            // While he sets it up he sees it there.
            if self.looks > 1 {
                self.tell(text, now)
            }
        }
        self.lost = Some(lost)
    }
    /// After a look that saw nothing: soon at first, then ever later.
    fn retry(&self, now: f64) -> f64 {
        let Some(lost) = &self.lost else { return self.next(now) };
        let wait = match lost.code.as_str() {
            "offline" | "failed" | "locked" => (now - lost.since).clamp(300., HOUR),
            "sign-in" | "blocked" | "moves" | "refused" if lost.said => DAY,
            "busy" => (now - lost.since).clamp(2. * HOUR, DAY),
            _ => (now - lost.since).clamp(900., 12. * HOUR),
        };
        ((now + wait) / 300.).ceil() * 300.
    }
    /// He pointed at one thing, and without him the page may say another.
    fn differs(&mut self, value: &str) {
        let same = match self.kind {
            Kind::Area | Kind::Text => true,
            Kind::Price | Kind::Number => words::number(value) == words::number(&self.value),
            _ => self.same(value, &self.value),
        };
        self.note = if same {
            String::new()
        } else {
            format!("Looked at without you, the page says {}, not {}.", short(value, 60), short(&self.value, 60))
        };
    }
    /// Whether two readings say the same. The clock in a sentence is no difference.
    fn same(&self, a: &str, b: &str) -> bool {
        a == b || matches!(self.kind, Kind::Status | Kind::Text) && words::calm(a) == words::calm(b)
    }
    fn brief(&self) -> String {
        short(if self.kind == Kind::Area { self.value.lines().next().unwrap_or_default() } else { &self.value }, 120)
    }
    fn view(&self, due: Option<f64>, fresh: bool) -> Value {
        let site = url::Url::parse(&self.url).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string()));
        json!({"id":self.id,"name":self.name,"title":self.title,"url":self.url,"site":site,"kind":self.kind,"words":self.when.words(self.kind, &self.since),
            "value":self.brief(),"holds":self.held,"made":self.made,
            "looked":(self.looked > 0.).then_some(self.looked),"looks":self.looks,"next":due,
            "past":self.past.iter().map(|p| json!([p.0, p.1, words::number(&p.1).filter(|_| matches!(self.kind, Kind::Price | Kind::Number))])).collect::<Vec<_>>(),
            "told":self.told,"fresh":fresh,"lost":self.lost,"note":self.note,"login":self.login})
    }
}
fn hash(line: &str) -> String {
    paths::key(line).chars().take(12).collect()
}

// ---- the store
fn load(db: &Connection, id: &str) -> Result<(Eye, Option<f64>, bool), Fault> {
    let (body, due, fresh): (String, _, _) = db
        .query_row("SELECT body, due, fresh FROM eye WHERE id = ? AND gone IS NULL", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(|e| if e == rusqlite::Error::QueryReturnedNoRows { Fault::missing("watch") } else { e.into() })?;
    Ok((serde_json::from_str(&body)?, due, fresh))
}
fn save(tx: &Transaction, c: &mut Changes, eye: &Eye, due: Option<f64>, fresh: bool) -> Result<Value, Fault> {
    let was: Option<bool> = tx.query_row("SELECT fresh FROM eye WHERE id = ?", [&eye.id], |r| r.get(0)).ok();
    tx.execute(
        "INSERT INTO eye (id, due, fresh, body) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (id) DO UPDATE SET due = ?2, fresh = ?3, body = ?4",
        params![eye.id, due, fresh, serde_json::to_string(eye)?],
    )?;
    let now = eye.view(due, fresh);
    c.add("eyes", "eye", &eye.id, now.clone());
    if was.unwrap_or(false) != fresh {
        // The bar counts it.
        c.add("desk", "eye", &eye.id, Value::Null)
    }
    Ok(now)
}
/// How many have something to tell him. For the count in the bar.
pub fn waiting(db: &Connection) -> rusqlite::Result<i64> {
    db.query_row("SELECT COUNT(*) FROM eye WHERE fresh AND gone IS NULL", [], |r| r.get(0))
}
/// What he had forgotten goes, also from what is no longer watched.
pub fn forget(tx: &Connection, c: &mut Changes, needle: &str) -> Result<usize, Fault> {
    let ids = tx
        .prepare("DELETE FROM eye WHERE instr(lower(body), ?) RETURNING id")?
        .query_map([needle], |r| r.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for id in &ids {
        c.add("eyes", "eye", id, Value::Null);
        c.add("desk", "eye", id, Value::Null)
    }
    Ok(ids.len())
}
/// Looks with this, and keeps what it saw unless he changed or removed the watch meanwhile.
fn work(ws: &Arc<Workspace>, id: &str, chrome: &mut Chrome) -> Reply {
    let now = now_secs();
    // Taken first, so that nobody else looks at the same time, and a crash costs one look.
    let mut eye = ws.change(|tx, _| {
        let eye = load(tx, id)?.0;
        tx.execute("UPDATE eye SET due = ? WHERE id = ?", params![now + 900., id])?;
        Ok(eye)
    })?;
    let was = eye.clone();
    // In a test the clock is his own, and nobody waits.
    let pause = if std::env::var_os("BLOODLINE_HOME").is_some() { 0.05 } else { 3. };
    eye.check(chrome, pause);
    ws.change(|tx, c| {
        let (is, _, fresh) = load(tx, id)?;
        if (&is.login, is.looks) != (&was.login, was.looks) {
            return save(tx, c, &is, Some(now), fresh);
        }
        let news = eye.told.as_ref().is_some_and(|t| t.at >= now && was.told.as_ref().is_none_or(|w| w.at < t.at));
        save(tx, c, &eye, Some(eye.retry(now_secs())), (fresh || news) && eye.told.is_some())
    })
}
/// Those whose time has come. Called whenever the routines are woken, which is also when the daemon starts.
pub fn due(ws: &Arc<Workspace>) {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    // What is nearly due goes along, and saves a waking of its own. Taken at once: a crash costs one look, and never repeats itself.
    let soon = "SELECT id FROM eye WHERE due <= ?1 + 150 AND gone IS NULL AND EXISTS (SELECT 1 FROM eye WHERE due <= ?1 AND gone IS NULL)";
    let ids = ws.change(|tx, _| {
        let ids = tx.prepare(soon)?.query_map([now_secs()], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
        for id in &ids {
            tx.execute("UPDATE eye SET due = ? WHERE id = ?", params![now_secs() + 900., id])?;
        }
        Ok(ids)
    });
    let ids = ids.unwrap_or_default();
    if ids.is_empty() {
        return;
    }
    let ws = ws.clone();
    let hold = ws.hold("looking at pages");
    thread::spawn(move || {
        let _hold = hold;
        let _turn = TURN.lock();
        let mut chrome = Chrome::default();
        for id in ids {
            if asks::paused() {
                break;
            }
            if let Err(e) = work(&ws, &id, &mut chrome) {
                eprintln!("A watched page: {}", e.message)
            }
        }
        nudge()
    });
}
fn start(ws: &Arc<Workspace>) {
    // What he stopped can be taken back until bloodline starts again.
    let _ = ws.change(|tx, _| Ok(tx.execute("DELETE FROM eye WHERE gone IS NOT NULL", [])?));
}

// ---- what he does
fn his(caller: Caller) -> Result<(), Fault> {
    if caller == Caller::Front { Ok(()) } else { Err(Fault::new("forbidden", "Only the user has watched pages.")) }
}
fn list(ws: &Arc<Workspace>, caller: Caller, _: Value) -> Reply {
    his(caller)?;
    let db = ws.store.read();
    let mut q = db.prepare("SELECT body, due, fresh FROM eye WHERE gone IS NULL ORDER BY rowid DESC")?;
    let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<Vec<_>, _>>()?;
    rows.iter()
        .map(|(body, due, fresh)| Ok(serde_json::from_str::<Eye>(body)?.view(*due, *fresh)))
        .collect::<Result<Vec<_>, Fault>>()
        .map(Value::Array)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Propose {
    /// A blob: the page as `eye-read.js` gives it, with the thing marked. It isn't kept.
    page: String,
    #[serde(default)]
    part: String,
}
fn propose(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    his(caller)?;
    let a: Propose = args(arg)?;
    let file = blobs::path(&a.page)?;
    let html = fs::read_to_string(&file).map_err(|_| Fault::missing("page"))?;
    // It can be a page he is signed in to.
    let _ = fs::remove_file(&file);
    ws.change(|tx, _| Ok(tx.execute("DELETE FROM blob WHERE id = ?", [&a.page])?))?;
    let mut sheet = Sheet::read(&html, false);
    let mut found = sheet.picked(&a.part);
    if found.is_none() {
        sheet = Sheet::read(&html, true);
        found = sheet.picked(&a.part)
    }
    let (place, kind, value, name) = found
        .ok_or_else(|| Fault::new("missing", "There is nothing there that could be watched, or only a clock. Point at the text itself."))?;
    let title = [" | ", " – ", " — ", " · ", " - ", " :: "]
        .iter()
        .filter_map(|s| sheet.title.split_once(s))
        .map(|(t, _)| t)
        .min_by_key(|t| t.len())
        .unwrap_or(&sheet.title);
    let name = if name.is_empty() { short(title, 70) } else { name };
    let offers = words::offers(kind, &value).into_iter().map(|(is, than)| {
        let words = When::chosen(is, "", kind, &value).map_or_else(
            |_| format!("when it {}", if is == "says" { "says".into() } else { format!("is {is}") }),
            |w| w.words(kind, &value),
        );
        json!({"is":is,"words":words,"than":than})
    });
    let offers = offers.collect::<Vec<_>>();
    Ok(json!({"place":place,"kind":kind,"value":value,"shown":short(&value, 120),"name":name,"title":sheet.title,"offers":offers}))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Put {
    url: String,
    #[serde(default)]
    title: String,
    name: String,
    place: Place,
    kind: Kind,
    value: String,
    is: String,
    /// The limit, or the words it should say.
    #[serde(default)]
    than: String,
}
/// Watches it from now on. It answers after the first look, so that he hears at once if it can't be seen without him.
fn put(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    his(caller)?;
    let a: Put = args(arg)?;
    if !url::Url::parse(&a.url).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some()) || a.url.len() > 8000 {
        return Err(Fault::new("arguments", "Only web pages can be watched."));
    }
    if asks::paused() {
        return Err(Fault::new("paused", "Everything is stopped. Let agents work again first."));
    }
    let when = When::chosen(&a.is, &a.than, a.kind, &a.value).map_err(|why| Fault::new("arguments", why))?;
    let eye = Eye {
        id: format!("e{}", paths::random()),
        name: short(&a.name, 80),
        title: short(&a.title, 200),
        url: a.url,
        place: a.place,
        kind: a.kind,
        when,
        made: now_secs(),
        since: a.value.clone(),
        value: a.value,
        ..Default::default()
    };
    ws.change(|tx, c| save(tx, c, &eye, Some(now_secs() + 900.), false))?;
    look_now(ws, &eye.id)
}
fn look_now(ws: &Arc<Workspace>, id: &str) -> Reply {
    if asks::paused() {
        return Err(Fault::new("paused", "Everything is stopped. Let agents work again first."));
    }
    let _hold = ws.hold("looking at pages");
    let done = work(ws, id, &mut Chrome::default());
    nudge();
    done
}
fn again(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    his(caller)?;
    look_now(ws, arg["id"].as_str().unwrap_or_default())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    id: String,
    /// With his sign-in for that site, or without.
    login: Option<bool>,
    /// He has read what happened.
    seen: Option<bool>,
}
fn set(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    his(caller)?;
    let a: Set = args(arg)?;
    let url = load(&ws.store.read(), &a.id)?.0.url;
    let login = match a.login {
        Some(true) => Some(borrow(ws, &url)?),
        _ => None,
    };
    let mut look = false;
    let done = ws.change(|tx, c| {
        let (mut eye, due, mut fresh) = load(tx, &a.id)?;
        if let Some(with) = a.login {
            // The page can be another one with it, so it starts again from what is there.
            (eye.login, eye.looks, eye.lost, look) = (login.clone().filter(|_| with), 0, None, true)
        }
        if a.seen == Some(true) {
            fresh = false
        }
        save(tx, c, &eye, due, fresh)
    })?;
    if look { look_now(ws, &a.id) } else { Ok(done) }
}
/// The sign-in that serves this page: one he saved for his agents, or that of his own Chrome, which this yes lends.
fn borrow(ws: &Arc<Workspace>, url: &str) -> Result<String, Fault> {
    let parsed = url::Url::parse(url).map_err(|e| e.to_string())?;
    let (origin, host) = (parsed.origin().ascii_serialization(), parsed.host_str().unwrap_or_default().to_string());
    if vault::enrolled() && !vault::unlocked() {
        return Err(Fault::new("locked", "Your sign-ins are locked. Unlock them first."));
    }
    let all = ws.call(Caller::Front, "login.list", json!({}))?;
    let mut names = all
        .as_array()
        .into_iter()
        .flatten()
        .filter(|l| !matches!(l["status"].as_str(), Some("signed-out" | "expired")))
        .filter_map(|l| l["name"].as_str());
    if let Some(name) = names.find(|n| login::load(n).is_ok_and(|l| l.serves(&origin))) {
        return Ok(name.into());
    }
    if let Some(profile) = bring::offer(url) {
        if !vault::enrolled() {
            ws.call(Caller::Front, "login.protect", json!({}))?;
        }
        let got = ws.call(Caller::Front, "login.bring", json!({"sites":[host],"profile":profile.path}))?;
        if let Some(name) = got["saved"][0]["name"].as_str() {
            return Ok(name.into());
        }
        return Err(Fault::new("sign-in", got["left"][0]["why"].as_str().unwrap_or("Your sign-in could not be used.")));
    }
    Err(Fault::new("sign-in", format!("There is no saved sign-in for {host}. Save one under Set up, then choose this again.")))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Drop {
    id: String,
    #[serde(default)]
    undo: bool,
}
fn drop_it(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    his(caller)?;
    let a: Drop = args(arg)?;
    ws.change(|tx, c| {
        let sql = if a.undo {
            "UPDATE eye SET gone = NULL, due = ?2 WHERE id = ?1"
        } else {
            "UPDATE eye SET gone = ?2, due = NULL WHERE id = ?1"
        };
        if tx.execute(sql, params![a.id, now_secs()])? != 1 {
            return Err(Fault::missing("watch"));
        }
        let now = if a.undo {
            let (eye, due, fresh) = load(tx, &a.id)?;
            save(tx, c, &eye, due, fresh)?
        } else {
            Value::Null
        };
        c.add("eyes", "eye", &a.id, now.clone());
        c.add("desk", "eye", &a.id, Value::Null);
        Ok(if a.undo { now } else { json!({}) })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Watches something for `days` that changes at these times. Looks a day, and how many hours after a change he heard of it.
    fn live(kind: Kind, days: f64, changes: &[f64]) -> (f64, f64) {
        let start = 1_800_000_000.;
        let mut eye = Eye { kind, made: start, past: vec![(start, "0".into(), start)], ..Default::default() };
        let (mut now, mut looks, mut late, mut next) = (start, 0., 0., 0);
        while now < start + days * DAY {
            let before = now;
            now = eye.next(now);
            looks += 1.;
            while changes.get(next).is_some_and(|c| start + c <= now) {
                late += now - start - changes[next];
                next += 1;
                if changes.get(next).is_none_or(|c| start + c > now) {
                    eye.changed(now, next.to_string(), before);
                }
            }
        }
        (looks / days, late / HOUR / (next as f64).max(1.))
    }
    #[test]
    fn it_looks_seldom_and_still_hears_soon() {
        let daily: Vec<f64> = (0..30).map(|d| (9.25 + d as f64 * 24.) * HOUR + ((d * 37) % 20) as f64 * 60.).collect();
        let odd: Vec<f64> = (1..12).map(|n| n as f64 * 2.6 * DAY + (n * n % 7) as f64 * 3. * HOUR).collect();
        let busy: Vec<f64> = (0..2000).map(|n| n as f64 * 1200.).collect();
        for (name, kind, changes, most, late) in [
            ("a price that never changes", Kind::Price, &vec![], 8., 0.),
            ("a price at nine each day", Kind::Price, &daily, 10., 2.),
            ("a price every few days", Kind::Price, &odd, 12., 3.),
            ("sold out for a month", Kind::Stock, &vec![29. * DAY], 26., 1.1),
            ("a status every 20 minutes", Kind::Status, &busy, 97., 0.3),
        ] {
            let (looks, hours) = live(kind, 30., changes);
            eprintln!("{name}: {looks:.1} looks a day, heard after {hours:.2} h (every 15 minutes: 96 looks, 0.13 h)");
            assert!(looks <= most && hours <= late, "{name}")
        }
    }
    #[test]
    fn an_area_hears_only_of_what_is_new() {
        let page = |tip: &str, item: &str| format!("Offers\n{tip}\nLamps\n{item}\nImprint");
        let mut eye = Eye { kind: Kind::Area, value: page("Tip one", "Halo 3"), ..Default::default() };
        eye.remember(&page("Tip two", "Halo 3"));
        eye.remember(&eye.value.clone());
        assert_eq!(eye.news(&page("Tip two", "Halo 3")), Default::default(), "they take turns");
        assert_eq!(eye.news(&page("Tip one", "Halo 4")).0, ["Halo 4"]);
        assert_eq!(eye.news("Lamps\nHalo 3\nOffers\nTip one\nImprint"), Default::default(), "only in another order");
        assert_eq!(eye.news("Offers\nTip one\nLamps\nImprint").1, ["Halo 3"]);
    }
}
