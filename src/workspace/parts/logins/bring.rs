//! Sign-ins he already has in his Chrome, for the agents he wants to have them. Chrome keeps them encrypted with a key in his
//! keyring. So a second Chrome, without a window or a page, opens a copy of that one file and says what is in it. His own Chrome can
//! stay open and is never written to.
use super::*;
use crate::browser::Browser;
use crate::workspace::parts::desk::fox;
use crate::workspace::parts::desk::kin::source::{self, Profile};
use rusqlite::Connection;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// They hold his plans. Agents use those through the plans' own programs, and bloodline never copies such a sign-in.
pub(crate) const PLANS: &[&str] = &["anthropic.com", "chatgpt.com", "claude.ai", "claude.com", "grok.com", "openai.com", "x.ai"];

/// Use the same tenant boundary for discovery, import and account selection.
/// Two customers of a hosted service need not share an account.
pub fn site(host: &str) -> String {
    let host = host.trim_matches('.').to_ascii_lowercase();
    if host.parse::<std::net::IpAddr>().is_ok() {
        return host;
    }
    psl::domain_str(&host).unwrap_or(&host).to_owned()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct From {
    /// A folder `history.chrome` names. Without one, the profile he used last.
    profile: Option<PathBuf>,
    #[serde(default)]
    sites: Vec<String>,
}
pub(super) fn profile(wanted: Option<&Path>) -> Result<Profile, Fault> {
    match wanted {
        Some(path) => source::find(path).map_err(|why| Fault::new("missing", why)),
        None => source::latest().ok_or_else(|| Fault::missing("browser profile")),
    }
}
/// A copy of one of Chrome's databases, whole, also while Chrome is writing to it.
pub fn copy(from: &Path, to: &Path) -> paths::Result<Connection> {
    let beside = |p: &Path, end: &str| PathBuf::from(format!("{}{end}", p.display()));
    for _ in 0..5 {
        for end in ["", "-journal", "-wal"] {
            let (from, to) = (beside(from, end), beside(to, end));
            let _ = fs::remove_file(&to);
            match fs::copy(&from, &to) {
                Err(e) if end.is_empty() || e.kind() != std::io::ErrorKind::NotFound => return Err(format!("{}: {e}", from.display())),
                _ => {}
            }
        }
        let whole = |db: &Connection| db.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0)).is_ok_and(|s| s == "ok");
        if let Ok(db) = Connection::open(to)
            && whole(&db)
        {
            return Ok(db);
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err("The browser file is busy or damaged. Close the browser and try again.".into())
}
pub(super) fn cookies(profile: &Path) -> PathBuf {
    let new = profile.join("Network/Cookies");
    if new.is_file() { new } else { profile.join("Cookies") }
}
/// Every cookie of the profile as the browser protocol gives them.
fn read(profile: &Profile, sites: &[String]) -> paths::Result<Vec<Value>> {
    let Some(app) = profile.chromium() else {
        return fox::cookies(&profile.path, sites).map_err(|e| e.message);
    };
    let program = app.required()?;
    let wanted: HashSet<_> = sites.iter().map(|s| site(s)).collect();
    filtered(&profile.path, &program, |db| {
        let text = |e: rusqlite::Error| format!("This version of Chrome keeps its cookies in another way: {e}");
        // Only the chosen sites should reach the browser or come back through the pipe.
        source::keep(db, |host| {
            let domain = site(host);
            !PLANS.contains(&domain.as_str()) && wanted.contains(&domain)
        })
        .map_err(text)?;
        Ok(true)
    })
}
/// `keep` may also inspect or narrow the copy before Chrome reopens it, and abort by saying no.
pub(super) fn filtered(profile: &Path, program: &Path, keep: impl FnOnce(&Connection) -> paths::Result<bool>) -> paths::Result<Vec<Value>> {
    let temp = session::profile()?;
    let dir = temp.0.join("Default");
    paths::private_dir(&dir)?;
    let db = copy(&cookies(profile), &dir.join("Cookies"))?;
    if !keep(&db)? {
        return Ok(vec![]);
    }
    // Chrome throws away what should end with the browser when it starts. It counts as signed in here too, so it is told a day.
    let text = |e: rusqlite::Error| format!("This version of Chrome keeps its cookies in another way: {e}");
    let mut brief = HashSet::new();
    {
        let mut rows = db.prepare("SELECT host_key, path, name FROM cookies WHERE is_persistent = 0").map_err(text)?;
        let all = rows.query_map([], |r| Ok([r.get::<_, String>(0)?, r.get(1)?, r.get(2)?])).map_err(text)?;
        for one in all {
            brief.insert(one.map_err(text)?);
        }
    }
    let day = ((crate::jobs::now() + 86_400. + 11_644_473_600.) * 1e6) as i64;
    db.execute("UPDATE cookies SET is_persistent = 1, has_expires = 1, expires_utc = ? WHERE is_persistent = 0", [day]).map_err(text)?;
    db.close().map_err(|(_, e)| text(e))?;
    let browser = Browser::keeper(program, &temp.0)?;
    let got = browser.call(None, "Storage.getCookies", json!({}), Duration::from_secs(15));
    let _ = browser.call(None, "Browser.close", json!({}), Duration::from_secs(2));
    browser.stop();
    let mut all = got?["cookies"].as_array().cloned().unwrap_or_default();
    all.retain(|c| c["partitionKey"].is_null() && c["value"].as_str().is_some_and(|v| !v.is_empty()));
    for c in &mut all {
        let word = |k: &str| c[k].as_str().unwrap_or_default().to_string();
        if brief.contains(&[word("domain"), word("path"), word("name")]) {
            c["session"] = true.into()
        }
    }
    Ok(all)
}
/// What a sign-in for the site takes with it.
fn of(all: &[Value], wanted: &str) -> Vec<Value> {
    all.iter().filter(|c| c["domain"].as_str().is_some_and(|d| site(d) == wanted)).map(session::cookie).collect()
}
fn address(site: &str) -> String {
    format!("https://{site}/")
}

// Counts only. A journal, a changing file or an unreadable estimate
// needs a recovered snapshot. Never take a lock in the running browser.
pub(crate) fn estimate<T, E>(path: &Path, query: impl FnOnce(&Connection) -> Result<T, E>) -> Option<T> {
    let modified = || path.metadata().ok()?.modified().ok();
    let before = modified()?;
    let mut uri = url::Url::from_file_path(path).ok()?;
    uri.set_query(Some("mode=ro&immutable=1"));
    let db = Connection::open(uri.as_str()).ok()?;
    let result = query(&db).ok()?;
    let pending = ["History-wal", "History-journal"].iter().any(|f| path.with_file_name(f).metadata().is_ok_and(|m| m.len() > 0));
    (!pending && before == modified()?).then_some(result)
}

fn visits(db: &Connection) -> rusqlite::Result<HashMap<String, i64>> {
    // Chrome stores canonical web addresses. Group by authority before parsing:
    // thousands of visits to a site need one URL and one suffix lookup.
    db.pragma_update(None, "temp_store", "MEMORY")?;
    let mut rows = db.prepare(
        "SELECT CASE WHEN instr(substr(url,9),'/')=0 THEN url
        ELSE substr(url,1,7+instr(substr(url,9),'/')) END, sum(visit_count)
        FROM urls WHERE hidden=0 AND (url GLOB 'https://*' OR url GLOB 'http://*') GROUP BY 1",
    )?;
    let mut visits = HashMap::new();
    for row in rows.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))? {
        let (url, count) = row?;
        if let Some(host) = url::Url::parse(&url).ok().as_ref().and_then(|u| u.host_str()) {
            *visits.entry(site(host)).or_default() += count;
        }
    }
    Ok(visits)
}

/// Which sites he has an account on, as far as that can be told without opening one: he goes there, and it keeps something that
/// pages can't read. No name or value of a cookie is in the answer.
pub fn sites(ws: &Arc<Workspace>, c: Caller, a: Value) -> Reply {
    user(c)?;
    vault::present(ws)?;
    let choice = profile(args::<From>(a)?.profile.as_deref())?;
    let profile = &choice.path;
    if choice.chromium().is_none() {
        let mut sites = BTreeMap::new();
        if profile.join("cookies.sqlite").is_file() {
            let had = brought(profile)?;
            for item in fox::cookies(profile, &[])? {
                if let Some(site) = item.as_str() {
                    sites.insert(site.to_owned(), json!({"site":site,"visits":null,"used":null,"name":had.get(site)}));
                }
            }
        }
        return Ok(json!({"profile":profile,"sites":sites.into_values().collect::<Vec<_>>()}));
    }
    let profile = choice.path;
    if !cookies(&profile).is_file() {
        return Ok(json!({"profile":profile,"sites":[]}));
    }
    let temp = session::profile()?;
    let history = profile.join("History");
    let visits = if history.is_file() {
        match estimate(&history, visits) {
            Some(v) => v,
            None => visits(&copy(&history, &temp.0.join("History"))?)?,
        }
    } else {
        HashMap::new()
    };
    let db = copy(&cookies(&profile), &temp.0.join("Cookies"))?;
    let mut rows = db.prepare("SELECT host_key, count(*), max(last_access_utc) FROM cookies WHERE is_httponly AND is_secure GROUP BY 1")?;
    let mut found: BTreeMap<String, (i64, i64)> = BTreeMap::new();
    for row in rows.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))? {
        let (host, count, used) = row?;
        let one = found.entry(site(&host)).or_default();
        *one = (one.0 + count, one.1.max(used));
    }
    let had = brought(&profile)?;
    let mut all: Vec<_> = found
        .into_iter()
        .filter(|(site, _)| visits.contains_key(site) && !PLANS.contains(&site.as_str()) && !asks::blocked(&address(site)))
        .map(|(site, (_, used))| {
            let used = used as f64 / 1e6 - 11_644_473_600.;
            (visits[&site], json!({"site":site,"visits":visits[&site],"used":used,"name":had.get(&site)}))
        })
        .collect();
    all.sort_by_key(|(visits, _)| std::cmp::Reverse(*visits));
    Ok(json!({"profile":profile,"sites":all.into_iter().map(|(_, s)| s).collect::<Vec<_>>()}))
}
/// Sites already brought over, with the name of the sign-in.
fn brought(profile: &Path) -> Result<HashMap<String, String>, Fault> {
    let mut all = HashMap::new();
    for name in names("logins")? {
        if let Ok(l) = login::load(&name)
            && l.from.as_deref().map(Path::new) == Some(profile)
            && let Some(host) = login::sign_in_address(&l.url).ok().as_ref().and_then(|u| u.host_str())
        {
            all.insert(site(host), name);
        }
    }
    Ok(all)
}
fn name(site: &str) -> Result<String, Fault> {
    let base: String = site.split('.').next().unwrap_or(site).chars().take(40).collect();
    let free = |n: &String| super::available(n).is_ok() && login::file(n).is_ok_and(|f| !f.exists());
    let mut all = std::iter::once(base.clone()).chain((2..100).map(|n| format!("{base}-{n}")));
    all.find(free).ok_or_else(|| Fault::new("arguments", "Give this one a name yourself."))
}

/// Copies the sign-ins of the sites he chose. One that was brought before is renewed under its name.
pub fn bring(ws: &Arc<Workspace>, c: Caller, a: Value) -> Reply {
    user(c)?;
    vault::present(ws)?;
    let From { profile: wanted, sites } = args(a)?;
    if sites.is_empty() || sites.len() > 200 {
        return Err(Fault::new("arguments", "Choose between 1 and 200 sites."));
    }
    if !vault::unlocked() {
        return Err(Fault::new("locked", "Unlock sign-ins first. Run bloodline ws login.protect to set up storage."));
    }
    let source = match wanted {
        Some(path) => profile(Some(&path))?,
        None => {
            let mut profiles = source::profiles();
            if profiles.len() != 1 {
                return Err("Choose a browser profile in Set up → Sign-ins first.".into());
            }
            profiles.pop().unwrap()
        }
    };
    static IMPORT: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = IMPORT.lock().unwrap();
    let all = read(&source, &sites)?;
    let profile = source.path;
    let had = brought(&profile)?;
    let (mut saved, mut left) = (vec![], vec![]);
    for one in sites.iter().map(|s| site(s)).collect::<std::collections::BTreeSet<_>>() {
        let url = address(&one);
        let take = || -> Result<Value, Fault> {
            if PLANS.contains(&one.as_str()) {
                return Err(Fault::new("blocked", "It holds an AI plan of yours, and those stay with their own programs."));
            }
            if asks::blocked(&url) {
                return Err(Fault::new("blocked", "That site is blocked."));
            }
            login::sign_in_address(&url)?;
            let cookies = of(&all, &one);
            if cookies.is_empty() {
                return Err(Fault::new("missing", format!("Your {} has no sign-in for it.", source.app)));
            }
            let name = had.get(&one).cloned().map_or_else(|| name(&one), Ok)?;
            let count = cookies.len();
            login::bring(&name, &url, cookies, &profile, paths::random())?;
            lost::renewed(&name);
            let _ = tell(ws, &name, json!({"saved":true,"cookies":count}));
            Ok(json!({"name":name,"site":one,"cookies":count}))
        };
        match take() {
            Ok(s) => saved.push(s),
            Err(e) => left.push(json!({"site":one,"why":e.message})),
        }
    }
    Ok(json!({"saved":saved,"left":left}))
}
/// Whether his Chrome has an account for the page an agent needs one for. So he can say yes instead of signing in once more.
pub fn offer(url: &str) -> Option<Profile> {
    let url = url::Url::parse(url).ok()?;
    let profile = source::latest()?;
    let wanted = site(url.host_str().unwrap_or_default());
    let look = || -> Result<bool, Fault> {
        let temp = session::profile()?;
        let db = copy(&cookies(&profile.path), &temp.0.join("Cookies"))?;
        let mut rows = db.prepare("SELECT DISTINCT host_key FROM cookies WHERE is_httponly AND is_secure")?;
        let hosts = rows.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
        Ok(hosts.iter().any(|h| site(h) == wanted))
    };
    (url.scheme() == "https" && !PLANS.contains(&wanted.as_str()) && (vault::unlocked() || !vault::enrolled()) && look().unwrap_or(false))
        .then_some(profile)
}
/// After that yes. It says which generation of the sign-in this is.
pub fn take(ws: &Arc<Workspace>, name: &str, url: &str, offered: &Profile) -> paths::Result<String> {
    vault::present(ws).map_err(|e| e.message)?;
    if !vault::enrolled() {
        ws.call(Caller::Front, "login.protect", json!({})).map_err(|e| e.message)?;
    }
    let url = login::sign_in_address(url)?;
    let wanted = site(url.host_str().unwrap_or_default());
    let profile = source::find(&offered.path)?;
    let cookies = of(&read(&profile, std::slice::from_ref(&wanted))?, &wanted);
    if cookies.is_empty() {
        return Err("Your Chrome is no longer signed in there.".into());
    }
    let (count, generation) = (cookies.len(), paths::random());
    login::bring(name, &address(&wanted), cookies, &profile.path, generation.clone())?;
    lost::renewed(name);
    let _ = tell(ws, name, json!({"saved":true,"cookies":count}));
    Ok(generation)
}
/// Before a browser of an agent opens with it. Some sites replace a sign-in all the time, Google every few minutes, and an older copy
/// counts as signed out there. When this fails the copy we have is used.
pub fn freshen(name: &str) {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _turn = TURN.lock().unwrap();
    let Ok(old) = login::load(name) else { return };
    let (Some(from), Some(since)) = (&old.from, old.confirmed) else { return };
    let Some(wanted) = login::sign_in_address(&old.url).ok().and_then(|u| u.host_str().map(site)) else { return };
    let changed = || -> Result<bool, Fault> {
        let temp = session::profile()?;
        let db = copy(&cookies(Path::new(from)), &temp.0.join("Cookies"))?;
        let since = ((since + 11_644_473_600.) * 1e6) as i64;
        let mut rows = db.prepare("SELECT DISTINCT host_key FROM cookies WHERE is_httponly AND last_update_utc > ?")?;
        let hosts = rows.query_map([since], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
        Ok(hosts.iter().any(|h| site(h) == wanted))
    };
    if changed().unwrap_or(false)
        && let Some(cookies) = newer(&old)
        && let Err(e) = login::freshen(name, &old, cookies)
    {
        eprintln!("The sign-in {name} was not taken again from Chrome: {e}")
    }
}
/// What his Chrome has now for a sign-in that came from there. None when that is what we have already, so it has ended there too.
pub(super) fn newer(old: &login::Login) -> Option<Vec<Value>> {
    let url = login::sign_in_address(&old.url).ok()?;
    let wanted = site(url.host_str()?);
    let source = source::find(Path::new(old.from.as_deref()?)).ok()?;
    let now = of(&read(&source, std::slice::from_ref(&wanted)).ok()?, &wanted);
    let secret = |all: &[Value]| -> BTreeMap<String, String> {
        let text = |c: &Value, k: &str| c[k].as_str().unwrap_or_default().to_string();
        all.iter()
            .filter(|c| c["httpOnly"] == true)
            .map(|c| (text(c, "domain") + &text(c, "path") + &text(c, "name"), text(c, "value")))
            .collect()
    };
    (!now.is_empty() && secret(&now) != secret(&old.brought) && who::still(old, &now)).then_some(now)
}

/// `bloodline login --from BROWSER [--profile NAME] [SITE...]`: without a site it says which there are.
pub fn command(mut words: Vec<String>) -> paths::Result<bool> {
    use crate::workspace::bridge::once;
    let profile = source::options(&mut words)?;
    if words.is_empty() {
        let got = once("login.chrome", json!({"profile":profile.path}))?;
        for s in got["sites"].as_array().into_iter().flatten() {
            println!(
                "{}{}",
                s["site"].as_str().unwrap_or_default(),
                s["name"].as_str().map_or(String::new(), |n| format!("  (agents have it as {n})"))
            );
        }
        println!("\n{} · {}. Repeat with site names to let agents use them.", profile.app, profile.name);
        return Ok(true);
    }
    if once("login.status", json!({}))?["enrolled"] != true {
        once("login.protect", json!({}))?;
    }
    let done = once("login.bring", json!({"profile":profile.path,"sites":words}))?;
    for s in done["saved"].as_array().into_iter().flatten() {
        println!("{}: agents can use it as {}.", s["site"].as_str().unwrap_or_default(), s["name"].as_str().unwrap_or_default());
    }
    for s in done["left"].as_array().into_iter().flatten() {
        println!("{}: {}", s["site"].as_str().unwrap_or_default(), s["why"].as_str().unwrap_or_default());
    }
    Ok(done["left"].as_array().is_none_or(Vec::is_empty))
}

#[cfg(test)]
mod tests {
    use super::site;
    #[test]
    fn a_site_is_what_people_call_one() {
        for (host, of) in [
            (".shop.example", "shop.example"),
            ("mail.Shop.example", "shop.example"),
            ("www.shop.co.uk", "shop.co.uk"),
            ("shop.co.uk", "shop.co.uk"),
            ("a.t.co", "t.co"),
            ("ana.github.io", "ana.github.io"),
            ("x.ana.vercel.app", "ana.vercel.app"),
            ("127.0.0.1", "127.0.0.1"),
            ("localhost", "localhost"),
        ] {
            assert_eq!(site(host), of);
        }
    }
}
