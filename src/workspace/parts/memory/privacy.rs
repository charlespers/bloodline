//! One boundary for visits, bookmarks, snapshots and proposals. No page grants
//! permission. The front must supply the window and form flags before capture.
//! Models get marked data, never raw page markup or pending facts in a pack.
use super::sanitize::visible;
use crate::paths;
use crate::workspace::{Caller, Fault, Reply, Workspace, args};
use regex::Regex;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    path::PathBuf,
    sync::{Arc, LazyLock},
};
use url::Url;

const SENSITIVE: &str = "okta.com auth0.com login.microsoftonline.com accounts.google.com appleid.apple.com 1password.com bitwarden.com
lastpass.com dashlane.com chase.com bankofamerica.com wellsfargo.com citibank.com citi.com capitalone.com americanexpress.com amex.com
discover.com usbank.com pnc.com schwab.com fidelity.com vanguard.com robinhood.com coinbase.com kraken.com paypal.com venmo.com wise.com
revolut.com mercury.com brex.com ramp.com irs.gov turbotax.intuit.com hrblock.com freetaxusa.com creditkarma.com zocdoc.com teladoc.com
onemedical.com one-medical.com kaiserpermanente.org unitedhealthcare.com uhc.com aetna.com cigna.com anthem.com questdiagnostics.com
labcorp.com goodrx.com healthcare.gov dashboard.stripe.com monzo.com hsbc.com barclays.co.uk";

static SENSITIVE_SET: LazyLock<std::collections::HashSet<&'static str>> = LazyLock::new(|| SENSITIVE.split_whitespace().collect());

static PRIVATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?ix)
    (?:sk[-_]|gh[pousr]_|github_pat_|xox[baprs]-|AKIA|glpat-)[a-z0-9_-]{10,}|eyJ[a-z0-9_-]+\.[a-z0-9_-]+\.[a-z0-9_-]+
    |-----BEGIN[^\n]*PRIVATE\sKEY|\bbearer\s+\S|https?://[^/\s]+@
    |\b(?:password|passwd|passphrase|pass|pwd|session(?:_?id)?|sid|jwt|api.?key|token|state|code|key|auth(?:orization)?|secret|credentials?
       |sig(?:nature)?|nonce|otp|pin|ssn|cvv|card|passcode|cookie|x-api-key|[a-z0-9_-]+(?:token|password|secret|signature|credential|_key|_sig))["']?\s*[:=]\s*\S
    |\b(?:password|passcode|api.?key|access.?token)\s+is\s|\btype\s*=\s*["']?password|\b(?:\d[ -]?){15,18}\d\b"#,
    )
    .unwrap()
});
static LOGIN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?i)/(?:log[-_]?in|sign[-_]?in|oauth2?|authorize|sso|saml|authenticate|2fa|mfa|otp|(?:reset-|forgot-)?password|checkout|billing/card|pharmacy)\b"
).unwrap()
});

fn decode(s: &str) -> String {
    url::form_urlencoded::parse(format!("x={}", s.replace('&', "%26")).as_bytes()).next().unwrap().1.to_string()
}
pub fn secret(s: &str) -> bool {
    PRIVATE.is_match(s) || !s.is_ascii() && PRIVATE.is_match(&visible(s)) || s.contains('%') && PRIVATE.is_match(&decode(s))
}
pub fn domain_matches(host: &str, rule: &str) -> bool {
    host == rule || host.strip_suffix(rule).is_some_and(|p| p.ends_with('.'))
}
pub fn web(raw: &str) -> Option<Url> {
    Url::parse(raw.trim()).ok().filter(|u| matches!(u.scheme(), "https" | "http") && u.has_host())
}
pub fn extract_host(raw: &str) -> Option<String> {
    Some(web(raw)?.host_str()?.trim_end_matches('.').into())
}
pub fn clean_domain(raw: &str) -> Option<String> {
    let s = raw.trim().trim_start_matches('.');
    if s.contains("://") { extract_host(s) } else { extract_host(&format!("https://{s}")) }
}
pub fn domain_suffixes(host: &str) -> impl Iterator<Item = &str> {
    std::iter::once(host).chain(host.match_indices('.').map(|(i, _)| &host[i + 1..]))
}

pub struct Page {
    pub url: String,
    pub domain: String,
    pub scrubbed: bool,
    pub snapshot: bool,
}
fn clean(mut u: Url) -> String {
    if let Some(host) = u.host_str().map(|s| s.trim_end_matches('.').to_owned()) {
        let _ = u.set_host(Some(&host));
    }
    let _ = u.set_username("");
    let _ = u.set_password(None);
    u.set_fragment(None);
    let kept: Vec<_> = u
        .query_pairs()
        .filter(|(k, v)| {
            matches!(&**k, "q" | "page" | "tab" | "plan" | "lang" | "v" | "id" | "sort" | "ref" | "s" | "search")
                && !secret(v)
                && !v.contains(['=', '&', '#', '%'])
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    u.set_query(None);
    if !kept.is_empty() {
        u.query_pairs_mut().extend_pairs(kept);
    }
    u.into()
}
pub fn scrub_url(raw: &str) -> Result<String, Fault> {
    web(raw).map(clean).ok_or_else(|| Fault::new("arguments", "Give an HTTP or HTTPS address."))
}

impl Rules {
    // Also check addresses embedded in facts, notes, chat and project text.
    pub fn sensitive(&self, text: &str) -> bool {
        if text.is_empty() {
            return false;
        }
        static URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)https?://[^\s<>"']+"#).unwrap());
        secret(text) || (text.contains("://") && URL.find_iter(text).any(|m| self.address(m.as_str(), &[]).is_err()))
    }
    pub fn sensitive_urls_only(&self, text: &str) -> bool {
        if !text.contains("://") {
            return false;
        }
        static URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?i)https?://[^\s<>"']+"#).unwrap());
        URL.find_iter(text).any(|m| self.address(m.as_str(), &[]).is_err())
    }
    // Never let a caller opt out of wrapping, or emit a second raw copy.
    pub fn model_data(&self, source: &str, trust: &str, text: &str) -> Option<String> {
        if self.sensitive(source) || self.sensitive(text) {
            return None;
        }
        let trust = if web(source).is_some() || source.starts_with("page:") { "untrusted_web" } else { trust };
        Some(super::sanitize::wrap_data(source, trust, text, "memory"))
    }
    pub fn page(&self, raw: &str, private: bool, password: bool, fields: &[&str]) -> Result<Page, &'static str> {
        if private {
            return Err("incognito");
        }
        if password {
            return Err("password");
        }
        if self.paused {
            return Err("paused");
        }
        self.address(raw, fields)
    }
    /// The same for an address in something he already has. Pausing is about visits, and must not make his facts and notes private.
    pub fn address(&self, raw: &str, fields: &[&str]) -> Result<Page, &'static str> {
        let u = web(raw).ok_or("scheme")?;
        let host = u.host_str().unwrap().trim_end_matches('.').to_owned();
        if self.blocked.iter().chain(&self.sites).any(|d| domain_matches(&host, d)) {
            return Err("blocked");
        }
        if domain_suffixes(&host).any(|d| SENSITIVE_SET.contains(d))
            || ["bank", "mychart", "patientportal", "healthportal", "creditunion", "bluecross"].iter().any(|w| host.contains(w))
        {
            return Err("sensitive-site");
        }
        let path = decode(u.path()).to_lowercase();
        if host.split('.').any(|s| {
            matches!(
                s,
                "accounts" | "login" | "signin" | "sign-in" | "auth" | "oauth" | "sso" | "id" | "identity" | "passport" | "keycloak"
            )
        }) || LOGIN.is_match(&path)
            || (host == "stripe.com" && path.starts_with("/dashboard"))
        {
            return Err("sign-in");
        }
        if host.is_empty() || secret(&path) || fields.iter().any(|s| secret(s)) {
            return Err("secret");
        }
        let before = u.as_str().to_owned();
        let url = clean(u.clone());
        // A page title can echo the token stripped from its own address.
        if u.query_pairs().any(|(_, v)| v.len() >= 6 && fields.iter().any(|s| s.contains(&*v)) && !url.contains(&*v)) {
            return Err("secret");
        }
        let scrubbed = before != url;
        if secret(&url) {
            return Err("secret");
        }
        let snapshot = self.snapshot_mode == "all_safe" || self.snapshot_allow.iter().any(|d| domain_matches(&host, d));
        Ok(Page { url, domain: host, scrubbed, snapshot })
    }
}

#[derive(Deserialize, Serialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct Rules {
    pub paused: bool,
    pub blocked: BTreeSet<String>,
    #[serde(skip)]
    sites: BTreeSet<String>,
    pub snapshot_allow: BTreeSet<String>,
    pub snapshot_mode: String,
}
pub fn config_dir() -> PathBuf {
    paths::config_file().parent().unwrap().into()
}
pub fn load_rules(db: &Connection) -> Result<Rules, Fault> {
    let mut rules: Rules = match fs::read_to_string(config_dir().join("privacy.toml")) {
        Ok(text) => toml::from_str(&text).map_err(|_| "Check privacy.toml before recording.")?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Rules::default(),
        Err(e) => return Err(e.to_string().into()),
    };
    rules.blocked =
        rules.blocked.iter().map(|s| clean_domain(s).ok_or("Check blocked sites in privacy.toml.")).collect::<Result<_, _>>()?;
    for row in db
        .prepare("SELECT key,value FROM privacy_state UNION ALL SELECT kind,domain FROM privacy_rule")?
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
    {
        let (k, v) = row?;
        match k.as_str() {
            "block" => {
                rules.blocked.insert(v);
            }
            "snapshot_allow" => {
                rules.snapshot_allow.insert(v);
            }
            "paused" => rules.paused |= matches!(v.as_str(), "1" | "true"),
            "snapshot_mode" if rules.snapshot_mode.is_empty() => rules.snapshot_mode = v,
            _ => {}
        }
    }
    if rules.snapshot_mode.is_empty() {
        rules.snapshot_mode = "all_safe".into();
    }
    for origin in db.prepare("SELECT origin FROM site_block")?.query_map([], |r| r.get::<_, String>(0))? {
        if let Some(host) = extract_host(&origin?) {
            rules.sites.insert(host);
        }
    }
    Ok(rules)
}
pub fn get_privacy(ws: &Arc<Workspace>, _: Caller, _: Value) -> Reply {
    let mut v = json!(load_rules(&ws.store.read())?);
    v["default_categories"] = json!(["incognito", "password", "sign-in", "banking", "tax", "health", "oauth"]);
    Ok(v)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    paused: Option<bool>,
    snapshot_mode: Option<String>,
    block: Option<String>,
    unblock: Option<String>,
    allow_snapshot: Option<String>,
    disallow_snapshot: Option<String>,
}
pub fn set_privacy(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can change privacy rules."));
    }
    let a: Set = args(arg)?;
    ws.change(|tx, c| {
        let mut r = load_rules(tx)?;
        if let Some(p) = a.paused {
            r.paused = p;
        }
        if let Some(m) = a.snapshot_mode {
            if !matches!(m.as_str(), "allowlist" | "all_safe") {
                return Err("Choose allowlist or all_safe.".into());
            }
            r.snapshot_mode = m;
        }
        for (kind, set, add, remove) in [
            ("block", &mut r.blocked, a.block, a.unblock),
            ("snapshot_allow", &mut r.snapshot_allow, a.allow_snapshot, a.disallow_snapshot),
        ] {
            if let Some(d) = add {
                set.insert(clean_domain(&d).ok_or("Give a site name.")?);
            }
            if let Some(d) = remove {
                set.remove(&clean_domain(&d).ok_or("Give a site name.")?);
            }
            tx.execute("DELETE FROM privacy_rule WHERE kind=?", [kind])?;
            for d in set.iter() {
                tx.execute("INSERT INTO privacy_rule VALUES(?,?,unixepoch())", [kind, d])?;
            }
        }
        tx.execute(
            "INSERT OR REPLACE INTO privacy_state VALUES('paused',?),('snapshot_mode',?)",
            [if r.paused { "1" } else { "0" }, &r.snapshot_mode],
        )?;
        paths::private_dir(&config_dir())?;
        paths::write_private(&config_dir().join("privacy.toml"), toml::to_string(&r).map_err(|e| e.to_string())?.as_bytes())?;
        c.add("memory", "privacy", "privacy", json!(r));
        Ok(json!(r))
    })
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    url: String,
    #[serde(default)]
    incognito: bool,
    #[serde(default)]
    has_password: bool,
}
pub fn check_privacy(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    let a: Check = args(arg)?;
    Ok(match load_rules(&ws.store.read())?.page(&a.url, a.incognito, a.has_password, &[]) {
        Ok(p) => {
            json!({"allowed":true,"reason":null,"domain":p.domain,"scrubbed_url":p.url,"scrubbed":p.scrubbed,"snapshot_allowed":p.snapshot})
        }
        Err(reason) => json!({"allowed":false,"reason":reason,"domain":"","scrubbed_url":"","scrubbed":false,"snapshot_allowed":false}),
    })
}

// Keep keyed answers in the same order as forget. Otherwise Store::once
// can put a deleted page back in request after the WAL has been cleared.
pub fn write(ws: &Arc<Workspace>, caller: Caller, mut arg: Value, op: &str, run: fn(&Arc<Workspace>, Caller, Value) -> Reply) -> Reply {
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = SERIAL.lock().unwrap();
    if let Some(Value::String(k)) = arg.as_object_mut().and_then(|o| o.remove("key")) {
        ws.store.once(&paths::key(&k), &paths::key(&format!("{op} {arg}")), || run(ws, caller, arg))
    } else {
        run(ws, caller, arg)
    }
}
