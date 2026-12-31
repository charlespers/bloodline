//! Chrome can take half a minute to commit a sign-in. Never take the
//! previous user's cookie just because he pressed Save sooner.
use super::{Result, STOP, Url, Value, Workspace, bring, session};
use crate::setup::Place;
use crate::workspace::parts::desk;
use notify::{RecursiveMode, Watcher};
use std::sync::mpsc;
use std::time::{Duration, Instant};

const CHECK: &str = "No new private sign-in cookie for this host. Sign out and back in with the Bloodline browser.";

pub(super) fn take(ws: &Workspace, url: &Url, at: f64, check: impl Fn() -> Result<()>) -> Result<Vec<Value>> {
    let host = url.host_str().ok_or(STOP)?;
    let since = ((at + 11_644_473_600.) * 1e6) as i64;
    let path = desk::own::dir().join("Default");
    let program = desk::own::engine(&Place::here())?.required().map_err(|_| CHECK)?;
    let (send, events) = mpsc::sync_channel(1);
    let mut watch = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if let Ok(e) = event
            && !e.kind.is_access()
            && e.paths.iter().any(|p| p.file_name().is_some_and(|s| s.as_encoded_bytes().starts_with(b"Cookies")))
        {
            let _ = send.try_send(());
        }
    })
    .map_err(|_| CHECK)?;
    watch.watch(bring::cookies(&path).parent().ok_or(CHECK)?, RecursiveMode::NonRecursive).map_err(|_| CHECK)?;
    let start = Instant::now();
    loop {
        check()?;
        if !desk::pages::now(ws).is_ok_and(|p| p.off) {
            return Err(STOP.into());
        }
        let cookies = bring::filtered(&path, &program, |db| {
            let sql = "DELETE FROM cookies WHERE host_key<>? OR source_port<>? OR NOT is_secure OR NOT is_httponly OR last_update_utc<?";
            db.execute(sql, rusqlite::params![host, url.port_or_known_default(), since]).map_err(|_| CHECK)?;
            db.query_row("SELECT EXISTS(SELECT 1 FROM cookies)", [], |r| r.get(0)).map_err(|_| CHECK.into())
        })
        .map_err(|_| CHECK)?;
        let jar: Vec<_> =
            cookies.iter().filter(|c| c["domain"] == host && c["httpOnly"] == true && c["secure"] == true).map(session::cookie).collect();
        if !jar.is_empty() {
            return Ok(jar);
        }
        let left = Duration::from_secs(40).saturating_sub(start.elapsed());
        if left.is_zero() || events.recv_timeout(left).is_err() {
            return Err(CHECK.into());
        }
    }
}
