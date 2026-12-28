//! Saved sign-ins. Sites renew their cookies as they are used, so what one thread gets goes back to the file for the others.
use crate::browser::Browser;
use crate::paths::{self, Result};
use crate::session::{self, SOON};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::time::SystemTime;
use std::{fs, thread, time::Duration};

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
}
/// What a thread has of a login, as it last saw it.
#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct Taken {
    pub name: String,
    seen: Login,
    /// The site showed this thread a sign-in page. What it has since then is no use to others.
    pub out: bool,
}
/// Held while a login is read and written, also by `bloodline login` in another process.
struct Lock(#[allow(dead_code)] fs::File);

fn file(name: &str) -> Result<PathBuf> {
    Ok(paths::state().join("logins").join(format!("{}.json", paths::safe_name(name)?)))
}
fn lock() -> Result<Lock> {
    let dir = paths::state().join("logins");
    paths::private_dir(&dir)?;
    let file = fs::File::create(dir.join(".lock")).map_err(|e| e.to_string())?;
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return Err("The saved logins are locked.".into());
    }
    Ok(Lock(file))
}
pub fn load(name: &str) -> Result<Login> {
    let text = fs::read(file(name)?).map_err(|_| format!("There is no saved login \"{name}\"."))?;
    serde_json::from_slice(&text).map_err(|e| format!("The saved login \"{name}\": {e}"))
}
fn write(name: &str, login: &Login) -> Result<()> {
    paths::write_private(&file(name)?, &serde_json::to_vec(login).map_err(|e| e.to_string())?)
}
pub fn changed(name: &str) -> Option<SystemTime> {
    file(name).ok()?.metadata().ok()?.modified().ok()
}

/// A window for the user to sign in to, with what an earlier sign-in left, so that the site still knows this device.
pub struct Window {
    pub browser: std::sync::Arc<Browser>,
    _profile: paths::TempDir,
    name: String,
    url: String,
}
impl Window {
    pub fn open(name: &str, url: &str) -> Result<Window> {
        paths::safe_name(name)?;
        let profile = paths::TempDir::new()?;
        let before = load(name).unwrap_or_default().cookies;
        let browser = Browser::chrome(&profile.0, Some(if before.is_empty() { url } else { "about:blank" }))?;
        let window = Window { browser, _profile: profile, name: name.into(), url: url.into() };
        if !before.is_empty() {
            window.browser.call(None, "Storage.setCookies", json!({ "cookies": before }), SOON)?;
            window.browser.call(None, "Target.createTarget", json!({ "url": url }), SOON)?;
        }
        Ok(window)
    }
    /// Keeps what the window holds, and says how many cookies that is.
    pub fn save(self) -> Result<usize> {
        let (cookies, storage) = session::capture(&self.browser)?;
        let count = cookies.len();
        let _lock = lock()?;
        write(&self.name, &Login { cookies, storage, url: self.url.clone(), signed: paths::random() })?;
        Ok(count)
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        // Asked to close, it leaves nothing running that would write to the profile while that is deleted.
        let _ = self.browser.call(None, "Browser.close", json!({}), Duration::from_secs(2));
        thread::sleep(Duration::from_millis(100));
        self.browser.stop();
    }
}

/// What a thread should take over from its login.
#[derive(Default)]
pub struct News {
    pub cookies: Vec<Value>,
    pub storage: Storage,
    /// When the file last changed.
    pub at: Option<SystemTime>,
}
impl Taken {
    pub fn new(name: &str) -> Taken {
        Taken { name: name.into(), ..Default::default() }
    }
    /// Gives the login what this thread was given since, and returns what others gave it.
    pub fn share(&mut self, cookies: &[Value], storage: &Storage, live: bool) -> Result<News> {
        let _lock = lock()?;
        let mut login = load(&self.name)?;
        let before = login.clone();
        let news = merge(&mut login, self, cookies, storage, live);
        if login != before {
            write(&self.name, &login)?
        }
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
        if !same(seen.get(k), v) && !same(shared.get(k), v) && give(k) {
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
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    let known = login.clone();

    let mut shared = by_name(&login.cookies);
    shared.retain(|_, c| c["expires"].as_f64().is_none_or(|end| end <= 0.0 || end > now));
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
