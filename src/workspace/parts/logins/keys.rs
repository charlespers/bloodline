//! One exact sign-in, in a place no task can visit. Save the session and
//! the entry reference together. Never save or ask for the password.
use super::*;
use paths::Result;
use serde::Serialize;
use std::sync::Mutex;
use url::Url;

#[path = "keys_browser.rs"]
mod browser;
#[path = "keys_cli.rs"]
mod cli;
pub(super) use cli::read;
#[path = "keys_code.rs"]
pub(super) mod code;
#[path = "keys_page.rs"]
mod page;

pub(super) const TABLE: &str = "CREATE TABLE key_attempt (account TEXT PRIMARY KEY, attempts INTEGER NOT NULL);";
const STOP: &str = "Sign-in stopped. Check the site, account and lock.";
const LIMIT: &str = "Two attempts without a confirmed sign-in. Sign in yourself in the browser.";

#[derive(Clone, PartialEq, Deserialize, Serialize)]
struct Key {
    manager: String,
    #[serde(default)]
    item: String,
    #[serde(default)]
    database: String,
}
#[derive(Clone, PartialEq, Deserialize, Serialize)]
pub struct Binding {
    key: Key,
    stamp: String,
    action: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Start {
    name: String,
    url: String,
    account: String,
    manager: String,
    #[serde(default)]
    item: String,
    #[serde(default)]
    database: String,
}

fn allowed(ws: &Workspace, url: &Url) -> Result<()> {
    let host = url.host_str().ok_or(STOP)?;
    if host.ends_with('.')
        || bring::PLANS.contains(&bring::site(host).as_str())
        || url.query().is_some()
        || url.fragment().is_some()
        || asks::blocked(url.as_str())
        || asks::paused()
        || vault::present(ws).is_err()
        || !vault::unlocked() && !vault::local(url.as_str())
    {
        return Err(STOP.into());
    }
    Ok(())
}

fn attempts(ws: &Workspace, url: &Url, account: &str) -> Result<String> {
    let id = paths::key(&format!("{} {}", url.origin().ascii_serialization(), account.to_lowercase()));
    let sql = "SELECT EXISTS(SELECT 1 FROM key_attempt WHERE account=? AND attempts>=2)";
    if ws.store.read().query_row(sql, [&id], |r| r.get(0)).unwrap_or(true) {
        return Err(LIMIT.into());
    }
    Ok(id)
}

pub(super) fn start(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    user(caller)?;
    let Start { name, url, account, manager, item, database } = args(arg)?;
    let url = login::destination(&url)?;
    allowed(ws, &url)?;
    available(&name)?;
    if login::file(&name)?.try_exists().unwrap_or(true) {
        return Err("Use a new name for this sign-in.".into());
    }
    if account.is_empty() || account.len() > 128 || !account.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("Give the exact user name in your manager.".into());
    }
    let key = Key { manager, item, database };
    key.validate()?;
    let binding = if key.manager == "browser" {
        Binding { key, stamp: String::new(), action: url.to_string() }
    } else {
        attempts(ws, &url, &account)?;
        let form = page::get(&url)?;
        Binding { key, stamp: form.stamp, action: form.action.to_string() }
    };
    review(ws, name, login::Login { url: url.to_string(), account: Some(account), keys: Some(binding), ..Default::default() }, false)
}

impl Binding {
    fn browser(&self) -> bool {
        self.key.manager == "browser"
    }
    pub(super) fn describe(&self, facts: &mut Vec<(String, String)>) {
        if self.browser() {
            facts.push(("Page".into(), self.action.clone()));
            facts.push(("Check".into(),"Pages are disconnected. Check the address in the Bloodline browser. Choose this account in the password field or confirm the passkey on your device. Check the account before saving. It may take half a minute.".into()));
        } else {
            let manager = match self.key.manager.as_str() {
                "bw" => "Bitwarden",
                "op" => "1Password",
                "pass-cli" => "Proton Pass",
                "keepassxc-cli" => "KeePassXC",
                name => name,
            };
            facts.push(("Manager".into(), manager.into()));
            facts.push(("Send to".into(), self.action.clone()));
            facts.push(("Code".into(), "If asked, send one sign-in code to this site. Use the manager’s code first.".into()));
        }
    }
}

pub(super) struct Review {
    at: f64,
    epoch: u64,
}
pub(super) fn now() -> Review {
    Review { at: crate::jobs::now(), epoch: vault::epoch() }
}

pub(super) fn review(ws: &Arc<Workspace>, name: String, login: login::Login, refresh: bool) -> Reply {
    let url = login::destination(&login.url)?;
    allowed(ws, &url)?;
    let site = url.origin().ascii_serialization();
    let binding = login.keys.as_ref().ok_or(STOP)?;
    let account = login.account.as_ref().ok_or(STOP)?;
    if !binding.browser() {
        attempts(ws, &url, account)?;
    }
    let mut q = ask::card(Kind::SignIn, &format!("Sign in as {account}?"), "", "Sign in and save");
    q.source = format!("login:{name}");
    q.job = Some(format!("keys-{}", paths::random()));
    q.choices[0].danger = true;
    q.facts = vec![("Site".into(), site.clone()), ("Account".into(), account.clone())];
    if binding.browser() {
        ws.call(Caller::Front, "desk.pages", json!({"off":true}))?;
        q.title = "Signed in with the Bloodline browser?".into();
        q.choices[0].label = "Save sign-in".into();
    }
    binding.describe(&mut q.facts);
    q.facts.push(("Access".into(), format!("Agents can use the saved sign-in “{name}”. They don’t get the password.")));
    let seen = now();
    let id = asks::open(ws, q)?;
    let (on, pending, hold) = (ws.clone(), id.clone(), ws.hold("sign-in"));
    thread::spawn(move || {
        let _hold = hold;
        let over = || seen.epoch != vault::epoch() || allowed(&on, &url).is_err() || available(&name).is_err();
        if !asks::wait(&on, &pending, over).is_some_and(|a| a.choice == "yes") {
            return;
        }
        let result = save(&on, &name, &login, refresh, paths::random(), seen, || true);
        let _ = tell(&on, &name, json!({"keys":true,"id":pending,"saved":result.is_ok(),"error":result.err()}));
    });
    Ok(json!({"id":id,"site":site}))
}

pub(super) fn renew(ws: &Arc<Workspace>, name: &str, old: &login::Login, generation: String, seen: Review) -> Result<Option<bool>> {
    let result = save(ws, name, old, true, generation.clone(), seen, || lost::waiting(name, &generation));
    let _ = tell(ws, name, json!({"keys":true,"saved":result.is_ok(),"error":result.as_ref().err()}));
    result.map(|()| Some(true))
}

// A password saved here and one in a manager share the same limit, even across restarts.
static BUSY: Mutex<Vec<String>> = Mutex::new(Vec::new());
struct Attempt(String);
impl Drop for Attempt {
    fn drop(&mut self) {
        BUSY.lock().unwrap().retain(|id| id != &self.0);
    }
}
impl Attempt {
    fn new(id: String) -> Result<Self> {
        let mut busy = BUSY.lock().unwrap();
        if busy.contains(&id) {
            return Err("Already signing in to this account.".into());
        }
        busy.push(id.clone());
        Ok(Self(id))
    }
    fn reserve(&self, ws: &Workspace) -> Result<()> {
        // Reserve before sending: a crash, lost reply or another login name
        // must never buy a third attempt.
        ws.change(|tx, _| {
            let sql = "INSERT INTO key_attempt VALUES (?,1) ON CONFLICT(account) DO UPDATE SET attempts=attempts+1 WHERE attempts<2";
            if tx.execute(sql, [&self.0])? == 0 {
                return Err(Fault::new("blocked", LIMIT));
            }
            Ok(())
        })
        .map_err(|e| e.message)
    }
    fn confirm(&self, ws: &Workspace) {
        let _ = ws.change(|tx, _| Ok(tx.execute("DELETE FROM key_attempt WHERE account=?", [&self.0])?));
    }
}

// As with a manager, only a fresh, inert sign-in form receives the password. Never the page an agent controls.
pub fn agent(script: &crate::script::Script, url: &Url, name: &str, user: &str, live: impl Fn() -> bool + Sync) -> Result<Vec<Value>> {
    let ws = &script.asks.ws;
    let epoch = vault::epoch();
    let check = || {
        allowed(ws, url)?;
        if !live() || epoch != vault::epoch() {
            return Err(STOP.to_string());
        }
        Ok(())
    };
    check()?;
    if !paths::sign_in(url.as_str()) {
        return Err("Open the sign-in page first. It was not filled in.".into());
    }
    let manual = "Use signIn for a one-time code.";
    let inspect = || page::get(url).and_then(|f| if f.code.is_none() { Ok(f) } else { Err(manual.into()) });
    let origin = url.origin().ascii_serialization();
    let ((account, password), form) = match paths::config()?.secrets.get(name) {
        None => (passwords::fill(name, &origin)?, inspect()?),
        Some(secret) if secret.origin == origin && !user.is_empty() => {
            let form = inspect()?;
            // A configured command, unlike a password saved for agents, doesn't authorize a send.
            let mut q = ask::card(Kind::SignIn, "Sign in with a configured secret?", name, "Sign in");
            q.facts = vec![("Send to".into(), form.action.to_string()), ("Account".into(), user.into())];
            if script.asks.ask(&script.thread, &script.job, q, None, || check().is_err()) != Some(true) {
                return Err(STOP.into());
            }
            let (program, args) = secret.command.split_first().ok_or(STOP)?;
            ((user.into(), cli::run(std::process::Command::new(program).args(args), || check().is_err())?), form)
        }
        _ => return Err("Check the secret’s site and enter the user name. It was not filled in.".into()),
    };
    let attempt = Attempt::new(attempts(ws, url, &account)?)?;
    check::web(Some(true), || check().is_err())?;
    check()?;
    attempt.reserve(ws)?;
    check()?;
    let jar = form.submit(&account, &password, None, || Err(manual.into()))?;
    check()?;
    attempt.confirm(ws);
    Ok(jar)
}

fn save(
    ws: &Arc<Workspace>,
    name: &str,
    login: &login::Login,
    refresh: bool,
    signed: String,
    seen: Review,
    live: impl Fn() -> bool + Sync,
) -> Result<()> {
    let url = &login::destination(&login.url)?;
    let account = login.account.as_deref().ok_or(STOP)?;
    let b = login.keys.as_ref().ok_or(STOP)?;
    let check = || -> Result<()> {
        allowed(ws, url)?;
        available(name)?;
        let file = login::file(name)?;
        if seen.epoch != vault::epoch()
            || !live()
            || file.try_exists().map_err(|_| STOP)? != refresh
            || refresh && &login::load(name)? != login
        {
            return Err(STOP.into());
        }
        Ok(())
    };
    check()?;
    let attempt = Attempt::new(if b.browser() { paths::key(name) } else { attempts(ws, url, account)? })?;
    let cookies = if b.browser() {
        browser::take(ws, url, seen.at, check)?
    } else {
        check::web(Some(true), || check().is_err())?;
        let pw = b.key.password(url, account)?;
        check()?;
        let inspect = || {
            let form = page::get(url)?;
            if form.action.as_str() != b.action || form.stamp != b.stamp {
                return Err("The form changed. Check the site in your browser.".to_string());
            }
            Ok(form)
        };
        let digits = || {
            check()?;
            b.key.digits(ws, &url.origin().ascii_serialization(), account, || check().is_err())
        };
        let mut form = inspect()?;
        let code = if form.code.is_some() {
            let code = digits()?;
            form = inspect()?;
            Some(code)
        } else {
            None
        };
        check()?;
        attempt.reserve(ws)?;
        check()?;
        form.submit(account, &pw, code, || {
            let code = digits()?;
            check::web(Some(true), || check().is_err())?;
            check()?;
            Ok(code)
        })
        .map_err(|why| attempts(ws, url, account).err().unwrap_or(why))?
    };
    let _lock = login::lock()?;
    check()?;
    login::write(
        name,
        &login::Login {
            cookies,
            url: url.to_string(),
            account: Some(account.into()),
            keys: login.keys.clone(),
            signed,
            confirmed: Some(crate::jobs::now()),
            ..Default::default()
        },
    )?;
    if !b.browser() {
        attempt.confirm(ws);
    }
    lost::renewed(name);
    Ok(())
}

pub(super) fn offer<'a>(ws: &Arc<Workspace>, old: &login::Login, generation: &'a str) -> Result<Option<(&'static str, Option<&'a str>)>> {
    let Some(b) = &old.keys else { return Ok(None) };
    allowed(ws, &login::destination(&old.url)?)?;
    let label = if b.browser() {
        ws.call(Caller::Front, "desk.pages", json!({"off":true})).map_err(|e| e.message)?;
        "I signed in. Save and continue"
    } else {
        attempts(ws, &login::destination(&old.url)?, old.account.as_deref().ok_or(STOP)?)?;
        "Sign in with my manager"
    };
    Ok(Some((label, Some(generation))))
}
