//! Put back a site's local storage without a round trip per key.
use super::{Browser, Result, SOON, Tab};
use crate::browser::Event;
use serde_json::json;
use std::{collections::BTreeMap, sync::mpsc, time::Instant};

pub(super) fn put(browser: &Browser, tab: &Tab, origin: &str, items: &BTreeMap<String, String>) -> Result<()> {
    let (to, from) = mpsc::channel();
    let id = json!({"securityOrigin": origin, "isLocalStorage": true});
    let mut left = items.iter();
    // Bound the pipe backlog. Wait for every reply before changing origins or allowing the page to run.
    while left.len() > 0 {
        let n = left.len().min(32);
        for (key, value) in left.by_ref().take(n) {
            let item = json!({"storageId": id, "key": key, "value": value});
            browser.ask(Some(&tab.session), "DOMStorage.setDOMStorageItem", &item.to_string(), &to, 0);
        }
        let end = Instant::now() + SOON;
        let mut failed = false;
        for _ in 0..n {
            let Ok(Event::Reply { body, .. }) = from.recv_timeout(end.saturating_duration_since(Instant::now())) else {
                return Err("The browser did not finish restoring site storage.".into());
            };
            failed |= body.is_err();
        }
        if failed {
            return Err("The browser could not restore storage. Check the saved sign-in or start a new session.".into());
        }
    }
    Ok(())
}
