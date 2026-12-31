//! Saved sign-ins. Sites renew their cookies as they are used, so what one thread gets goes back to the file for the others.
use crate::browser::Browser;
use crate::paths::{self, Result};
use crate::session::{self, SOON};
use crate::workspace::parts::logins::vault;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::{fs, thread, time::Duration};

/// Keep the key and sign-in window in the daemon, including for CLI users.
pub fn terminal(name: &str, url: &str) -> Result<()> {
    use crate::workspace::bridge::{ask, once};
    use std::{
        io::{self, Write},
        sync::mpsc,
    };
    let (_, events) = ask("watch", json!({"scopes":["logins"]}))?;
    let response = once("login.open", json!({"name":name,"url":url}))?;
    let id = response["id"].clone();
    let q = once("ask.get", json!({"id":id}))?;
    print!("Sign in on {}. Leave the window open. Press Enter to share it as {name}. ", response["site"]);
    let _ = io::stdout().flush();
    let (to, from) = mpsc::channel();
    let end = to.clone();
    thread::spawn(move || {
        for event in events.map_while(|r| r.ok()) {
            if let Ok(e) = serde_json::from_str::<Value>(&event)
                && e["now"]["id"] == id
            {
                let _ = end.send(e["now"].clone());
                return;
            }
        }
        let _ = end.send(Value::Null);
    });
    thread::spawn(move || {
        let _ = to.send(json!(io::stdin().read_line(&mut String::new()).is_ok_and(|n| n > 0)));
    });
    let mut answer = from.recv().map_err(|e| e.to_string())?;
    if let Some(yes) = answer.as_bool() {
        once("ask.answer", json!({"id":q["id"],"hash":q["hash"],"choice":if yes{"yes"}else{"no"}}))?;
        answer = from.recv_timeout(Duration::from_secs(30)).map_err(|_| "Check saved sign-ins before trying again.")?;
    }
    let count = answer["cookies"]
        .as_u64()
        .ok_or_else(|| answer["error"].as_str().unwrap_or("The window closed or the sign-in was cancelled.").to_owned())?;
    println!("Saved {count} cookies. Agents can use this sign-in with session({{login:\"{name}\"}}).");
    Ok(())
}

/// localStorage by origin.
pub type Storage = BTreeMap<String, BTreeMap<String, String>>;

#[derive(Serialize, Deserialize, Default, Clone, PartialEq)]
#[serde(default)]
pub struct Login {
    pub cookies: Vec<Value>,
    pub storage: Storage,
    /// Where to sign in.
    pub url: String,
    /// Changes each time the user signs in.
    pub signed: String,
    pub confirmed: Option<f64>,
    pub account: Option<String>,
    /// The page its name was read on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub named_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keys: Option<crate::workspace::parts::logins::keys::Binding>,
    /// The profile of his Chrome it was copied from, and what that had then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub brought: Vec<Value>,
}
/// What a thread has of a login, as it last saw it.
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct Taken {
    pub name: String,
    #[serde(skip)]
    seen: Login,
    pub generation: String,
    /// The site showed this thread a sign-in page. What it has since then is no use to others.
    pub out: bool,
}
/// Held while a login is read and written, also by `bloodline login` in another process.
pub struct Lock(#[allow(dead_code)] fs::File);

pub fn file(name: &str) -> Result<PathBuf> {
    Ok(paths::state().join("logins").join(format!("{}.json", paths::safe_name(name)?)))
}
pub fn lock() -> Result<Lock> {
    let dir = paths::state().join("logins");
    paths::private_dir(&dir)?;
    let file = fs::File::create(dir.join(".lock")).map_err(|e| e.to_string())?;
    let start = std::time::Instant::now();
    while unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        if start.elapsed() > Duration::from_secs(2) {
            return Err("Another sign-in change is in progress.".into());
        }
        thread::sleep(Duration::from_millis(10));
    }
    Ok(Lock(file))
}
pub fn destination(text: &str) -> Result<url::Url> {
    let u = sign_in_address(text)?;
    if u.scheme() == "http" && (u.host_str() != Some("127.0.0.1") || u.port().is_none()) {
        return Err("Use an HTTPS address.".into());
    }
    Ok(u)
}
pub fn sign_in_address(text: &str) -> Result<url::Url> {
    let bad = "Use an HTTPS address without a password or user name.";
    let u = url::Url::parse(text).map_err(|_| bad)?;
    let local = u.scheme() == "http" && matches!(u.host_str(), Some("127.0.0.1" | "localhost"));
    if !(local || u.scheme() == "https")
        || !u.username().is_empty()
        || u.password().is_some()
        || u.as_str() != text && u.as_str() != format!("{text}/")
    {
        return Err(bad.into());
    }
    Ok(u)
}
pub fn load(name: &str) -> Result<Login> {
    crate::workspace::parts::logins::available(name)?;
    let path = file(name)?;
    if !path.try_exists().map_err(|e| e.to_string())? {
        return Err(format!("There is no saved login \"{name}\"."));
    }
    let text = vault::read(&path)?;
    let login: Login = serde_json::from_slice(&text).map_err(|_| format!("The saved login \"{name}\" could not be read."))?;
    if !vault::unlocked() && !login.local() {
        return Err("Unlock sign-ins first.".into());
    }
    Ok(login)
}
impl Login {
    /// Whether it is for pages of this origin. One from his Chrome has the cookies of the whole site.
    pub fn serves(&self, origin: &str) -> bool {
        use crate::workspace::parts::logins::bring::site;
        let (Ok(own), Ok(page)) = (sign_in_address(&self.url), url::Url::parse(origin)) else { return false };
        let of = |u: &url::Url| u.host_str().map(site);
        own.origin() == page.origin() || self.from.is_some() && page.scheme() == "https" && of(&own) == of(&page)
    }
    fn local(&self) -> bool {
        let url = if self.url.is_empty() { self.storage.keys().next().map_or("", String::as_str) } else { &self.url };
        vault::local(url) && self.cookies.iter().all(|c| c["domain"] == "127.0.0.1") && self.storage.keys().all(|u| vault::local(u))
    }
}
pub(crate) fn write(name: &str, login: &Login) -> Result<()> {
    vault::write(&file(name)?, serde_json::to_vec(login).map_err(|e| e.to_string())?, login.local())
}
/// Saves what his own Chrome has for a site. A sign-in he made in a window of ours is never replaced by it.
pub fn bring(name: &str, url: &str, cookies: Vec<Value>, from: &std::path::Path, signed: String) -> Result<()> {
    let _lock = lock()?;
    crate::workspace::parts::logins::available(name)?;
    let old = if file(name)?.try_exists().map_err(|e| e.to_string())? { Some(load(name)?) } else { None };
    if old.as_ref().is_some_and(|o| o.from.as_deref().map(std::path::Path::new) != Some(from) || o.url != url) {
        return Err("That name is for another sign-in.".into());
    }

    let from = Some(from.display().to_string());
    let brought = cookies.clone();
    write(name, &Login { cookies, brought, url: url.into(), signed, confirmed: Some(crate::jobs::now()), from, ..Default::default() })
}
/// The same sign-in, as his Chrome has it by now. Threads that have it take over what is new.
pub fn freshen(name: &str, before: &Login, cookies: Vec<Value>) -> Result<()> {
    let _lock = lock()?;
    let now = load(name)?;
    if now.signed != before.signed || now.brought != before.brought {
        return Ok(());
    }
    write(name, &Login { brought: cookies.clone(), cookies, confirmed: Some(crate::jobs::now()), ..now })
}
pub type Stamp = (u64, i64, i64);
pub fn changed(name: &str) -> Option<Stamp> {
    let m = file(name).ok()?.metadata().ok()?;
    Some((m.ino(), m.ctime(), m.ctime_nsec()))
}

/// A window for the user to sign in to, with what an earlier sign-in left, so that the site still knows this device.
pub struct Window {
    pub browser: std::sync::Arc<Browser>,
    _profile: paths::TempDir,
    name: String,
    url: String,
    before: Option<Login>,
    pub account: Option<String>,
}
impl Window {
    pub fn open(name: &str, url: &str) -> Result<Window> {
        crate::workspace::parts::logins::available(name)?;
        let url = sign_in_address(url)?;
        if !vault::unlocked() && !vault::local(url.as_str()) {
            return Err("Unlock sign-ins first. Run bloodline ws login.protect to set up storage.".into());
        }
        let before = if file(name)?.try_exists().map_err(|e| e.to_string())? { Some(load(name)?) } else { None };
        if let Some(old) = &before
            && sign_in_address(&old.url)?.origin() != url.origin()
        {
            return Err("That name is for another site. Choose a new name.".into());
        }
        let profile = session::profile()?;
        let account = before.as_ref().filter(|b| b.from.is_none()).and_then(|b| b.account.clone());
        let url = url.as_str();
        let browser = Browser::chrome(&profile.0, Some("about:blank"), name)?;
        let window = Window { browser, _profile: profile, name: name.into(), url: url.into(), before, account };
        crate::workspace::parts::logins::available(name)?;
        if !vault::unlocked() && !vault::local(url) {
            return Err("Sign-ins locked while opening the window.".into());
        }
        if let Some(old) = &window.before
            && !old.cookies.is_empty()
        {
            window.browser.call(None, "Storage.setCookies", json!({ "cookies": old.cookies }), SOON)?;
        }
        let list = window.browser.call(None, "Target.getTargets", json!({}), SOON)?;
        let target = list["targetInfos"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|t| t["type"] == "page")
            .and_then(|t| t["targetId"].as_str())
            .ok_or("The window closed.")?;
        let tab = session::attach(&window.browser, target)?;
        if let Some(old) = &window.before {
            let site = sign_in_address(url)?.origin().ascii_serialization();
            if let Some(items) = old.storage.get(&site).filter(|m| !m.is_empty()) {
                session::restore(&window.browser, &tab, &Storage::from([(site, items.clone())]), true)?;
            }
        }
        window.browser.call(Some(&tab.session), "Page.navigate", json!({"url":url}), SOON)?;
        Ok(window)
    }
    /// Keeps what the window holds, and says how many cookies that is.
    pub fn save(self) -> Result<usize> {
        self.save_as(paths::random())
    }
    pub fn save_as(self, signed: String) -> Result<usize> {
        let (cookies, storage) = session::capture(&self.browser, &self.url)?;
        let count = cookies.len();
        let _lock = lock()?;
        if count == 0 && storage.values().all(|m| m.is_empty()) {
            return Err("No sign-in was found. Nothing was saved.".into());
        }
        crate::workspace::parts::logins::available(&self.name)?;
        let present = file(&self.name)?.try_exists().map_err(|e| e.to_string())?;
        if present != self.before.is_some() || present && Some(load(&self.name)?) != self.before {
            return Err("This login changed. Open the window again.".into());
        }
        write(
            &self.name,
            &Login {
                cookies,
                storage,
                url: self.url.clone(),
                signed,
                confirmed: Some(crate::jobs::now()),
                account: self.account.clone(),
                ..Default::default()
            },
        )?;
        Ok(count)
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        // Asked to close, it leaves nothing running that would write to the profile while that is deleted.
        let _ = self.browser.call(None, "Browser.close", json!({}), Duration::from_secs(2));
        self.browser.stop();
    }
}

/// What a thread should take over from its login.
#[derive(Default)]
pub struct News {
    pub cookies: Vec<Value>,
    pub storage: Storage,
    /// When the file last changed.
    pub at: Option<Stamp>,
}
impl Taken {
    pub fn new(name: &str) -> Taken {
        Taken { name: name.into(), ..Default::default() }
    }
    /// Gives the login what this thread was given since, and returns what others gave it.
    pub fn share(&mut self, cookies: &[Value], storage: &Storage, live: bool) -> Result<News> {
        let mut login = load(&self.name)?;
        let generation = paths::key(&login.signed);
        if self.out && !live && self.generation == generation && self.seen == Login::default() {
            // A restart is not a new sign-in. Don't send the same credentials again.
            self.seen = login;
            return Ok(News { at: changed(&self.name), ..Default::default() });
        }
        let before = login.clone();
        let mut next = self.clone();
        next.generation = generation;
        let news = merge(&mut login, &mut next, cookies, storage, live);
        if login != before {
            write(&self.name, &login)?
        }
        *self = next;
        Ok(News { at: changed(&self.name), ..news })
    }
}

type Items<K> = BTreeMap<K, Value>;
fn by_name(cookies: &[Value]) -> Items<[String; 3]> {
    let text = |c: &Value, k: &str| c[k].as_str().unwrap_or_default().to_string();
    cookies.iter().map(|c| ([text(c, "domain"), text(c, "path"), text(c, "name")], c.clone())).collect()
}
fn by_key(storage: &Storage) -> Items<[String; 2]> {
    storage.iter().flat_map(|(o, items)| items.iter().map(move |(k, v)| ([o.clone(), k.clone()], json!(v)))).collect()
}
/// A cookie whose end only moves by seconds is the same one.
fn same(a: Option<&Value>, b: &Value) -> bool {
    let Some(a) = a else { return false };
    let end = |c: &Value| c["expires"].as_f64().unwrap_or(0.0);
    if a.is_string() { a == b } else { a["value"] == b["value"] && (end(a) - end(b)).abs() < 60.0 }
}
/// Sites the login is for: those it has cookies of, with the domains above and below them.
fn covers(login: &Login, host: &str) -> bool {
    let host = host.trim_start_matches('.');
    let under = |a: &str, b: &str| a == b || a.strip_suffix(b).is_some_and(|rest| rest.ends_with('.'));
    let hosts = login.cookies.iter().filter_map(|c| c["domain"].as_str()).chain(login.storage.keys().map(|o| host_of(o)));
    hosts.map(|h| h.trim_start_matches('.')).any(|h| under(h, host) || under(host, h))
}
fn host_of(origin: &str) -> &str {
    let host = origin.split("://").nth(1).unwrap_or(origin);
    host.split(':').next().unwrap_or(host)
}
/// `shared` takes the changes of `mine` since `seen`, and what remains different there is news.
fn meet<K: Ord + Clone>(shared: &mut Items<K>, seen: &Items<K>, mine: &Items<K>, give: impl Fn(&K) -> bool, all: bool) -> Items<K> {
    for (k, v) in mine {
        // A late background update must not overwrite another thread's newer copy.
        if shared.get(k) == seen.get(k) && !same(seen.get(k), v) && give(k) {
            shared.insert(k.clone(), v.clone());
        }
    }
    // What the thread deleted stays deleted there, and in the login.
    let news = shared.iter().filter(|(k, v)| !same(mine.get(k), v) && (all || !same(seen.get(k), v)));
    news.map(|(k, v)| (k.clone(), v.clone())).collect()
}
fn merge(login: &mut Login, taken: &mut Taken, cookies: &[Value], storage: &Storage, live: bool) -> News {
    let signed = login.signed != taken.seen.signed;
    let give = !signed && !taken.out;
    let known = login.clone();

    let mut shared = by_name(&login.cookies);
    // Let the browser apply expiry. A clock jump must not destroy the saved copy.
    let new_cookies = meet(&mut shared, &by_name(&taken.seen.cookies), &by_name(cookies), |k| give && covers(&known, &k[0]), signed);
    login.cookies = shared.into_values().collect();

    let mut shared = by_key(&login.storage);
    let seen = by_key(&taken.seen.storage);
    let new_storage = meet(&mut shared, &seen, &by_key(storage), |k| give && covers(&known, host_of(&k[0])), signed);
    let nest = |items: Items<[String; 2]>| {
        let mut out = Storage::new();
        for ([origin, key], value) in items {
            out.entry(origin).or_default().insert(key, value.as_str().unwrap_or_default().into());
        }
        out
    };
    login.storage = nest(shared.clone());

    let old = std::mem::replace(&mut taken.seen, login.clone());
    let news = News { cookies: new_cookies.into_values().collect(), storage: nest(new_storage.clone()), at: None };
    if signed || !news.cookies.is_empty() {
        taken.out = false
    }
    if live && !signed {
        // Writing it under open pages is slow and could undo their work. It is still news when they next open.
        let mut later = shared;
        for key in new_storage.into_keys() {
            match by_key(&old.storage).remove(&key) {
                Some(value) => later.insert(key, value),
                None => later.remove(&key),
            };
        }
        taken.seen.storage = nest(later);
        return News { storage: Storage::new(), ..news };
    }
    news
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cookie(name: &str, value: &str, domain: &str) -> Value {
        json!({ "name": name, "value": value, "domain": domain, "path": "/" })
    }
    fn values(cookies: &[Value]) -> Vec<&str> {
        cookies.iter().map(|c| c["value"].as_str().unwrap()).collect()
    }
    fn start() -> (Login, Taken, Vec<Value>) {
        let login = Login { cookies: vec![cookie("sid", "1", ".shop.com")], signed: "a".into(), ..Default::default() };
        let mut taken = Taken::new("shop");
        let news = merge(&mut login.clone(), &mut taken, &[], &Storage::new(), false);
        assert_eq!(values(&news.cookies), ["1"]);
        (login, taken, news.cookies)
    }
    #[test]
    fn a_renewed_cookie_goes_to_the_login_and_from_there_to_others() {
        let (mut login, mut one, _) = start();
        let mut two = one.clone();
        merge(&mut login, &mut one, &[cookie("sid", "2", ".shop.com"), cookie("ad", "x", ".ads.com")], &Storage::new(), true);
        assert_eq!(values(&login.cookies), ["2"], "and only cookies of its sites");
        let news = merge(&mut login, &mut two, &[cookie("sid", "1", ".shop.com")], &Storage::new(), true);
        assert_eq!(values(&news.cookies), ["2"]);
        assert!(merge(&mut login, &mut two, &[cookie("sid", "2", ".shop.com")], &Storage::new(), true).cookies.is_empty());
    }
    #[test]
    fn a_thread_that_was_signed_out_changes_nothing_until_the_user_signs_in_again() {
        let (mut login, mut one, _) = start();
        one.out = true;
        let nobody = [cookie("sid", "nobody", ".shop.com")];
        assert!(merge(&mut login, &mut one, &nobody, &Storage::new(), true).cookies.is_empty());
        assert_eq!(values(&login.cookies), ["1"]);
        login = Login { cookies: vec![cookie("sid", "3", ".shop.com")], signed: "b".into(), ..Default::default() };
        assert_eq!(values(&merge(&mut login, &mut one, &nobody, &Storage::new(), true).cookies), ["3"]);
        assert_eq!(values(&login.cookies), ["3"]);
        assert!(!one.out);
    }
    #[test]
    fn a_cookie_deleted_in_one_thread_stays_in_the_login() {
        let (mut login, mut one, _) = start();
        assert!(merge(&mut login, &mut one, &[], &Storage::new(), true).cookies.is_empty());
        assert_eq!(values(&login.cookies), ["1"]);
    }
    #[test]
    fn storage_reaches_open_pages_only_after_a_new_sign_in_and_others_when_they_open() {
        let (mut login, mut one, mine) = start();
        let mut two = one.clone();
        let token = |v: &str| Storage::from([("https://app.shop.com".into(), BTreeMap::from([("token".into(), v.into())]))]);
        merge(&mut login, &mut one, &mine, &token("t1"), true);
        assert_eq!(login.storage, token("t1"));
        assert!(merge(&mut login, &mut two, &mine, &Storage::new(), true).storage.is_empty());
        assert_eq!(merge(&mut login, &mut two, &mine, &Storage::new(), false).storage, token("t1"));
    }
}
