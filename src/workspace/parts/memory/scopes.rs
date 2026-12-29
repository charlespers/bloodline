//! Per-agent read scopes and 30-day query audit log (MEM-13).
use crate::jobs::now;
use crate::workspace::{Caller, Fault, Reply, Workspace, args};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, OnceLock, RwLock};

pub const AUDIT_DAYS: f64 = 30.0;

#[derive(Clone, Default)]
struct LiveAgent {
    client: Option<String>,
    folder: String,
}

static LIVE: OnceLock<RwLock<HashMap<String, LiveAgent>>> = OnceLock::new();

fn live_map() -> &'static RwLock<HashMap<String, LiveAgent>> {
    LIVE.get_or_init(|| RwLock::new(HashMap::new()))
}

pub fn remember(thread: &str, client: Option<&str>, folder: &str) {
    if thread.is_empty() {
        return;
    }
    let mut map = live_map().write().unwrap();
    if map.len() > 4096 {
        map.clear();
    }
    let entry = map.entry(thread.to_string()).or_default();
    if let Some(c) = client.filter(|s| !s.is_empty()) {
        entry.client = Some(c.to_string());
    }
    if !folder.is_empty() {
        entry.folder = folder.to_string();
    }
}

#[derive(Clone, Debug)]
pub struct AgentScope {
    pub agent: String,
    pub facts: bool,
    pub project: Option<String>,
    pub notes: bool,
    pub history: bool,
    pub chats: bool,
}

impl AgentScope {
    pub fn allowed_kinds(&self) -> Vec<&'static str> {
        let mut kinds = Vec::new();
        if self.facts || self.project.is_some() {
            kinds.push("memory");
        }
        if self.notes {
            kinds.push("note");
        }
        if self.history {
            kinds.extend(["history", "bookmark", "snapshot"]);
        }
        if self.chats {
            kinds.extend(["task", "message", "ask"]);
        }
        kinds
    }
}

fn match_project_folder(db: &Connection, folder: &str) -> Result<Option<String>, Fault> {
    if folder.is_empty() {
        return Ok(None);
    }
    let target = Path::new(folder);
    let canon = target.canonicalize().ok();
    let mut best: Option<(usize, String)> = None;
    let mut stmt = db.prepare_cached("SELECT id, folder FROM project WHERE NOT archived AND folder IS NOT NULL AND folder != ''")?;
    for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (id, pfolder) = row?;
        let p = Path::new(&pfolder);
        let matched = target.starts_with(p)
            || canon.as_ref().is_some_and(|c| {
                let pc = p.canonicalize().ok();
                pc.as_deref().is_some_and(|pc| c.starts_with(pc))
            });
        if matched {
            let len = pfolder.len();
            if best.as_ref().is_none_or(|(b, _)| len > *b) {
                best = Some((len, id));
            }
        }
    }
    Ok(best.map(|(_, id)| id))
}

fn resolve_project_id(db: &Connection, raw: &str) -> Result<Option<String>, Fault> {
    if raw.is_empty() || raw.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    let found = db
        .prepare_cached("SELECT id FROM project WHERE id = ?1 OR name = ?1 ORDER BY id = ?1 DESC, id LIMIT 1")?
        .query_row([raw], |r| r.get::<_, String>(0))
        .optional()?;
    Ok(Some(found.unwrap_or_else(|| raw.to_string())))
}

pub fn resolve(db: &Connection, agent: Option<&str>) -> Result<AgentScope, Fault> {
    let thread = agent.unwrap_or("").trim();
    let live = if thread.is_empty() { None } else { live_map().read().unwrap().get(thread).cloned() };

    let known: Option<(String, String)> = if thread.is_empty() {
        None
    } else {
        db.prepare_cached(
            "SELECT id, folder FROM agent WHERE id = ?1 OR substr(id, instr(id, ':') + 1) = ?1 ORDER BY changed DESC LIMIT 1",
        )?
        .query_row([thread], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .optional()?
    };

    let folder = known
        .as_ref()
        .map(|(_, f)| f.as_str())
        .filter(|f| !f.is_empty())
        .or_else(|| live.as_ref().map(|l| l.folder.as_str()).filter(|f| !f.is_empty()))
        .unwrap_or("");

    let mut candidates = Vec::new();
    let mut push = |s: String| {
        if !s.is_empty() && !candidates.contains(&s) {
            candidates.push(s);
        }
    };
    if !thread.is_empty() {
        push(thread.to_string());
    }
    if let Some((id, _)) = &known {
        push(id.clone());
    }
    if !thread.is_empty() {
        push(format!("thread:{thread}"));
    }
    if let Some(client) = live.as_ref().and_then(|l| l.client.as_deref()) {
        push(client.to_string());
        if let Some((prefix, _)) = client.split_once('-') {
            push(prefix.to_string());
        }
    }
    if let Some((id, _)) = &known
        && let Some((vendor, _)) = id.split_once(':')
    {
        push(vendor.to_string());
    }
    push("*".to_string());

    let mut rule: Option<(bool, Option<String>, bool, bool, bool)> = None;
    let mut stmt = db.prepare_cached("SELECT facts, project, notes, history, chats FROM memory_agent_scope WHERE agent = ?")?;
    for key in &candidates {
        if let Some(r) = stmt
            .query_row([key], |r| {
                Ok((
                    r.get::<_, i64>(0)? != 0,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, i64>(2)? != 0,
                    r.get::<_, i64>(3)? != 0,
                    r.get::<_, i64>(4)? != 0,
                ))
            })
            .optional()?
        {
            rule = Some(r);
            break;
        }
    }

    let (facts, project_rule, notes, history, chats) = rule.unwrap_or((true, None, false, false, false));
    let project = match project_rule.as_deref() {
        None => match_project_folder(db, folder)?,
        Some(p) => resolve_project_id(db, p)?,
    };

    let display = known
        .map(|(id, _)| id)
        .or_else(|| live.and_then(|l| l.client).map(|c| if thread.is_empty() { c } else { format!("{c}:{thread}") }))
        .or_else(|| (!thread.is_empty()).then(|| thread.to_string()))
        .unwrap_or_else(|| "unknown".into());

    Ok(AgentScope { agent: display, facts, project, notes, history, chats })
}

pub fn prune_audit(db: &Connection) -> Result<(), Fault> {
    let cutoff = now() - AUDIT_DAYS * 86400.0;
    db.execute("DELETE FROM memory_audit WHERE at < ?", [cutoff])?;
    Ok(())
}

pub fn log_query(ws: &Workspace, agent: &str, op: &str, query: &str, hits: &[String], allowed: bool) {
    let cutoff = now() - AUDIT_DAYS * 86400.0;
    let q: String = query.chars().take(500).collect();
    let hits_json = json!(hits).to_string();
    let db = ws.store.read();
    let _ = db.execute("DELETE FROM memory_audit WHERE at < ?", [cutoff]);
    let _ = db.execute(
        "INSERT INTO memory_audit (at, agent, op, query, hits, allowed) VALUES (?, ?, ?, ?, ?, ?)",
        params![now(), agent, op, q, hits_json, i64::from(allowed)],
    );
}

pub fn list(ws: &Arc<Workspace>, caller: Caller, _: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can view agent memory scopes."));
    }
    let db = ws.store.read();
    let mut stmt = db.prepare("SELECT agent, facts, project, notes, history, chats, updated FROM memory_agent_scope ORDER BY agent")?;
    let rules: Vec<Value> = stmt
        .query_map([], |r| {
            Ok(json!({
                "agent": r.get::<_, String>(0)?,
                "facts": r.get::<_, i64>(1)? != 0,
                "project": r.get::<_, Option<String>>(2)?,
                "notes": r.get::<_, i64>(3)? != 0,
                "history": r.get::<_, i64>(4)? != 0,
                "chats": r.get::<_, i64>(5)? != 0,
                "updated": r.get::<_, f64>(6)?,
            }))
        })?
        .collect::<Result<_, _>>()?;
    Ok(json!({
        "default": { "facts": true, "project": "folder", "notes": false, "history": false, "chats": false },
        "rules": rules,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetScope {
    agent: String,
    facts: Option<bool>,
    #[serde(default)]
    project: Option<Value>,
    notes: Option<bool>,
    history: Option<bool>,
    chats: Option<bool>,
    #[serde(default)]
    reset: bool,
}

pub fn set(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can change agent memory scopes."));
    }
    let a: SetScope = args(arg)?;
    let agent = a.agent.trim();
    if agent.is_empty() || agent.len() > 128 || agent.chars().any(char::is_control) {
        return Err(Fault::new("arguments", "Give an agent name."));
    }
    ws.change(|tx, c| {
        if a.reset {
            tx.execute("DELETE FROM memory_agent_scope WHERE agent = ?", [agent])?;
            c.add("memory", "scope", agent, Value::Null);
            return Ok(json!({"agent": agent, "reset": true}));
        }
        let existing = tx
            .query_row("SELECT facts, project, notes, history, chats FROM memory_agent_scope WHERE agent = ?", [agent], |r| {
                Ok((
                    r.get::<_, i64>(0)? != 0,
                    r.get::<_, Option<String>>(1)?,
                    r.get::<_, i64>(2)? != 0,
                    r.get::<_, i64>(3)? != 0,
                    r.get::<_, i64>(4)? != 0,
                ))
            })
            .optional()?;
        let (mut facts, mut project, mut notes, mut history, mut chats) = existing.unwrap_or((true, None, false, false, false));
        if let Some(v) = a.facts {
            facts = v;
        }
        if let Some(v) = a.notes {
            notes = v;
        }
        if let Some(v) = a.history {
            history = v;
        }
        if let Some(v) = a.chats {
            chats = v;
        }
        if let Some(pv) = a.project {
            match pv {
                Value::Null => project = None,
                Value::String(s) => {
                    let s = s.trim();
                    if s.eq_ignore_ascii_case("auto") || s.eq_ignore_ascii_case("folder") {
                        project = None;
                    } else if s.is_empty() || s.eq_ignore_ascii_case("none") {
                        project = Some(String::new());
                    } else {
                        project = resolve_project_id(tx, s)?;
                    }
                }
                _ => return Err(Fault::new("arguments", "project must be a project id, name, \"none\", or null.")),
            }
        }
        let updated = now();
        tx.execute(
            "INSERT OR REPLACE INTO memory_agent_scope (agent, facts, project, notes, history, chats, updated)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![agent, i64::from(facts), project, i64::from(notes), i64::from(history), i64::from(chats), updated],
        )?;
        let out = json!({
            "agent": agent,
            "facts": facts,
            "project": project,
            "notes": notes,
            "history": history,
            "chats": chats,
            "updated": updated,
        });
        c.add("memory", "scope", agent, out.clone());
        Ok(out)
    })
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct AuditArg {
    agent: Option<String>,
    since: Option<f64>,
    limit: Option<u32>,
}

pub fn audit(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can read the memory audit log."));
    }
    let a: AuditArg = args(arg)?;
    let cutoff = now() - AUDIT_DAYS * 86400.0;
    let since = a.since.map_or(cutoff, |s| s.max(cutoff));
    let limit = a.limit.unwrap_or(100).clamp(1, 500);
    let db = ws.store.read();
    let mut stmt = db.prepare(
        "SELECT id, at, agent, op, query, hits, allowed FROM memory_audit
         WHERE at >= ?1 AND (?2 IS NULL OR agent = ?2)
         ORDER BY at DESC, id DESC LIMIT ?3",
    )?;
    let rows: Vec<Value> = stmt
        .query_map(params![since, a.agent, limit], |r| {
            let hits_raw: String = r.get(5)?;
            let hits: Value = serde_json::from_str(&hits_raw).unwrap_or_else(|_| json!([]));
            Ok(json!({
                "id": r.get::<_, i64>(0)?,
                "at": r.get::<_, f64>(1)?,
                "agent": r.get::<_, String>(2)?,
                "op": r.get::<_, String>(3)?,
                "query": r.get::<_, String>(4)?,
                "hits": hits,
                "allowed": r.get::<_, i64>(6)? != 0,
            }))
        })?
        .collect::<Result<_, _>>()?;
    Ok(Value::Array(rows))
}
