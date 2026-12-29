//! The question log already has decisions. Group by thread and kind,
//! not mutable page text or the title that an agent picked.
use super::*;
use std::collections::BTreeMap;
use std::sync::Mutex;

static MUTED: Mutex<BTreeMap<(String, String), u64>> = Mutex::new(BTreeMap::new());

pub fn muted(thread: &str, kind: Kind) -> bool {
    let key = (super::super::owner(thread).to_string(), json!(kind).as_str().unwrap().to_string());
    let mut muted = MUTED.lock().unwrap();
    if let Some(n) = muted.get_mut(&key) {
        *n += 1;
        return true;
    }
    false
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mute {
    thread: String,
    kind: String,
    muted: bool,
}
pub(super) fn set(ws: &Arc<Workspace>, c: Caller, a: Value) -> Reply {
    user(c)?;
    let Mute { thread, kind, muted } = args(a)?;
    if thread.len() > 256 || thread.is_empty() || !matches!(kind.as_str(), "act" | "sign-in" | "takeover" | "secret") {
        return Err(Fault::new("arguments", "Choose a thread and a browser question type."));
    }
    let key = (thread, kind);
    if muted {
        MUTED.lock().unwrap().entry(key).or_default();
    } else {
        MUTED.lock().unwrap().remove(&key);
    }
    ws.hub.live("logins", json!({"refusals":true}));
    list(ws, c, Value::Null)
}
pub(super) fn list(ws: &Arc<Workspace>, c: Caller, _: Value) -> Reply {
    user(c)?;
    let mut muted = MUTED.lock().unwrap().clone();
    let db = ws.store.read();
    let mut rows = db.prepare(
        "SELECT substr(source,8),body->>'kind',count(*) FROM ask
        WHERE state='answered' AND choice='no' AND source LIKE 'thread:%' AND body->>'kind' IN ('act','sign-in','takeover','secret')
        GROUP BY 1,2 ORDER BY max(closed) DESC LIMIT 200",
    )?;
    let item = |(thread, kind): (String, String), n: i64, m: Option<u64>| json!({"thread":thread,"kind":kind,"count":n,"muted":m.is_some(),"suppressed":m.unwrap_or(0)});
    let mut all = vec![];
    for row in rows.query_map([], |r| Ok(((r.get(0)?, r.get(1)?), r.get(2)?)))? {
        let (key, n) = row?;
        let m = muted.remove(&key);
        all.push(item(key, n, m));
    }
    all.extend(muted.into_iter().map(|(key, n)| item(key, 0, Some(n))));
    Ok(all.into())
}
