//! The copy of a tab that was put away, not a visit: neither a later visit nor history GC can replace it.
//! One commit covers the text, position and search index. Forget deletes all three together.
use super::history::codec;
use super::memory::{privacy, sanitize::sanitize_untrusted};
use crate::paths;
use crate::workspace::{Caller, Fault, Module, Op, Reply, Workspace, args};
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

pub const MODULE: Module = Module {
    name: "tide",
    migrations: &["
        CREATE TABLE tide(
            doc_id INTEGER PRIMARY KEY REFERENCES search_doc(doc_id) ON DELETE CASCADE,
            url_hash TEXT NOT NULL, x REAL NOT NULL, y REAL NOT NULL, body BLOB NOT NULL
        );
        CREATE INDEX tide_url ON tide(url_hash);
    "],
    ops: &[("tide.save", Op::Slow(save)), ("tide.get", Op::Read(get))],
    start: |_| {},
};

fn front(caller: Caller) -> Result<(), Fault> {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can manage tabs."));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Copy {
    document: String,
    seen: f64,
    url: String,
    title: String,
    text: String,
    x: f64,
    y: f64,
    pages: i64,
}

fn save(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    front(caller)?;
    let id = format!("s{}", paths::key(&arg.to_string()));
    let a: Copy = args(arg)?;
    let text = sanitize_untrusted(&a.text).text;
    let title = sanitize_untrusted(&a.title).text;
    if text.is_empty() || a.document.is_empty() || a.url.len() > 8192 || a.title.len() > 4096 {
        return Err("Leave this tab open.".into());
    }
    let body = codec::compress(text.as_bytes());
    let snippet: String = text.chars().take(200).collect();
    ws.change(|tx, c| {
        let pages = super::desk::pages::read(tx)?;
        let forgotten: Option<f64> = tx.query_row("SELECT max(at) FROM history_forgot", [], |r| r.get(0))?;
        if pages.off || pages.number != a.pages || forgotten.is_some_and(|at| at >= a.seen) {
            return Err(Fault::new("stale", "Leave this tab open. Your pages or history changed."));
        }
        let rules = privacy::load_rules(tx)?;
        let page = rules.page(&a.url, false, false, &[&a.title, &a.text]).map_err(|_| Fault::new("blocked", "This page is private."))?;
        // Never put away an address that would reopen somewhere else.
        if page.url != a.url || !page.snapshot || rules.sensitive(&title) || rules.sensitive(&text) {
            return Err(Fault::new("blocked", "This page cannot be kept as it is."));
        }
        if tx.execute(
            "INSERT OR IGNORE INTO search_doc(kind,ref_id,url,title,snippet,site,trust,ts)
            VALUES('shelf',?,?,?,?,?,'untrusted_web',unixepoch('subsec'))",
            params![id, a.url, title, snippet, page.domain],
        )? > 0
        {
            let doc = tx.last_insert_rowid();
            let key = paths::key(&a.url);
            tx.execute("INSERT INTO tide VALUES(?,?,?,?,?)", params![doc, key, a.x, a.y, body])?;
            // A page he leaves every day: the same words once, and otherwise the newest three.
            let old: Vec<i64> = tx
                .prepare(
                    "SELECT doc_id FROM tide WHERE url_hash=?1 AND doc_id<>?2 AND (body=?3 OR doc_id NOT IN
                    (SELECT doc_id FROM tide WHERE url_hash=?1 ORDER BY doc_id DESC LIMIT 3))",
                )?
                .query_map(params![key, doc, body], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            for doc in old {
                tx.execute("DELETE FROM search_fts WHERE rowid=?", [doc])?;
                tx.execute("DELETE FROM search_doc WHERE doc_id=?", [doc])?;
            }
            tx.execute("INSERT INTO search_fts(rowid,title,url,body) VALUES(?,?,?,?)", params![doc, title, a.url, text])?;
            c.add("tide", "shelf", &id, json!({"id":id}));
        }
        Ok(json!({"id":id}))
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Id {
    id: String,
}
fn get(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    front(caller)?;
    let a: Id = args(arg)?;
    let (url, x, y, body) = ws.store.read().query_row(
        "SELECT url,x,y,body FROM tide JOIN search_doc USING(doc_id) WHERE ref_id=? AND kind='shelf'",
        [a.id],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?, r.get::<_, f64>(2)?, r.get::<_, Vec<u8>>(3)?)),
    )?;
    let text = String::from_utf8(codec::decompress(&body)?).map_err(|_| "Could not read the saved text.")?;
    Ok(json!({"url":url,"x":x,"y":y,"text":text}))
}
