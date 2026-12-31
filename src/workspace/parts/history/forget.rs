//! Delete referenced copies, not user files, configuration or independent backups.
use super::super::blobs;
use super::super::memory::{learned, privacy, search};
use super::super::{bend, calm, margin};
use super::super::{tape, tasks};
use crate::jobs::now;
use crate::paths;
use crate::workspace::{Caller, Changes, Fault, Reply, Workspace, args};
use rusqlite::{Connection, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs;
use std::sync::Arc;

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct ForgetArg {
    url: Option<String>,
    domain: Option<String>,
    query: Option<String>,
    since: Option<f64>,
    until: Option<f64>,
    all: bool,
    /// Also remove matching rows in task/message/draft/ask tables. Defaults to true for url/domain/query.
    include_chats: Option<bool>,
    /// Also add the domain to the permanent never-record denylist.
    block: bool,
    /// Only say what would go and what would stay. Nothing is changed.
    preview: bool,
    /// From the preview. With it, nothing goes that he wasn't shown.
    review: Option<String>,
}

/// What goes, for him to read: as much as fits in an answer. The counts are of all.
struct Going {
    what: Value,
    ids: Vec<String>,
    room: usize,
}
impl Going {
    fn add(&mut self, list: &str, id: String, item: Value) {
        self.ids.push(format!("{list} {id}"));
        self.room = self.room.saturating_sub(item.to_string().len());
        if self.room > 0 {
            self.what[list].as_array_mut().unwrap().push(item)
        }
    }
}
fn start(text: &str) -> String {
    text.chars().take(300).collect()
}

pub fn forget(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can forget history."));
    }
    let a: ForgetArg = args(arg)?;
    let url = a.url.as_deref().map(privacy::scrub_url).transpose()?;
    let host = url.as_deref().and_then(privacy::extract_host);
    let domain = a.domain.as_deref().map(|d| privacy::clean_domain(d).ok_or("Give a domain.")).transpose()?;
    let query = a.query.as_deref().map(str::trim);
    let plan = search::parse_query(query.unwrap_or(""), now());
    let since = a.since.or(plan.since);
    let until = a.until.or(plan.until);
    let selectors = [url.is_some(), domain.is_some(), query.is_some(), a.all].into_iter().filter(|v| *v).count();
    if selectors > 1 || (selectors == 0 && since.is_none() && until.is_none()) || query.is_some() && plan.fts_or.is_empty() {
        return Err(Fault::new("arguments", "Give one address, site, search or time range."));
    }
    // All of the words. Any of them is right for finding, and far too much for forgetting.
    let words = plan.fts_or.replace("\" OR \"", "\" \"");
    let needle = url.as_deref().or(domain.as_deref()).or(query).map(str::to_lowercase);
    let chats = a.include_chats.unwrap_or(needle.is_some());
    let bounded = since.is_some() || until.is_some();
    let mut blobs = HashSet::<String>::new();
    learned::sync_from_disk(ws)?;
    let holds = |text: String| {
        let text = text.to_lowercase();
        needle.as_ref().is_some_and(|n| text.contains(n)) || query.is_some() && words.split('"').all(|w| text.contains(w.trim()))
    };
    let mut going = Going { what: json!({"pages":[],"facts":[],"chats":[]}), ids: vec![], room: 600_000 };
    let mut looked = None;
    let mut shots = vec![];
    // No earlier panel search may still be reading when we broadcast the erasure.
    let searches = ws.store.search();
    let done = ws.change(|tx, c| {
        // Older bodies are deliberately absent from FTS, but still visible in diffs.
        let mut old = vec![];
        if needle.is_some() {
            let mut q = tx.prepare(
                "SELECT doc_id,prev_body_z FROM history_snapshot WHERE prev_body_z IS NOT NULL
                AND (?1 IS NULL OR prev_at>=?1) AND (?2 IS NULL OR prev_at<=?2)",
            )?;
            let mut rows = q.query(params![since, until])?;
            while let Some(r) = rows.next()? {
                if holds(super::decode(&r.get::<_, Vec<u8>>(1)?)?) {
                    old.push(r.get::<_, i64>(0)?);
                }
            }
        }
        for doc in &old {
            tx.execute("UPDATE history_snapshot SET prev_at=NULL,prev_hash=NULL,prev_body_z=NULL WHERE doc_id=?", [doc])?;
        }
        let mut ids = HashSet::new();
        if query.is_some() {
            ids = tx
                .prepare("SELECT doc_id FROM search_doc JOIN search_fts(?) ON doc_id=search_fts.rowid WHERE kind='memory'")?
                .query_map([&words], |r| r.get::<_, i64>(0))?
                .collect::<Result<_, _>>()?;
        }
        let mut tombstones = 0;
        let mut snapshots = 0;
        let mut removed = 0;
        let mut urls = HashSet::new();
        // Resolve the entire selection in the write transaction. Search display limits never apply.
        let mut rows = tx.prepare(
            "SELECT doc_id,ref_id,url,url_hash,blob_id,title,ts FROM (SELECT doc_id,url_hash,blob_id FROM history_extra
            UNION ALL SELECT doc_id,url_hash,NULL FROM tide) JOIN search_doc USING(doc_id)
            WHERE (?1 IS NULL OR ts>=?1) AND (?2 IS NULL OR ts<=?2) AND (?3 IS NULL OR site=?3)
            AND (?4 IS NULL OR site=?4 OR substr(site,-length(?4)-1)='.'||?4)
            AND (?5 IS NULL OR doc_id IN (SELECT rowid FROM search_fts(?5)))",
        )?;
        let targets = rows
            .query_map(params![since, until, host, domain, query.map(|_| &words)], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    json!({"title":r.get::<_, String>(5)?,"url":r.get::<_, String>(2)?,"ts":r.get::<_, f64>(6)?}),
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for (doc, id, page, key, blob, shown) in targets {
            // Old databases also kept fragments and tracking parameters.
            if let Some(target) = &url
                && privacy::scrub_url(&page).as_ref().ok() != Some(target)
            {
                continue;
            }
            urls.insert(page);
            old.retain(|d| *d != doc);
            going.add("pages", id.clone(), shown);
            if let Some(id) = blob {
                blobs.insert(id);
            }
            snapshots += tx.prepare_cached("DELETE FROM history_snapshot WHERE doc_id=?")?.execute([doc])?;
            tx.prepare_cached("DELETE FROM search_fts WHERE rowid=?")?.execute([doc])?;
            removed += tx.prepare_cached("DELETE FROM search_doc WHERE doc_id=?")?.execute([doc])?;
            tx.prepare_cached("DELETE FROM history_chrome_seen WHERE url_hash=?")?.execute([&key])?;
            tombstones += tx.prepare_cached("INSERT OR REPLACE INTO history_tombstone VALUES(?,unixepoch('subsec'))")?.execute([key])?;
            c.add("history", "page", &id, Value::Null);
        }
        if let Some(u) = &url
            && !bounded
            && !urls.contains(u)
        {
            tombstones += tx.execute("INSERT OR REPLACE INTO history_tombstone VALUES(?,unixepoch('subsec'))", [paths::key(u)])?;
        }
        if let Some(d) = &domain {
            if !bounded {
                tombstones +=
                    tx.execute("INSERT OR REPLACE INTO history_domain_tombstone VALUES(?,unixepoch('subsec'))", [paths::key(d)])?;
            }
            if a.block {
                tx.execute("INSERT OR IGNORE INTO privacy_rule VALUES('block',?,unixepoch())", [d])?;
                c.add("memory", "privacy", "privacy", json!(privacy::load_rules(tx)?));
            }
        }
        let within = |at: f64| since.is_none_or(|s| at >= s) && until.is_none_or(|t| at <= t);
        let facts = learned::purge_facts_matching(tx, c, |f| {
            if urls.contains(&f.source) {
                return true;
            }
            if !within(f.updated) {
                return false;
            }
            if a.all && (f.trust == "untrusted_web" || privacy::web(&f.source).is_some()) {
                return true;
            }
            if let Some(d) = &domain
                && f.site.as_deref().is_some_and(|s| privacy::domain_matches(s, d))
            {
                return true;
            }
            f.doc_id.is_some_and(|id| ids.contains(&id))
                || needle.as_ref().is_some_and(|n| [&f.source, &f.title, &f.body].iter().any(|s| s.to_lowercase().contains(n)))
        })?;
        for (_, f) in &facts {
            going.add("facts", f.id.clone(), json!({"id":f.id,"title":f.title,"body":start(&f.body)}));
        }

        // What he made on pages, and what he chose for sites: each names the site. Without a word to go by it is the time that counts.
        let his = |text: &str, at: f64| within(at) && (needle.is_none() || holds(text.into()));
        let mut marked = 0;
        let marks = margin::forget(tx, c, |page, text, made| urls.contains(page) && !bounded || his(text, made))?;
        let bends = bend::forget(tx, c, his)?;
        let calm = calm::forget(tx, his)?;
        for (title, list) in [("A mark", marks), ("A change of a site", bends), ("A choice for a site", calm)] {
            for (id, text) in list {
                marked += 1;
                going.add("facts", format!("{title} {id}"), json!({"id":id,"title":title,"body":start(&text)}));
            }
        }
        // One that waits in a Chrome comes later, and is held against this.
        let by: Vec<_> = words.split('"').map(str::trim).filter(|w| !w.is_empty() && query.is_some()).map(paths::key).collect();
        if url.is_none() && domain.is_none() {
            margin::hold(tx, since, until, query.map(|_| by))?;
        }

        // Other modules hold their own originals. Redact referenced transcripts and
        // results, retaining receipt state so an uncertain action is never retried.
        let mut summary = json!({"history":removed,"tombstones":tombstones,"snapshots":snapshots,"versions":old.len(),"memory":facts.len()+marked,
          "messages":0,"drafts":0,"tasks":0,"asks":0,"receipts":0,"unsettled":0,"other":0});
        // What the records that go name: files that go too, unless something else shows them.
        let mut named = HashSet::new();
        let (lines, pictures) = tape::forget(tx, &needle, since, until, a.all)?;
        shots = pictures;
        if chats {
            scrub(tx, c, &mut summary, &mut going, &mut named, &needle, since, until)?;
        }
        summary["other"] = json!(summary["other"].as_i64().unwrap_or_default() + lines as i64);
        let requests = tx.execute(
            "DELETE FROM request WHERE (?1 IS NOT NULL AND instr(lower(key||' '||answer),?1))
            OR json_extract(answer,'$.url') IN (SELECT value FROM json_each(?2))",
            params![needle, json!(urls).to_string()],
        )?;
        if a.all {
            tx.execute("DELETE FROM memory_audit WHERE (?1 IS NULL OR at>=?1) AND (?2 IS NULL OR at<=?2)", params![since, until])?;
        } else if let Some(n) = needle.as_deref() {
            tx.execute("DELETE FROM memory_audit WHERE instr(lower(query||' '||hits),?)", [n])?;
        }
        // A picture or page text that something he keeps still shows stays.
        let mut used = tx.prepare(
            "SELECT EXISTS(SELECT 1 FROM message WHERE instr(data,?1)) OR EXISTS(SELECT 1 FROM draft WHERE instr(data,?1))
            OR EXISTS(SELECT 1 FROM ask WHERE instr(body,?1))",
        )?;
        for id in named {
            if !used.query_row([&id], |r| r.get(0))? {
                blobs.insert(id);
            }
        }
        // The text of a page tells what it is about even when nothing that names it does.
        if let Some(n) = needle.as_deref().filter(|_| chats && !bounded) {
            let texts: Vec<String> =
                tx.prepare("SELECT id FROM blob WHERE type LIKE 'text/%'")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
            for id in texts {
                if fs::read(blobs::path(&id)?).is_ok_and(|b| String::from_utf8_lossy(&b).to_lowercase().contains(n)) {
                    blobs.insert(id);
                }
            }
        }
        for id in &blobs {
            tx.execute("DELETE FROM blob WHERE id=?", [id])?;
        }
        // A front end keeps copies for its first picture. It drops them now, or when it comes back and sees that this number is new.
        tx.execute("DELETE FROM memory_undo", [])?; // A correction must not bring forgotten text back.
        tx.execute("DELETE FROM history_forgot", [])?;
        tx.execute("INSERT INTO history_forgot VALUES(unixepoch('subsec'))", [])?;
        c.add("tasks", "forgot", "all", json!(now()));
        summary["blobs"] = json!(blobs.len());
        going.ids.sort();
        let review = paths::key(&format!("{summary} {:?}", going.ids));
        summary["requests"] = json!(requests);
        if a.preview {
            let phrase = query.map_or_else(|| needle.as_ref().map(|n| format!("\"{n}\"")), |_| Some(words.clone()));
            summary["stays"] = stays(tx, &needle, phrase)?;
            summary["what"] = going.what.take();
            summary["review"] = json!(review);
            summary["forgotten"] = json!(false);
            looked = Some(summary);
            // Undoes all of it. So what he is shown is what the same code would do.
            return Err("Only looked.".into());
        }
        if a.review.as_ref().is_some_and(|r| r != &review) {
            return Err(Fault::new("stale", "There is something new that matches. Look at it again."));
        }
        tx.execute("INSERT INTO search_fts(search_fts) VALUES('optimize')", [])?;
        // Last, right before the commit: his file can't be in the same transaction.
        learned::rewrite(tx, &facts)?;
        summary["forgotten"] = json!(true);
        Ok(summary)
    });
    if let Some(look) = looked {
        return Ok(look);
    }
    let out = done?;
    if let Ok(d) = ws.daemon() {
        d.pages.clear();
    }
    calm::again(ws)?;
    tape::delete(&shots);
    for id in blobs {
        if let Err(e) = fs::remove_file(blobs::path(&id)?)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(e.to_string().into());
        }
    }
    crate::workspace::parts::wall::forget();
    super::super::memory::tabs::evict(url.as_deref(), domain.as_deref(), needle.as_deref(), a.all);
    drop(searches);
    super::super::memory::checkpoint(ws)?;
    Ok(out)
}

/// The files that this record names, wherever it names them: a tab, one in a group, a picture.
fn files(tx: &rusqlite::Connection, record: &str, found: &mut HashSet<String>) -> Result<(), Fault> {
    fn walk(v: &Value, f: &mut impl FnMut(&str)) {
        match v {
            Value::String(s) => f(s),
            Value::Array(a) => a.iter().for_each(|v| walk(v, f)),
            Value::Object(o) => o.values().for_each(|v| walk(v, f)),
            _ => {}
        }
    }
    let mut names = vec![];
    walk(&serde_json::from_str(record).unwrap_or_default(), &mut |s| names.push(s.to_string()));
    let mut known = tx.prepare_cached("SELECT 1 FROM blob WHERE id=?")?;
    for name in names {
        if known.exists([&name])? {
            found.insert(name);
        }
    }
    Ok(())
}

/// What has the words too, and is not ours to delete.
fn stays(tx: &Connection, needle: &Option<String>, phrase: Option<String>) -> Reply {
    let names = |dir: std::path::PathBuf| fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    let mut backups: Vec<_> =
        names(paths::state().join("backups")).iter().filter_map(|p| Some(p.file_name()?.to_string_lossy().into_owned())).collect();
    backups.sort();
    let mut out = json!({"backups":backups,"notes":0,"settings":0,"files":[]});
    let (Some(needle), Some(phrase)) = (needle, phrase) else { return Ok(out) };
    let count = |sql: &str, with: &str| tx.query_row(sql, [with], |r| r.get::<_, i64>(0));
    out["notes"] =
        json!(count("SELECT count(*) FROM search_doc JOIN search_fts(?) ON doc_id=search_fts.rowid WHERE kind='note'", &phrase)?);
    out["settings"] = json!(count(
        "SELECT (SELECT count(*) FROM routine WHERE instr(lower(name||' '||instructions),?1))
        +(SELECT count(*) FROM project WHERE instr(lower(name),?1))",
        needle
    )?);
    let own = privacy::config_dir();
    let files = names(own.join("skills"))
        .into_iter()
        .map(|d| d.join("SKILL.md"))
        .chain(names(own.join("routine-notes")).into_iter().map(|d| d.join("MEMORY.md")));
    let files = files.filter(|f| fs::read_to_string(f).is_ok_and(|t| t.to_lowercase().contains(needle)));
    out["files"] = files.chain(margin::mentions(tx, needle)).map(|f| json!(f)).collect();
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn scrub(
    tx: &Connection,
    c: &mut Changes,
    summary: &mut Value,
    going: &mut Going,
    named: &mut HashSet<String>,
    needle: &Option<String>,
    since: Option<f64>,
    until: Option<f64>,
) -> Result<(), Fault> {
    let bounded = since.is_some() || until.is_some();
    let purge = |sql: &str| tx.execute(sql, [needle]);
    const RANGE: &str = "(?1 IS NULL OR at>=?1) AND (?2 IS NULL OR at<=?2) AND (?3 IS NULL OR";
    let within = params![since, until, needle];
    let mut row = tx.prepare(&format!(
        "SELECT id,task,data,text,(SELECT title FROM task WHERE id=task) FROM message WHERE {RANGE} instr(lower(text||' '||data),?3))"
    ))?;
    let mut rows = row.query(within)?;
    let mut messages = 0;
    while let Some(r) = rows.next()? {
        let (id, task): (i64, String) = (r.get(0)?, r.get(1)?);
        files(tx, &r.get::<_, String>(2)?, named)?;
        let shown = json!({"task":task,"title":r.get::<_, Option<String>>(4)?,"text":start(&r.get::<_, String>(3)?)});
        going.add("chats", id.to_string(), shown);
        c.add(format!("task:{task}"), "message", &id.to_string(), Value::Null);
        messages += 1;
    }
    drop(rows);
    tx.execute(&format!("DELETE FROM message WHERE {RANGE} instr(lower(text||' '||data),?3))"), within)?;
    summary["messages"] = json!(messages);
    let drafts = format!("FROM draft WHERE {RANGE} instr(lower(place||' '||text||' '||data),?3))");
    for data in tx.prepare(&format!("SELECT data {drafts}"))?.query_map(within, |r| r.get::<_, String>(0))? {
        files(tx, &data?, named)?;
    }
    summary["drafts"] = json!(tx.execute(&format!("DELETE {drafts}"), within)?);
    let sheets = super::super::sheet::forget(tx, c, needle, since, until)?;
    summary["other"] = json!(sheets);
    if let Some(needle) = needle
        && !bounded
    {
        let titles = tx
            .prepare("SELECT id FROM task WHERE instr(lower(title||' '||line),?)")?
            .query_map([&needle], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        for id in &titles {
            tx.execute("UPDATE task SET title='[forgotten]',line='' WHERE id=?", [id])?;
            tasks::tell(tx, c, id)?;
        }
        summary["tasks"] = json!(titles.len());
        // A task title was copied into *every* message's FTS entry, even if the message itself was unrelated.
        let stale = tx
            .prepare("SELECT ref_id FROM search_doc WHERE kind='message' AND instr(lower(title),?)")?
            .query_map([&needle], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        for id in stale {
            tx.execute("UPDATE search_doc SET title='' WHERE kind='message' AND ref_id=?", [&id])?;
            tx.execute("UPDATE message SET text=text WHERE id=?", [&id])?;
        }
        let mut other =
            sheets + super::super::show::forget(tx, c, needle)? + purge("DELETE FROM reviewed WHERE instr(lower(origin||' '||words),?)")?;
        let asks = "SELECT id FROM ask WHERE instr(lower(body||source||coalesce(text,'')||coalesce(edited,'')||coalesce(choice,'')),?1)";
        for body in tx.prepare(&asks.replacen("id", "body", 1))?.query_map([&needle], |r| r.get::<_, String>(0))? {
            files(tx, &body?, named)?;
        }
        purge(&format!("DELETE FROM allowance WHERE id IN ({asks}) OR instr(lower(fixed),?1)"))?;
        summary["asks"] = json!(purge(&format!("DELETE FROM ask WHERE id IN ({asks})"))?);
        let sent = tx
            .prepare("SELECT id,state,request FROM receipt WHERE source!='forgotten' AND instr(lower(source||' '||request),?)")?
            .query_map([&needle], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut unsettled = 0;
        for (id, state, request) in &sent {
            // Nobody knows yet whether this one went out. The address stays as a hash, so that it isn't sent a second time.
            let facts: Vec<(String, String)> = serde_json::from_str(request).unwrap_or_default();
            let address = facts.iter().find(|(k, _)| k == "Address" && matches!(state.as_str(), "pending" | "unknown"));
            unsettled += usize::from(address.is_some());
            let left: Vec<_> = address.iter().map(|(k, v)| json!([k, paths::key(v)])).collect();
            tx.execute("UPDATE receipt SET request=?,source='forgotten' WHERE id=?", params![json!(left).to_string(), id])?;
        }
        summary["receipts"] = json!(sent.len());
        summary["unsettled"] = json!(unsettled);
        let threads = tx
            .prepare("DELETE FROM agent WHERE instr(lower(title||' '||line||' '||folder),?) RETURNING id")?
            .query_map([&needle], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        for id in &threads {
            c.add("threads", "thread", id, Value::Null);
        }
        other += threads.len();
        other += purge("DELETE FROM skill_proposal WHERE instr(lower(raw||diff||source),?)")?;
        other += crate::workspace::parts::eye::forget(tx, c, needle)?;
        other += purge("DELETE FROM routine_watch_state WHERE instr(lower(url||normalized_text),?)")?;
        other += purge(
            "UPDATE routine_run SET summary='',error=NULL,diff_text=NULL,checkpoint_json='{}'
                WHERE instr(lower(summary||coalesce(error,'')||coalesce(diff_text,'')||checkpoint_json),?)",
        )?;
        other += purge("DELETE FROM routine_alert WHERE instr(lower(message),?)")?;
        other += purge("DELETE FROM routine_digest WHERE instr(lower(title||body),?)")?;
        other += purge("DELETE FROM record_batch WHERE instr(lower(source||rows),?)")?;
        // Drafts and recorded jobs are named by what they are for.
        purge("DELETE FROM event WHERE instr(lower(id),?)")?;
        summary["other"] = json!(other);
    }
    Ok(())
}
