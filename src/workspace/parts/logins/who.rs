//! An account is what the signed-in page says, not the profile or a cookie.
//! Only the user may request this read. Never do it while listing accounts.
use super::*;
use crate::browser::Browser;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::BTreeSet;
use std::sync::{Condvar, Mutex};
use std::time::Duration;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Identify {
    name: String,
    url: String,
    account: Option<String>,
}

pub(super) fn identify(ws: &Arc<Workspace>, c: Caller, arg: Value) -> Reply {
    user(c)?;
    vault::present(ws)?;
    let Identify { name, url, account } = args(arg)?;
    let page = login::sign_in_address(&url)?;
    let saved = login::load(&name)?;
    if saved.from.is_none() || !saved.serves(&url) || page.fragment().is_some() || page.query().is_some() || asks::blocked(&url) {
        return Err("Give an account page on the imported site without a query or fragment.".into());
    }
    if saved.account.is_some() {
        return Err("The name was already read. Bring the sign-in again to change it.".into());
    }
    let profile = session::profile()?;
    let b = Browser::chrome(&profile.0, None, "")?;
    let read = label(&b, &saved, page.as_str(), account);
    b.stop();
    let account = read
        .ok()
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 128
                && !crate::hooks::sensitive(s)
                && !s
                    .chars()
                    .any(|c| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}'))
                && !saved.cookies.iter().filter_map(|c| c["value"].as_str()).any(|v| v.len() >= 8 && s.contains(v))
        })
        .ok_or("No clear name. Give the account page and the name or address on a line there.")?;
    vault::present(ws)?;
    {
        let _lock = login::lock()?;
        let mut now = login::load(&name)?;
        if now != saved || asks::blocked(&url) || asks::paused() {
            return Err("The sign-in changed. Check it again.".into());
        }
        now.account = Some(account.clone());
        now.named_at = Some(url);
        login::write(&name, &now)?;
    }
    tell(ws, &name, json!({"identified":true}))?;
    Ok(json!({"account":account}))
}

/// Whether newer cookies from the same profile are still the account whose name was read. He may have changed it there.
pub(super) fn still(old: &login::Login, cookies: &[Value]) -> bool {
    let (Some(account), Some(url)) = (&old.account, &old.named_at) else { return old.account.is_none() };
    let new = login::Login { cookies: cookies.to_vec(), ..Default::default() };
    let read = || -> paths::Result<String> {
        let profile = session::profile()?;
        let b = Browser::chrome(&profile.0, None, "")?;
        let read = label(&b, &new, url, Some(account.clone()));
        b.stop();
        read
    };
    read().is_ok_and(|name| name == *account)
}

fn label(b: &Browser, saved: &login::Login, url: &str, wanted: Option<String>) -> paths::Result<String> {
    let wait = Duration::from_secs(6);
    let id = b.call(None, "Target.createBrowserContext", json!({}), wait)?["browserContextId"].take();
    b.call(None, "Browser.setDownloadBehavior", json!({"browserContextId":id,"behavior":"deny"}), wait)?;
    b.call(None, "Storage.setCookies", json!({"browserContextId":id,"cookies":saved.cookies}), wait)?;
    let t = b.call(None, "Target.createTarget", json!({"url":"about:blank","browserContextId":id,"newWindow":true}), wait)?;
    let tab = session::attach(b, t["targetId"].as_str().ok_or("No page.")?)?;
    b.page_access(&tab.target, url, true, true)?;
    let call = |method, params| b.call(Some(&tab.session), method, params, wait);
    let nav = call("Page.navigate", json!({"url":url}))?;
    if nav["errorText"].is_string() {
        return Err("Could not open this page.".into());
    }
    let world = call("Page.createIsolatedWorld", json!({"frameId":nav["frameId"]}))?;
    let expression = format!("({IDENTITY})({},{})", json!(session::origin(url)), json!(wanted));
    let state = call(
        "Runtime.evaluate",
        json!({"contextId":world["executionContextId"],"expression":expression,
        "awaitPromise":true,"returnByValue":true}),
    )?;
    Ok(state["result"]["value"].as_str().unwrap_or_default().into())
}

const IDENTITY: &str = r#"async (origin, wanted) => {
    if (document.readyState !== 'complete') await new Promise(resolve => addEventListener('load',resolve,{once:true}))
    if (location.origin !== origin || document.querySelector('input[type=password]') ||
        performance.getEntriesByType('navigation')[0]?.responseStatus !== 200) return
    const lines = document.body.innerText.split('\n').map(s => s.trim()).filter(Boolean)
    const names = new Set()
    for (const line of lines) {
        const match = /^(?:signed in as|logged in as|current account)[: ]+(.+)$/i.exec(line)
        if (match) names.add(match[1])
    }
    for (const el of document.querySelectorAll('[data-current-user],[data-current-account],[aria-label="Current account" i]')) {
        const text = el.innerText?.trim()
        if (text && lines.includes(text)) names.add(text)
    }
    if (!names.size && wanted && lines.includes(wanted)) return wanted
    if (names.size === 1 && (!wanted || names.has(wanted))) return [...names][0]
}"#;

// A queued message cannot acquire another project's sign-ins when moved.
pub(super) const TABLE: &str = "
    CREATE TABLE login_last (name TEXT PRIMARY KEY, generation TEXT, task TEXT REFERENCES task ON DELETE CASCADE, at REAL);
    CREATE TABLE login_choice (owner TEXT, origin TEXT, name TEXT, generation TEXT, PRIMARY KEY(owner,origin));
    CREATE TABLE login_move (task TEXT PRIMARY KEY REFERENCES task ON DELETE CASCADE, through INTEGER);
    CREATE TRIGGER login_moved AFTER UPDATE OF project ON task WHEN new.project IS NOT old.project
    BEGIN
        INSERT OR REPLACE INTO login_move SELECT new.id,coalesce(max(id),0) FROM message WHERE task=new.id;
        DELETE FROM login_choice WHERE owner='task:'||new.id;
    END;
    CREATE TRIGGER login_block AFTER INSERT ON site_block
    BEGIN DELETE FROM login_choice WHERE origin=new.origin; END;";

fn scope(db: &Connection, task: &str, message: i64) -> Result<Option<(String, String)>, Fault> {
    Ok(db
        .query_row(
            "SELECT coalesce('project:'||p.id,'task:'||t.id),coalesce('Project: '||p.name,'This task')
         FROM task t LEFT JOIN project p ON p.id=t.project LEFT JOIN login_move l ON l.task=t.id
         WHERE t.id=? AND t.source='user' AND NOT t.archived AND NOT coalesce(p.archived,0) AND ?>coalesce(l.through,0)",
            params![task, message],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?)
}

// At most one open choice for an origin in a project, even with simultaneous reads.
static DECIDING: Mutex<BTreeSet<(String, String)>> = Mutex::new(BTreeSet::new());
static NEXT: Condvar = Condvar::new();
struct Turn((String, String));
impl Drop for Turn {
    fn drop(&mut self) {
        DECIDING.lock().unwrap().remove(&self.0);
        NEXT.notify_all();
    }
}

type Saved = (String, (String, Option<String>));
pub struct Plan {
    pub choices: Vec<Saved>,
    pub known: Option<usize>,
    owner: Option<(String, String)>,
    _turn: Option<Turn>,
}

pub fn plan(ws: &Workspace, task: &str, message: i64, site: &str, requested: Option<&str>, over: impl Fn() -> bool) -> Result<Plan, Fault> {
    let mut owner = scope(&ws.store.read(), task, message)?;
    let mut turn = None;
    if let Some((id, _)) = &owner {
        let key = (id.clone(), site.to_owned());
        let mut busy = DECIDING.lock().unwrap();
        while !busy.insert(key.clone()) {
            if over() {
                return Err("Stopped".into());
            }
            busy = NEXT.wait_timeout(busy, Duration::from_secs(1)).unwrap().0;
        }
        turn = Some(Turn(key));
    }
    let mut choices = vec![];
    for name in names("logins")? {
        if let Ok(saved) = lost::review(&name, site) {
            choices.push((name, saved));
        }
    }
    if requested.is_some_and(|n| !choices.iter().any(|(name, _)| name == n)) {
        return Err("No matching saved sign-in. Check Sign-ins.".into());
    }
    if choices.len() > 1 {
        let mut labels = BTreeSet::new();
        for (name, (_, label)) in &choices {
            if label.is_none() && login::load(name)?.from.is_some() {
                return Err("Check both account names in Set up → Sign-ins → Read name first.".into());
            }
            if !labels.insert(label.as_deref().unwrap_or(name)) {
                return Err("Two sign-ins show the same name. Check them in Set up → Sign-ins.".into());
            }
        }
    }
    let mut known = None;
    if choices.is_empty() || choices.iter().any(|(_, (_, label))| label.as_deref().is_none_or(str::is_empty)) {
        owner = None;
    }
    if let Some((id, _)) = &owner {
        let db = ws.store.read();
        if owner != scope(&db, task, message)? {
            return Err("The task moved. Ask again.".into());
        }
        let prior: Option<(String, String)> = db
            .query_row("SELECT name,generation FROM login_choice WHERE owner=? AND origin=?", [id, site], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        if let Some((name, generation)) = prior {
            known = choices.iter().position(|(n, (signed, _))| *n == name && paths::key(signed) == generation);
            if requested.is_some_and(|r| r != name) {
                known = None;
                owner = None; // A conflicting request always needs a new, one-time decision.
            }
        }
    }
    if owner.is_none() {
        turn = None;
    }
    Ok(Plan { choices, known, owner, _turn: turn })
}

impl Plan {
    /// For this time, nothing to remember: he didn't choose it himself.
    pub fn once(mut self) -> Self {
        self.owner = None;
        self
    }
    pub fn question(&self, q: &mut asks::Ask) {
        if self.choices.len() > 1 {
            q.title = "Which account should this task use?".into();
            q.words.clear();
            q.choices[0].key = "0".into();
        }
        if let Some((_, title)) = &self.owner {
            q.facts.push(("Remember for".into(), title.clone()));
            q.facts.push(("Access".into(), "Allow reads when you name the page. Change this in Sign-ins.".into()));
        }
    }
    pub fn select(mut self, ws: &Workspace, task: &str, message: i64, site: &str, i: usize) -> Result<(String, String), Fault> {
        let (name, saved) = self.choices.swap_remove(i);
        if lost::review(&name, site)? != saved || asks::blocked(site) || asks::paused() {
            return Err("The sign-in changed. Review it again.".into());
        }
        if let Some((id, title)) = self.owner {
            ws.change(|tx, c| {
                if scope(tx, task, message)? != Some((id.clone(), title)) {
                    return Err("The task moved. Ask again.".into());
                }
                let generation = paths::key(&saved.0);
                if self.known.is_some() {
                    tx.query_row(
                        "SELECT 1 FROM login_choice WHERE owner=? AND origin=? AND name=? AND generation=?",
                        params![id, site, name, generation],
                        |_| Ok(()),
                    )?;
                } else {
                    tx.execute("INSERT OR REPLACE INTO login_choice VALUES(?,?,?,?)", params![id, site, name, generation])?;
                    c.add("logins", "choice", &name, json!({"remembered":true}));
                }
                Ok(())
            })?;
        }
        Ok((name, saved.0))
    }
}

pub(super) fn reset(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    user(caller)?;
    let name = arg["name"].as_str().ok_or("Choose a sign-in.")?;
    ws.change(|tx, c| {
        tx.execute("DELETE FROM login_choice WHERE name=?", [name])?;
        c.add("logins", "choice", name, json!({"remembered":false}));
        Ok(json!({}))
    })
}

// The turn deletes its browser files on completion. Keep just a task id, not a copy of the title or account label.
pub fn used(ws: &Workspace, name: &str, signed: &str, task: &str) -> paths::Result<()> {
    ws.change(|tx, c| {
        tx.execute("INSERT OR REPLACE INTO login_last VALUES(?,?,?,unixepoch('subsec'))", params![name, paths::key(signed), task])?;
        c.add("logins", "used", name, json!({"task":task}));
        Ok(())
    })
    .map_err(|e| e.message)
}

pub(super) fn describe(ws: &Workspace, name: &str, generation: &str, item: &mut Value) -> Result<(), Fault> {
    let db = ws.store.read();
    item["revision"] = generation.into();
    if let Some(last) = db
        .query_row(
            "SELECT t.id,t.title,l.at FROM login_last l JOIN task t ON t.id=l.task
        WHERE l.name=? AND l.generation=?",
            [name, generation],
            |r| Ok(json!({"id":r.get::<_,String>(0)?,"title":r.get::<_,String>(1)?,"at":r.get::<_,f64>(2)?})),
        )
        .optional()?
    {
        item["used"] = last["at"].clone();
        item["lastTask"] = last;
    }
    let mut q = db.prepare(
        "SELECT coalesce('Project: '||p.name,'Task: '||t.title),origin FROM login_choice c
        LEFT JOIN project p ON 'project:'||p.id=c.owner LEFT JOIN task t ON 'task:'||t.id=c.owner
        WHERE c.name=? AND c.generation=? AND (p.id IS NOT NULL OR t.id IS NOT NULL) ORDER BY 1",
    )?;
    item["remembered"] = q
        .query_map([name, generation], |r| Ok(json!({"for":r.get::<_,String>(0)?,"site":r.get::<_,String>(1)?})))?
        .collect::<Result<Vec<_>, _>>()?
        .into();
    Ok(())
}

// A replacement under the same name must not relabel an already open page.
pub fn caption(pin: &Option<(String, String)>) -> paths::Result<String> {
    let Some((name, generation)) = pin else { return Ok("Thread session".into()) };
    let saved = login::load(name)?;
    if paths::key(&saved.signed) != *generation {
        return Err("The sign-in changed. Read the page again.".into());
    }
    Ok(match saved.account {
        Some(label) if saved.from.is_some() && label != "Thread session" => label,
        Some(label) => format!("{label} ({name})"),
        None if saved.from.is_some() => return Err("Check the account in Set up → Sign-ins → Read name before sending.".into()),
        None => name.clone(),
    })
}
