//! What belongs to one thread: a browser context, its tabs, and what is kept of them on disk.
pub mod room;
mod sleep;
mod undo;
pub mod upload;
use crate::browser::{Browser, light};
use crate::login::{self, Storage, Taken};
use crate::paths::{self, Result, TempDir};
use crate::script::{self, Events, Outcome, Script};
use crate::workspace::parts::logins::vault;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::PathBuf;
use std::sync::Condvar;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
pub use undo::review;

pub const SOON: Duration = Duration::from_secs(10);

#[cfg(target_os = "linux")]
fn profiles() -> PathBuf {
    PathBuf::from("/dev/shm").join(format!("bloodline-{}-{}", unsafe { libc::getuid() }, paths::key(&paths::state().to_string_lossy())))
}
pub fn clean_profiles() {
    // Only the daemon with the home lock can launch a browser here.
    #[cfg(target_os = "linux")]
    if paths::private_dir(&profiles()).is_ok() {
        let _ = fs::remove_dir_all(profiles());
    }
}
// A file lock around merge alone is too late: both pages have already
// sent the same single-use cookie. Hold the turn through the final save.
// Quarantined jobs must still be able to join a shared reconnect.
pub(crate) struct Turn(String);
pub fn reserve(name: &str) -> Result<Turn> {
    ACTIVE.lock().unwrap().insert(name.into()).then(|| Turn(name.into())).ok_or_else(|| "This sign-in is in use.".into())
}
static ACTIVE: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
static NEXT: Condvar = Condvar::new();
pub fn wake() {
    let _guard = ACTIVE.lock().unwrap();
    NEXT.notify_all();
}
impl Drop for Turn {
    fn drop(&mut self) {
        ACTIVE.lock().unwrap().remove(&self.0);
        NEXT.notify_all();
    }
}
pub fn run(script: &Script, session: &Mutex<Session>, engines: &Engines, events: Events) -> Outcome {
    let take = || -> Result<Option<Turn>> {
        let name = {
            let mut s = session.lock().unwrap();
            s.ready()?;
            s.saved.login.as_ref().filter(|l| !l.out).map(|l| l.name.clone())
        };
        let Some(name) = name else { return Ok(None) };
        let mut running = ACTIVE.lock().unwrap();
        loop {
            let left = script.end.lock().unwrap().saturating_duration_since(Instant::now());
            if script.cancelled.load(std::sync::atomic::Ordering::Relaxed) || left.is_zero() {
                return Err("Stopped while another job used this sign-in.".into());
            }
            if !running.contains(&name) {
                break;
            }
            running = NEXT.wait_timeout(running, left).unwrap().0;
        }
        running.insert(name.clone());
        Ok(Some(Turn(name)))
    };
    let _turn = match take() {
        Ok(turn) => turn,
        Err(e) => return Outcome { error: Some(e), ..Default::default() },
    };
    let mut out = script::run(script, session, engines, events);
    let mut s = session.lock().unwrap();
    if (out.state_changed || s.saved.login.is_some())
        && let Err(e) = s.save()
    {
        out.notes.push(format!("Could not save this session: {e}"));
    }
    out
}

/// Chrome can leave cookies and local storage in a profile on a crash.
pub fn profile() -> Result<TempDir> {
    #[cfg(target_os = "linux")]
    {
        paths::private_dir(&profiles())?;
        let dir = profiles().join(paths::random());
        paths::private_dir(&dir)?;
        Ok(TempDir(dir))
    }
    #[cfg(not(target_os = "linux"))]
    TempDir::new()
}

/// Chrome and Blood share a process, never a context. Lightpanda can't
/// isolate contexts, so has only a registry for shutdown.
#[derive(Default)]
pub struct Engines {
    light: light::Light,
    blood: Mutex<Option<Shared>>,
    chrome: Mutex<Option<Shared>>,
    firefox: Mutex<Option<Shared>>,
}
struct Shared {
    browser: Arc<Browser>,
    _profile: Option<TempDir>,
}
impl Engines {
    pub fn get(&self, name: &str) -> Result<Arc<Browser>> {
        let mut slot = match name {
            light::NAME => return self.light.open(),
            "chrome" => &self.chrome,
            "firefox" => &self.firefox,
            "blood" => &self.blood,
            _ => return Err("Choose blood, lightpanda, chrome or firefox.".into()),
        }
        .lock()
        .unwrap();
        if let Some(b) = slot.as_ref().filter(|b| b.browser.alive()) {
            return Ok(b.browser.clone());
        }
        let profile = matches!(name, "chrome" | "firefox").then(profile).transpose()?;
        let browser = match (name, &profile) {
            ("chrome", Some(dir)) => Browser::chrome(&dir.0, None, "")?,
            ("firefox", Some(dir)) => Browser::firefox(&dir.0)?,
            _ => Browser::blood()?,
        };
        *slot = Some(Shared { browser: browser.clone(), _profile: profile });
        Ok(browser)
    }
    pub fn running(&self) -> Vec<&'static str> {
        let alive = |slot: &Mutex<Option<Shared>>| slot.lock().unwrap().as_ref().is_some_and(|b| b.browser.alive());
        [
            (alive(&self.blood), "blood"),
            (self.light.running(), light::NAME),
            (alive(&self.chrome), "chrome"),
            (alive(&self.firefox), "firefox"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect()
    }
    pub fn stop(&self) {
        self.sweep(false)
    }
    pub fn stop_unused(&self) {
        self.sweep(true)
    }
    fn sweep(&self, unused: bool) {
        self.light.stop(unused);
        for slot in [&self.chrome, &self.firefox, &self.blood] {
            if let Some(b) = slot.lock().unwrap().take_if(|b| !unused || Arc::strong_count(&b.browser) <= 2) {
                b.browser.stop()
            }
        }
    }
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default, rename_all = "camelCase")]
pub struct Saved {
    pub key: String,
    pub used: Option<f64>,
    pub engine: String,
    pub read_only: bool,
    cookies: Vec<Value>,
    storage: Storage,
    /// The saved login it is signed in with.
    pub login: Option<Taken>,
    pub state: Map<String, Value>,
    /// The last known address of each named tab.
    pub tabs: BTreeMap<String, String>,
    /// One of his secrets was typed here, so it may be signed in as him.
    pub his: bool,
}
impl Saved {
    fn plain(&self) -> bool {
        !vault::enrolled()
            && self.cookies.iter().all(|c| c["domain"] == "127.0.0.1" && self.tabs.values().any(|u| vault::local(u)))
            && self.storage.keys().all(|u| vault::local(u))
    }
}
#[derive(Clone)]
pub struct Tab {
    pub target: String,
    pub session: String,
}
struct Context {
    browser: Arc<Browser>,
    id: String,
}
/// Values and names of the secrets it has used, to keep them out of results.
pub type Secrets = Arc<Mutex<Vec<(String, String)>>>;
pub struct Session {
    pub unpicked: bool,
    file: PathBuf,
    unavailable: Option<String>,
    pub saved: Saved,
    context: Option<Context>,
    pub tabs: HashMap<String, Tab>,
    origins: BTreeSet<String>,
    /// The last outline of each tab, with its address.
    pub outlines: HashMap<String, crate::outline::Snapshot>,
    pub secrets: Secrets,
    /// When the file of its login last changed, as far as it knows.
    met: Option<login::Stamp>,
    revision: Option<String>,
    pub sealed: bool,
    pub temporary: bool,
    pub approved: Option<String>,
    /// Its cookies are only here: without a key they don't go to disk.
    pub unsealed: bool,
}

impl Session {
    pub fn load(key: &str) -> Session {
        let file = paths::state().join("threads").join(paths::key(key) + ".json");
        let read = || -> Result<Saved> {
            if !file.try_exists().map_err(|e| e.to_string())? {
                return Ok(Saved::default());
            }
            let saved: Saved = serde_json::from_slice(&vault::read(&file)?).map_err(|_| "This thread file could not be read.")?;
            if !vault::unlocked() && !saved.plain() {
                return Err("Unlock sign-ins before using this thread.".into());
            }
            Ok(saved)
        };
        let (mut saved, unavailable) = match read() {
            Ok(s) => (s, None),
            Err(e) => (Saved::default(), Some(e)),
        };
        saved.key = key.into();
        let unpicked = saved.engine.is_empty() && unavailable.is_none();
        if saved.engine.is_empty() {
            saved.engine = "blood".into()
        }
        // Older thread files contained both a cookie jar and Taken.seen.
        // Never revive either copy in preference to the reviewed snapshot.
        if saved.login.is_some() {
            saved.cookies.clear();
            saved.storage.clear();
        }
        Session {
            unpicked,
            file,
            unavailable,
            saved,
            context: None,
            tabs: HashMap::new(),
            origins: BTreeSet::new(),
            outlines: HashMap::new(),
            secrets: Arc::default(),
            met: None,
            revision: None,
            sealed: false,
            temporary: false,
            approved: None,
            unsealed: false,
        }
    }
    pub(crate) fn ready(&mut self) -> Result<()> {
        if self.unavailable.is_some() {
            *self = Self::load(&self.saved.key);
            if let Some(e) = &self.unavailable {
                return Err(e.clone());
            }
        }
        Ok(())
    }
    // A task owns a throwaway browser. Its public pages never need vault storage.
    fn disposable(&self) -> bool {
        let key = &self.saved.key;
        (key.starts_with("task-") || key.starts_with("routine:")) && key.contains('~')
    }
    pub fn private(&self) -> bool {
        self.temporary || self.saved.login.is_some() || self.approved.is_some() || self.file.try_exists().unwrap_or(true)
    }
    pub fn is_open(&self) -> bool {
        self.context.is_some()
    }
    /// While it lives.
    pub fn browser(&self) -> Option<Arc<Browser>> {
        self.context.as_ref().map(|c| c.browser.clone()).filter(|b| b.alive())
    }
    pub fn engine(&self) -> &str {
        &self.saved.engine
    }
    pub fn lent(&self) -> bool {
        self.context.as_ref().is_some_and(|c| c.browser.cdp.get().is_some())
    }
    pub fn prepare(&self, engines: &Engines, engine: Option<&str>, login: bool) -> Result<()> {
        if engine.unwrap_or(self.engine()) == light::NAME {
            self.public_only(login)?;
            paths::which(light::NAME).ok_or("Lightpanda was not found on PATH.")?;
        } else if let Some(name) = engine {
            engines.get(name)?;
        }
        Ok(())
    }
    fn public_only(&self, login: bool) -> Result<()> {
        if login || self.temporary || self.saved.login.is_some() || self.saved.his || self.approved.is_some() || self.disposable() {
            return Err(light::PUBLIC.into());
        }
        Ok(())
    }
    pub fn read_only(&self) -> bool {
        self.engine() == light::NAME || self.saved.read_only || paths::config().map_or(true, |c| c.access == "read")
    }

    /// An agent's own session that acts in nobody's name: no sign-in, and not a task or routine of the workspace.
    pub fn free(&self) -> bool {
        let key = &self.saved.key;
        !(self.read_only()
            || self.temporary
            || self.saved.login.is_some()
            || self.approved.is_some()
            || self.saved.his
            || key.starts_with("task-")
            || key.starts_with("routine:"))
    }

    /// Something of his was typed into `tab`, or he had it in his own hands. From here on no page of this session sends anything without a yes.
    pub fn now_his(&mut self, tab: &Tab) -> Result<()> {
        self.saved.his = true;
        let Some(c) = &self.context else { return Ok(()) };
        c.browser.strict(&tab.target);
        for tab in self.tabs.values().chain([tab]).filter(|_| self.engine() == "blood") {
            c.browser.call(Some(&tab.session), "Fetch.enable", json!({ "patterns": [{ "urlPattern": "*" }] }), SOON)?;
            c.browser.call(Some(&tab.session), "Network.setBypassServiceWorker", json!({ "bypass": true }), SOON)?;
        }
        Ok(())
    }

    /// The browser and context, and whether an earlier browser was lost.
    pub fn open(&mut self, engines: &Engines) -> Result<(Arc<Browser>, String, bool)> {
        self.ready()?;
        if vault::enrolled() && !vault::unlocked() && self.private() {
            return Err("Sign-ins are locked. Run bloodline ws login.unlock.".into());
        }
        if let Some(l) = &self.saved.login {
            crate::workspace::parts::logins::available(&l.name)?
        }
        if self.engine() == light::NAME {
            self.public_only(false)?;
        }
        self.unpicked = false;
        self.saved.used = Some(crate::jobs::now());
        let lost = self.context.as_ref().is_some_and(|c| !c.browser.alive());
        if lost {
            self.drop_pages()
        }
        if self.context.is_none() {
            if let Some(l) = &self.saved.login {
                crate::workspace::parts::logins::bring::freshen(&l.name)
            }
            self.meet_login()?;
            let browser = engines.get(self.engine())?;
            let made = browser.call(None, "Target.createBrowserContext", json!({}), SOON)?;
            let id = made["browserContextId"].as_str().ok_or("The browser made no context.")?.to_string();
            if self.engine() == "chrome" {
                browser.deny_downloads(&id)?;
            }
            if !self.saved.cookies.is_empty() {
                browser.call(None, "Storage.setCookies", json!({ "browserContextId": id, "cookies": self.saved.cookies }), SOON)?;
            }
            self.context = Some(Context { browser, id });
            self.restore_storage(&self.saved.storage).inspect_err(|_| self.close())?;
        } else if self.saved.login.as_ref().is_some_and(|l| login::changed(&l.name) != self.met) {
            self.save()?
        }
        let c = self.context.as_ref().unwrap();
        Ok((c.browser.clone(), c.id.clone(), lost))
    }
    pub fn new_tab(&mut self, engines: &Engines) -> Result<Tab> {
        let (browser, id, _) = self.open(engines)?;
        // Chrome throttles input to hidden tabs. Separate headless windows stay visible to the renderer.
        let mut options = json!({ "url": "about:blank", "browserContextId": id });
        if self.engine() == "chrome" {
            options["newWindow"] = true.into()
        }
        let made = browser.call(None, "Target.createTarget", options, SOON)?;
        let tab = attach(&browser, made["targetId"].as_str().unwrap_or_default())?;
        browser.watch_load(&tab.session);
        let on = Some(tab.session.as_str());
        if self.read_only() || self.engine() == "blood" && !self.free() {
            browser.call(on, "Fetch.enable", json!({ "patterns": [{ "urlPattern": "*" }] }), SOON)?;
            browser.call(on, "Network.setBypassServiceWorker", json!({ "bypass": true }), SOON)?;
            browser.strict(&tab.target);
        } else if self.engine() == "blood" {
            // Only what is always a read, so that ads can be left out.
            let reads = ["Script", "Image"].map(|t| json!({ "urlPattern": "*", "resourceType": t }));
            browser.call(on, "Fetch.enable", json!({ "patterns": reads }), SOON)?;
        }
        if self.engine() == "blood" {
            crate::workspace::parts::calm::hide(&browser, &tab.session)
        }
        Ok(tab)
    }
    fn restore_storage(&self, storage: &Storage) -> Result<()> {
        let Some(c) = self.context.as_ref().filter(|_| !storage.is_empty()) else { return Ok(()) };
        let chrome = self.engine() != "blood";
        let made = c.browser.call(None, "Target.createTarget", json!({ "url": "about:blank", "browserContextId": c.id }), SOON)?;
        let tab = attach(&c.browser, made["targetId"].as_str().unwrap_or_default())?;
        restore(&c.browser, &tab, storage, chrome)?;
        c.browser.call(None, "Target.closeTarget", json!({ "targetId": tab.target }), SOON).map(drop)
    }
    /// A named tab, and the address to bring it back to when it is a saved one.
    pub fn tab(&mut self, name: &str, engines: &Engines) -> Result<(Tab, Option<String>)> {
        self.open(engines)?;
        if let Some(tab) = self.tabs.get(name) {
            return Ok((tab.clone(), None));
        }
        let tab = self.new_tab(engines)?;
        self.tabs.insert(name.into(), tab.clone());
        Ok((tab, self.saved.tabs.get(name).cloned()))
    }
    pub fn close_tab(&mut self, target: &str) {
        self.outlines.remove(target);
        for (name, _) in self.tabs.extract_if(|_, t| t.target == target) {
            self.saved.tabs.remove(&name);
        }
        if let Some(c) = &self.context {
            let _ = c.browser.call(None, "Target.closeTarget", json!({ "targetId": target }), SOON);
        }
    }
    pub fn visited(&mut self, url: &str) {
        if let Some(origin) = origin(url) {
            self.origins.insert(origin.into());
        }
    }
    pub fn addresses(&self) -> BTreeMap<String, String> {
        let mut all = self.saved.tabs.clone();
        if let Some(c) = &self.context {
            for (name, tab) in &self.tabs {
                let url = url_of(&c.browser, &tab.target);
                if url.starts_with("http") {
                    all.insert(name.clone(), url);
                } else if !url.is_empty() {
                    all.remove(name);
                }
            }
        }
        all
    }

    pub fn save(&mut self) -> Result<()> {
        // Do not carry a sealed task's choices to the next page via a
        // shared cookie or local storage, even on idle or shutdown.
        if self.sealed || self.temporary {
            return Ok(());
        }
        self.ready()?;
        if self.browser().is_some() {
            // The client may have opened or closed tabs. Reconcile on all
            // save paths, including session stop, idle and daemon shutdown.
            if let Some(c) = self.context.as_ref().filter(|c| c.browser.cdp.get().is_some()) {
                let tabs = tabs(&c.browser, &c.id)?;
                let names: HashMap<_, _> = self.tabs.drain().map(|(n, t)| (t.target, n)).collect();
                self.saved.tabs.clear();
                for tab in tabs {
                    let name = names.get(&tab.target).cloned().unwrap_or_else(|| format!("tab-{}", &tab.target[..8]));
                    self.tabs.insert(name, tab);
                }
            }
            self.saved.tabs = self.addresses();
            self.origins.extend(self.saved.tabs.values().filter_map(|url| origin(url)).map(String::from));
            let c = self.context.as_ref().unwrap();
            let got = c.browser.call(None, "Storage.getCookies", json!({ "browserContextId": c.id }), SOON)?;
            self.saved.cookies = got["cookies"].as_array().into_iter().flatten().map(cookie).collect();
            for tab in self.tabs.values().cloned().collect::<Vec<_>>() {
                self.keep_storage(&tab)
            }
        }
        // A browser that died has told us what it could before.
        self.meet_login()?;
        self.write()
    }
    /// Gives its login what this thread was given, and takes over what others were.
    fn meet_login(&mut self) -> Result<()> {
        let live = self.browser().is_some();
        let Some(login) = &mut self.saved.login else { return Ok(()) };
        let _lock = login::lock()?;
        let changed = login::changed(&login.name);
        if changed.is_none() {
            self.close();
            self.saved.cookies.clear();
            self.saved.storage.clear();
            self.saved.login = None;
            self.revision = None;
            return Err("The saved login was removed. Open a new session.".into());
        }
        if changed != self.met || self.revision.is_none() {
            let signed = login::load(&login.name)?.signed;
            if self.approved.as_ref().is_some_and(|expected| *expected != signed) {
                return Err("The sign-in changed. Review it again.".into());
            }
            if self.revision.as_ref().is_some_and(|old| *old != signed) {
                // A replacement is not a patch. Credentials absent from the new snapshot must go too.
                if let Some(c) = &self.context {
                    c.browser.call(None, "Storage.clearCookies", json!({"browserContextId":c.id}), SOON)?;
                    for tab in self.tabs.values() {
                        for origin in self.saved.storage.keys() {
                            let key = json!({"storageId":{"securityOrigin":origin,"isLocalStorage":true}});
                            let _ = c.browser.call(Some(&tab.session), "DOMStorage.clear", key, SOON);
                        }
                    }
                }
                self.saved.cookies.clear();
                self.saved.storage.clear();
            }
            self.revision = Some(signed);
        }
        let news = login.share(&self.saved.cookies, &self.saved.storage, live)?;
        self.met = news.at;
        let key = |c: &Value| ["domain", "path", "name"].map(|k| c[k].as_str().unwrap_or_default().to_string());
        self.saved.cookies.retain(|c| !news.cookies.iter().any(|n| key(n) == key(c)));
        self.saved.cookies.extend(news.cookies.iter().cloned());
        for (origin, items) in &news.storage {
            self.saved.storage.entry(origin.clone()).or_default().extend(items.clone())
        }
        if let Some(c) = self.context.as_ref().filter(|_| live) {
            if !news.cookies.is_empty() {
                let cookies = json!({ "browserContextId": c.id, "cookies": news.cookies });
                c.browser.call(None, "Storage.setCookies", cookies, SOON)?;
            }
            self.restore_storage(&news.storage).inspect_err(|_| self.close())?
        }
        Ok(())
    }
    /// Whoever has the cookies of a sign-in is signed in. Their values are no more for an agent to see than a password.
    pub fn hide_cookies(&self) {
        let Some(c) = self.context.as_ref().filter(|c| (self.temporary || self.saved.login.is_some()) && c.browser.alive()) else { return };
        let got = c.browser.call(None, "Storage.getCookies", json!({ "browserContextId": c.id }), SOON).unwrap_or_default();
        let mut secrets = self.secrets.lock().unwrap();
        for c in got["cookies"].as_array().into_iter().flatten() {
            let value = c["value"].as_str().unwrap_or_default();
            if value.len() >= 16 && !secrets.iter().any(|(v, _)| v == value) {
                secrets.push((value.into(), format!("cookie {}", c["name"].as_str().unwrap_or_default())))
            }
        }
    }
    /// Signs this session in as it is, with its pages open.
    pub fn sign_in(&mut self, name: &str) -> Result<()> {
        self.met = None;
        self.revision = Some(String::new());
        self.saved.login = Some(Taken::new(name));
        self.save()
    }
    /// Blood answers for any site from any tab, Chrome only for the one the tab is on. What gets no answer stays as it was saved.
    pub fn keep_storage(&mut self, tab: &Tab) {
        let Some(c) = &self.context else { return };
        for origin in &self.origins {
            let id = json!({ "storageId": { "securityOrigin": origin, "isLocalStorage": true } });
            if let Ok(got) = c.browser.call(Some(&tab.session), "DOMStorage.getDOMStorageItems", id, SOON) {
                let entries = got["entries"].as_array().into_iter().flatten();
                let items: BTreeMap<_, _> =
                    entries.filter_map(|e| Some((e[0].as_str()?.to_string(), e[1].as_str()?.to_string()))).collect();
                if items.is_empty() {
                    self.saved.storage.remove(origin);
                } else {
                    self.saved.storage.insert(origin.clone(), items);
                }
            }
        }
    }
    fn write(&mut self) -> Result<()> {
        // Never replace an encrypted thread or fall back to plaintext. A
        // new public context can stay in memory while the vault is locked.
        if (self.disposable() || vault::enrolled() && !vault::unlocked()) && !self.private() {
            return Ok(());
        }
        let _lock = login::lock()?;
        let s = &mut self.saved;
        if let Some(l) = &s.login {
            crate::workspace::parts::logins::available(&l.name)?
        }
        // Before login.protect there is no key. The rest is saved, and the cookies last as long as this daemon.
        self.unsealed = s.login.is_none() && !vault::enrolled() && !s.plain();
        let bytes = if s.login.is_some() || self.unsealed {
            let jar = std::mem::take(&mut s.cookies);
            let storage = std::mem::take(&mut s.storage);
            let data = serde_json::to_vec(s);
            s.cookies = jar;
            s.storage = storage;
            data
        } else {
            serde_json::to_vec(s)
        };
        let plain = if s.login.is_some() || self.unsealed { !vault::enrolled() } else { s.plain() };
        vault::write(&self.file, bytes.map_err(|e| e.to_string())?, plain)
    }
    /// Closes the pages. What `save` wrote brings them back.
    pub fn close(&mut self) {
        if let Some(c) = self.context.take() {
            if self.engine() == light::NAME || c.browser.cdp.get().is_some() {
                c.browser.stop();
            } else {
                c.browser.begin(&c.id, false);
                let _ = c.browser.call(None, "Target.disposeBrowserContext", json!({ "browserContextId": c.id }), SOON);
            }
        }
        self.drop_pages();
    }
    fn drop_pages(&mut self) {
        self.context = None;
        self.tabs.clear();
        self.outlines.clear();
    }
    pub fn forget(&mut self) {
        let _ = fs::remove_file(&self.file);
        self.close();
        *self = Session::load(&self.saved.key);
    }

    // Only the reviewed origin, in a fresh task context. Never serialized,
    // even if the user sets up storage while this task is running.
    pub fn once(&mut self, window: &Guest, url: &str) -> Result<()> {
        if self.is_open() || self.private() || !self.disposable() || !window.browser.alive() {
            return Err("The task or sign-in window changed.".into());
        }
        let (cookies, storage) = capture(&window.browser, url)?;
        if cookies.is_empty() && storage.values().all(|m| m.is_empty()) {
            return Err("No sign-in was found.".into());
        }
        self.temporary = true;
        self.saved.cookies = cookies;
        self.saved.storage = storage;
        Ok(())
    }
    /// Starts over, signed in. Save once with the new engine and access, never in between.
    pub fn use_login(&mut self, name: &str) -> Result<()> {
        login::load(name)?;
        self.met = None;
        self.revision = None;
        self.saved = Saved {
            used: None,
            cookies: vec![],
            storage: Storage::new(),
            tabs: BTreeMap::new(),
            login: Some(Taken::new(name)),
            ..self.saved.clone()
        };
        Ok(())
    }
}

pub fn restore(browser: &Browser, tab: &Tab, storage: &Storage, chrome: bool) -> Result<()> {
    let on = Some(tab.session.as_str());
    if chrome {
        // Chrome only writes the storage of a page that is open, so each site gets an empty one that never leaves this machine.
        browser.blank.lock().unwrap().insert(tab.session.clone());
        browser.call(on, "Fetch.enable", json!({ "patterns": [{ "urlPattern": "*" }] }), SOON)?;
    }
    for (origin, items) in storage {
        if self::origin(origin) != Some(origin) {
            return Err("The browser could not restore storage. A saved site address is invalid.".into());
        }
        if chrome {
            browser.call(on, "Page.navigate", json!({ "url": origin }), SOON)?;
        }
        sleep::put(browser, tab, origin, items)?;
    }
    if chrome {
        browser.blank.lock().unwrap().remove(&tab.session);
        browser.call(on, "Fetch.disable", json!({}), SOON)?;
    }
    Ok(())
}

/// Keep the reviewed site only. A popup for a different account or
/// identity provider must never turn into a second sign-in for the agent.
pub fn capture(browser: &Browser, url: &str) -> Result<(Vec<Value>, Storage)> {
    let url = login::sign_in_address(url)?;
    let site = url.origin().ascii_serialization();
    let host = url.host_str().ok_or("Missing sign-in site.")?;
    // He may press Save while the page after the sign-in is still landing.
    let end = Instant::now() + Duration::from_secs(3);
    let page = loop {
        let list = browser.call(None, "Target.getTargets", json!({}), SOON)?;
        let mut open = list["targetInfos"].as_array().into_iter().flatten();
        if let Some(page) = open.find(|t| t["type"] == "page" && t["url"].as_str().and_then(origin) == Some(&site)) {
            break page.clone();
        }
        if Instant::now() > end {
            return Err("Return to the requested site before saving. Nothing was changed.".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let tab = attach(browser, page["targetId"].as_str().ok_or("The window closed.")?)?;
    let found = browser.call(
        Some(&tab.session),
        "DOMStorage.getDOMStorageItems",
        json!({"storageId":{"securityOrigin":site,"isLocalStorage":true}}),
        SOON,
    )?;
    let items = BTreeMap::<String, String>::from_iter(
        serde_json::from_value::<Vec<(String, String)>>(found["entries"].clone()).map_err(|_| "Could not read site storage.")?,
    );
    let got = browser.call(None, "Storage.getCookies", json!({}), SOON)?;
    let cookies = got["cookies"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| {
            c["partitionKey"].is_null()
                && c["domain"].as_str().is_some_and(|d| d == host || d.starts_with('.') && (host.ends_with(d) || host == &d[1..]))
        })
        .map(cookie)
        .collect();
    Ok((cookies, Storage::from([(site, items)])))
}

/// The temporary account stays inside its own window. No capture, merge or save.
pub struct Guest {
    pub browser: Arc<Browser>,
    _profile: TempDir,
}
impl Guest {
    pub fn open(url: &str) -> Result<Self> {
        let profile = profile()?;
        let browser = Browser::chrome(&profile.0, Some(url), "")?;
        Ok(Self { browser, _profile: profile })
    }
    pub fn tab(&self) -> Result<Tab> {
        let targets = self.browser.call(None, "Target.getTargets", json!({}), SOON)?;
        let pages: Vec<_> = targets["targetInfos"].as_array().into_iter().flatten().filter(|t| t["type"] == "page").collect();
        let [page] = pages.as_slice() else { return Err("Leave only the signed-in page open.".into()) };
        // From here on the agent is in it, and it may only read.
        self.browser.guard(Duration::from_secs(5))?;
        let tab = attach(&self.browser, page["targetId"].as_str().ok_or("Window closed.")?)?;
        self.browser.call(Some(&tab.session), "Network.setBypassServiceWorker", json!({"bypass":true}), SOON)?;
        self.browser.call(Some(&tab.session), "Fetch.enable", json!({}), SOON)?;
        self.browser.draft(&tab.target)?;
        Ok(tab)
    }
}
impl Drop for Guest {
    fn drop(&mut self) {
        let _ = self.browser.call(None, "Browser.close", json!({}), Duration::from_secs(2));
        self.browser.stop();
    }
}
pub fn attach(browser: &Browser, target: &str) -> Result<Tab> {
    let on = browser.call(None, "Target.attachToTarget", json!({ "targetId": target, "flatten": true }), SOON)?;
    let session = on["sessionId"].as_str().ok_or("The browser opened no page.")?.to_string();
    browser.call(Some(&session), "Page.enable", json!({}), SOON)?; // so that dialogs are answered
    Ok(Tab { target: target.into(), session })
}
/// All tabs of a context, with those that pages opened.
pub fn tabs(browser: &Browser, context: &str) -> Result<Vec<Tab>> {
    let list = browser.call(None, "Target.getTargets", json!({}), SOON)?;
    let mine = list["targetInfos"].as_array().into_iter().flatten().filter(|t| t["type"] == "page" && t["browserContextId"] == context);
    // One that is closing can't be attached to, and is no reason to leave out the others.
    Ok(mine.filter_map(|t| attach(browser, t["targetId"].as_str().unwrap_or_default()).ok()).collect())
}
/// Tabs that these opened, and those that they opened in turn.
pub fn opened_by(browser: &Browser, targets: &[Tab]) -> Vec<String> {
    let list = browser.call(None, "Target.getTargets", json!({}), SOON).unwrap_or_default();
    let mut all: Vec<_> = targets.iter().map(|t| t.target.clone()).collect();
    let mut i = 0;
    while i < all.len() {
        let mine = list["targetInfos"].as_array().into_iter().flatten().filter(|t| t["openerId"] == all[i].as_str());
        all.extend(mine.filter_map(|t| t["targetId"].as_str().map(String::from)).collect::<Vec<_>>());
        i += 1;
    }
    all.split_off(targets.len())
}
/// Whether he may sign in on the page that `tab` is on now. One on this computer is one he develops, and nobody's account.
pub fn others(browser: &Browser, tab: &Tab) -> bool {
    let url = url::Url::parse(&url_of(browser, &tab.target));
    url.is_ok_and(|u| u.host_str().is_some_and(|h| !matches!(h, "localhost" | "127.0.0.1" | "[::1]")))
}
/// Empty when the tab or its browser is gone.
pub fn url_of(browser: &Browser, target: &str) -> String {
    let mut url = String::new();
    // Between two pages Chrome gives an empty address for a moment. A page that closed has none at all.
    for _ in 0..40 {
        let info = browser.call(None, "Target.getTargetInfo", json!({ "targetId": target }), SOON).unwrap_or_default();
        url = info["targetInfo"]["url"].as_str().unwrap_or_default().into();
        if !url.is_empty() || info["targetInfo"].is_null() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    url
}
pub fn origin(url: &str) -> Option<&str> {
    let start = url.starts_with("http").then(|| url.find("://"))?? + 3;
    Some(&url[..url[start..].find(['/', '?', '#']).map_or(url.len(), |i| start + i)])
}
/// The parts of a cookie that can be set again.
pub fn cookie(c: &Value) -> Value {
    let mut keep: Map<String, Value> = ["name", "value", "domain", "path", "secure", "httpOnly", "sameSite"]
        .iter()
        .filter(|k| !c[**k].is_null())
        .map(|k| (k.to_string(), c[*k].clone()))
        .collect();
    if c["session"] != true {
        keep.insert("expires".into(), c["expires"].clone());
    }
    keep.into()
}
