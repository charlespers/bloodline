//! What belongs to one thread: a browser context, its tabs, and what is kept of them on disk.
use crate::browser::Browser;
use crate::login::{self, Storage, Taken};
use crate::paths::{self, Result, TempDir};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

pub const SOON: Duration = Duration::from_secs(10);

/// The browsers, started when first needed.
#[derive(Default)]
pub struct Engines {
    blood: Mutex<Option<Arc<Browser>>>,
    chrome: Mutex<Option<(Arc<Browser>, TempDir)>>,
}
impl Engines {
    pub fn get(&self, name: &str) -> Result<Arc<Browser>> {
        if name == "chrome" {
            let mut slot = self.chrome.lock().unwrap();
            if slot.as_ref().is_none_or(|(b, _)| !b.alive()) {
                let profile = TempDir::new()?;
                *slot = Some((Browser::chrome(&profile.0, None)?, profile));
            }
            return Ok(slot.as_ref().unwrap().0.clone());
        }
        let mut slot = self.blood.lock().unwrap();
        if slot.as_ref().is_none_or(|b| !b.alive()) {
            *slot = Some(Browser::blood()?)
        }
        Ok(slot.as_ref().unwrap().clone())
    }
    pub fn running(&self) -> Vec<&'static str> {
        let blood = self.blood.lock().unwrap().is_some().then_some("blood");
        blood.into_iter().chain(self.chrome.lock().unwrap().is_some().then_some("chrome")).collect()
    }
    pub fn stop(&self) {
        if let Some((browser, _profile)) = self.chrome.lock().unwrap().take() {
            browser.stop()
        }
        if let Some(browser) = self.blood.lock().unwrap().take() {
            browser.stop()
        }
    }
    /// Those that only we and their own reading thread still hold.
    pub fn stop_unused(&self) {
        let unused = |b: &Arc<Browser>| Arc::strong_count(b) <= 2;
        if let Some((browser, _profile)) = self.chrome.lock().unwrap().take_if(|(b, _)| unused(b)) {
            browser.stop()
        }
        if let Some(browser) = self.blood.lock().unwrap().take_if(|b| unused(b)) {
            browser.stop()
        }
    }
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default, rename_all = "camelCase")]
pub struct Saved {
    key: String,
    pub engine: String,
    pub read_only: bool,
    cookies: Vec<Value>,
    storage: Storage,
    /// The saved login it is signed in with.
    pub login: Option<Taken>,
    pub state: Map<String, Value>,
    /// The last known address of each named tab.
    pub tabs: BTreeMap<String, String>,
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
    file: PathBuf,
    pub saved: Saved,
    context: Option<Context>,
    pub tabs: HashMap<String, Tab>,
    origins: BTreeSet<String>,
    /// The last outline of each tab, with its address.
    pub outlines: HashMap<String, (String, Vec<String>)>,
    pub secrets: Secrets,
    /// When the file of its login last changed, as far as it knows.
    met: Option<SystemTime>,
}

impl Session {
    pub fn load(key: &str) -> Session {
        let file = paths::state().join("threads").join(paths::key(key) + ".json");
        let mut saved: Saved = fs::read(&file).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
        saved.key = key.into();
        if saved.engine.is_empty() {
            saved.engine = "blood".into()
        }
        Session {
            file,
            saved,
            context: None,
            tabs: HashMap::new(),
            origins: BTreeSet::new(),
            outlines: HashMap::new(),
            secrets: Arc::default(),
            met: None,
        }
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
    pub fn read_only(&self) -> bool {
        self.saved.read_only || paths::config().is_ok_and(|c| c.access == "read")
    }

    /// The browser and context, and whether an earlier browser was lost.
    pub fn open(&mut self, engines: &Engines) -> Result<(Arc<Browser>, String, bool)> {
        let lost = self.context.as_ref().is_some_and(|c| !c.browser.alive());
        if lost {
            self.drop_pages()
        }
        if self.context.is_none() {
            let browser = engines.get(self.engine())?;
            let made = browser.call(None, "Target.createBrowserContext", json!({}), SOON)?;
            let id = made["browserContextId"].as_str().ok_or("The browser made no context.")?.to_string();
            self.meet_login()?;
            if !self.saved.cookies.is_empty() {
                browser.call(None, "Storage.setCookies", json!({ "browserContextId": id, "cookies": self.saved.cookies }), SOON)?;
            }
            self.context = Some(Context { browser, id });
            self.restore_storage(&self.saved.storage)?;
        } else if self.saved.login.as_ref().is_some_and(|l| login::changed(&l.name) != self.met) {
            self.save()?
        }
        let c = self.context.as_ref().unwrap();
        Ok((c.browser.clone(), c.id.clone(), lost))
    }
    pub fn new_tab(&mut self, engines: &Engines) -> Result<Tab> {
        let (browser, id, _) = self.open(engines)?;
        let made = browser.call(None, "Target.createTarget", json!({ "url": "about:blank", "browserContextId": id }), SOON)?;
        let tab = attach(&browser, made["targetId"].as_str().unwrap_or_default())?;
        let on = Some(tab.session.as_str());
        if self.read_only() {
            browser.call(on, "Fetch.enable", json!({ "patterns": [{ "urlPattern": "*" }] }), SOON)?;
            browser.call(on, "Network.setBypassServiceWorker", json!({ "bypass": true }), SOON)?;
        }
        Ok(tab)
    }
    fn restore_storage(&self, storage: &Storage) -> Result<()> {
        let Some(c) = self.context.as_ref().filter(|_| !storage.is_empty()) else { return Ok(()) };
        let chrome = self.engine() == "chrome";
        let made = c.browser.call(None, "Target.createTarget", json!({ "url": "about:blank", "browserContextId": c.id }), SOON)?;
        let tab = attach(&c.browser, made["targetId"].as_str().unwrap_or_default())?;
        let on = Some(tab.session.as_str());
        if chrome {
            // Chrome only writes the storage of a page that is open, so each site gets an empty one that never leaves this machine.
            c.browser.blank.lock().unwrap().insert(tab.session.clone());
            c.browser.call(on, "Fetch.enable", json!({ "patterns": [{ "urlPattern": "*" }] }), SOON)?;
        }
        for (origin, items) in storage {
            if chrome {
                c.browser.call(on, "Page.navigate", json!({ "url": origin }), SOON)?;
            }
            for (key, value) in items {
                let id = json!({ "securityOrigin": origin, "isLocalStorage": true });
                let item = json!({ "storageId": id, "key": key, "value": value });
                if let Err(e) = c.browser.call(on, "DOMStorage.setDOMStorageItem", item, SOON) {
                    eprintln!("The storage of {origin} was not restored: {e}");
                    break;
                }
            }
        }
        c.browser.blank.lock().unwrap().remove(&tab.session);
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
        if self.browser().is_some() {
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
        if login::changed(&login.name).is_none() {
            self.saved.login = None; // the user deleted it
            return Ok(());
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
            self.restore_storage(&news.storage)?
        }
        Ok(())
    }
    /// Signs this session in as it is, with its pages open.
    pub fn sign_in(&mut self, name: &str) -> Result<()> {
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
    fn write(&self) -> Result<()> {
        paths::write_private(&self.file, &serde_json::to_vec(&self.saved).map_err(|e| e.to_string())?)
    }
    /// Closes the pages. What `save` wrote brings them back.
    pub fn close(&mut self) {
        if let Some(c) = self.context.take() {
            let _ = c.browser.call(None, "Target.disposeBrowserContext", json!({ "browserContextId": c.id }), SOON);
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

    /// Starts over, signed in.
    pub fn use_login(&mut self, name: &str) -> Result<()> {
        login::load(name)?;
        self.saved =
            Saved { cookies: vec![], storage: Storage::new(), tabs: BTreeMap::new(), login: Some(Taken::new(name)), ..self.saved.clone() };
        self.save()
    }
}

/// All that a browser someone signed in to holds.
pub fn capture(browser: &Browser) -> Result<(Vec<Value>, Storage)> {
    let got = browser.call(None, "Storage.getCookies", json!({}), SOON)?;
    let cookies = got["cookies"].as_array().into_iter().flatten().map(cookie).collect();
    let mut storage = Storage::new();
    let list = browser.call(None, "Target.getTargets", json!({}), SOON)?;
    for t in list["targetInfos"].as_array().into_iter().flatten().filter(|t| t["type"] == "page") {
        let (Some(origin), Ok(tab)) =
            (origin(t["url"].as_str().unwrap_or_default()), attach(browser, t["targetId"].as_str().unwrap_or_default()))
        else {
            continue;
        };
        let found = browser.call(
            Some(&tab.session),
            "Runtime.evaluate",
            json!({ "expression": "JSON.stringify(localStorage)", "returnByValue": true }),
            SOON,
        )?;
        if let Some(items) = found["result"]["value"].as_str().and_then(|s| serde_json::from_str(s).ok()) {
            storage.insert(origin.to_string(), items);
        }
    }
    Ok((cookies, storage))
}

fn attach(browser: &Browser, target: &str) -> Result<Tab> {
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
/// Empty when the tab or its browser is gone.
pub fn url_of(browser: &Browser, target: &str) -> String {
    let info = browser.call(None, "Target.getTargetInfo", json!({ "targetId": target }), SOON).unwrap_or_default();
    info["targetInfo"]["url"].as_str().unwrap_or_default().into()
}
pub fn origin(url: &str) -> Option<&str> {
    let start = url.starts_with("http").then(|| url.find("://"))?? + 3;
    Some(&url[..url[start..].find(['/', '?', '#']).map_or(url.len(), |i| start + i)])
}
/// The parts of a cookie that can be set again.
fn cookie(c: &Value) -> Value {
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
