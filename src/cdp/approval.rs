//! Arm the existing request gate at the request, not at a particular
//! client's idea of a click. One outstanding decision; no queued releases.
use super::*;
use crate::{
    browser::{Gates, Held, Place},
    script,
    session::Secrets,
    workspace::parts::{
        asks::{self, Kind},
        logins, receipts,
    },
};

pub(super) struct Guard {
    review: Option<mpsc::SyncSender<Held>>,
    pub(super) secrets: Secrets,
}

impl Guard {
    pub fn new(b: &Arc<Browser>, session: &Session, ws: Arc<Workspace>) -> Self {
        let secrets = session.secrets.clone();
        let review = (!session.read_only()).then(|| {
            let (tx, rx) = mpsc::sync_channel::<Held>(1);
            let name = session.saved.login.as_ref().map(|l| l.name.clone());
            let key = session.saved.key.clone();
            let b = Arc::downgrade(b);
            thread::spawn(move || {
                for h in rx {
                    let Some(b) = b.upgrade() else { break };
                    let account = name.as_deref().unwrap_or("Thread session");
                    let receipt = approve(&b, &ws, &key, account, &h);
                    let _ = b.finish(&h, receipt.map(|tx| (tx, mpsc::channel().0)));
                }
            });
            tx
        });
        Self { review, secrets }
    }
    // A cookie jar can arrive without a cookie command. In particular
    // requestWillBeSentExtraInfo includes even HttpOnly cookies.
    pub fn clean(&self, v: &mut Value) {
        if v["method"].as_str().is_some_and(|m| m.starts_with("Network.")) {
            for at in ["/params", "/params/request", "/params/response", "/params/redirectResponse"] {
                if let Some(fields) = v.pointer_mut(at).and_then(Value::as_object_mut) {
                    for key in ["headersText", "requestHeadersText", "requestHeaders"] {
                        fields.remove(key);
                    }
                    for key in ["associatedCookies", "blockedCookies", "exemptedCookies"] {
                        if let Some(c) = fields.get_mut(key) {
                            *c = json!([])
                        }
                    }
                    if let Some(headers) = fields.get_mut("headers").and_then(Value::as_object_mut) {
                        headers.retain(|k, _| {
                            !matches!(k.to_ascii_lowercase().as_str(), "cookie" | "set-cookie" | "authorization" | "proxy-authorization")
                        });
                    }
                }
            }
        }
        // Keep long, page-visible sign-in values out of ordinary JS results too.
        fn hide(v: &mut Value, secrets: &[(String, String)]) {
            match v {
                Value::String(s) => {
                    for (value, _) in secrets {
                        if s.contains(value) {
                            *s = s.replace(value, "[private]")
                        }
                    }
                }
                Value::Object(o) => o.values_mut().for_each(|x| hide(x, secrets)),
                Value::Array(a) => a.iter_mut().for_each(|x| hide(x, secrets)),
                _ => (),
            }
        }
        hide(v, &self.secrets.lock().unwrap())
    }
}
impl Bridge {
    pub(in crate::browser) fn handled(&self, b: &Browser, g: &mut Gates, place: &Place, s: &str, p: &Value) -> bool {
        let r = &p["request"];
        if crate::browser::plain_read(r) {
            b.tell(Some(s), "Fetch.continueRequest", json!({"requestId":p["requestId"]}));
        } else if let Some(tx) = &self.guard.review
            && place.context == self.context
            && r["method"] != "OPTIONS"
            && !place.tab.is_empty()
            && !g.active.contains_key(&place.context)
            && matches!(p["resourceType"].as_str(), Some("Document" | "Fetch" | "XHR"))
            && self.connected.load(Relaxed)
        {
            g.active.insert(place.context.clone(), Some(tx.clone()));
            return false;
        } else {
            b.tell(Some(s), "Fetch.failRequest", json!({"requestId":p["requestId"],"errorReason":"Aborted"}));
        }
        true
    }
}

fn approve(b: &Browser, ws: &Arc<Workspace>, key: &str, account: &str, h: &Held) -> Option<mpsc::Sender<u16>> {
    let c = b.cdp.get()?;
    let gone = || !b.alive() || h.gone.load(Relaxed) || !c.connected.load(Relaxed) || asks::paused() || asks::blocked(&h.url);
    let mut ask = crate::ask::card(Kind::Act, "", "", "Send");
    ask.choices[0].danger = true;
    ask.choices[1].label = "Don't send".into();
    ask.source = format!("thread:{key}");
    ask.job = Some("cdp".into());
    ask.facts = vec![("Account".into(), account.into()), ("Thread".into(), key.into())];
    if gone()
        || logins::refusals::muted(key, Kind::Act)
        || !script::request_card(&mut ask, h, &c.guard.secrets, &mut script::Own::default())
    {
        return None;
    }
    let facts = ask.facts.clone();
    receipts::check(&ws.store.read(), &facts).ok()?;
    let id = asks::open(ws, ask).ok()?;
    if asks::wait(ws, &id, gone)?.choice != "yes" || gone() {
        return None;
    }
    logins::check::web(Some(true), gone).ok()?;
    if gone() {
        return None;
    }
    receipts::record(ws, &id, &facts, false).ok()
}
