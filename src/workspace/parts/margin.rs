//! What he marked on pages, with his notes. The store has the marks. The folder he names has a Markdown file per page, and that is his
//! as much as ours: only the lines of the mark in question are ever written, and what he changed there is taken over first.
mod file;

use super::memory::{privacy, scopes};
use crate::jobs::now;
use crate::paths;
use crate::workspace::{Caller, Changes, Fault, Module, Op, Reply, Workspace, args};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex};

pub const MODULE: Module = Module {
    name: "margin",
    // `wrote` is a mark's part of the file as it stood there last. Null: it isn't in a file yet.
    // A page stays when its last mark goes, so that every Chrome hears of it.
    migrations: &["CREATE TABLE margin_page (url TEXT PRIMARY KEY, title TEXT NOT NULL, file TEXT, seen REAL, changed REAL NOT NULL);
        CREATE TABLE margin_mark (id TEXT PRIMARY KEY, url TEXT NOT NULL REFERENCES margin_page(url) ON DELETE CASCADE, quote TEXT NOT NULL,
          before TEXT NOT NULL, after TEXT NOT NULL, at REAL NOT NULL, note TEXT NOT NULL, state TEXT NOT NULL, made REAL NOT NULL, wrote TEXT);
        CREATE INDEX margin_of ON margin_mark(url);
        CREATE TABLE margin_folder (path TEXT NOT NULL);
        CREATE TABLE margin_project (id TEXT PRIMARY KEY);
        CREATE TABLE margin_forgot (at REAL NOT NULL, since REAL, until REAL, words TEXT);"],
    ops: &[
        ("margin.put", Op::Slow(put)),
        ("margin.set", Op::Slow(set)),
        ("margin.drop", Op::Slow(drop_mark)),
        ("margin.list", Op::Slow(list)),
        ("margin.sync", Op::Read(sync)),
        ("margin.folder", Op::Slow(folder)),
        ("margin.allow", Op::Write(allow)),
    ],
    // What was marked while the folder was away, or right before the end.
    start: |ws| {
        let ws = ws.clone();
        std::thread::spawn(move || files(&ws));
    },
};
/// Letters of a mark, and of a note.
const LONG: usize = 4000;
/// Marks an answer to a front end holds. Chrome takes 1 MB.
const MOST: usize = 400;
/// One at a time changes files.
static FILES: Mutex<()> = Mutex::new(());

#[derive(Clone)]
struct Mark {
    id: String,
    url: String,
    quote: String,
    before: String,
    after: String,
    at: f64,
    note: String,
    state: String,
    made: f64,
    wrote: Option<String>,
}
const COLS: &str = "id,url,quote,before,after,at,note,state,made,wrote";
fn from(r: &Row) -> rusqlite::Result<Mark> {
    Ok(Mark {
        id: r.get(0)?,
        url: r.get(1)?,
        quote: r.get(2)?,
        before: r.get(3)?,
        after: r.get(4)?,
        at: r.get(5)?,
        note: r.get(6)?,
        state: r.get(7)?,
        made: r.get(8)?,
        wrote: r.get(9)?,
    })
}
impl Mark {
    fn json(&self) -> Value {
        json!({"id":self.id,"quote":self.quote,"before":self.before,"after":self.after,"at":self.at,"note":self.note,"state":self.state,"made":self.made})
    }
}
fn one(db: &Connection, id: &str) -> Result<Mark, Fault> {
    let sql = format!("SELECT {COLS} FROM margin_mark WHERE id=?");
    db.query_row(&sql, [id], from).optional()?.ok_or_else(|| Fault::missing("mark"))
}
fn of(db: &Connection, url: &str) -> Result<Vec<Mark>, Fault> {
    let sql = format!("SELECT {COLS} FROM margin_mark WHERE url=? ORDER BY at,made");
    Ok(db.prepare_cached(&sql)?.query_map([url], from)?.collect::<Result<_, _>>()?)
}
fn page(db: &Connection, url: &str) -> Result<Value, Fault> {
    let marks: Vec<_> = of(db, url)?.iter().map(Mark::json).collect();
    Ok(json!({"url":url,"marks":marks}))
}
fn tell(tx: &Connection, c: &mut Changes, url: &str) -> Result<(), Fault> {
    tx.execute("UPDATE margin_page SET changed=? WHERE url=?", params![now(), url])?;
    // What happened is kept for a month, and that must not be a list of addresses.
    c.add("margin", "page", &paths::key(url), page(tx, url)?);
    Ok(())
}
fn his(caller: Caller) -> Result<(), Fault> {
    if caller == Caller::Front { Ok(()) } else { Err(Fault::new("forbidden", "Only the user marks pages.")) }
}
/// Without what can't be seen, and without blank lines, which would end the part of the file it stands in.
fn tidy(text: &str, what: &str) -> Result<String, Fault> {
    let text = text.replace('\r', "");
    let lines: Vec<_> = text.lines().map(|l| l.replace(|c: char| c.is_control() && c != '\t', "")).collect();
    let text = lines.iter().map(|l| l.trim_end()).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n");
    if text.chars().count() > LONG {
        return Err(Fault::new("large", format!("{what} can have {LONG} letters.")));
    }
    Ok(text.trim().into())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Put {
    id: Option<String>,
    url: String,
    #[serde(default)]
    title: String,
    quote: String,
    #[serde(default)]
    before: String,
    #[serde(default)]
    after: String,
    #[serde(default)]
    at: f64,
    #[serde(default)]
    note: String,
    made: Option<f64>,
}
/// The same id again changes nothing, so that Chrome may send what it isn't sure of.
fn put(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    his(caller)?;
    let a: Put = args(arg)?;
    let url = privacy::web(&a.url).filter(|_| a.url.len() <= 4096).ok_or(Fault::new("arguments", "Only web pages can be marked."))?;
    let (quote, note) = (tidy(&a.quote, "A mark")?, tidy(&a.note, "A note")?);
    if quote.is_empty() {
        return Err(Fault::new("arguments", "There are no words to mark."));
    }
    let id = a.id.unwrap_or_else(|| format!("m{}", &paths::random()[..10]));
    if id.len() > 40 || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(Fault::new("arguments", "That is no id of a mark."));
    }
    let title: String = a.title.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).take(200).collect();
    let short = |s: &str| s.chars().take(64).collect::<String>();
    let made = a.made.unwrap_or_else(now);
    ws.change(|tx, c| {
        // It waited in a Chrome that didn't hear that he had this forgotten.
        let host = privacy::extract_host(url.as_str()).unwrap_or_default();
        let hosts: Vec<_> = privacy::domain_suffixes(&host).map(paths::key).collect();
        let forgotten = "SELECT 1 FROM history_tombstone WHERE url_hash=?1 AND deleted_at>=?3 UNION ALL
            SELECT 1 FROM history_domain_tombstone WHERE domain_hash IN (SELECT value FROM json_each(?2)) AND deleted_at>=?3";
        let all = format!("{url} {title} {quote} {note} {} {}", a.before, a.after);
        if tx.prepare(forgotten)?.exists(params![paths::key(url.as_str()), json!(hosts).to_string(), made])? || held(tx, made, &all)? {
            return Err(Fault::new("stale", "You had this forgotten after you marked it."));
        }
        tx.execute(
            "INSERT INTO margin_page(url,title,changed) VALUES(?1,?2,0) ON CONFLICT DO UPDATE SET title=iif(?2='',title,?2)",
            params![url.as_str(), title],
        )?;
        tx.execute(
            "INSERT INTO margin_mark VALUES(?,?,?,?,?,?,?,'there',?,NULL) ON CONFLICT DO NOTHING",
            params![id, url.as_str(), quote, short(&a.before), short(&a.after), a.at.clamp(0., 1.), note, made],
        )?;
        tell(tx, c, url.as_str())
    })?;
    let why = file::keep(ws, url.as_str()).err().map(|e| e.message);
    let mut out = one(&ws.store.read(), &id)?.json();
    out["why"] = json!(why);
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    id: String,
    note: Option<String>,
    /// The note he saw when he began to write.
    was: Option<String>,
    /// there, changed or gone: what the page showed last.
    state: Option<String>,
}
fn set(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    his(caller)?;
    let a: Set = args(arg)?;
    let url = one(&ws.store.read(), &a.id)?.url;
    if a.state.as_deref().is_some_and(|s| !matches!(s, "there" | "changed" | "gone")) {
        return Err(Fault::new("arguments", "A mark is there, changed or gone."));
    }
    let note = a.note.as_deref().map(|n| tidy(n, "A note")).transpose()?;
    let mut why = None;
    if note.is_some() {
        why = file::look(ws, &url).err().map(|e| e.message);
    }
    ws.change(|tx, c| {
        let had = one(tx, &a.id)?;
        if note.is_some() && a.was.as_ref().is_some_and(|w| w.trim() != had.note) {
            return Err(Fault::new("stale", "This note was changed in its file. Look at it again."));
        }
        let state = a.state.as_ref().unwrap_or(&had.state);
        tx.execute("UPDATE margin_mark SET note=?,state=? WHERE id=?", params![note.as_ref().unwrap_or(&had.note), state, a.id])?;
        tell(tx, c, &url)
    })?;
    if note.is_some() {
        why = file::note(ws, &a.id).err().map(|e| e.message).or(why);
    }
    let mut out = one(&ws.store.read(), &a.id)?.json();
    out["why"] = json!(why);
    Ok(out)
}
fn drop_mark(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    his(caller)?;
    let id = arg["id"].as_str().ok_or(Fault::new("arguments", "Give the id of a mark."))?;
    let mark = one(&ws.store.read(), id)?;
    let left = file::cut(ws, &mark);
    ws.change(|tx, c| {
        tx.execute("DELETE FROM margin_mark WHERE id=?", [id])?;
        tell(tx, c, &mark.url)
    })?;
    // He wrote in it, or it can't be reached.
    Ok(json!({"dropped":id,"in_file":!left.unwrap_or(false)}))
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct List {
    query: String,
    url: Option<String>,
    /// Pages to leave out from the newest on.
    offset: usize,
    /// The thread of an agent, which gets only what its project allows.
    agent: Option<String>,
}
fn wanted(query: &str) -> impl Fn(&Mark, &str) -> bool {
    let words: Vec<String> = query.to_lowercase().split_whitespace().map(String::from).collect();
    move |m, title| {
        let text = format!("{title} {} {} {}", m.url, m.quote, m.note).to_lowercase();
        words.iter().all(|w| text.contains(w))
    }
}
fn list(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    let a: List = args(arg)?;
    if caller == Caller::Agent {
        let scope = scopes::resolve(&ws.store.read(), a.agent.as_deref())?;
        return Ok(json!(for_agent(ws, &scope.agent, scope.project.as_deref(), &a.query)?));
    }
    files(ws);
    let why = file::root(ws).err().map(|e| e.message);
    let db = ws.store.read();
    let fits = wanted(&a.query);
    let titles: HashMap<String, (String, Option<String>)> = db
        .prepare("SELECT url,title,file FROM margin_page")?
        .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
        .collect::<Result<_, _>>()?;
    let mut pages: Vec<(String, Vec<Mark>)> = vec![];
    let mut place = HashMap::new();
    let mut total = 0;
    for m in db.prepare(&format!("SELECT {COLS} FROM margin_mark ORDER BY url,at,made"))?.query_map([], from)? {
        let m = m?;
        total += 1;
        if a.url.as_ref().is_some_and(|u| *u != m.url) || !fits(&m, &titles[&m.url].0) {
            continue;
        }
        let i = *place.entry(m.url.clone()).or_insert_with(|| (pages.push((m.url.clone(), vec![])), pages.len() - 1).1);
        pages[i].1.push(m);
    }
    let last = |marks: &[Mark]| marks.iter().map(|m| m.made).fold(0., f64::max);
    pages.sort_by(|a, b| last(&b.1).total_cmp(&last(&a.1)));
    let found: usize = pages.iter().map(|p| p.1.len()).sum();
    let (mut n, mut size) = (0, 0);
    let shown: Vec<_> = pages
        .iter()
        .skip(a.offset)
        .take_while(|(_, marks)| {
            let fits = n == 0 || n + marks.len() <= MOST && size < 400_000;
            n += marks.len();
            size += marks.iter().map(|m| m.quote.len() + m.note.len() + 300).sum::<usize>();
            fits
        })
        .map(|(url, marks)| json!({"url":url,"title":titles[url].0,"file":titles[url].1,"marks":marks.iter().map(Mark::json).collect::<Vec<_>>()}))
        .collect();
    let folder: Option<String> = db.query_row("SELECT path FROM margin_folder", [], |r| r.get(0)).optional()?;
    let projects: Vec<String> = db.prepare("SELECT id FROM margin_project")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    let next = a.offset + shown.len();
    Ok(json!({"pages":shown,"next":(next < pages.len()).then_some(next),"found":found,"total":total,
        "folder":folder,"why":why,"projects":projects}))
}
/// Takes over what he changed in his files, and writes what isn't in one yet.
fn files(ws: &Arc<Workspace>) {
    if !matches!(file::root(ws), Ok(Some(_))) {
        return;
    }
    let urls: Vec<String> = {
        let db = ws.store.read();
        let Ok(mut all) = db.prepare("SELECT DISTINCT url FROM margin_mark") else { return };
        all.query_map([], |r| r.get(0)).map(|rows| rows.flatten().collect()).unwrap_or_default()
    };
    for url in urls {
        let _ = file::look(ws, &url).and_then(|()| file::keep(ws, &url));
    }
}
/// All pages that changed after `since`, with all of their marks: what a Chrome keeps, so that marks are there before anyone is asked.
fn sync(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    his(caller)?;
    // A time loses its last digit on the way through JSON, and the same page would come again.
    let since = arg["since"].as_f64().unwrap_or(0.) + 1e-6;
    let db = ws.store.read();
    let urls = db
        .prepare("SELECT url,changed FROM margin_page WHERE changed>? ORDER BY changed LIMIT 300")?
        .query_map([since], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<Vec<(String, f64)>, _>>()?;
    let (mut pages, mut at, mut size) = (vec![], since, 0);
    for (url, changed) in &urls {
        if size > 400_000 {
            break;
        }
        pages.push(page(&db, url)?);
        size += pages.last().unwrap().to_string().len();
        at = *changed;
    }
    let more = pages.len() == 300 || pages.len() < urls.len();
    Ok(json!({"pages":pages,"at":at,"more":more}))
}
fn folder(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    his(caller)?;
    let path = arg["path"].as_str().ok_or(Fault::new("arguments", "Give a folder."))?.trim();
    let mut to: Option<PathBuf> = None;
    if !path.is_empty() {
        let dir = paths::whole(path);
        if !dir.is_absolute() {
            return Err(Fault::new("arguments", "Give the whole path of a folder, such as ~/Notes/Marks."));
        }
        // One new folder is what he meant. More is a slip of the hand.
        if !dir.is_dir() {
            std::fs::create_dir(&dir).map_err(|e| Fault::new("arguments", format!("{}: {e}", dir.display())))?;
        }
        to = Some(dir.canonicalize().map_err(|e| e.to_string())?);
    }
    let _one = FILES.lock().unwrap();
    ws.change(|tx, c| {
        let had: Option<String> = tx.query_row("SELECT path FROM margin_folder", [], |r| r.get(0)).optional()?;
        let new = to.as_ref().map(|p| p.to_str().ok_or("Choose a UTF-8 path.")).transpose()?;
        if had.as_deref() != new {
            tx.execute_batch("DELETE FROM margin_folder; UPDATE margin_page SET file=NULL,seen=NULL; UPDATE margin_mark SET wrote=NULL;")?;
            if let Some(new) = new {
                tx.execute("INSERT INTO margin_folder VALUES(?)", [new])?;
            }
        }
        c.add("margin", "folder", "folder", json!({"path":new}));
        Ok(())
    })?;
    drop(_one);
    files(ws);
    let written: i64 =
        ws.store.read().query_row("SELECT count(DISTINCT url) FROM margin_mark WHERE wrote IS NOT NULL", [], |r| r.get(0))?;
    Ok(json!({"path":to,"files":written}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Allow {
    project: String,
    allowed: bool,
}
fn allow(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    his(caller)?;
    let a: Allow = args(arg)?;
    ws.change(|tx, c| {
        tx.query_row("SELECT 1 FROM project WHERE id=?", [&a.project], |_| Ok(())).optional()?.ok_or_else(|| Fault::missing("project"))?;
        let sql = if a.allowed { "INSERT OR IGNORE INTO margin_project VALUES(?)" } else { "DELETE FROM margin_project WHERE id=?" };
        tx.execute(sql, [&a.project])?;
        c.add("margin", "allow", &a.project, json!({"allowed":a.allowed}));
        Ok(json!({"project":a.project,"allowed":a.allowed}))
    })
}

/// Whether agents of this project may read his marks.
fn allowed(db: &Connection, project: Option<&str>) -> bool {
    project.is_some_and(|p| db.query_row("SELECT 1 FROM margin_project WHERE id=?", [p], |_| Ok(())).is_ok())
}
/// So that a link in an answer opens at the words it rests on.
pub const CITE: &str = " Beside each claim from a page: [site](url \"exact words from it\").";
/// The rest of what a task is told, where its project lets it.
pub fn rules(db: &Connection, task: &str) -> &'static str {
    if allowed(db, of_task(db, task).as_deref()) { " read with only query searches what the user marked on pages." } else { "" }
}
/// A line of an answer for the list, where a link is only its name.
pub fn unlinked(line: &str) -> std::borrow::Cow<'_, str> {
    static LINK: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r#"\[([^\]\n]*)\]\((?:[^()"\n]|"[^"\n]*"|\([^()\n]*\))*\)"#).unwrap());
    LINK.replace_all(line, "$1")
}
pub fn of_task(db: &Connection, task: &str) -> Option<String> {
    db.query_row("SELECT project FROM task WHERE id=?", [task], |r| r.get(0)).ok().flatten()
}
/// The newest of them that have these words, as data: a mark is text of a page. What looks like a secret stays here.
pub fn for_agent(ws: &Workspace, agent: &str, project: Option<&str>, query: &str) -> Result<Vec<Value>, Fault> {
    let db = ws.store.read();
    if !allowed(&db, project) {
        return Err(Fault::new("forbidden", "This project doesn't let agents read the user's marks."));
    }
    let (fits, rules) = (wanted(query), privacy::load_rules(&db)?);
    let sql = "SELECT id,m.url,quote,before,after,at,note,state,made,wrote,title FROM margin_mark m JOIN margin_page USING(url) ORDER BY made DESC";
    let mut size = 0;
    let mut out = vec![];
    for row in db.prepare(sql)?.query_map([], |r| Ok((from(r)?, r.get::<_, String>(10)?)))? {
        let (m, title) = row?;
        if !fits(&m, &title) || rules.sensitive(&m.quote) || rules.sensitive(&m.note) || rules.address(&m.url, &[]).is_err() {
            continue;
        }
        size += m.quote.len() + m.note.len();
        if out.len() == 30 || size > 16_000 {
            break;
        }
        out.push(json!({"id":m.id,"url":m.url,"title":title,"marked":m.quote,"users_note":m.note}));
    }
    drop(db);
    let ids: Vec<_> = out.iter_mut().map(|m| m.as_object_mut().unwrap().remove("id").unwrap().as_str().unwrap().to_string()).collect();
    scopes::log_query(ws, agent, "margin.list", query, &ids, true);
    Ok(out)
}
/// When he has something forgotten. His files stay: they are named by `mentions`.
pub fn forget(tx: &Connection, c: &mut Changes, which: impl Fn(&str, &str, f64) -> bool) -> Result<Vec<(String, String)>, Fault> {
    let sql = format!("SELECT {COLS} FROM margin_mark");
    let all = tx.prepare(&sql)?.query_map([], from)?.collect::<Result<Vec<_>, _>>()?;
    let mut gone = vec![];
    for m in all {
        let title: String = tx.query_row("SELECT title FROM margin_page WHERE url=?", [&m.url], |r| r.get(0))?;
        if which(&m.url, &format!("{} {title} {} {} {} {}", m.url, m.quote, m.note, m.before, m.after), m.made) {
            tx.execute("DELETE FROM margin_mark WHERE id=?", [&m.id])?;
            gone.push((m.id, m.quote));
        }
    }
    // Every Chrome throws its copy away and asks again, so nothing has to stay for that either.
    tx.execute("DELETE FROM margin_page WHERE url NOT IN (SELECT url FROM margin_mark)", [])?;
    if !gone.is_empty() {
        c.add("margin", "gone", "all", Value::Null);
    }
    Ok(gone)
}
/// Remembers that he had something forgotten, for marks that were made before and come only now, from a Chrome that was away. Of the
/// words there are only their keys, as in all tombstones. None is everything.
pub fn hold(tx: &Connection, since: Option<f64>, until: Option<f64>, words: Option<Vec<String>>) -> Result<(), Fault> {
    let words = words.map(|w| json!(w).to_string());
    tx.execute("INSERT INTO margin_forgot VALUES(unixepoch('subsec'),?,?,?)", params![since, until, words])?;
    tx.execute("DELETE FROM margin_forgot WHERE at < (SELECT at FROM margin_forgot ORDER BY at DESC LIMIT 1 OFFSET 200)", [])?;
    Ok(())
}
fn held(tx: &Connection, made: f64, text: &str) -> Result<bool, Fault> {
    let sql = "SELECT words FROM margin_forgot WHERE at>=?1 AND (since IS NULL OR since<=?1) AND (until IS NULL OR until>=?1)";
    let all = tx.prepare(sql)?.query_map([made], |r| r.get::<_, Option<String>>(0))?.collect::<Result<Vec<_>, _>>()?;
    if all.is_empty() {
        return Ok(false);
    }
    // He may have had "roof" forgotten, and this has "roofs".
    let text = text.to_lowercase();
    let has: HashSet<String> = text
        .split(|c: char| !c.is_alphanumeric())
        .flat_map(|w| w.char_indices().map(move |(i, c)| &w[..i + c.len_utf8()]))
        .collect::<HashSet<_>>()
        .into_iter()
        .map(paths::key)
        .collect();
    let all = all.into_iter().map(|w| w.map(|w| serde_json::from_str::<Vec<String>>(&w).unwrap_or_default()));
    Ok(all.into_iter().any(|w| w.is_none_or(|w| w.iter().all(|k| has.contains(k)))))
}
pub fn mentions(tx: &Connection, needle: &str) -> Vec<PathBuf> {
    let Ok(root) = tx.query_row("SELECT path FROM margin_folder", [], |r| r.get::<_, String>(0)) else { return vec![] };
    let all = ignore::WalkBuilder::new(root).follow_links(false).standard_filters(false).build().flatten().map(|e| e.into_path());
    all.filter(|p| super::memory::vaults::read(p).is_some_and(|t| t.to_lowercase().contains(needle))).take(50).collect()
}

#[cfg(test)]
#[test]
fn a_link_in_the_list_is_only_its_name() {
    assert_eq!(
        unlinked(r#"Frost [“cracks (them)”](http://a.example/x "cracks (them) in frost") often, [b](http://b.example/y_(z)) and [1]."#),
        "Frost “cracks (them)” often, b and [1]."
    );
}
