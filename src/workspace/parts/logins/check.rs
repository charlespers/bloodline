//! Only a typed local action has a trustworthy count. A generic web
//! request cannot prove its effects, even if its label looks harmless.
use super::*;
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Deserialize, serde::Serialize, PartialEq, Default)]
#[serde(deny_unknown_fields)]
struct Limits {
    currency: Option<String>,
    minor: Option<u64>,
    deletions: Option<u64>,
}
fn file() -> std::path::PathBuf {
    paths::state().join("logins/.limits")
}
fn limits() -> paths::Result<Limits> {
    match fs::read(file()) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Limits::default()),
        Ok(s) => serde_json::from_slice(&s).map_err(|_| "Cannot read the payment and deletion limits.".into()),
        Err(e) => Err(e.to_string()),
    }
}
fn valid(currency: &str) -> bool {
    currency.len() == 3 && currency.bytes().all(|c| c.is_ascii_uppercase())
}
pub(super) fn get(_: &Arc<Workspace>, c: Caller, _: Value) -> Reply {
    user(c)?;
    Ok(json!(limits()?))
}
pub(super) fn set(ws: &Arc<Workspace>, c: Caller, a: Value) -> Reply {
    user(c)?;
    let next: Limits = args(a)?;
    if next.minor.is_some() != next.currency.is_some() || next.currency.as_ref().is_some_and(|s| !valid(s)) {
        return Err(Fault::new("arguments", "Give the three-letter currency and a limit in minor units."));
    }
    // Prove the policy works before enabling it, also before relaxing it.
    authenticate(|| false)?;
    let now = json!(next);
    vault::atomic(&file(), now.to_string().as_bytes())?;
    tell(ws, "limits", now.clone())?;
    Ok(now)
}
fn authenticate(gone: impl Fn() -> bool + Sync) -> paths::Result<()> {
    static CHECK: Mutex<()> = Mutex::new(());
    let _turn = CHECK.try_lock().map_err(|_| "Another system check is open.")?;
    let denied = "The system did not confirm. Check the Bloodline polkit policy and authentication agent.";
    let stat = fs::read_to_string("/proc/self/stat").map_err(|_| denied)?;
    let start = stat.rsplit_once(") ").and_then(|(_, fields)| fields.split_whitespace().nth(19)).ok_or(denied)?;
    let subject = format!("{},{},{}", std::process::id(), start, unsafe { libc::getuid() });
    let mut cmd = Command::new("pkcheck");
    cmd.args(["--action-id", "io.bloodline.confirm", "--process", &subject, "--allow-user-interaction"]);
    let begin = Instant::now();
    // Just after the start "away" only means that nobody has looked yet.
    while super::super::desk::unsure() && begin.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(5))
    }
    let over = || gone() || super::super::desk::quiet() == Some("away") || asks::paused() || begin.elapsed() >= Duration::from_secs(55);
    if over() || !paths::output(&mut cmd, over).is_ok_and(|o| o.status.success()) || over() {
        return Err(denied.into());
    }
    Ok(())
}
pub fn web(said: Option<bool>, gone: impl Fn() -> bool + Sync) -> paths::Result<Option<bool>> {
    if said == Some(true) && limits()? != Limits::default() {
        authenticate(gone)?
    }
    Ok(said)
}
pub(super) fn deletion() -> paths::Result<()> {
    if limits()?.deletions == Some(0) {
        authenticate(|| false)?
    }
    Ok(())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Checkout {
    url: String,
    confirm: String,
    currency: String,
    minor: u64,
    cart: String,
}
pub(super) fn checkout(ws: &Arc<Workspace>, c: Caller, a: Value) -> Reply {
    user(c)?;
    vault::present(ws)?;
    let Checkout { url, confirm, currency, minor, cart } = args(a)?;
    if login::destination(&url)?.origin().ascii_serialization() != confirm
        || !valid(&currency)
        || cart.trim().is_empty()
        || cart.len() > 4096
    {
        return Err(Fault::new("arguments", "Check the exact site, currency and draft order."));
    }
    if asks::blocked(&url) {
        return Err(Fault::new("blocked", "This site is blocked."));
    }
    let mut q = ask::card(
        Kind::Act,
        "Review checkout in your Chrome?",
        &format!("Draft order: {cart}\nQuoted price: {minor} minor units of {currency}"),
        "Open checkout",
    );
    q.source = "checkout".into();
    q.job = Some(format!("checkout-{}", paths::random()));
    q.facts = vec![("Site".into(), confirm.clone()), ("Next".into(), "Check the merchant, cart and final price in Incognito. Use your saved card and pay yourself. Close all Incognito windows before reconnecting pages.".into())];
    let id = asks::open(ws, q)?;
    let pending = id.clone();
    let hold = ws.hold("checkout");
    let on = ws.clone();
    thread::spawn(move || {
        let _hold = hold;
        if !asks::wait(&on, &pending, asks::paused).is_some_and(|a| a.choice == "yes") {
            return;
        }
        let launch = || -> Result<(), Fault> {
            let is = limits()?;
            if is.minor.is_some_and(|n| minor > n || is.currency.as_ref() != Some(&currency)) {
                authenticate(|| asks::blocked(&url))?;
            }
            human::open(&on, &url)
        };
        let report = match launch() {
            Ok(()) => json!({"opened":true}),
            Err(e) => json!({"opened":false,"error":e.message}),
        };
        let _ = tell(&on, &pending, report);
    });
    Ok(json!({"id":id,"site":confirm}))
}
