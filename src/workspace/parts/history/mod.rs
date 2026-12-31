//! Browsing history, bookmarks, readable page snapshots, Chrome import, retention, diffs, and forgetting.
pub mod chrome;
pub mod codec;
pub mod forget;

use super::blobs;
use super::memory::{privacy, sanitize, scopes, search};
use crate::jobs::now;
use crate::paths;
use crate::workspace::{Caller, Fault, Module, Op, Reply, Workspace, args};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs;
use std::sync::Arc;

pub const MODULE: Module = Module {
    name: "history",
    migrations: &[
        "
        CREATE TABLE history_extra (
            doc_id INTEGER PRIMARY KEY REFERENCES search_doc(doc_id) ON DELETE CASCADE,
            url_hash TEXT NOT NULL,
            domain_hash TEXT NOT NULL,
            visit_count INTEGER NOT NULL DEFAULT 1,
            pinned INTEGER NOT NULL DEFAULT 0,
            folder TEXT NOT NULL DEFAULT '',
            source TEXT NOT NULL DEFAULT 'visit',
            blob_id TEXT
        );
        CREATE UNIQUE INDEX history_extra_url_hash ON history_extra (url_hash);
        CREATE INDEX history_extra_domain_hash ON history_extra (domain_hash);
        CREATE TABLE history_snapshot (
            doc_id INTEGER PRIMARY KEY REFERENCES search_doc(doc_id) ON DELETE CASCADE,
            content_hash TEXT NOT NULL,
            body_z BLOB NOT NULL,
            body_len INTEGER NOT NULL,
            captured_at REAL NOT NULL,
            prev_hash TEXT,
            prev_body_z BLOB,
            prev_at REAL
        );
        CREATE TABLE history_tombstone (
            url_hash TEXT PRIMARY KEY,
            deleted_at REAL NOT NULL
        );
        CREATE TABLE history_domain_tombstone (
            domain_hash TEXT PRIMARY KEY,
            deleted_at REAL NOT NULL
        );
    ",
        "CREATE TABLE history_chrome_seen (
            url_hash TEXT PRIMARY KEY,
            kind TEXT NOT NULL DEFAULT 'history'
        );",
        "CREATE TABLE history_forgot(at REAL NOT NULL);",
    ],
    ops: &[
        ("history.put", Op::Slow(|w, c, a| privacy::write(w, c, a, "history.put", put))),
        ("history.get", Op::Read(get)),
        ("history.search", Op::Slow(history_search)),
        ("history.forget", Op::Slow(|w, c, a| privacy::write(w, c, a, "history.forget", forget::forget))),
        ("history.pin", Op::Slow(|w, c, a| privacy::write(w, c, a, "history.pin", pin))),
        ("history.diff", Op::Slow(diff)),
        ("history.gc", Op::Slow(|w, c, a| privacy::write(w, c, a, "history.gc", gc_op))),
        ("history.stats", Op::Read(stats)),
        ("history.chrome", Op::Read(chrome::profiles)),
        ("history.import_chrome", Op::Slow(chrome::import_chrome)),
        ("history.sync_chrome", Op::Slow(chrome::sync_chrome_op)),
    ],
    start: |ws| {
        chrome::spawn_watcher(ws.clone());
        let ws = ws.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(60));
            loop {
                let _ = run_gc(&ws, 90.0, false);
                std::thread::sleep(std::time::Duration::from_secs(24 * 3600));
            }
        });
    },
};

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Visit {
    url: String,
    title: String,
    at: Option<f64>,
    kind: Option<String>,
    text: Option<String>,
    blob: Option<String>,
    dwell_s: Option<f64>,
    incognito: bool,
    has_password: bool,
    folder: String,
    pinned: bool,
    #[serde(skip)]
    chrome_count: Option<i64>,
}

/// A browser import is a total, not a new visit. Never revive a forgotten page.
pub(super) fn imported(db: &Connection, rules: &privacy::Rules, arg: Value, count: i64) -> Result<bool, Fault> {
    let mut visit: Visit = args(arg)?;
    visit.chrome_count = Some(count);
    Ok(save(db, rules, &visit)?["recorded"] == true)
}

fn put(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the browser can record visits."));
    }
    let mut a: Visit = args(arg)?;
    if !matches!(a.kind.as_deref(), None | Some("bookmark" | "history")) {
        return Err("Choose history or bookmark.".into());
    }
    if let Some(id) = a.blob.clone() {
        // A capture upload is temporary, not a second unfiltered archive.
        let file = blobs::path(&id)?;
        let n = ws.change(|tx, _| Ok(tx.execute("DELETE FROM blob WHERE id=? AND whole AND NOT kept", [&id])?))?;
        if n == 0 {
            return Err(Fault::missing("upload"));
        }
        let text = fs::read_to_string(&file);
        fs::remove_file(file).map_err(|e| e.to_string())?;
        a.text = Some(text.map_err(|_| "Upload plain text.")?);
    }
    ws.change(|tx, c| {
        let r = privacy::load_rules(tx)?;
        let result = save(tx, &r, &a)?;
        if let Some(id) = result["id"].as_str() {
            if a.blob.is_some() {
                tx.execute("UPDATE history_extra SET blob_id=? WHERE doc_id=?", params![a.blob, result["doc_id"].as_i64()])?;
            }
            c.add("history", "page", id, result.clone());
        }
        Ok(result)
    })
}

struct BulkState {
    pub url_tombstones: HashSet<String>,
    pub domain_tombstones: HashSet<String>,
    pub fresh_empty: bool,
    pub seen_hashes: HashSet<String>,
}

enum SaveOutcome {
    Recorded {
        id: String,
        doc_id: i64,
        url: String,
        domain: String,
        scrubbed: bool,
        snapshot: bool,
        dwell_skipped: bool,
        deduplicated: bool,
        changed: bool,
    },
    Skipped(&'static str),
}

fn save(db: &Connection, r: &privacy::Rules, a: &Visit) -> Reply {
    Ok(match save_inner(db, r, a, None)? {
        SaveOutcome::Skipped(reason) => json!({"recorded":false,"reason":reason}),
        SaveOutcome::Recorded { id, doc_id, url, domain, scrubbed, snapshot, dwell_skipped, deduplicated, changed } => json!({
            "recorded": true, "id": id, "doc_id": doc_id, "url": url, "domain": domain,
            "scrubbed": scrubbed, "snapshot": snapshot, "dwell_skipped": dwell_skipped,
            "deduplicated": deduplicated, "changed": changed
        }),
    })
}

fn save_inner(db: &Connection, r: &privacy::Rules, a: &Visit, bulk: Option<&mut BulkState>) -> Result<SaveOutcome, Fault> {
    let raw = a.text.as_deref().unwrap_or_default();
    let page = match r.page(&a.url, a.incognito, a.has_password, &[&a.title, raw, &a.folder]) {
        Ok(p) => p,
        Err(reason) => return Ok(SaveOutcome::Skipped(reason)),
    };
    let url = &page.url;
    let hash = paths::key(url);
    let ts = a.at.unwrap_or_else(now);
    if let Some(b) = bulk.as_deref() {
        if b.url_tombstones.contains(&hash) {
            return Ok(SaveOutcome::Skipped("forgotten"));
        }
        if !b.domain_tombstones.is_empty() && privacy::domain_suffixes(&page.domain).any(|d| b.domain_tombstones.contains(&paths::key(d))) {
            return Ok(SaveOutcome::Skipped("forgotten"));
        }
    } else {
        let cutoff = if a.chrome_count.is_some() { 0.0 } else { ts - 1.0 };
        if db.prepare_cached("SELECT 1 FROM history_tombstone WHERE url_hash=? AND deleted_at>=?")?.exists(params![hash, cutoff])? {
            return Ok(SaveOutcome::Skipped("forgotten"));
        }
        let mut blocked = db.prepare_cached("SELECT 1 FROM history_domain_tombstone WHERE domain_hash=? AND deleted_at>=?")?;
        for d in privacy::domain_suffixes(&page.domain) {
            if blocked.exists(params![paths::key(d), cutoff])? {
                return Ok(SaveOutcome::Skipped("forgotten"));
            }
        }
    }
    let skipped = !raw.is_empty() && a.dwell_s.is_some_and(|d| d < 5.0);
    let body = if page.snapshot && !skipped && !raw.is_empty() { sanitize::sanitize_untrusted(raw).text } else { String::new() };
    let title = sanitize::sanitize_untrusted(&a.title).text;
    let folder = if a.folder.is_empty() { String::new() } else { sanitize::sanitize_untrusted(&a.folder).text };
    // r.page() already ran secret() on raw title/body/folder; only re-check embedded sensitive URLs (and secrets if HTML changed text).
    if r.sensitive_urls_only(&title)
        || r.sensitive_urls_only(&body)
        || r.sensitive_urls_only(&folder)
        || (raw.contains('<') && privacy::secret(&body))
        || (a.title.contains('<') && privacy::secret(&title))
    {
        return Ok(SaveOutcome::Skipped("secret"));
    }
    let bookmark = a.kind.as_deref() == Some("bookmark");
    let id = format!("h{}", &hash[..12]);
    let skip_lookup = bulk.is_some_and(|b| b.fresh_empty && b.seen_hashes.insert(hash.clone()));
    let old = if skip_lookup {
        None
    } else {
        db.prepare_cached("SELECT doc_id,kind,title,folder FROM history_extra JOIN search_doc USING(doc_id) WHERE url_hash=?")?
            .query_row([&hash], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))
            .optional()?
    };
    let (doc, old_kind, old_title, old_folder) = old.unwrap_or_default();
    let title = if title.is_empty() { &old_title } else { &title };
    let folder = if folder.is_empty() { &old_folder } else { &folder };
    let kind = if bookmark || old_kind == "bookmark" {
        "bookmark"
    } else if !body.is_empty() || old_kind == "snapshot" {
        "snapshot"
    } else {
        "history"
    };
    let snippet_owned: String;
    let snippet: &str = if body.is_empty() {
        title
    } else {
        snippet_owned = body.chars().take(300).collect();
        &snippet_owned
    };
    let doc = if doc == 0 {
        db.prepare_cached("INSERT INTO search_doc(kind,ref_id,url,title,snippet,site,trust,ts) VALUES(?,?,?,?,?,?,'untrusted_web',?)")?
            .execute(params![kind, id, url, title, snippet, page.domain, ts])?;
        let doc = db.last_insert_rowid();
        db.prepare_cached("INSERT INTO history_extra(doc_id,url_hash,domain_hash,visit_count,pinned,folder,source) VALUES(?,?,?,?,?,?,?)")?
            .execute(params![doc, hash, paths::key(&page.domain), a.chrome_count.unwrap_or(1), a.pinned, folder, kind])?;
        doc
    } else {
        let upd_snippet = if body.is_empty() { "" } else { snippet };
        db.prepare_cached(
            "UPDATE search_doc SET kind=?, title=?, snippet=CASE WHEN ?3='' THEN snippet ELSE ?3 END,ts=max(ts,?4) WHERE doc_id=?5",
        )?
        .execute(params![kind, title, upd_snippet, ts, doc])?;
        db.prepare_cached(
            "UPDATE history_extra SET visit_count=max(visit_count,coalesce(?,visit_count+1)),pinned=max(pinned,?),folder=? WHERE doc_id=?",
        )?
        .execute(params![a.chrome_count, a.pinned, folder, doc])?;
        doc
    };
    let mut dedup = false;
    let mut changed = false;
    if !body.is_empty() {
        let digest = paths::key(&body);
        let previous =
            db.query_row("SELECT content_hash FROM history_snapshot WHERE doc_id=?", [doc], |r| r.get::<_, String>(0)).optional()?;
        dedup = previous.as_ref() == Some(&digest);
        changed = !dedup && previous.is_some();
        if dedup {
            db.execute("UPDATE history_snapshot SET captured_at=max(captured_at,?) WHERE doc_id=?", params![ts, doc])?;
        } else {
            db.execute(
                "INSERT INTO history_snapshot(doc_id,content_hash,body_z,body_len,captured_at) VALUES(?,?,?,?,?)
            ON CONFLICT(doc_id) DO UPDATE SET prev_body_z=body_z,prev_at=captured_at,prev_hash=content_hash,
            content_hash=excluded.content_hash,body_z=excluded.body_z,body_len=excluded.body_len,captured_at=excluded.captured_at",
                params![doc, digest, codec::compress(body.as_bytes()), body.len() as i64, ts],
            )?;
        }
    }
    if old_kind.is_empty() || title != &old_title || folder != &old_folder || (!dedup && !body.is_empty()) {
        let mut text = body.clone();
        if !old_kind.is_empty() {
            db.prepare_cached("DELETE FROM search_fts WHERE rowid=?")?.execute([doc])?;
            if text.is_empty()
                && let Some(z) = db
                    .prepare_cached("SELECT body_z FROM history_snapshot WHERE doc_id=?")?
                    .query_row([doc], |r| r.get::<_, Vec<u8>>(0))
                    .optional()?
            {
                text = decode(&z)?;
            }
        }
        let fts_body_owned;
        let fts_body: &str = if folder.is_empty() && text.is_empty() {
            ""
        } else if folder.is_empty() {
            &text
        } else if text.is_empty() {
            folder
        } else {
            fts_body_owned = format!("{folder} {text}");
            &fts_body_owned
        };
        db.prepare_cached("INSERT INTO search_fts(rowid,title,url,body) VALUES(?,?,?,?)")?.execute(params![doc, title, url, fts_body])?;
    }
    Ok(SaveOutcome::Recorded {
        id,
        doc_id: doc,
        url: page.url,
        domain: page.domain,
        scrubbed: page.scrubbed,
        snapshot: !body.is_empty(),
        dwell_skipped: skipped,
        deduplicated: dedup,
        changed,
    })
}

fn decode(z: &[u8]) -> Result<String, Fault> {
    String::from_utf8(codec::decompress(z)?).map_err(|_| "Invalid page text.".into())
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct PageArg {
    id: Option<String>,
    url: Option<String>,
    pinned: Option<bool>,
    wrap: Option<bool>,
    agent: Option<String>,
}
impl PageArg {
    fn find(&self, db: &Connection) -> Reply {
        let hash = self.url.as_deref().map(privacy::scrub_url).transpose()?.map(|u| paths::key(&u));
        db.query_row(
            "SELECT json_object('doc_id',doc_id,'kind',kind,'id',ref_id,'url',url,'title',title,'site',site,
        'trust',trust,'ts',ts,'visit_count',visit_count,'pinned',json(iif(pinned,'true','false')),'folder',folder)
        FROM search_doc JOIN history_extra USING(doc_id) WHERE (ref_id=?1 OR (?1 IS NULL AND url_hash=?2))",
            params![self.id, hash],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .map(|s| serde_json::from_str(&s))
        .transpose()?
        .ok_or_else(|| Fault::missing("page"))
    }
}
fn get(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    let a: PageArg = args(arg)?;
    let db = ws.store.read();
    let agent_scope = if caller == Caller::Agent {
        let scope = scopes::resolve(&db, a.agent.as_deref())?;
        if !scope.history {
            let query = a.id.as_deref().or(a.url.as_deref()).unwrap_or("").to_string();
            drop(db);
            scopes::log_query(ws, &scope.agent, "history.get", &query, &[], false);
            return Err(Fault::new("forbidden", "This agent cannot read browsing history."));
        }
        Some(scope)
    } else {
        None
    };
    let mut item = a.find(&db)?;
    if let Some((hash, z, at, prev)) = db
        .query_row(
            "SELECT content_hash,body_z,captured_at,prev_at IS NOT NULL FROM history_snapshot WHERE doc_id=?",
            [item["doc_id"].as_i64()],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?, r.get::<_, f64>(2)?, r.get::<_, bool>(3)?)),
        )
        .optional()?
    {
        drop(db);
        let text = decode(&z)?;
        if caller == Caller::Agent || a.wrap.unwrap_or(false) {
            item["envelope"] = json!(sanitize::wrap_data(item["url"].as_str().unwrap(), "untrusted_web", &text, &hash));
        }
        item["body_len"] = json!(text.len());
        item["compressed_len"] = json!(z.len());
        item["content_hash"] = json!(hash);
        item["text"] = json!(text);
        item["captured_at"] = json!(at);
        item["has_prev"] = json!(prev);
    } else {
        drop(db);
    }
    if let Some(scope) = agent_scope {
        let id = item["id"].as_str().unwrap_or("").to_string();
        scopes::log_query(ws, &scope.agent, "history.get", &id, std::slice::from_ref(&id), true);
    }
    Ok(item)
}
fn pin(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err("Only you can pin pages.".into());
    }
    let a: PageArg = args(arg)?;
    ws.change(|tx, c| {
        let page = a.find(tx)?;
        let pinned = a.pinned.unwrap_or(true);
        tx.execute("UPDATE history_extra SET pinned=? WHERE doc_id=?", params![pinned, page["doc_id"].as_i64()])?;
        let out = json!({"id":page["id"],"url":page["url"],"pinned":pinned});
        c.add("history", "page", page["id"].as_str().unwrap(), out.clone());
        Ok(out)
    })
}
fn diff(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    let a: PageArg = args(arg)?;
    let db = ws.store.read();
    let mut page = a.find(&db)?;
    let (z, prev, at, old) = db.query_row(
        "SELECT body_z,prev_body_z,captured_at,prev_at FROM history_snapshot WHERE doc_id=?",
        [page["doc_id"].as_i64()],
        |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Option<Vec<u8>>>(1)?, r.get::<_, f64>(2)?, r.get::<_, Option<f64>>(3)?)),
    )?;
    drop(db);
    let d = if let Some(p) = prev { codec::line_diff(&decode(&p)?, &decode(&z)?) } else { String::new() };
    page["added_lines"] = json!(d.lines().filter(|l| l.starts_with('+')).count());
    page["removed_lines"] = json!(d.lines().filter(|l| l.starts_with('-')).count());
    page["changed"] = json!(!d.is_empty());
    page["diff"] = json!(d);
    page["current_at"] = json!(at);
    page["prev_at"] = json!(old);
    Ok(page)
}
fn stats(ws: &Arc<Workspace>, _: Caller, _: Value) -> Reply {
    let db = ws.store.read();
    let row: String = db.query_row(
        "SELECT json_object(
        'total_history', (SELECT count(*) FROM history_extra),
        'bookmarks', (SELECT count(*) FROM search_doc WHERE kind='bookmark'),
        'snapshots', count(*), 'pinned', (SELECT count(*) FROM history_extra WHERE pinned),
        'raw_snapshot_bytes',coalesce(sum(body_len),0),'compressed_snapshot_bytes',coalesce(sum(length(body_z)),0),
        'imported_at',(SELECT CAST(value AS REAL) FROM privacy_state WHERE key='last_chrome_import'),
        'following',(SELECT value FROM privacy_state WHERE key='chrome_profile'))
        FROM history_snapshot",
        [],
        |r| r.get(0),
    )?;
    Ok(serde_json::from_str(&row)?)
}

fn history_search(ws: &Arc<Workspace>, caller: Caller, mut arg: Value) -> Reply {
    if caller == Caller::Agent {
        let scope = scopes::resolve(&ws.store.read(), arg["agent"].as_str())?;
        if !scope.history {
            let query = arg["query"].as_str().unwrap_or("").to_string();
            scopes::log_query(ws, &scope.agent, "history.search", &query, &[], false);
            return Err(Fault::new("forbidden", "This agent cannot read browsing history."));
        }
    }
    if let Some(obj) = arg.as_object_mut()
        && !obj.contains_key("kinds")
        && !obj.contains_key("only")
    {
        obj.insert("kinds".into(), json!(["history", "bookmark", "snapshot"]));
    }
    search::search_op_named(ws, caller, arg, "history.search")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GcArg {
    keep_days: Option<f64>,
}

fn gc_op(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user can run retention cleanup."));
    }
    let a: GcArg = args(arg)?;
    let keep_days = a.keep_days.unwrap_or(90.0).max(0.0);
    run_gc(ws, keep_days, true)
}

fn run_gc(ws: &Workspace, keep_days: f64, report: bool) -> Reply {
    let cutoff = now() - keep_days * 86400.0;
    let res = ws.change(|tx, changes| {
        let expired = tx
            .prepare(
                "SELECT doc_id,ref_id FROM history_snapshot JOIN history_extra USING(doc_id)
            JOIN search_doc USING(doc_id) WHERE NOT pinned AND captured_at<?",
            )?
            .query_map([cutoff], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        for (doc, id) in &expired {
            tx.execute("DELETE FROM history_snapshot WHERE doc_id=?", [doc])?;
            tx.execute(
                "UPDATE search_doc SET kind=iif(kind='bookmark',kind,'history'),snippet=iif(title='',url,title) WHERE doc_id=?",
                [doc],
            )?;
            tx.execute("DELETE FROM search_fts WHERE rowid=?", [doc])?;
            tx.execute(
                "INSERT INTO search_fts(rowid,title,url,body)
                SELECT doc_id,title,url,folder FROM search_doc JOIN history_extra USING(doc_id) WHERE doc_id=?",
                [doc],
            )?;
            changes.add("history", "page", id, json!({"id":id,"snapshot":false}));
        }
        if !expired.is_empty() {
            tx.execute("INSERT INTO search_fts(search_fts) VALUES('optimize')", [])?;
        }
        // Counting pins can scan a year of visits. Nobody reads this number on the daily sweep.
        let pins = "SELECT count(*) FROM history_snapshot JOIN history_extra USING(doc_id) WHERE pinned";
        let pinned: Option<i64> = report.then(|| tx.query_row(pins, [], |r| r.get(0))).transpose()?;
        Ok(json!({"expired_snapshots":expired.len(),"kept_pinned":pinned,"keep_days":keep_days}))
    })?;
    if res["expired_snapshots"] != 0 {
        super::memory::checkpoint(ws)?;
    }
    Ok(res)
}
