//! Unified instant search across memory, history, snapshots, bookmarks, notes, tasks, messages, asks, and live tabs.
use super::learned::sync_from_disk;
use super::privacy::clean_domain;
use super::{scopes, tabs};

use crate::jobs::now;
use crate::workspace::{Caller, Fault, Reply, Workspace, args};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

const STOP_WORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "been", "by", "did", "do", "does", "for", "from", "had", "has", "have", "he", "her", "him",
    "his", "how", "i", "in", "into", "is", "it", "its", "me", "my", "of", "on", "or", "our", "page", "pages", "saw", "she", "site",
    "sites", "some", "that", "the", "their", "them", "there", "these", "they", "this", "those", "to", "was", "we", "website", "were",
    "what", "when", "where", "which", "who", "with", "you", "your",
];

#[derive(Debug, Clone)]
pub struct QueryPlan {
    pub terms: Vec<String>,
    pub fts_or: String,
    pub since: Option<f64>,
    pub until: Option<f64>,
}

pub fn parse_query(raw: &str, current_ts: f64) -> QueryPlan {
    let mut lower = format!(" {} ", raw.to_lowercase().replace(|c: char| !c.is_alphanumeric(), " "));
    let mut since = None;
    let mut until = None;
    for (phrase, days) in [
        ("yesterday", 2),
        ("today", 1),
        ("last week", 14),
        ("past week", 14),
        ("this week", 7),
        ("last month", 45),
        ("past month", 45),
        ("this month", 31),
    ] {
        if lower.contains(&format!(" {phrase} ")) {
            lower = lower.replace(phrase, " ");
            since = Some(current_ts - (days * 86400) as f64);
            until = (phrase == "yesterday").then_some(current_ts - 43200.);
            break;
        }
    }
    let mut seen = HashSet::new();
    let mut terms = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty() && seen.insert(*w)).take(64).collect::<Vec<_>>();
    let useful = |s: &&str| s.len() >= 2 && !STOP_WORDS.contains(s);
    if terms.iter().any(useful) {
        terms.retain(useful);
    }
    let terms_owned: Vec<String> = terms.iter().map(|s| (*s).to_string()).collect();
    let fts_or = terms.into_iter().map(|w| format!("\"{w}\"")).collect::<Vec<_>>().join(" OR ");
    QueryPlan { terms: terms_owned, fts_or, since, until }
}

/// Build tiered FTS5 expressions so common-word multi-term queries never scan tens of thousands
/// of single-term posting list entries unless needed. Each entry is `(fts_expr, stop_if_non_empty)`.
pub(crate) fn fts_tiers(db: &Connection, terms: &[String], full_or: &str) -> Result<Vec<(String, bool)>, Fault> {
    if terms.len() <= 1 {
        return Ok(vec![(full_or.to_string(), false)]);
    }
    // Check whether each term has >200 docs (fast: FTS5 stops at row 201 without bm25 or docsize lookups).
    let mut rare = Vec::new();
    let mut common = Vec::new();
    let mut probe = db.prepare_cached("SELECT 1 FROM search_fts WHERE search_fts MATCH ? LIMIT 1 OFFSET 200")?;
    for t in terms {
        let q = format!("\"{t}\"");
        if probe.query_row([&q], |_| Ok(())).optional()?.is_some() {
            common.push(q);
        } else {
            rare.push(q);
        }
    }
    // If every term is rare (<= 200 docs each), a single exact OR scan is already tiny (<1 ms).
    if common.is_empty() {
        return Ok(vec![(full_or.to_string(), false)]);
    }
    let mut tiers = Vec::with_capacity(4);
    // Tier 1: all-terms AND, plus any rare terms (high IDF terms win decisively over single common terms).
    let all_and = terms.iter().map(|t| format!("\"{t}\"")).collect::<Vec<_>>().join(" ");
    let tier1 = if rare.is_empty() { format!("({all_and})") } else { format!("({all_and}) OR {}", rare.join(" OR ")) };
    // If rare terms already matched and there are no common-term pairs to combine, stop after Tier 1.
    tiers.push((tier1, !rare.is_empty() && common.len() < 2));

    // Tier 2a: 3-of-k intersections of common terms (tiny posting intersections, strictly higher BM25 than 2-of-k).
    if common.len() >= 3 {
        let cap = common.len().min(5);
        let mut parts = rare.clone();
        for i in 0..cap {
            for j in (i + 1)..cap {
                for k in (j + 1)..cap {
                    parts.push(format!("({} {} {})", common[i], common[j], common[k]));
                }
            }
        }
        tiers.push((parts.join(" OR "), false));
    }

    // Tier 2b: pairwise ANDs of common terms (up to 6 common terms -> <= 15 pairs) + rare terms.
    // Stop if we found any multi-term or rare-term match rather than padding with noisy 1-term common matches.
    if common.len() >= 2 && terms.len() >= 3 {
        let cap = common.len().min(6);
        let mut parts = rare.clone();
        for i in 0..cap {
            for j in (i + 1)..cap {
                parts.push(format!("({} {})", common[i], common[j]));
            }
        }
        tiers.push((parts.join(" OR "), true));
    }

    // Tier 3: full OR fallback only if earlier tiers found nothing (or had < limit with no stop-on-hit).
    tiers.push((full_or.to_string(), false));
    Ok(tiers)
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct SearchArg {
    pub query: String,
    pub kinds: Option<Vec<String>>,
    pub only: Option<String>,
    pub project: Option<String>,
    pub site: Option<String>,
    pub domain: Option<String>,
    pub since: Option<f64>,
    pub until: Option<f64>,
    pub limit: Option<u32>,
    pub wrap: Option<bool>,
    /// The last word may be the beginning of one: he is still typing.
    pub prefix: bool,
    pub agent: Option<String>,
    /// Only pages he pinned.
    pub pinned: bool,
}

pub fn search_op(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    search_op_named(ws, caller, arg, "memory.search")
}

struct DocRow {
    doc_id: i64,
    kind: String,
    id: String,
    url: String,
    title: String,
    snippet: String,
    project: Option<String>,
    site: Option<String>,
    trust: String,
    ts: f64,
    score: f64,
}

fn run_unfiltered_fts(db: &Connection, expr: &str, cap: usize, now_ts: f64) -> Result<Vec<DocRow>, Fault> {
    let mut fts = db.prepare_cached("SELECT rowid, -bm25(search_fts, 10, 5, 1) FROM search_fts(?) ORDER BY 2 DESC, rowid DESC LIMIT ?")?;
    let candidates: Vec<(i64, f64)> =
        fts.query_map(params![expr, cap as i64], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?)))?.collect::<Result<_, _>>()?;
    if candidates.is_empty() {
        return Ok(vec![]);
    }
    let mut fetch =
        db.prepare_cached("SELECT doc_id, kind, ref_id, url, title, snippet, project, site, trust, ts FROM search_doc WHERE doc_id = ?")?;
    let mut out = Vec::with_capacity(candidates.len());
    for (doc_id, bm25) in candidates {
        if let Some(mut row) = fetch
            .query_row([doc_id], |r| {
                Ok(DocRow {
                    doc_id: r.get(0)?,
                    kind: r.get(1)?,
                    id: r.get(2)?,
                    url: r.get(3)?,
                    title: r.get(4)?,
                    snippet: r.get(5)?,
                    project: r.get(6)?,
                    site: r.get(7)?,
                    trust: r.get(8)?,
                    ts: r.get(9)?,
                    score: 0.0,
                })
            })
            .optional()?
        {
            let age = (now_ts - row.ts).max(0.0);
            row.score = bm25 * (1.0 + 0.1 / (1.0 + age / 1_209_600.0));
            out.push(row);
        }
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
fn run_filtered_query(
    db: &Connection,
    expr: &str,
    project: Option<&str>,
    since: Option<f64>,
    until: Option<f64>,
    site: Option<&str>,
    kinds_json: Option<&str>,
    limit: u32,
    model: bool,
    allow_facts: bool,
    allow_project: Option<&str>,
    pinned: bool,
) -> Result<Vec<DocRow>, Fault> {
    let (source, rank, order) = if expr.is_empty() {
        ("search_doc", "0.0", "")
    } else {
        ("search_fts(?1) JOIN search_doc ON doc_id=search_fts.rowid", "-bm25(search_fts,10,5,1)", "relevance DESC,")
    };
    let score = format!("{rank}*(1+0.1/(1+max(0,unixepoch()-ts)/1209600.0))");
    let sql = format!(
        "SELECT doc_id,kind,ref_id,search_doc.url,search_doc.title,snippet,project,site,trust,ts,{score} AS relevance
        FROM {source} WHERE (?2 IS NULL OR project=?2) AND (?3 IS NULL OR ts>=?3) AND (?4 IS NULL OR ts<=?4)
        AND (?5 IS NULL OR site=?5 OR substr(site,-length(?5)-1)='.'||?5)
        AND (?6 IS NULL OR kind IN (SELECT value FROM json_each(?6)))
        AND (NOT ?11 OR doc_id IN (SELECT doc_id FROM history_extra WHERE pinned))
        AND (NOT ?8 OR (
            (kind='memory' AND ((project IS NULL AND ?9) OR (?10 IS NOT NULL AND project=?10)))
            OR (kind!='memory' AND (project IS NULL OR (?10 IS NOT NULL AND project=?10))
                AND (kind!='ask' OR ref_id NOT IN (SELECT id FROM ask WHERE json_extract(body,'$.kind') IN ('secret','sign-in'))))
        ))
        ORDER BY {order} ts DESC, doc_id DESC LIMIT ?7"
    );
    let mut stmt = db.prepare_cached(&sql)?;
    let rows = stmt
        .query_map(params![expr, project, since, until, site, kinds_json, limit, model, allow_facts, allow_project, pinned], |r| {
            Ok(DocRow {
                doc_id: r.get(0)?,
                kind: r.get(1)?,
                id: r.get(2)?,
                url: r.get(3)?,
                title: r.get(4)?,
                snippet: r.get(5)?,
                project: r.get(6)?,
                site: r.get(7)?,
                trust: r.get(8)?,
                ts: r.get(9)?,
                score: r.get(10)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn search_op_named(ws: &Arc<Workspace>, caller: Caller, arg: Value, op_name: &str) -> Reply {
    let a: SearchArg = args(arg)?;

    let mut kinds = a.kinds.unwrap_or_default();
    if let Some(only) = a.only {
        if only == "chats" {
            kinds.extend(["task".into(), "message".into(), "ask".into()]);
        } else {
            kinds.push(only);
        }
    }
    if kinds.is_empty() || kinds.iter().any(|k| k == "memory") {
        sync_from_disk(ws)?;
    }
    let site = a.site.or(a.domain).map(|s| clean_domain(&s).ok_or("Give a site name.")).transpose()?;
    let t = Instant::now();
    let now_ts = now();
    let mut plan = parse_query(&a.query, now_ts);
    if a.prefix && !plan.fts_or.is_empty() {
        plan.fts_or.push('*')
    }
    let since = a.since.or(plan.since);
    let until = a.until.or(plan.until);
    let model = caller == Caller::Agent;
    let limit = a.limit.unwrap_or(20).clamp(1, 200);
    // Keep scope checks for agents serialized with edits. Panel searches can run beside the writer,
    // but ranking and fetching the rows must see the same version.
    let mut reader = if model { ws.store.read() } else { ws.store.search() };
    let db = reader.transaction()?;
    let agent_scope = if model { Some(scopes::resolve(&db, a.agent.as_deref())?) } else { None };
    let want_tabs = !a.pinned
        && a.project.is_none()
        && (kinds.is_empty() || kinds.iter().any(|k| k == "tab"))
        && agent_scope.as_ref().is_none_or(|s| s.history);
    let want_groups = !a.pinned
        && a.project.is_none()
        && (kinds.is_empty() || kinds.iter().any(|k| k == "tab_group"))
        && agent_scope.as_ref().is_none_or(|s| s.history);

    if let Some(scope) = &agent_scope {
        let allowed = scope.allowed_kinds();
        if kinds.is_empty() {
            kinds = allowed.into_iter().map(String::from).collect();
        } else {
            kinds.retain(|k| allowed.contains(&k.as_str()));
        }
        if kinds.is_empty() && !want_tabs && !want_groups {
            let agent_name = scope.agent.clone();
            drop(db);
            drop(reader);
            scopes::log_query(ws, &agent_name, op_name, &a.query, &[], true);
            return Ok(json!({"query":a.query,"ms":t.elapsed().as_secs_f64()*1000.0,"hits":[]}));
        }
    }

    let need_wrap = model || a.wrap.unwrap_or(false);
    let rules = if need_wrap { Some(super::privacy::load_rules(&db)?) } else { None };
    let db_only_live = !kinds.is_empty() && kinds.iter().all(|k| matches!(k.as_str(), "tab" | "tab_group"));

    let mut ranked: Vec<(f64, f64, i64, String, Value)> = Vec::new();
    if want_tabs || want_groups {
        for lh in tabs::search_live(
            &plan.terms,
            want_tabs,
            want_groups,
            site.as_deref(),
            since,
            until,
            model,
            a.wrap.unwrap_or(false),
            rules.as_ref(),
            false,
        ) {
            ranked.push((lh.score, lh.ts, 0, lh.id, lh.value));
        }
    }

    if !db_only_live {
        let unfiltered =
            !model && !a.pinned && kinds.is_empty() && a.project.is_none() && site.is_none() && since.is_none() && until.is_none();
        let kinds_json = (!kinds.is_empty()).then(|| json!(kinds).to_string());
        let allow_facts = agent_scope.as_ref().is_some_and(|s| s.facts);
        let allow_project = agent_scope.as_ref().and_then(|s| s.project.as_deref());
        let cap = (limit as usize * 3).clamp(64, 256);

        let rows = if plan.fts_or.is_empty() {
            run_filtered_query(
                &db,
                "",
                a.project.as_deref(),
                since,
                until,
                site.as_deref(),
                kinds_json.as_deref(),
                limit,
                model,
                allow_facts,
                allow_project,
                a.pinned,
            )?
        } else {
            let tiers = fts_tiers(&db, &plan.terms, &plan.fts_or)?;
            let mut merged: HashMap<i64, DocRow> = HashMap::new();
            for (expr, stop_if_hit) in tiers {
                let batch = if unfiltered {
                    run_unfiltered_fts(&db, &expr, cap, now_ts)?
                } else {
                    run_filtered_query(
                        &db,
                        &expr,
                        a.project.as_deref(),
                        since,
                        until,
                        site.as_deref(),
                        kinds_json.as_deref(),
                        limit,
                        model,
                        allow_facts,
                        allow_project,
                        a.pinned,
                    )?
                };
                for row in batch {
                    merged
                        .entry(row.doc_id)
                        .and_modify(|e| {
                            if row.score > e.score {
                                e.score = row.score;
                            }
                        })
                        .or_insert(row);
                }
                if merged.len() >= limit as usize || (stop_if_hit && !merged.is_empty()) {
                    break;
                }
            }
            merged.into_values().collect()
        };

        for row in rows {
            let mut hit = json!({"doc_id":row.doc_id,"kind":row.kind,"id":row.id,"trust":row.trust,"ts":row.ts,"score":row.score});
            if !model {
                hit["project"] = json!(row.project);
                hit["site"] = json!(row.site);
                hit["url"] = json!(row.url);
                hit["title"] = json!(row.title);
                hit["snippet"] = json!(row.snippet);
            }
            if matches!(row.kind.as_str(), "task" | "message") {
                hit["task"] = json!(row.url);
            }
            if let Some(rules) = &rules {
                let Some(env) = rules.model_data(&row.url, &row.trust, &format!("{}\n{}", row.title, row.snippet)) else { continue };
                hit["envelope"] = json!(env);
            }
            ranked.push((row.score, row.ts, row.doc_id, row.id, hit));
        }
    }
    drop(db);
    drop(reader);

    if !plan.fts_or.is_empty() {
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| b.1.total_cmp(&a.1)).then_with(|| b.2.cmp(&a.2)));
    } else {
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| b.2.cmp(&a.2)));
    }
    let mut hits = vec![];
    let mut hit_ids = vec![];
    let mut remaining = 850_000usize;
    for (_, _, _, id, hit) in ranked.into_iter().take(limit as usize) {
        let Some(left) = remaining.checked_sub(hit.to_string().len()) else { break };
        remaining = left;
        hit_ids.push(id);
        hits.push(hit);
    }
    if let Some(scope) = agent_scope {
        scopes::log_query(ws, &scope.agent, op_name, &a.query, &hit_ids, true);
    }
    Ok(json!({"query":a.query,"ms":t.elapsed().as_secs_f64()*1000.0,"hits":hits}))
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct PickArg {
    query: String,
    project: Option<String>,
    limit: Option<u32>,
}

/// Fast `@`-box picker for pages, notes, and facts with exact char/token sizes (MEM-14).
pub fn pick_op(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the panel can use memory.pick."));
    }
    let a: PickArg = args(arg)?;
    sync_from_disk(ws)?;
    let t = Instant::now();
    let now_ts = now();
    let limit = a.limit.unwrap_or(20).clamp(1, 50) as usize;

    let mut seen = HashSet::new();
    let terms: Vec<String> = a
        .query
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty() && seen.insert(*w))
        .take(16)
        .map(String::from)
        .collect();

    let mut ranked: Vec<(f64, f64, Value)> = Vec::new();
    if a.project.is_none() {
        for item in tabs::pick_live(&terms, limit) {
            let ts = item["ts"].as_f64().unwrap_or(now_ts);
            let boost = if item["kind"] == "tab" { 20.0 } else { 15.0 };
            ranked.push((boost, ts, item));
        }
    }

    let db = ws.store.read();
    let hydrate_sql = "SELECT d.doc_id, d.kind, d.ref_id, d.url, d.title, d.project, d.site, d.ts,
            CASE d.kind
                WHEN 'snapshot' THEN coalesce(s.body_len, length(d.title) + length(d.url))
                WHEN 'bookmark' THEN coalesce(s.body_len, length(d.title) + length(d.url))
                WHEN 'note' THEN coalesce(n.size, length(d.snippet))
                WHEN 'memory' THEN coalesce(length(f.title) + length(f.body), length(d.snippet))
                ELSE length(d.title) + length(d.url)
            END AS chars
         FROM search_doc d
         LEFT JOIN history_snapshot s ON s.doc_id = d.doc_id
         LEFT JOIN note_file n ON n.doc_id = d.doc_id
         LEFT JOIN memory_fact f ON f.doc_id = d.doc_id
         WHERE d.doc_id = ?1 AND d.kind IN ('memory', 'note', 'snapshot', 'bookmark', 'history')
           AND (?2 IS NULL OR d.project IS NULL OR d.project = ?2)";

    if terms.is_empty() {
        let mut stmt = db.prepare_cached(
            "SELECT doc_id FROM search_doc
             WHERE kind IN ('memory', 'note', 'snapshot', 'bookmark', 'history')
               AND (?1 IS NULL OR project IS NULL OR project = ?1)
             ORDER BY ts DESC, doc_id DESC LIMIT ?",
        )?;
        let ids: Vec<i64> = stmt.query_map(params![a.project, (limit * 2) as i64], |r| r.get(0))?.collect::<Result<_, _>>()?;
        let mut fetch = db.prepare_cached(hydrate_sql)?;
        for doc_id in ids {
            if let Some((ts, val)) = fetch
                .query_row(params![doc_id, a.project], |r| {
                    let kind: String = r.get(1)?;
                    let chars = r.get::<_, i64>(8)?.max(0) as usize;
                    let tokens = chars.div_ceil(4).max(usize::from(chars > 0));
                    let url: String = r.get(3)?;
                    let title: String = r.get(4)?;
                    let ts: f64 = r.get(7)?;
                    Ok((
                        ts,
                        json!({
                            "kind": kind,
                            "id": r.get::<_, String>(2)?,
                            "title": title,
                            "subtitle": url,
                            "url": url,
                            "project": r.get::<_, Option<String>>(5)?,
                            "site": r.get::<_, Option<String>>(6)?,
                            "chars": chars,
                            "tokens": tokens,
                            "ts": ts,
                        }),
                    ))
                })
                .optional()?
            {
                ranked.push((1.0, ts, val));
            }
        }
    } else {
        // Prefix-match the last token so typing `@pri` autocompletes `pricing`.
        let last_idx = terms.len() - 1;
        let parts: Vec<String> = terms
            .iter()
            .enumerate()
            .map(|(i, w)| if i == last_idx && w.len() >= 2 { format!("\"{w}\"*") } else { format!("\"{w}\"") })
            .collect();
        let and_expr = parts.join(" ");
        let cap = (limit * 3).clamp(40, 120) as i64;

        let mut fts =
            db.prepare_cached("SELECT rowid, -bm25(search_fts, 10, 5, 1) FROM search_fts(?) ORDER BY 2 DESC, rowid DESC LIMIT ?")?;
        let mut candidates: Vec<(i64, f64)> =
            fts.query_map(params![and_expr, cap], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?)))?.collect::<Result<_, _>>()?;

        if candidates.len() < limit && terms.len() >= 2 {
            let or_expr = parts.join(" OR ");
            let mut seen_ids: HashSet<i64> = candidates.iter().map(|(id, _)| *id).collect();
            let extra: Vec<(i64, f64)> =
                fts.query_map(params![or_expr, cap], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?)))?.collect::<Result<_, _>>()?;
            for (id, sc) in extra {
                if seen_ids.insert(id) {
                    candidates.push((id, sc));
                }
            }
        }

        let mut fetch = db.prepare_cached(hydrate_sql)?;
        for (doc_id, bm25) in candidates {
            if let Some((kind, ts, val)) = fetch
                .query_row(params![doc_id, a.project], |r| {
                    let kind: String = r.get(1)?;
                    let chars = r.get::<_, i64>(8)?.max(0) as usize;
                    let tokens = chars.div_ceil(4).max(usize::from(chars > 0));
                    let url: String = r.get(3)?;
                    let title: String = r.get(4)?;
                    let ts: f64 = r.get(7)?;
                    Ok((
                        kind.clone(),
                        ts,
                        json!({
                            "kind": kind,
                            "id": r.get::<_, String>(2)?,
                            "title": title,
                            "subtitle": url,
                            "url": url,
                            "project": r.get::<_, Option<String>>(5)?,
                            "site": r.get::<_, Option<String>>(6)?,
                            "chars": chars,
                            "tokens": tokens,
                            "ts": ts,
                        }),
                    ))
                })
                .optional()?
            {
                let age = (now_ts - ts).max(0.0);
                let kind_boost = match kind.as_str() {
                    "memory" | "note" => 1.15,
                    "snapshot" | "bookmark" => 1.05,
                    _ => 1.0,
                };
                let sc = bm25 * kind_boost * (1.0 + 0.1 / (1.0 + age / 1_209_600.0));
                ranked.push((sc, ts, val));
            }
        }
    }
    drop(db);

    if terms.is_empty() {
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    } else {
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| b.1.total_cmp(&a.1)));
    }
    let items: Vec<Value> = ranked.into_iter().take(limit).map(|(_, _, v)| v).collect();
    Ok(json!({"query": a.query, "ms": t.elapsed().as_secs_f64() * 1000.0, "items": items}))
}
