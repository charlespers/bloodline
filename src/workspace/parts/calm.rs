//! Pages without clutter, for the pages of agents: what the panel does in his Chrome, by the same list and the same script. Here is
//! also the memory of which sites he wants as they were. It holds for both.
use crate::browser::Browser;
use crate::workspace::{Caller, Fault, Module, Op, Reply, Workspace, args};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, LazyLock, Mutex, RwLock};

pub const MODULE: Module = Module {
    name: "calm",
    migrations: &["CREATE TABLE calm (site TEXT PRIMARY KEY, what TEXT NOT NULL, at REAL NOT NULL) WITHOUT ROWID;"],
    ops: &[("calm.sync", Op::Write(sync))],
    start: |ws| {
        if let Ok(all) = load(ws) {
            *SITES.write().unwrap() = all
        }
    },
};

/// `what` is hide, no (hide, and press "no" in his Chrome; an agent only hides), ads (nothing is hidden, as the site won't go on without
/// its ads), off (as the site made it), or empty for "as everywhere". The site "" is all.
#[derive(Serialize, Deserialize, Clone)]
struct Said {
    what: String,
    at: f64,
}
type Sites = BTreeMap<String, Said>;
static SITES: RwLock<Sites> = RwLock::new(BTreeMap::new());

fn load(ws: &Workspace) -> Result<Sites, Fault> {
    let db = ws.store.read();
    let mut all = db.prepare("SELECT site,what,at FROM calm")?;
    Ok(all.query_map([], |r| Ok((r.get(0)?, Said { what: r.get(1)?, at: r.get(2)? })))?.collect::<Result<_, _>>()?)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sync {
    #[serde(default)]
    sites: Sites,
}
/// Takes what is newer, and answers with all of it. What was said last holds, wherever he said it.
fn sync(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user says how pages look."));
    }
    let given: Sync = args(arg)?;
    let plain = |s: &str| s.len() < 254 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-._[]:".contains(&b));
    if given.sites.iter().any(|(s, v)| !plain(s) || !["", "hide", "no", "ads", "off"].contains(&v.what.as_str()) || !v.at.is_finite()) {
        return Err(Fault::new("arguments", "Give sites such as example.com, each with hide, no, ads, off or nothing."));
    }
    let now = crate::jobs::now();
    ws.change(|tx, _| {
        // A Chrome that was away still has the sites he had forgotten since.
        let forgot: Option<f64> = tx.query_row("SELECT max(at) FROM history_forgot", [], |r| r.get(0))?;
        for (site, v) in &given.sites {
            let old = !site.is_empty() && forgot.is_some_and(|at| v.at <= at);
            if old && !tx.prepare_cached("SELECT 1 FROM calm WHERE site=?")?.exists([site])? {
                continue;
            }
            tx.execute(
                "INSERT INTO calm VALUES (?1,?2,?3) ON CONFLICT(site) DO UPDATE SET what=?2,at=?3 WHERE at<?3",
                rusqlite::params![site, v.what, v.at.min(now)],
            )?;
        }
        Ok(())
    })?;
    let all = load(ws)?;
    *SITES.write().unwrap() = all.clone();
    Ok(json!({ "sites": all }))
}

/// When he has something forgotten. What holds for all sites names none, and stays.
pub fn forget(tx: &Connection, which: impl Fn(&str, f64) -> bool) -> Result<Vec<(String, String)>, Fault> {
    let all = tx
        .prepare("SELECT site,at FROM calm WHERE site<>''")?
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    let gone: Vec<_> = all.into_iter().filter(|(site, at)| which(site, *at)).map(|(site, _)| (site.clone(), site)).collect();
    for (site, _) in &gone {
        tx.execute("DELETE FROM calm WHERE site=?", [site])?;
    }
    Ok(gone)
}
/// Agents go by what is in the store now.
pub fn again(ws: &Workspace) -> Result<(), Fault> {
    let all = load(ws)?;
    *SITES.write().unwrap() = all;
    Ok(())
}

/// What he or an agent builds: a banner there is the work, not in its way.
const LOCAL: [&str; 7] = ["localhost", "127.0.0.1", "[::1]", "0.0.0.0", "local", "test", "internal"];
/// The entry for the name itself or the nearest one above it counts.
fn quiet(host: &str) -> bool {
    let sites = SITES.read().unwrap();
    let said = names(host).find_map(|n| sites.get(n).filter(|v| !v.what.is_empty()));
    let local = names(host).any(|n| LOCAL.contains(&n));
    said.or_else(|| sites.get("").filter(|v| !v.what.is_empty() && !local)).map_or(!local, |v| !matches!(v.what.as_str(), "off" | "ads"))
}
/// a.b.c, b.c, c
fn names(host: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(host).filter(|h| !h.is_empty()), |h| h.split_once('.').map(|(_, rest)| rest))
}

/// The page each tab shows, by its frame and its session: the address of its site.
pub type Tops = Mutex<HashMap<String, (String, String)>>;
pub fn went(tops: &Tops, session: &str, frame: &Value) {
    if frame["parentId"].is_null()
        && let (Some(id), Some(host)) = (frame["id"].as_str(), frame["url"].as_str().and_then(host))
    {
        let mut tops = tops.lock().unwrap();
        for key in [id, session] {
            tops.insert(key.into(), (id.into(), host.into()));
        }
    }
}
pub fn left(tops: &Tops, session: &str) {
    let mut tops = tops.lock().unwrap();
    if let Some((frame, _)) = tops.remove(session) {
        tops.remove(&frame);
    }
}
fn host(url: &str) -> Option<&str> {
    let host = crate::session::origin(url)?.split_once("://")?.1;
    let host = if host.ends_with(']') { host } else { host.rsplit_once(':').map_or(host, |(h, _)| h) };
    Some(host.strip_prefix("www.").unwrap_or(host))
}
/// Has the script run in every page of this tab, before the page's own.
pub fn hide(b: &Browser, session: &str) {
    static SCRIPT: &str = include_str!("../../../ext/calm-page.js");
    let sites = SITES.read().unwrap();
    let all = json!(sites.iter().map(|(s, v)| (s, &v.what)).collect::<BTreeMap<_, _>>());
    // The same choice as `quiet`, made in the page: a tab goes to many sites.
    let source = format!(
        "{SCRIPT}\n;{{const all={all},host=location.hostname.replace(/^www\\./,''),names=host.split('.').map((_,i,a)=>a.slice(i).join('.'));\
         const local=names.some(n=>{local}.includes(n)),own=names.map(n=>all[n]).find(Boolean);\
         if(!/off|ads/.test(own||!local&&all['']||(local?'off':'hide')))calm({{sheets:{sheets}}})}}",
        local = json!(LOCAL),
        // In Blood 0.1.11 one sheet from a script, even an empty one, makes linear.app lose most of its page.
        sheets = b.holds
    );
    b.tell(Some(session), "Page.addScriptToEvaluateOnNewDocument", json!({ "source": source, "worldName": "bloodline" }));
}

// ---- ads and trackers
#[derive(Deserialize)]
struct Rule<'a> {
    #[serde(borrow)]
    action: Action<'a>,
    #[serde(borrow)]
    condition: Condition<'a>,
}
#[derive(Deserialize)]
struct Action<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Condition<'a> {
    #[serde(borrow)]
    url_filter: Option<&'a str>,
    /// Sorted by make.mjs.
    #[serde(borrow)]
    request_domains: Vec<&'a str>,
    #[serde(borrow)]
    initiator_domains: Vec<&'a str>,
    #[serde(borrow)]
    excluded_initiator_domains: Vec<&'a str>,
    #[serde(borrow)]
    resource_types: Vec<&'a str>,
    #[serde(borrow)]
    domain_type: Option<&'a str>,
}
static RULES: LazyLock<Vec<Rule<'static>>> = LazyLock::new(|| {
    let list = crate::setup::FILES.iter().find(|(name, _)| *name == "rules/noise.json").expect("the panel has its list").1;
    serde_json::from_slice(list).expect("the list is made by make.mjs")
});
fn party(host: &str) -> &str {
    let parts = host.rsplitn(4, '.').collect::<Vec<_>>();
    let short = parts.len() > 2 && parts[0].len() == 2 && parts[1].len() < 4;
    names(host).nth(host.matches('.').count().saturating_sub(if short { 2 } else { 1 })).unwrap_or(host)
}
/// An address against "||host/path", where * is anything and ^ is an end or a sign that parts an address.
fn fits(filter: &str, url: &str) -> bool {
    fn at(f: &[u8], u: &[u8]) -> bool {
        match f {
            [] => true,
            [b'*', f @ ..] => (0..=u.len()).any(|i| at(f, &u[i..])),
            [b'|'] => u.is_empty(),
            [b'^', rest @ ..] => match u {
                [] => rest.is_empty(),
                [c, u @ ..] => !(c.is_ascii_alphanumeric() || b"_-.%".contains(c)) && at(rest, u),
            },
            [c, f @ ..] => u.first().is_some_and(|x| x.eq_ignore_ascii_case(c)) && at(f, &u[1..]),
        }
    }
    let (filter, start) = (filter.trim_start_matches('|').as_bytes(), url.find("://").map_or(0, |i| i + 3));
    let end = url[start..].find(['/', '?']).map_or(url.len(), |i| start + i);
    let starts = std::iter::once(start).chain(url[start..end].match_indices('.').map(|(i, _)| start + i + 1));
    starts.into_iter().any(|i| at(filter, &url.as_bytes()[i..]))
}
impl Condition<'_> {
    fn meets(&self, url: &str, host: &str, page: &str, kind: &str) -> bool {
        let of = |list: &[&str], host: &str| names(host).any(|n| list.binary_search(&n).is_ok());
        let on = |list: &[&str]| names(page).any(|n| list.contains(&n));
        (self.resource_types.is_empty() || self.resource_types.contains(&kind))
            && (self.domain_type.is_none() || party(host) != party(page))
            && (self.request_domains.is_empty() || of(&self.request_domains, host))
            && (self.initiator_domains.is_empty() || on(&self.initiator_domains))
            && !on(&self.excluded_initiator_domains)
            && self.url_filter.is_none_or(|f| fits(f, url))
    }
}
/// Whether a page can do without this request. Never the page itself, and nothing on a site he wants as it was.
pub fn noise(tops: &Tops, tab: &str, p: &Value) -> bool {
    let (url, kind) = (p["request"]["url"].as_str().unwrap_or_default(), p["resourceType"].as_str().unwrap_or_default());
    let Some((frame, page)) = tops.lock().unwrap().get(tab).cloned() else { return false };
    if kind == "Document" && p["frameId"] == *frame || !quiet(&page) {
        return false;
    }
    let kind = match kind {
        "Document" => "sub_frame",
        "XHR" | "Fetch" => "xmlhttprequest",
        k => &k.to_ascii_lowercase(),
    };
    let Some(host) = host(url) else { return false };
    let any = |what| RULES.iter().any(|r| r.action.kind == what && r.condition.meets(url, host, &page, kind));
    any("block") && !any("allow")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn left_out(page: &str, kind: &str, url: &str) -> bool {
        let tops = Tops::default();
        went(&tops, "s", &json!({"id":"f","url":page}));
        noise(&tops, "s", &json!({"request":{"url":url},"resourceType":kind,"frameId":"other"}))
    }
    #[test]
    fn the_list_means_here_what_it_means_in_chrome() {
        let news = "https://www.news.example/a";
        assert!(left_out(news, "Script", "https://securepubads.g.doubleclick.net/tag/js/gpt.js"));
        assert!(left_out(news, "Image", "https://ib.adnxs.com:443/pixel?x=1"));
        assert!(left_out(news, "Script", "https://connect.facebook.net/signals/config/1?v=2"));
        assert!(!left_out(news, "Script", "https://connect.facebook.net/en_US/sdk.js"), "signing in with it");
        assert!(!left_out(news, "Script", "https://cdn.news.example/app.js"));
        assert!(!left_out("https://www.criteo.com/", "Script", "https://static.criteo.com/app.js"), "its own site");
        assert!(!left_out("http://localhost:3000/", "Script", "https://www.googletagmanager.com/gtm.js"), "what he builds");
        for check in ["https://js.px-cloud.net/x.js", "https://js.hcaptcha.com/1/api.js", "https://h.online-metrix.net/fp/tags.js"] {
            assert!(!left_out(news, "Script", check), "{check} asks whether he is a person")
        }
        // An exception for one site stays with it.
        let gtm = "https://www.googletagmanager.com/gtm.js?id=GTM-1";
        let free =
            RULES.iter().find(|r| r.action.kind == "allow" && r.condition.url_filter == Some("||googletagmanager.com/gtm.js")).unwrap();
        assert!(!left_out(&format!("https://{}/", free.condition.initiator_domains[0]), "Script", gtm));
        assert!(left_out(news, "Script", gtm));
    }
    #[test]
    fn filters_and_names() {
        assert!(fits("||a.com^*/b.js", "https://x.a.com/1/2/b.js?c"));
        assert!(!fits("||a.com^*/b.js", "https://xa.com/1/b.js"));
        assert!(!fits("||a.com/b", "https://z.example/?u=a.com/b"));
        assert!(fits("||a.com^", "https://a.com"));
        assert_eq!([party("x.shop.co.uk"), party("a.b.example"), party("localhost")], ["shop.co.uk", "b.example", "localhost"]);
    }
}
