//! A receipt may point back into the document that answered it. Nothing that
//! can dispatch survives the document, a second send, a timeout or a restart.
use super::*;
use crate::browser::{Browser, Held};
use crate::session::{Secrets, origin};
use crate::workspace::parts::{asks, logins};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, Weak, atomic::Ordering::Relaxed};
use std::thread;

pub(super) const SCHEMA: &str = "ALTER TABLE receipt ADD COLUMN undo TEXT";
pub(super) fn restart(tx: &Connection) -> Result<(), Fault> {
    tx.execute("UPDATE receipt SET undo='expired' WHERE undo IN ('undo','delete')", [])?;
    tx.execute("UPDATE receipt SET undo='uncertain' WHERE undo='review'", [])?;
    Ok(())
}
fn set(ws: &Workspace, id: &str, state: &str) -> Result<(), Fault> {
    ws.change(|tx, c| {
        if tx.execute("UPDATE receipt SET undo=? WHERE id=? AND source!='forgotten'", params![state, id])? == 1 {
            tell(tx, c, id)?;
        }
        Ok(())
    })
}
const WAIT: Duration = Duration::from_secs(2);
const LIFE: Duration = Duration::from_secs(90);
static LIVE: LazyLock<Mutex<HashMap<String, Lease>>> = LazyLock::new(Default::default);
struct Lease {
    thread: String,
    close: bool,
    offer: Option<Offer>,
}
struct Offer {
    page: Probe,
    secrets: Weak<Mutex<Vec<(String, String)>>>,
    original: String,
    account: String,
    site: String,
}
pub struct Probe {
    browser: Weak<Browser>,
    session: String,
    target: String,
    thread: String,
    object: Value,
}
impl Drop for Probe {
    fn drop(&mut self) {
        if let Some(b) = self.browser.upgrade()
            && self.object.is_string()
        {
            b.release_object(&self.session, &self.object);
        }
    }
}
impl Probe {
    pub fn before(b: &Arc<Browser>, session: &str, target: &str, thread: &str, ready: bool) -> Self {
        let mut page =
            Self { browser: Arc::downgrade(b), session: session.into(), target: target.into(), thread: thread.into(), object: Value::Null };
        if ready {
            page.attach(b);
        }
        page
    }
    fn attach(&mut self, b: &Browser) {
        let s = Some(self.session.as_str());
        if let Ok(world) = b.call(s, "Page.createIsolatedWorld", json!({"frameId":self.target,"worldName":"receipt"}), WAIT)
            && let Ok(r) =
                b.call(s, "Runtime.evaluate", json!({"contextId":world["executionContextId"],"expression":include_str!("undo.js")}), WAIT)
        {
            self.object = r["result"]["objectId"].clone();
        }
    }
    fn run(&self, b: &Browser, code: &str, args: Value) -> Value {
        b.call(
            Some(&self.session),
            "Runtime.callFunctionOn",
            json!({"objectId":self.object,"functionDeclaration":code,
          "arguments":args,"returnByValue":true,"awaitPromise":true}),
            WAIT,
        )
        .ok()
        .map(|r| r["result"]["value"].clone())
        .unwrap_or_default()
    }
    pub fn after(mut self, ws: &Arc<Workspace>, h: &Held, headers: &Value, id: &str, secrets: &Secrets, facts: &[(String, String)]) {
        let Some(b) = self.browser.upgrade() else { return };
        // Supersede a previous offer on the same page, even if the new send has none.
        let mut live = LIVE.lock().unwrap();
        let old = live.extract_if(|_, o| o.thread == self.thread && o.offer.is_some()).collect::<Vec<_>>();
        drop(live);
        for (id, _) in old {
            let _ = set(ws, &id, "expired");
        }
        let Some(site) = origin(&h.url) else { return };
        let args = json!([{"value":headers},{"value":h.url.split('?').next()}]);
        let code = "function(h,u){return this.offer(h,u)}";
        let mut offered = self.run(&b, code, args.clone());
        if offered.is_null() && headers["document"] == true && b.has_page(&self.target) {
            // A form submission replaced the whole document. Only the new
            // document can now offer an Undo.
            let old = self.object.clone();
            self.attach(&b);
            if old != self.object {
                offered = self.run(&b, "function(h,u){return this.offer(h,u,true)}", args);
            }
        }
        let Some(kind @ ("undo" | "delete" | "none")) = offered.as_str() else { return };
        if kind == "none" {
            let _ = set(ws, id, kind);
            return;
        }
        let Some((_, account)) = facts.iter().rev().find(|(k, _)| k == "Account") else { return };
        let key = self.thread.clone();
        let offer = Offer {
            page: self,
            secrets: Arc::downgrade(secrets),
            original: h.url.split('?').next().unwrap().into(),
            account: account.clone(),
            site: site.into(),
        };
        LIVE.lock().unwrap().insert(id.into(), Lease { thread: key, close: false, offer: Some(offer) });
        let _ = set(ws, id, kind);
        let (ws, id) = (ws.clone(), id.to_string());
        thread::spawn(move || {
            thread::sleep(LIFE);
            let mut live = LIVE.lock().unwrap();
            if live.get(&id).is_none_or(|o| o.offer.is_none()) {
                return;
            }
            let offer = live.remove(&id);
            drop(live);
            if let Some(o) = offer {
                let _ = set(&ws, &id, "expired");
                o.end(&ws);
            }
        });
    }
}

// A task normally destroys its only page on completion. Keep just the latest
// offered page until the user has had a chance to answer.
pub fn keep(thread: &str) -> bool {
    let mut live = LIVE.lock().unwrap();
    let Some(o) = live.values_mut().find(|o| o.thread == thread) else { return false };
    if let Some(offer) = &o.offer
        && let Some(b) = offer.page.browser.upgrade()
    {
        let _ = b.task(&offer.page.target, "", true);
    }
    o.close = true;
    true
}
impl Lease {
    fn end(&self, ws: &Workspace) {
        if self.close
            && let Ok(d) = ws.daemon()
        {
            let _ = d.close_session(&self.thread);
        }
    }
}
impl Offer {
    fn card(&self, h: &Held, id: &str) -> Result<asks::Ask, Fault> {
        if !matches!(h.method.as_str(), "DELETE" | "POST")
            || origin(&h.url) != Some(&self.site)
            || h.url == self.original
            || h.url.contains('?')
            || h.body.is_none()
            || asks::blocked(&h.url)
        {
            return Err("The control didn't give a separate, same-site undo request.".into());
        }
        let mut q = crate::ask::card(asks::Kind::Act, "", "", "");
        q.source = format!("undo:{id}");
        q.job = Some(q.source.clone());
        q.facts = vec![
            ("Button".into(), "Undo".into()),
            ("Page".into(), self.site.clone()),
            ("Account".into(), self.account.clone()),
            ("Receipt".into(), id.into()),
        ];
        let secrets = self.secrets.upgrade().ok_or("The original session ended.")?;
        let whole = crate::script::request_card(&mut q, h, &secrets, &mut Default::default());
        if h.body.is_some() && !whole || q.facts[0].1 != h.method || q.facts[1].1 != h.url {
            return Err("Could not show the whole undo request.".into());
        }
        q.title = format!("Send this {} request to {}?", h.method, self.site);
        q.choices[0].label = format!("Send {}", h.method);
        q.choices[0].danger = true;
        Ok(q)
    }
    fn attempt(&self, ws: &Arc<Workspace>, id: &str, ready: &mpsc::Sender<Reply>) -> Result<&'static str, Fault> {
        let b = self.page.browser.upgrade().ok_or("That page closed.")?;
        let h = b.reverse(&self.page.target, || self.page.run(&b, "function(){return this.act()}", json!([])) == true)?;
        let approve = || -> Result<_, Fault> {
            let card = self.card(&h, id)?;
            check(&ws.store.read(), &card.facts)?;
            let facts = card.facts.clone();
            let ask = asks::open(ws, card)?;
            let _ = ready.send(Ok(json!({"id":ask})));
            let expires = std::time::Instant::now() + LIFE;
            let gone =
                || std::time::Instant::now() >= expires || h.gone.load(Relaxed) || !b.alive() || asks::paused() || asks::blocked(&h.url);
            if !asks::wait(ws, &ask, gone).is_some_and(|a| a.choice == "yes") || gone() {
                return Ok(None);
            }
            logins::check::web(Some(true), gone)?;
            Ok(Some(record(ws, &ask, &facts, false)?))
        };
        let tx = match approve() {
            Ok(Some(tx)) => tx,
            other => {
                b.finish(&h, None)?;
                other?;
                return Ok("declined");
            }
        };
        let (report, status) = mpsc::channel();
        if b.finish(&h, Some((tx, report))).is_err() {
            return Ok("uncertain");
        }
        match status.recv_timeout(Duration::from_secs(10)) {
            Ok((200..=299, _)) if self.page.run(&b, "function(){return this.result()}", json!([])) == true => Ok("reported"),
            Ok((400..=599, _)) => Ok("refused"),
            _ => Ok("uncertain"),
        }
    }
}
pub(super) fn review(ws: &Arc<Workspace>, caller: Caller, a: Value) -> Reply {
    if caller != Caller::Front || asks::paused() {
        return Err(Fault::new("forbidden", "Only you can ask to undo a send."));
    }
    let id = a["id"].as_str().ok_or(Fault::missing("receipt"))?.to_owned();
    let d = ws.daemon()?;
    let mut live = LIVE.lock().unwrap();
    let o = live.get_mut(&id).filter(|o| o.offer.is_some()).ok_or(Fault::new("stale", "That offer expired. Check the site."))?;
    let key = o.thread.clone();
    if !d.hands.lock().unwrap().insert(key.clone()) {
        return Err("This page is in use.".into());
    }
    if d.jobs_of(&key).iter().any(|j| j.runs()) {
        d.hands.lock().unwrap().remove(&key);
        return Err("The page is still busy. Try again in a moment.".into());
    }
    let o = o.offer.take().unwrap();
    drop(live);
    let (ws, hold) = (ws.clone(), ws.hold("undo"));
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _hold = hold;
        let done = ws
            .change(|db, c| {
                if db.execute(
                    "UPDATE receipt SET undo='review' WHERE id=? AND state='sent' AND source!='forgotten'
              AND undo IN ('undo','delete') AND ended>=unixepoch('subsec')-90",
                    [&id],
                )? != 1
                {
                    return Err(Fault::new("stale", "That offer expired. Check the site."));
                }
                tell(db, c, &id)
            })
            .and_then(|_| d.undo(&key, &o.account, || o.attempt(&ws, &id, &tx))?);
        let _ = set(&ws, &id, done.as_ref().copied().unwrap_or("expired"));
        if let Err(e) = done {
            let _ = tx.send(Err(e));
        }
        let lease = LIVE.lock().unwrap().remove(&id);
        if let Some(l) = lease {
            l.end(&ws)
        }
        d.hands.lock().unwrap().remove(&key);
    });
    rx.recv().unwrap_or(Err("That offer expired.".into()))
}
