//! One lost sign-in is one question. It names everyone who waits, also those who come later, and after it all of them go on.
use super::*;
use crate::login::Window;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, mpsc};

struct Waiter {
    who: String,
    gone: Box<dyn Fn() -> bool + Send>,
    before: String,
    approved: Option<String>,
    reply: mpsc::Sender<paths::Result<Option<String>>>,
}
static WAITING: Mutex<BTreeMap<String, Vec<Waiter>>> = Mutex::new(BTreeMap::new());
/// The sign-in he said no to, by name. Only a new one is asked about again by itself.
static LEFT: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

/// Keep cookie values out of the task worker, including while the card is open.
pub fn review(name: &str, site: &str) -> paths::Result<(String, Option<String>)> {
    let saved = login::load(name)?;
    if !saved.serves(site) {
        return Err("No matching saved sign-in. Check Sign-ins.".into());
    }
    Ok((saved.signed, saved.account))
}
fn signed(name: &str) -> Option<String> {
    login::load(name).ok().map(|l| l.signed)
}
/// Whether he has said that he doesn't want to renew it now.
fn left(name: &str) -> bool {
    LEFT.lock().unwrap().get(name).is_some_and(|s| signed(name).as_ref() == Some(s))
}

/// Waits until he has signed in to `name` again. None when he doesn't want to, or has said so before. `who` is "task:ID" or "thread:KEY".
pub fn again(
    ws: &Arc<Workspace>,
    name: &str,
    who: &str,
    before: Option<&str>,
    gone: impl Fn() -> bool + Send + 'static,
) -> paths::Result<Option<String>> {
    if who.strip_prefix("thread:").is_some_and(|t| refusals::muted(t, Kind::SignIn)) || left(name) {
        return Ok(None);
    }
    let before = match before {
        Some(s) => s.to_string(),
        None => login::load(name)?.signed,
    };
    let (reply, told) = mpsc::channel();
    let first = {
        let mut all = WAITING.lock().unwrap();
        let first = !all.contains_key(name);
        all.entry(name.into()).or_default().push(Waiter { before, approved: None, who: who.into(), gone: Box::new(gone), reply });
        first
    };
    if first {
        let (on, name) = (ws.clone(), name.to_string());
        thread::spawn(move || {
            let _hold = on.hold("sign-in");
            loop {
                let result = ask(&on, &name).transpose();
                let mut all = WAITING.lock().unwrap();
                // Somebody came just as the last one had gone.
                let Some(result) = result.or_else(|| all[&name].is_empty().then_some(Ok(false))) else { continue };
                for w in all.remove(&name).unwrap_or_default() {
                    let _ = w.reply.send(result.clone().map(|yes| w.approved.filter(|_| yes && !(w.gone)())));
                }
                return;
            }
        });
    } else {
        asks::moved(); // so that the question names this one too
    }
    told.recv().map_err(|_| "The sign-in window closed.")?
}

/// Those that still wait, for the card. None when nobody does.
fn who(ws: &Workspace, name: &str, before: &Option<String>) -> Option<Vec<(String, String)>> {
    let live: BTreeSet<_> = {
        let mut all = WAITING.lock().unwrap();
        let group = all.get_mut(name)?;
        for w in group.extract_if(.., |w| (w.gone)() || Some(&w.before) != before.as_ref()) {
            let _ = w.reply.send(Ok(None));
        }
        group.iter().map(|w| w.who.clone()).collect()
    };
    let db = ws.store.read();
    let title = |who: &str| {
        let id = crate::workspace::parts::owner(who.split_once(':').map_or(who, |(_, id)| id));
        let id = id.strip_prefix("task-").unwrap_or(id);
        db.query_row(
            "SELECT title FROM task WHERE id=?1 UNION ALL SELECT title FROM agent WHERE id=?1 OR id LIKE '%:'||?1 LIMIT 1",
            [id],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| format!("An agent, {}", id.chars().take(24).collect::<String>()))
    };
    (!live.is_empty()).then(|| live.iter().map(|w| (format!("Waits for it · {w}"), title(w))).collect())
}

/// Whether he pressed yes. Signing in elsewhere does not answer this question. None when nobody waits any more.
fn put(
    ws: &Arc<Workspace>,
    name: &str,
    (site, binding): (&str, Option<&keys::Binding>),
    before: &Option<String>,
    texts: [&str; 3],
    saving: Option<&str>,
    over: impl Fn() -> bool,
) -> paths::Result<Option<bool>> {
    let facts = || {
        let mut facts = vec![("Site".to_string(), site.to_string())];
        if let Some(b) = binding {
            b.describe(&mut facts);
        }
        facts.extend(who(ws, name, before)?);
        Some(facts)
    };
    let mut q = ask::card(Kind::SignIn, texts[0], "", texts[1]);
    q.choices[1].label = texts[2].into();
    q.source = format!("login:{name}");
    q.choices[0].danger = binding.is_some();
    q.job = Some(format!("{}-{}", if binding.is_some() { "keys" } else { "login" }, paths::random()));
    let Some(now) = facts() else { return Ok(None) };
    q.task = now.iter().find_map(|(k, _)| k.strip_prefix("Waits for it · task:").map(String::from));
    q.facts = now;
    let id = asks::open(ws, q).map_err(|e| e.message)?;
    let renewed = || &signed(name) != before;
    let said = asks::wait(ws, &id, || {
        let Some(now) = facts() else { return true };
        asks::amend(ws, &id, now).is_err() || over() || renewed() || asks::paused()
    });
    let yes = said.is_some_and(|a| a.choice == "yes") && !renewed() && !asks::paused();
    if yes && let Some(generation) = saving {
        // Use exactly the roster he answered, not whoever happens to be
        // waiting when Chrome finishes saving. Titles need not be unique.
        let q = ws.call(Caller::Front, "ask.get", json!({"id":id})).map_err(|e| e.message)?;
        for w in WAITING.lock().unwrap().get_mut(name).into_iter().flatten() {
            let key = format!("Waits for it · {}", w.who);
            if Some(&w.before) == before.as_ref() && q["facts"].as_array().is_some_and(|facts| facts.iter().any(|f| f[0] == key)) {
                w.approved = Some(generation.into());
            }
        }
    }
    Ok((yes || who(ws, name, before).is_some()).then_some(yes))
}

fn ask(ws: &Arc<Workspace>, name: &str) -> paths::Result<Option<bool>> {
    let old = login::load(name)?;
    let site = login::sign_in_address(&old.url).map_err(|_| "This sign-in has no saved address. Sign in again under a new name.")?;
    let site = site.origin().ascii_serialization();
    if asks::blocked(&old.url) {
        return Err("This sign-in site is blocked.".into());
    }
    let before = Some(old.signed.clone());
    let account = old.account.as_ref().map(|a| format!(" as {a}")).unwrap_or_default();
    let title = format!("Sign in to {name} again{account}?");
    let generation = paths::random();
    // He may have signed in again in his own Chrome since. Then one press is enough, and no window opens.
    let fresh = bring::newer(&old);
    let (press, saving) = if fresh.is_some() { ("Take it from Chrome", Some(generation.as_str())) } else { ("Open the window", None) };
    let seen = keys::now();
    let (press, saving) = keys::offer(ws, &old, &generation)?.unwrap_or((press, saving));
    let said = put(ws, name, (&site, old.keys.as_ref()), &before, [&title, press, "Not now"], saving, || false)?;
    if said != Some(true) {
        if said.is_some() && !asks::paused() {
            LEFT.lock().unwrap().insert(name.into(), old.signed);
        }
        return Ok(said);
    }
    if signed(name) != before {
        return Ok(Some(false));
    }
    if old.keys.is_some() {
        return keys::renew(ws, name, &old, generation, seen);
    }
    if let (Some(from), Some(cookies)) = (&old.from, fresh) {
        login::bring(name, &old.url, cookies, std::path::Path::new(from), generation)?;
        let _ = tell(ws, name, json!({"saved":true}));
        return Ok(Some(true));
    }
    let window = Window::open(name, &old.url)?;
    let title = format!("Signed in to {name}?");
    let said = put(ws, name, (&site, None), &before, [&title, "Save it and go on", "Stop"], Some(&generation), || !window.browser.alive())?;
    if said == Some(true) {
        if signed(name) != before || asks::paused() || asks::blocked(&old.url) {
            return Ok(Some(false));
        }
        let count = window.save_as(generation)?;
        let _ = tell(ws, name, json!({"saved":true,"cookies":count}));
    }
    Ok(said)
}

/// He signed in from the panel: whoever waits for it hears so.
pub(super) fn renewed(name: &str) {
    LEFT.lock().unwrap().remove(name);
    asks::moved();
}

pub(super) fn waiting(name: &str, generation: &str) -> bool {
    WAITING.lock().unwrap().get(name).into_iter().flatten().any(|w| w.approved.as_deref() == Some(generation) && !(w.gone)())
}
