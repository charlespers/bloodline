//! Live open tabs and tab groups reported by the panel (MEM-15).
//! Kept strictly in memory — never written to disk or SQLite.
use super::{privacy, sanitize};
use crate::jobs::now;
use crate::workspace::{Caller, Fault, Reply, Workspace, args};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock, RwLock};

const MAX_TABS: usize = 500;
const MAX_GROUPS: usize = 100;
const MAX_TAB_TEXT: usize = 16 * 1024;

#[derive(Clone)]
pub struct LiveTab {
    pub id: i64,
    pub window_id: i64,
    pub group_id: Option<i64>,
    pub group_title: String,
    pub url: String,
    pub domain: String,
    pub title: String,
    pub text: String,
    pub snippet: String,
    pub active: bool,
    pub ts: f64,
}

#[derive(Clone)]
pub struct LiveGroup {
    pub id: i64,
    pub window_id: i64,
    pub title: String,
    pub color: String,
    pub collapsed: bool,
    pub tab_count: usize,
    pub summary: String,
    pub ts: f64,
}

#[derive(Default)]
struct TabState {
    tabs: Vec<LiveTab>,
    groups: Vec<LiveGroup>,
}

static STATE: OnceLock<RwLock<TabState>> = OnceLock::new();

fn store() -> &'static RwLock<TabState> {
    STATE.get_or_init(|| RwLock::new(TabState::default()))
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct TabInput {
    id: i64,
    window_id: i64,
    group_id: Option<i64>,
    url: String,
    title: String,
    text: String,
    active: bool,
    incognito: bool,
    ts: Option<f64>,
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct GroupInput {
    id: i64,
    window_id: i64,
    title: String,
    color: String,
    collapsed: bool,
    incognito: bool,
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct TabsArg {
    tabs: Vec<TabInput>,
    groups: Vec<GroupInput>,
}

pub fn update_op(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the browser panel can report open tabs."));
    }
    let a: TabsArg = args(arg)?;
    let rules = privacy::load_rules(&ws.store.read())?;
    let stamp = now();

    let mut private_windows = HashSet::new();
    for t in &a.tabs {
        if t.incognito {
            private_windows.insert(t.window_id);
        }
    }
    for g in &a.groups {
        if g.incognito {
            private_windows.insert(g.window_id);
        }
    }

    let mut group_titles: HashMap<i64, String> = HashMap::new();
    let mut clean_groups: Vec<GroupInput> = Vec::new();
    for g in a.groups.into_iter().take(MAX_GROUPS) {
        if g.incognito || private_windows.contains(&g.window_id) {
            continue;
        }
        let title = sanitize::sanitize_untrusted(&g.title).text;
        if rules.sensitive(&title) {
            continue;
        }
        group_titles.insert(g.id, title.clone());
        clean_groups.push(GroupInput { title, ..g });
    }

    let mut tabs = Vec::new();
    let mut group_tabs: HashMap<i64, Vec<String>> = HashMap::new();
    for t in a.tabs.into_iter().take(MAX_TABS) {
        if t.incognito || private_windows.contains(&t.window_id) {
            continue;
        }
        let raw_text = if t.text.len() > MAX_TAB_TEXT { &t.text[..t.text.floor_char_boundary(MAX_TAB_TEXT)] } else { &t.text };
        let Ok(page) = rules.page(&t.url, false, false, &[&t.title, raw_text]) else {
            continue;
        };
        let title = sanitize::sanitize_untrusted(&t.title).text;
        let text = sanitize::sanitize_untrusted(raw_text).text;
        if rules.sensitive(&title) || rules.sensitive(&text) {
            continue;
        }
        let gid = t.group_id.filter(|&id| id >= 0);
        let group_title = gid.and_then(|id| group_titles.get(&id)).cloned().unwrap_or_default();
        if let Some(id) = gid {
            group_tabs.entry(id).or_default().push(if title.is_empty() { page.url.clone() } else { title.clone() });
        }
        let snippet: String = if text.is_empty() { title.chars().take(300).collect() } else { text.chars().take(300).collect() };
        tabs.push(LiveTab {
            id: t.id,
            window_id: t.window_id,
            group_id: gid,
            group_title,
            url: page.url,
            domain: page.domain,
            title,
            text,
            snippet,
            active: t.active,
            ts: t.ts.unwrap_or(stamp),
        });
    }

    let mut groups = Vec::new();
    for g in clean_groups {
        let titles = group_tabs.remove(&g.id).unwrap_or_default();
        let tab_count = titles.len();
        let summary = if titles.is_empty() {
            "Empty tab group".to_string()
        } else {
            let preview: String = titles.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
            format!("{tab_count} tabs: {preview}")
        };
        groups.push(LiveGroup {
            id: g.id,
            window_id: g.window_id,
            title: g.title,
            color: g.color,
            collapsed: g.collapsed,
            tab_count,
            summary,
            ts: stamp,
        });
    }

    let (nt, ng) = (tabs.len(), groups.len());
    {
        let mut s = store().write().unwrap();
        s.tabs = tabs;
        s.groups = groups;
    }
    ws.hub.live("memory", json!({"tabs": nt, "groups": ng}));
    Ok(json!({"tabs": nt, "groups": ng}))
}

pub fn counts() -> (usize, usize) {
    let s = store().read().unwrap();
    (s.tabs.len(), s.groups.len())
}

pub fn evict(url: Option<&str>, domain: Option<&str>, needle: Option<&str>, all: bool) {
    let mut s = store().write().unwrap();
    if all {
        s.tabs.clear();
        s.groups.clear();
        return;
    }
    s.tabs.retain(|t| {
        if let Some(u) = url
            && t.url == u
        {
            return false;
        }
        if let Some(d) = domain
            && privacy::domain_matches(&t.domain, d)
        {
            return false;
        }
        if let Some(n) = needle
            && (t.title.to_lowercase().contains(n) || t.url.to_lowercase().contains(n) || t.text.to_lowercase().contains(n))
        {
            return false;
        }
        true
    });
    if let Some(n) = needle {
        s.groups.retain(|g| !g.title.to_lowercase().contains(n) && !g.summary.to_lowercase().contains(n));
    }
}

fn score_fields(terms: &[String], prefix: bool, title: &str, url: &str, body: &str) -> f64 {
    if terms.is_empty() {
        return 1.0;
    }
    let tl = title.to_lowercase();
    let ul = url.to_lowercase();
    let bl = body.to_lowercase();
    let mut score = 0.0;
    for term in terms {
        let mut s = 0.0;
        let hit = |hay: &str| {
            if prefix {
                hay.contains(term.as_str())
            } else {
                hay.split(|c: char| !c.is_alphanumeric()).any(|w| w == term) || hay.contains(term.as_str())
            }
        };
        if hit(&tl) {
            s += 10.0;
        }
        if hit(&ul) {
            s += 5.0;
        }
        if hit(&bl) {
            s += 1.5;
        }
        score += s;
    }
    score
}

pub struct LiveHit {
    pub score: f64,
    pub ts: f64,
    pub id: String,
    pub value: Value,
}

#[allow(clippy::too_many_arguments)]
pub fn search_live(
    terms: &[String],
    want_tabs: bool,
    want_groups: bool,
    site: Option<&str>,
    since: Option<f64>,
    until: Option<f64>,
    model: bool,
    wrap: bool,
    rules: Option<&privacy::Rules>,
    prefix: bool,
) -> Vec<LiveHit> {
    if !want_tabs && !want_groups {
        return vec![];
    }
    let s = store().read().unwrap();
    let mut out = Vec::new();
    if want_tabs {
        for t in &s.tabs {
            if let Some(d) = site
                && !privacy::domain_matches(&t.domain, d)
            {
                continue;
            }
            if since.is_some_and(|lo| t.ts < lo) || until.is_some_and(|hi| t.ts > hi) {
                continue;
            }
            let sc = score_fields(terms, prefix, &t.title, &format!("{} {}", t.url, t.group_title), &t.text);
            if sc <= 0.0 {
                continue;
            }
            let sc = sc * if t.active { 1.15 } else { 1.05 };
            let id = format!("tab:{}", t.id);
            let mut hit = json!({
                "doc_id": 0,
                "kind": "tab",
                "id": id,
                "trust": "untrusted_web",
                "ts": t.ts,
                "score": sc,
                "tab_id": t.id,
                "window_id": t.window_id,
                "group_id": t.group_id,
                "active": t.active,
            });
            if !model {
                hit["project"] = Value::Null;
                hit["site"] = json!(t.domain);
                hit["url"] = json!(t.url);
                hit["title"] = json!(t.title);
                hit["snippet"] = json!(t.snippet);
                if !t.group_title.is_empty() {
                    hit["group_title"] = json!(t.group_title);
                }
            }
            if model || wrap {
                let Some(r) = rules else { continue };
                let Some(env) = r.model_data(&t.url, "untrusted_web", &format!("{}\n{}", t.title, t.snippet)) else {
                    continue;
                };
                hit["envelope"] = json!(env);
            }
            out.push(LiveHit { score: sc, ts: t.ts, id, value: hit });
        }
    }
    if want_groups && site.is_none() {
        for g in &s.groups {
            if since.is_some_and(|lo| g.ts < lo) || until.is_some_and(|hi| g.ts > hi) {
                continue;
            }
            let sc = score_fields(terms, prefix, &g.title, "", &g.summary);
            if sc <= 0.0 {
                continue;
            }
            let id = format!("group:{}", g.id);
            let mut hit = json!({
                "doc_id": 0,
                "kind": "tab_group",
                "id": id,
                "trust": "user_authored",
                "ts": g.ts,
                "score": sc,
                "group_id": g.id,
                "window_id": g.window_id,
                "color": g.color,
                "collapsed": g.collapsed,
                "tab_count": g.tab_count,
            });
            if !model {
                hit["project"] = Value::Null;
                hit["site"] = Value::Null;
                hit["url"] = json!("");
                hit["title"] = json!(g.title);
                hit["snippet"] = json!(g.summary);
            }
            if model || wrap {
                let Some(r) = rules else { continue };
                let Some(env) = r.model_data(&id, "user_authored", &format!("{}\n{}", g.title, g.summary)) else {
                    continue;
                };
                hit["envelope"] = json!(env);
            }
            out.push(LiveHit { score: sc, ts: g.ts, id, value: hit });
        }
    }
    out
}

pub fn pick_live(terms: &[String], limit: usize) -> Vec<Value> {
    let s = store().read().unwrap();
    let mut items = Vec::new();
    for t in &s.tabs {
        let sc = score_fields(terms, true, &t.title, &format!("{} {}", t.url, t.group_title), &t.text);
        if sc <= 0.0 {
            continue;
        }
        let chars = if t.text.is_empty() { t.title.len() + t.url.len() } else { t.text.len() };
        let tokens = chars.div_ceil(4).max(usize::from(chars > 0));
        items.push((
            sc * if t.active { 1.15 } else { 1.05 },
            t.ts,
            json!({
                "kind": "tab",
                "id": format!("tab:{}", t.id),
                "tab_id": t.id,
                "window_id": t.window_id,
                "group_id": t.group_id,
                "title": t.title,
                "subtitle": t.url,
                "url": t.url,
                "site": t.domain,
                "chars": chars,
                "tokens": tokens,
                "ts": t.ts,
            }),
        ));
    }
    for g in &s.groups {
        let sc = score_fields(terms, true, &g.title, "", &g.summary);
        if sc <= 0.0 {
            continue;
        }
        let chars: usize = s
            .tabs
            .iter()
            .filter(|t| t.group_id == Some(g.id))
            .map(|t| if t.text.is_empty() { t.title.len() + t.url.len() } else { t.text.len() })
            .sum();
        let chars = chars.max(g.title.len() + g.summary.len());
        let tokens = chars.div_ceil(4).max(usize::from(chars > 0));
        items.push((
            sc,
            g.ts,
            json!({
                "kind": "tab_group",
                "id": format!("group:{}", g.id),
                "group_id": g.id,
                "window_id": g.window_id,
                "title": g.title,
                "subtitle": g.summary,
                "tab_count": g.tab_count,
                "chars": chars,
                "tokens": tokens,
                "ts": g.ts,
            }),
        ));
    }
    items.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| b.1.total_cmp(&a.1)));
    items.into_iter().take(limit).map(|(_, _, v)| v).collect()
}
