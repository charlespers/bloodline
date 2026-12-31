//! The load event doesn't wait for the data that fills a page. Watch the
//! browser's existing traffic, without replacing fetch or XHR in the page.
use super::{Browser, Message, drain::Drain};
use serde::Deserialize;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Mutex;

#[derive(Default)]
pub(super) struct Pending {
    // (DevTools session, request) -> (frame, document). No addresses, headers or bodies.
    pub(super) requests: Mutex<HashMap<(String, String), (String, String)>>,
}

#[derive(Deserialize)]
struct Request<'a> {
    #[serde(rename = "requestId")]
    id: &'a str,
    #[serde(rename = "frameId")]
    frame: Option<&'a str>,
    #[serde(rename = "loaderId")]
    loader: Option<&'a str>,
    #[serde(rename = "type")]
    kind: Option<&'a str>,
    #[serde(borrow, default)]
    request: Address<'a>,
}
#[derive(Default, Deserialize)]
struct Address<'a> {
    #[serde(borrow, default)]
    url: Cow<'a, str>,
}

impl Pending {
    pub(super) fn take(&self, message: &Message<'_>, drain: Option<&Drain>) {
        let Some(method @ ("Network.requestWillBeSent" | "Network.loadingFinished")) = message.method.as_deref() else { return };
        let (Some(s), Some(p)) = (message.session.as_deref(), message.params) else { return };
        let Ok(request) = serde_json::from_str::<Request>(p.get()) else { return };
        if method == "Network.loadingFinished" {
            self.remove(s, Some(request.id));
            if let Some(d) = drain {
                d.lost(s, Some(request.id))
            }
        } else if let (Some(frame), Some(loader)) = (request.frame, request.loader) {
            match request.kind {
                Some("Fetch" | "XHR" | "Ping") => {
                    if let Some(d) = drain.filter(|_| request.request.url.starts_with("http")) {
                        d.sent(s, request.id)
                    }
                    self.requests.lock().unwrap().insert((s.into(), request.id.into()), (frame.into(), loader.into()));
                }
                // A tab can outlive a cancelled request with no final event.
                Some("Document") => self.requests.lock().unwrap().retain(|_, (f, _)| f != frame),
                _ => {}
            }
        }
    }

    pub(super) fn remove(&self, session: &str, request: Option<&str>) {
        let mut active = self.requests.lock().unwrap();
        if let Some(id) = request {
            if !active.is_empty() {
                active.remove(&(session.into(), id.into()));
            }
        } else {
            active.retain(|(s, _), _| s != session);
        }
    }
}

impl Browser {
    pub fn pending(&self, loader: &str) -> bool {
        self.pending.requests.lock().unwrap().values().any(|(_, id)| id == loader)
    }

    pub fn watch_load(&self, session: &str) {
        self.tell(
            Some(session),
            "Page.addScriptToEvaluateOnNewDocument",
            serde_json::json!({"worldName":"bloodline", "source":include_str!("plain.js")}),
        );
        // Chrome already reports these on the session guarding the tab.
        if !self.holds {
            self.tell(Some(session), "Network.enable", serde_json::json!({}));
        }
    }
}
