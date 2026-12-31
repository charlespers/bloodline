//! Only labels, origins and thread names go to a front end. Never probe a
//! site to see whether it still accepts a cookie: even a GET may rotate it.
pub mod bring;
pub mod check;
pub mod human;
pub mod keys;
pub mod lost;
pub mod passwords;
pub mod private;
pub mod refusals;
mod remove;
pub mod vault;
pub mod who;
use super::asks::{self, Kind};
use crate::workspace::{Caller, Fault, Module, Op, Reply, Workspace, args};
use crate::{ask, login, paths, session};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{fs, sync::Arc, thread};

pub const MODULE: Module = Module {
    name: "logins",
    migrations: &[who::TABLE, keys::TABLE],
    ops: &[
        ("private.plans", Op::Read(private::plans)),
        ("private.turn", Op::Slow(private::run)),
        ("login.limits", Op::Read(check::get)),
        ("login.limits.set", Op::Slow(check::set)),
        ("login.checkout", Op::Slow(check::checkout)),
        ("login.refusals", Op::Slow(refusals::list)),
        ("login.mute", Op::Slow(refusals::set)),
        ("login.status", Op::Slow(vault::status)),
        ("login.protect", Op::Slow(|w, c, _| vault::unlock(w, c, true))),
        ("login.unlock", Op::Slow(|w, c, _| vault::unlock(w, c, false))),
        ("login.lock", Op::Slow(vault::lock)),
        ("login.list", Op::Slow(list)),
        ("login.handoff", Op::Slow(|w, c, a| human::handoff(w, c, a, false))),
        ("login.secret", Op::Slow(|w, c, a| human::handoff(w, c, a, true))),
        ("login.code", Op::Slow(keys::code::receive)),
        ("login.keys", Op::Slow(keys::start)),
        ("login.open", Op::Slow(|w, c, a| open(w, c, a, false))),
        ("login.refresh", Op::Slow(|w, c, a| open(w, c, a, true))),
        ("login.chrome", Op::Slow(bring::sites)),
        ("login.bring", Op::Slow(bring::bring)),
        ("login.reset", Op::Write(who::reset)),
        ("login.identify", Op::Slow(who::identify)),
        ("login.forget", Op::Slow(remove::forget)),
        ("password.list", Op::Slow(passwords::list)),
        ("password.bring", Op::Slow(passwords::from_chrome)),
        ("password.add", Op::Slow(passwords::add)),
        ("password.forget", Op::Slow(passwords::forget)),
    ],
    start: |ws| {
        session::clean_profiles();
        vault::watch(ws);
        if !vault::enrolled() {
            let _ = remove::resume(ws);
        }
    },
};

fn user(c: Caller) -> Result<(), Fault> {
    if c != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can manage sign-ins."));
    }
    Ok(())
}

fn names(dir: &str) -> Result<Vec<String>, Fault> {
    let mut names = vec![];
    for item in fs::read_dir(paths::state().join(dir)).map_err(|e| e.to_string())? {
        let item = item.map_err(|e| e.to_string())?;
        if item.file_type().is_ok_and(|t| t.is_file())
            && let Some(n) = item.file_name().to_str().and_then(|n| n.strip_suffix(".json"))
            && paths::safe_name(n).is_ok()
        {
            names.push(n.to_owned());
        }
    }
    names.sort();
    Ok(names)
}
fn list(ws: &Arc<Workspace>, c: Caller, _: Value) -> Reply {
    user(c)?;
    let mut all = std::collections::BTreeMap::new();
    for n in names("logins")? {
        let item = login::load(&n).ok();
        let site = item.as_ref().and_then(|l| login::sign_in_address(&l.url).ok()).map(|u| u.origin().ascii_serialization());
        let status = match &item {
            None if vault::enrolled() && !vault::unlocked() => "locked",
            None => "unavailable",
            Some(l)
                if l.storage.values().all(|s| s.is_empty())
                    && l.cookies.iter().all(|v| v["expires"].as_f64().is_some_and(|x| x > 0. && x <= crate::jobs::now())) =>
            {
                "expired"
            }
            _ => "unknown",
        };
        let generation = item.as_ref().map(|l| paths::key(&l.signed));
        let confirmed = item.as_ref().and_then(|l| l.confirmed);
        all.insert(n.clone(), (generation,json!({"name":n,"site":site,"imported":item.as_ref().is_some_and(|l|l.from.is_some()),"profile":item.as_ref().and_then(|l|l.from.clone()),"account":item.and_then(|l|l.account),"threads":[],"used":null,"confirmed":confirmed,"status":status})));
    }
    for (name, (generation, item)) in &mut all {
        if let Some(generation) = generation {
            who::describe(ws, name, generation, item)?;
        }
    }
    for n in names("threads")? {
        let path = paths::state().join("threads").join(format!("{n}.json"));
        let Some(s) = vault::read(&path).ok().and_then(|b| serde_json::from_slice::<session::Saved>(&b).ok()) else { continue };
        if let Some(link) = s.login
            && let Some((generation, item)) = all.get_mut(&link.name)
        {
            // One who has had several browsers is named once.
            let (all, owner) = (item["threads"].as_array_mut().unwrap(), json!(super::owner(&s.key)));
            if !all.contains(&owner) {
                all.push(owner)
            }
            if link.out && item["status"] == "unknown" && (link.generation.is_empty() || generation.as_ref() == Some(&link.generation)) {
                item["status"] = "signed-out".into();
            }
            if s.used > item["used"].as_f64() {
                item["used"] = json!(s.used);
            }
        }
    }
    Ok(Value::Array(all.into_values().map(|(_, item)| item).collect()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Open {
    name: String,
    url: Option<String>,
    account: Option<String>,
}

fn open(ws: &Arc<Workspace>, c: Caller, a: Value, refresh: bool) -> Reply {
    user(c)?;
    vault::present(ws)?;
    let Open { name, url, account } = args(a)?;
    if account.as_ref().is_some_and(|s| s.len() > 128 || s.chars().any(char::is_control)) {
        return Err(Fault::new("arguments", "Use up to 128 characters for the account."));
    }
    let url = match url {
        None => {
            let old = login::load(&name)?;
            if refresh && old.keys.is_some() && account.is_none() {
                return keys::review(ws, name, old, true);
            }
            old.url
        }
        Some(url) if !refresh => url,
        _ => return Err(Fault::new("arguments", "Refresh uses the saved address.")),
    };
    let site = login::sign_in_address(&url)?.origin().ascii_serialization();
    if asks::blocked(&url) {
        return Err(Fault::new("blocked", "That site is blocked."));
    }
    let mut window = login::Window::open(&name, &url)?;
    if account.is_some() {
        window.account = account
    }
    let mut q = ask::card(Kind::SignIn, &format!("Save this sign-in as {name}?"), "", "Save sign-in");
    q.source = format!("login:{name}");
    q.job = Some(format!("login-{}", paths::random()));
    q.facts.push(("Site".into(), site.clone()));
    if let Some(label) = &window.account {
        q.facts.push(("Account label".into(), label.clone()))
    }
    q.facts.push(("Access".into(), "Check the site and account. Leave the window open. Agents can use this sign-in.".into()));
    let id = asks::open(ws, q)?;
    let on = ws.clone();
    let pending = id.clone();
    let hold = ws.hold("sign-in");
    thread::spawn(move || {
        let _hold = hold;
        let done = asks::wait(&on, &pending, || !window.browser.alive() || asks::paused());
        if done.is_some_and(|d| d.choice == "yes") && !asks::blocked(&url) && !asks::paused() {
            let mut result = match window.save() {
                Ok(count) => {
                    lost::renewed(&name);
                    json!({"saved":true,"cookies":count})
                }
                Err(e) => json!({"saved":false,"error":e}),
            };
            result["id"] = pending.into();
            let _ = tell(&on, &name, result);
        } else {
            let _ = tell(&on, &name, json!({"id":pending,"saved":false}));
        }
    });
    Ok(json!({"id":id,"site":site}))
}

fn tell(ws: &Workspace, name: &str, now: Value) -> Result<(), Fault> {
    ws.change(|_, c| {
        c.add("logins", "login", name, now);
        Ok(())
    })
}

pub fn available(name: &str) -> paths::Result<()> {
    remove::available(name)
}
