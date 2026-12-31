//! A table that fills itself. Rows are things, columns are questions, and a cell holds what a page says, with the line that says it.
//! What is still to do is in the store: a cell that waits. So a stop, a limit or a restart loses nothing, and going on is starting again.
mod fill;
mod page;
use crate::paths;
use crate::workspace::{Caller, Changes, Fault, Module, Op, Reply, Workspace, args};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;

type Result<T> = std::result::Result<T, Fault>;
const ROWS: usize = 200;
const COLUMNS: usize = 20;

pub const MODULE: Module = Module {
    name: "sheet",
    migrations: &["
        CREATE TABLE sheet (id TEXT PRIMARY KEY, record TEXT NOT NULL, state TEXT NOT NULL, line TEXT NOT NULL DEFAULT '', made REAL NOT NULL,
          changed REAL NOT NULL, gone REAL);
        CREATE TABLE sheet_row (id TEXT PRIMARY KEY, sheet TEXT NOT NULL REFERENCES sheet ON DELETE CASCADE, n INTEGER NOT NULL, record TEXT NOT NULL);
        CREATE INDEX sheet_row_sheet ON sheet_row (sheet, n);
        CREATE TABLE sheet_page (sheet TEXT NOT NULL REFERENCES sheet ON DELETE CASCADE, url TEXT NOT NULL, at REAL NOT NULL, page BLOB NOT NULL,
          PRIMARY KEY (sheet, url));"],
    ops: &[
        ("sheet.list", Op::Read(list)),
        ("sheet.get", Op::Read(get)),
        ("sheet.new", Op::Write(new)),
        ("sheet.ask", Op::Slow(ask)),
        ("sheet.add", Op::Write(add)),
        ("sheet.set", Op::Write(set)),
        ("sheet.fill", Op::Write(go)),
        ("sheet.stop", Op::Write(stop)),
        ("sheet.drop", Op::Write(drop_sheet)),
    ],
    start: |ws| {
        let _ = ws.change(|tx, _| {
            tx.execute("DELETE FROM sheet WHERE gone < unixepoch() - 86400", [])?;
            tx.execute("DELETE FROM sheet_page WHERE at < unixepoch() - 30*86400", [])?;
            tx.execute("UPDATE sheet SET state='stopped', line='Bloodline was started again in between.' WHERE state='working'", [])?;
            Ok(())
        });
    },
};

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Column {
    id: String,
    name: String,
    /// "text", "number" or "yesno".
    kind: String,
    /// How pages call it, to find the place in a long one.
    words: Vec<String>,
    gone: bool,
}
#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Sheet {
    title: String,
    /// What he asked for, all of it.
    wish: String,
    columns: Vec<Column>,
    /// Which rows he wants to see. The page applies them.
    rules: Vec<Value>,
    sort: Value,
    /// Rows still to be found, and what they are.
    want: usize,
    find: String,
    /// Sites he named himself, also in his own network.
    own: Vec<String>,
    engine: String,
    model: String,
    used: Total,
}
#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Total {
    input: u64,
    output: u64,
    searches: u64,
    calls: u64,
    pages: u64,
}
#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Row {
    name: String,
    urls: Vec<String>,
    /// He gave the address, so it is this page and no other.
    given: bool,
    /// It has been asked whether the model knows an address for it.
    sought: bool,
    cells: BTreeMap<String, Cell>,
    /// How far it has been looked for: 0 not at all, 1 on its own pages, 2 on what they lead to, 3 on the web.
    step: u8,
    why: Option<String>,
    /// Its pages are to be read once more.
    again: bool,
    /// He wants it looked for on the web, however much that takes.
    further: bool,
    gone: bool,
}
#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Cell {
    /// "wait", "ok" or "none".
    s: String,
    /// More than one when pages disagree.
    v: Vec<Said>,
    /// What stood here before the last refresh, when that was something else.
    #[serde(skip_serializing_if = "Option::is_none")]
    was: Option<Was>,
    /// When a page last said it.
    at: f64,
    /// At the last refresh its page could not be read, so this is from before.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    old: bool,
}
#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Said {
    v: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    y: Option<bool>,
    from: Vec<Source>,
}
#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Source {
    /// Opens at the sentence.
    url: String,
    /// The page alone.
    page: String,
    title: String,
    quote: String,
    near: String,
}
#[derive(Serialize, Deserialize, Clone, Default, Debug)]
pub struct Was {
    v: String,
    at: f64,
}

// ---- the store
fn load(db: &Connection, id: &str) -> Result<Sheet> {
    let text: Option<String> = db.query_row("SELECT record FROM sheet WHERE id=? AND gone IS NULL", [id], |r| r.get(0)).optional()?;
    Ok(serde_json::from_str(&text.ok_or_else(|| Fault::missing("table"))?)?)
}
fn rows(db: &Connection, id: &str) -> Result<Vec<(String, Row)>> {
    let mut q = db.prepare_cached("SELECT id, record FROM sheet_row WHERE sheet=? ORDER BY n")?;
    let all = q.query_map([id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()?;
    all.into_iter().map(|(id, text)| Ok((id, serde_json::from_str(&text)?))).collect()
}
impl Sheet {
    fn columns(&self) -> impl Iterator<Item = &Column> {
        self.columns.iter().filter(|c| !c.gone)
    }
}
impl Row {
    /// The columns that this row still has to be asked about.
    fn waits<'a>(&self, sheet: &'a Sheet) -> Vec<&'a Column> {
        if self.gone {
            return vec![];
        }
        // A column whose name he just typed waits until it is known how pages call it.
        sheet.columns().filter(|c| !c.kind.is_empty() && self.cells.get(&c.id).is_none_or(|c| c.s == "wait")).collect()
    }
    fn bare(&self) -> bool {
        self.urls.is_empty() && !self.sought && !self.gone
    }
}
fn head(db: &Connection, id: &str) -> Reply {
    let (state, line, made, changed): (String, String, f64, f64) = db
        .query_row("SELECT state, line, made, changed FROM sheet WHERE id=? AND gone IS NULL", [id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })
        .optional()?
        .ok_or_else(|| Fault::missing("table"))?;
    let mut v = serde_json::to_value(load(db, id)?)?;
    v["id"] = json!(id);
    v["state"] = json!(state);
    v["line"] = json!(line);
    v["made"] = json!(made);
    v["changed"] = json!(changed);
    Ok(v)
}
fn short(db: &Connection, id: &str) -> Reply {
    let head = head(db, id)?;
    let count: i64 =
        db.query_row("SELECT count(*) FROM sheet_row WHERE sheet=? AND NOT json_extract(record,'$.gone')", [id], |r| r.get(0))?;
    Ok(json!({"id":id,"title":head["title"],"state":head["state"],"line":head["line"],"rows":count,"changed":head["changed"]}))
}
fn tell(tx: &Connection, c: &mut Changes, id: &str) -> Result<()> {
    c.add("sheets", "sheet", id, short(tx, id)?);
    c.add(format!("sheet:{id}"), "sheet", id, head(tx, id)?);
    Ok(())
}
fn save(tx: &Connection, c: &mut Changes, id: &str, sheet: &Sheet) -> Result<()> {
    let text = serde_json::to_string(sheet)?;
    tx.execute("UPDATE sheet SET record=?, changed=unixepoch('subsec') WHERE id=?", params![text, id])?;
    tell(tx, c, id)
}
fn state(tx: &Connection, c: &mut Changes, id: &str, state: &str, line: &str) -> Result<()> {
    tx.execute("UPDATE sheet SET state=?, line=?, changed=unixepoch('subsec') WHERE id=?", params![state, line, id])?;
    tell(tx, c, id)
}
fn keep(tx: &Connection, c: &mut Changes, sheet: &str, id: &str, row: &Row) -> Result<()> {
    // He may have deleted the table, or had it forgotten, while this was on its way.
    if tx.execute("UPDATE sheet_row SET record=? WHERE id=?", params![serde_json::to_string(row)?, id])? == 1 {
        shown(tx, c, sheet, id, row)?
    }
    Ok(())
}
fn shown(tx: &Connection, c: &mut Changes, sheet: &str, id: &str, row: &Row) -> Result<()> {
    let n: i64 = tx.query_row("SELECT n FROM sheet_row WHERE id=?", [id], |r| r.get(0))?;
    c.add(format!("sheet:{sheet}"), "row", id, outside(id, n, row)?);
    Ok(())
}
fn outside(id: &str, n: i64, row: &Row) -> Reply {
    let mut v = serde_json::to_value(row)?;
    v["id"] = json!(id);
    v["n"] = json!(n);
    Ok(v)
}
/// Adds rows that aren't there yet, and says how many.
fn insert(tx: &Connection, c: &mut Changes, sheet: &str, new: Vec<Row>) -> Result<usize> {
    let had = rows(tx, sheet)?;
    let key = |r: &Row| if r.given { r.urls[0].clone() } else { r.name.to_lowercase() };
    let mut known: Vec<String> = had.iter().filter(|(_, r)| !r.gone).map(|(_, r)| key(r)).collect();
    let mut n: i64 = tx.query_row("SELECT coalesce(max(n),0) FROM sheet_row WHERE sheet=?", [sheet], |r| r.get(0))?;
    let mut added = 0;
    for row in new {
        if known.contains(&key(&row)) || row.name.is_empty() {
            continue;
        }
        if known.len() >= ROWS {
            return Err(Fault::new("large", format!("A table holds {ROWS} rows. Start a second one for the rest.")));
        }
        known.push(key(&row));
        n += 1;
        added += 1;
        let id = format!("w{}", &paths::random()[..10]);
        tx.execute("INSERT INTO sheet_row VALUES (?,?,?,?)", params![id, sheet, n, serde_json::to_string(&row)?])?;
        shown(tx, c, sheet, &id, &row)?;
    }
    Ok(added)
}

// ---- operations
fn his(caller: Caller) -> Result<()> {
    if caller == Caller::Front { Ok(()) } else { Err(Fault::new("forbidden", "Only the user can work on a table.")) }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Id {
    id: String,
}
fn list(ws: &Arc<Workspace>, caller: Caller, _: Value) -> Reply {
    his(caller)?;
    let db = ws.store.read();
    let ids = db
        .prepare("SELECT id FROM sheet WHERE gone IS NULL ORDER BY changed DESC LIMIT 200")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Value::Array(ids.iter().map(|id| short(&db, id)).collect::<Result<_>>()?))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Get {
    id: String,
    /// Rows after this number.
    #[serde(default)]
    after: i64,
}
fn get(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    his(caller)?;
    let a: Get = args(arg)?;
    let db = ws.store.read();
    let mut q = db.prepare("SELECT id, n, record FROM sheet_row WHERE sheet=? AND n>? ORDER BY n")?;
    let (mut out, mut size, mut more) = (vec![], 0, false);
    for row in q.query_map(params![a.id, a.after], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))? {
        let (id, n, text) = row?;
        size += text.len();
        // One answer has to fit in one of Chrome's messages.
        if size > 700_000 && !out.is_empty() {
            more = true;
            break;
        }
        out.push(outside(&id, n, &serde_json::from_str(&text)?)?);
    }
    Ok(json!({"sheet":head(&db, &a.id)?,"rows":out,"more":more}))
}

/// A line that he pasted: an address, a name, or a name with its address.
fn pasted(line: &str) -> Option<Row> {
    let line = line.trim().trim_start_matches(['-', '*', '•']).trim();
    let line: String = line.chars().take(300).collect();
    if line.is_empty() {
        return None;
    }
    let found = line
        .split(|c: char| c.is_whitespace() || c == '\t' || c == '|')
        .find_map(|w| super::asks::named::address(w.trim_end_matches([',', ';', '.', ')'])).map(|u| (w.to_string(), u.to_string())));
    let Some((word, url)) = found else { return Some(Row { name: line, ..Default::default() }) };
    let rest = line.replace(&word, "");
    let rest = rest.trim_matches(|c: char| c.is_whitespace() || ",;|:()-–\t".contains(c)).to_string();
    let bare =
        url.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.").trim_end_matches('/').to_string();
    // A name with a site is the name of something on it. An address alone is that page.
    Some(Row { name: if rest.is_empty() { bare } else { rest }, urls: vec![url], given: true, ..Default::default() })
}
/// The sites in what he wrote. Those he may name also in his own network.
fn named(text: &str) -> Vec<String> {
    let word = |w: &str| super::asks::named::address(w.trim_end_matches([',', ';', '.', ')'])).map(|u| u.origin().ascii_serialization());
    text.split(|c: char| c.is_whitespace() || c == '|').filter_map(word).collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct New {
    /// What he wants, or what he wants to know about each row.
    text: String,
    /// The first column, when he has it already.
    #[serde(default)]
    rows: Vec<String>,
}
fn new(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    his(caller)?;
    let a: New = args(arg)?;
    let text = a.text.trim();
    if text.is_empty() || text.len() > 4000 {
        return Err(Fault::new(
            "arguments",
            if text.is_empty() { "Say what you want to know." } else { "Say it shorter: up to 4,000 letters." },
        ));
    }
    let (engine, model) = super::engines::plain::pick(&ws.store.read())?;
    let first: Vec<Row> = a.rows.iter().filter_map(|r| pasted(r)).collect();
    let id = format!("s{}", &paths::random()[..10]);
    let mut own = named(text);
    own.extend(a.rows.iter().flat_map(|r| named(r)));
    own.dedup();
    let title = text.lines().next().unwrap_or_default().chars().take(80).collect();
    let sheet = Sheet { title, wish: text.into(), engine, model, own, ..Default::default() };
    let given = first.len();
    ws.change(|tx, c| {
        tx.execute(
            "INSERT INTO sheet (id, record, state, made, changed) VALUES (?, ?, 'working', unixepoch('subsec'), unixepoch('subsec'))",
            params![id, serde_json::to_string(&sheet)?],
        )?;
        insert(tx, c, &id, first)?;
        tell(tx, c, &id)
    })?;
    fill::begin(ws, &id, text.into(), given);
    head(&ws.store.read(), &id)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Say {
    id: String,
    text: String,
}
/// Anything he types over the table: a column, more rows, only some of them, another order.
fn ask(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    his(caller)?;
    let a: Say = args(arg)?;
    let text = a.text.trim();
    if text.is_empty() || text.len() > 4000 {
        return Err(Fault::new("arguments", "Say what the table should show."));
    }
    let own = named(text);
    ws.change(|tx, c| {
        let mut sheet = load(tx, &a.id)?;
        sheet.own.extend(own);
        save(tx, c, &a.id, &sheet)
    })?;
    let said = fill::understand(ws, &a.id, text, None)?;
    fill::wake(ws, &a.id)?;
    Ok(said)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Add {
    id: String,
    #[serde(default)]
    column: Option<String>,
    #[serde(default)]
    rows: Vec<String>,
}
fn add(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    his(caller)?;
    let a: Add = args(arg)?;
    let new: Vec<Row> = a.rows.iter().filter_map(|r| pasted(r)).collect();
    let added = ws.change(|tx, c| {
        let mut sheet = load(tx, &a.id)?;
        sheet.own.extend(a.rows.iter().flat_map(|r| named(r)));
        if let Some(name) = a.column.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
            // The words are his for now. A worker asks how pages call it before it reads on.
            column(&mut sheet, name, "", vec![])?;
        }
        save(tx, c, &a.id, &sheet)?;
        insert(tx, c, &a.id, new)
    })?;
    fill::wake(ws, &a.id)?;
    Ok(json!({"rows":added}))
}
/// Adds a column, or brings back the one of this name with all that was in it.
fn column(sheet: &mut Sheet, name: &str, kind: &str, words: Vec<String>) -> Result<String> {
    let name: String = name.chars().take(60).collect();
    if let Some(had) = sheet.columns.iter_mut().find(|c| c.name.to_lowercase() == name.to_lowercase()) {
        had.gone = false;
        return Ok(had.id.clone());
    }
    if sheet.columns().count() >= COLUMNS {
        return Err(Fault::new("large", format!("A table holds {COLUMNS} columns. Take one out first.")));
    }
    let id = format!("c{}", sheet.columns.len() + 1);
    sheet.columns.push(Column { id: id.clone(), name, kind: kind.into(), words, gone: false });
    Ok(id)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    id: String,
    title: Option<String>,
    rules: Option<Vec<Value>>,
    sort: Option<Value>,
    row: Option<String>,
    column: Option<String>,
    /// Of the row or column: take it out, or bring it back.
    gone: Option<bool>,
}
fn set(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    his(caller)?;
    let a: Set = args(arg)?;
    let gone = a.gone;
    ws.change(|tx, c| {
        let mut sheet = load(tx, &a.id)?;
        if let Some(title) = a.title.filter(|t| !t.trim().is_empty()) {
            sheet.title = title.trim().chars().take(120).collect()
        }
        sheet.rules = a.rules.unwrap_or(sheet.rules);
        sheet.sort = a.sort.unwrap_or(sheet.sort);
        if let (Some(id), Some(gone)) = (&a.column, gone) {
            sheet.columns.iter_mut().find(|c| c.id == *id).ok_or_else(|| Fault::missing("column"))?.gone = gone;
        }
        if let (Some(id), Some(gone)) = (&a.row, gone) {
            let mut row = rows(tx, &a.id)?.into_iter().find(|(r, _)| r == id).ok_or_else(|| Fault::missing("row"))?.1;
            row.gone = gone;
            keep(tx, c, &a.id, id, &row)?;
        }
        save(tx, c, &a.id, &sheet)
    })?;
    if gone == Some(false) {
        fill::wake(ws, &a.id)?;
    }
    head(&ws.store.read(), &a.id)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Go {
    id: String,
    /// "refresh" reads the pages again, "further" looks on the web for what wasn't found.
    how: Option<String>,
}
fn go(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    his(caller)?;
    let a: Go = args(arg)?;
    if !matches!(a.how.as_deref(), None | Some("refresh" | "further")) {
        return Err(Fault::new("arguments", "Leave it out, or say \"refresh\" or \"further\"."));
    }
    // The plan it started with may rest until a limit ends. He pressed knowing which one goes on: the page names it.
    let (engine, model) = super::engines::plain::pick(&ws.store.read())?;
    ws.change(|tx, c| {
        let mut sheet = load(tx, &a.id)?;
        (sheet.engine, sheet.model) = (engine, model);
        if a.how.as_deref() == Some("further") {
            for (id, mut row) in rows(tx, &a.id)? {
                if row.gone || row.step >= 3 {
                    continue;
                }
                let mut some = false;
                for cell in row.cells.values_mut().filter(|c| c.s == "none") {
                    cell.s = "wait".into();
                    some = true;
                }
                if some {
                    row.further = true;
                    keep(tx, c, &a.id, &id, &row)?
                }
            }
        }
        save(tx, c, &a.id, &sheet)
    })?;
    if a.how.as_deref() == Some("refresh") {
        fill::refresh(ws, &a.id)?
    } else {
        fill::wake(ws, &a.id)?
    }
    head(&ws.store.read(), &a.id)
}
fn stop(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    his(caller)?;
    let a: Id = args(arg)?;
    fill::stop(ws, &a.id, "stopped", "Stopped")?;
    head(&ws.store.read(), &a.id)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Drop {
    id: String,
    /// Brings it back, for a day.
    #[serde(default)]
    undo: bool,
}
fn drop_sheet(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    his(caller)?;
    let a: Drop = args(arg)?;
    if !a.undo {
        fill::stop(ws, &a.id, "stopped", "Stopped")?;
    }
    ws.change(|tx, c| {
        tx.execute("UPDATE sheet SET gone=CASE WHEN ? THEN NULL ELSE unixepoch() END WHERE id=?", params![a.undo, a.id])?;
        if a.undo {
            return tell(tx, c, &a.id);
        }
        c.add("sheets", "sheet", &a.id, Value::Null);
        c.add(format!("sheet:{}", a.id), "sheet", &a.id, Value::Null);
        Ok(())
    })?;
    Ok(json!({}))
}

/// For forgetting: a table goes whole when its words have it, and otherwise the rows and pages that do. Says how many went.
pub fn forget(tx: &Connection, c: &mut Changes, needle: &Option<String>, since: Option<f64>, until: Option<f64>) -> Result<usize> {
    let ids = tx
        .prepare("SELECT id, record, (?1 IS NULL OR made>=?1) AND (?2 IS NULL OR made<=?2) FROM sheet")?
        .query_map(params![since, until], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut count = 0;
    for (id, record, _) in ids.into_iter().filter(|s| s.2) {
        let has = |text: &str| needle.as_ref().is_none_or(|n| text.to_lowercase().contains(n));
        if has(&record) {
            fill::halt(&id);
            count += tx.execute("DELETE FROM sheet WHERE id=?", [&id])?;
            c.add("sheets", "sheet", &id, Value::Null);
            c.add(format!("sheet:{id}"), "sheet", &id, Value::Null);
            continue;
        }
        for (row, record) in rows(tx, &id)? {
            if has(&serde_json::to_string(&record)?) {
                count += tx.execute("DELETE FROM sheet_row WHERE id=?", [&row])?;
                c.add(format!("sheet:{id}"), "row", &row, Value::Null);
            }
        }
        let pages = tx
            .prepare("SELECT url, page FROM sheet_page WHERE sheet=?")?
            .query_map([&id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (url, page) in pages {
            if has(&url) || has(&String::from_utf8_lossy(&super::history::codec::decompress(&page)?)) {
                tx.execute("DELETE FROM sheet_page WHERE sheet=? AND url=?", [&id, &url])?;
            }
        }
    }
    Ok(count)
}
