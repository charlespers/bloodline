//! A normal text answer would be copied to the store, retries and the
//! answer status line. Instead, only "yes" travels through ask.answer.
use super::super::*;
use super::{Key, STOP, cli::Secret};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

static CODES: Mutex<BTreeMap<String, Secret>> = Mutex::new(BTreeMap::new());

pub(super) fn valid(code: &str) -> bool {
    (4..=10).contains(&code.len()) && code.bytes().all(|c| c.is_ascii_digit())
}

pub(in crate::workspace::parts::logins) fn receive(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    user(caller)?;
    let id = arg["id"].as_str().ok_or(STOP)?;
    let code = arg["code"].as_str().filter(|s| valid(s)).ok_or("Enter just the digits of the code.")?;
    let q = ws.call(caller, "ask.get", json!({"id":id}))?;
    if !q["job"].as_str().is_some_and(|s| s.starts_with("keys-code-")) {
        return Err(STOP.into());
    }
    let mut codes = CODES.lock().unwrap();
    asks::answer_if(ws, json!({"id":id,"hash":arg["hash"],"choice":"yes"}), |_| Ok(()))?;
    codes.insert(id.into(), Secret::new(code.into()));
    Ok(json!({}))
}

impl Key {
    pub(super) fn digits(&self, ws: &Arc<Workspace>, site: &str, account: &str, over: impl Fn() -> bool) -> paths::Result<Secret> {
        if let Some(code) = self.code() {
            return Ok(code);
        }
        if over() {
            return Err(STOP.into());
        }
        let mut q = ask::card(Kind::Secret, "Enter the sign-in code", "", "Send code");
        q.source = "login".into();
        q.job = Some(format!("keys-code-{}", paths::random()));
        q.facts = vec![("Site".into(), site.into()), ("Account".into(), account.into())];
        let id = asks::open(ws, q).map_err(|e| e.message)?;
        let at = Instant::now();
        let expired = || at.elapsed() >= Duration::from_secs(180);
        let said = asks::wait(ws, &id, || over() || expired());
        let code = CODES.lock().unwrap().remove(&id);
        if expired() || !said.is_some_and(|a| a.choice == "yes") {
            return Err(STOP.into());
        }
        code.ok_or(STOP.into())
    }
}
