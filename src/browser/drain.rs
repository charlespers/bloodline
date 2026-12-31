//! Chrome lets go what it holds for a page when that page closes. So a page
//! closes only once Chrome has confirmed the end of everything it still held.
use super::{Browser, Message, Place};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Drain(Mutex<Open>);
#[derive(Default)]
struct Open {
    /// Every connection to a page, with its tab and context. Each can hold requests of its own.
    sessions: HashMap<String, (String, String)>,
    /// By request: who told us of it, and whether it has reached us to be held. The page can tell first.
    told: HashMap<String, (String, bool)>,
    /// (session, held request) without an answer from us.
    held: HashSet<(String, String)>,
    /// Our refusals, by command, until Chrome confirms them.
    refused: HashMap<u64, String>,
}
#[derive(Deserialize)]
struct Paused<'a> {
    #[serde(rename = "requestId")]
    id: &'a str,
    #[serde(rename = "networkId")]
    network: Option<&'a str>,
    #[serde(rename = "resourceType")]
    kind: Option<&'a str>,
}

impl Drain {
    pub fn take(&self, m: &Message<'_>) {
        if let Some(id) = m.id {
            self.0.lock().unwrap().refused.remove(&id);
        } else if m.method.as_deref() == Some("Target.attachedToTarget")
            && let Some(p) = m.params.and_then(|p| serde_json::from_str::<Value>(p.get()).ok())
        {
            let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
            let mut open = self.0.lock().unwrap();
            // A worker or an embedded page of another site is announced on its page's connection, and closes with it.
            let parent = m.session.as_deref().and_then(|s| open.sessions.get(s).cloned());
            let page = parent.unwrap_or_else(|| (text(&p["targetInfo"]["targetId"]), text(&p["targetInfo"]["browserContextId"])));
            open.sessions.insert(text(&p["sessionId"]), page);
        } else if m.method.as_deref() == Some("Fetch.requestPaused")
            && let (Some(s), Some(p)) = (m.session.as_deref(), m.params)
            && let Ok(p) = serde_json::from_str::<Paused>(p.get())
        {
            let mut open = self.0.lock().unwrap();
            open.held.insert((s.into(), p.id.into()));
            if let (Some(network), Some("Fetch" | "XHR" | "Ping")) = (p.network, p.kind) {
                open.told.insert(network.into(), (s.into(), true));
            }
        }
    }
    pub fn sent(&self, s: &str, network: &str) {
        self.0.lock().unwrap().told.entry(network.into()).or_insert_with(|| (s.into(), false));
    }
    pub fn answer(&self, id: u64, s: &str, method: &str, params: &str) {
        let Ok(p) = serde_json::from_str::<Paused>(params) else { return };
        let mut open = self.0.lock().unwrap();
        open.held.remove(&(s.into(), p.id.into()));
        if method == "Fetch.failRequest" {
            open.refused.insert(id, s.into());
        }
    }
    pub fn lost(&self, s: &str, network: Option<&str>) {
        let mut open = self.0.lock().unwrap();
        if let Some(id) = network {
            open.told.remove(id);
        } else {
            open.sessions.remove(s);
            open.told.retain(|_, (of, _)| of != s);
            open.held.retain(|(of, _)| of != s);
            open.refused.retain(|_, of| of != s);
        }
    }
    /// What the closing pages still hold, or nothing when all of it has ended.
    fn left(&self, closing: &Value) -> Option<Vec<(String, String)>> {
        let open = self.0.lock().unwrap();
        let ours = |s: &String| open.sessions.get(s).is_some_and(|(t, c)| closing["targetId"] == *t || closing["browserContextId"] == *c);
        let held: Vec<_> = open.held.iter().filter(|(s, _)| ours(s)).cloned().collect();
        let busy = !held.is_empty() || open.refused.values().any(ours) || open.told.values().any(|(s, held)| !held && ours(s));
        busy.then_some(held)
    }
}

impl Browser {
    /// Stop a page's scripts and see every refusal through before it closes, even for a single tab.
    /// Don't navigate away: that fires fetchLater.
    pub(super) fn hush(&self, closing: &Value) {
        let pages: Vec<String> = {
            let g = self.gates.lock().unwrap();
            let closing = |p: &Place| !p.worker && (closing["targetId"] == p.tab || closing["browserContextId"] == p.context);
            g.targets.iter().filter(|(_, p)| closing(p)).map(|(s, _)| s.clone()).collect()
        };
        // A busy computer needs seconds for this. Closing sooner sends what was refused.
        let until = Instant::now() + Duration::from_secs(10);
        for s in &pages {
            for (method, params) in
                [("Emulation.setScriptExecutionDisabled", json!({"value":true})), ("Page.setWebLifecycleState", json!({"state":"frozen"}))]
            {
                let soon = until.saturating_duration_since(Instant::now()).min(Duration::from_secs(5));
                let _ = self.call_raw(Some(s), method, params, soon);
            }
        }
        while let Some(held) = self.drain.left(closing)
            && Instant::now() < until
        {
            for (s, id) in held {
                self.tell(Some(&s), "Fetch.failRequest", json!({"requestId":id,"errorReason":"Aborted"}));
            }
            thread::sleep(Duration::from_millis(3));
        }
    }
}
