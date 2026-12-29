//! Do not attach to personal Chrome. No agent browser, shared cookie jar,
//! debugging flags or page tools in this path.
use super::{Caller, Fault, Reply, Workspace, args, ask, asks, login, paths, user};
use asks::{Ask, Choice, Kind};
use serde::Deserialize;
use serde_json::{Value, json};
use std::process::{Command, Stdio};
use std::sync::Arc;

const CHECK: &str = "Check the address and the Incognito icon. Allow only your password manager there. Use the site’s form, not chat. For a passkey, check the site in the prompt. Turn off automatic code copying. Fill or type the code without using the clipboard. Close all Incognito windows before reconnecting pages.";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Handoff {
    url: String,
    confirm: String,
}

pub(super) fn handoff(ws: &Arc<Workspace>, caller: Caller, a: Value, secret: bool) -> Reply {
    user(caller)?;
    let Handoff { url, confirm } = args(a)?;
    if login::destination(&url)?.origin().ascii_serialization() != confirm {
        return Err(Fault::new("arguments", "Confirm the exact site, including the port."));
    }
    open(ws, &url)?;
    let id = if secret {
        let mut q = ask::card(Kind::Secret, &format!("Finished on {confirm}?"), "", "Done");
        q.source = "login".into();
        q.facts.push(("Site".into(), confirm.clone()));
        q.facts.push(("Check".into(), CHECK.into()));
        q.job = Some(format!("form-{}", paths::random()));
        Some(asks::open(ws, q)?)
    } else {
        None
    };
    Ok(json!({"site":confirm,"shared":false,"check":CHECK,"id":id}))
}

pub(super) fn open(ws: &Arc<Workspace>, url: &str) -> Result<(), Fault> {
    super::vault::present(ws)?;
    login::destination(url)?;
    if asks::blocked(url) || asks::paused() {
        return Err(Fault::new("blocked", "Check site access and agent pause."));
    }
    ws.call(Caller::Front, "desk.pages", json!({"off":true}))?;
    let mut child = Command::new(paths::chrome()?)
        .args(["--incognito", "--new-window", url])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

pub fn offer(asker: &ask::Asks, thread: &str, job: &str, mut q: Ask, url: &str, over: impl Fn() -> bool) -> paths::Result<bool> {
    let site = login::destination(url)?.origin().ascii_serialization();
    if asks::blocked(url) {
        return Err("This site is blocked.".into());
    }
    q.choices.push(Choice { key: "mine".into(), label: "Use my manager without sharing".into(), danger: false });
    q.facts.push(("Site".into(), site.clone()));
    q.facts.push(("With my manager".into(), CHECK.into()));
    let Some((_, answer)) = asker.question(thread, job, q, None, &over).filter(|_| !over()) else { return Ok(false) };
    if answer.choice != "mine" {
        return Ok(answer.choice == "yes");
    }
    open(&asker.ws, url).map_err(|e| e.message)?;
    let mut q = ask::card(Kind::SignIn, &format!("Finished on {site}?"), "", "Done");
    q.facts.push(("Check".into(), CHECK.into()));
    asker.ask(thread, job, q, None, over);
    // A yes here is never permission to use this session.
    Ok(false)
}
