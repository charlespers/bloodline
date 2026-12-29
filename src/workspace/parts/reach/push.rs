//! Web Push without a payload. Only the service worker knows what words to show.
use super::*;
use crate::workspace::parts::blobs;
use ring::{
    rand::SystemRandom,
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING as ALG, EcdsaKeyPair, KeyPair},
};
use std::{
    io::Write,
    process::Stdio,
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

fn encode(bytes: &[u8]) -> String {
    blobs::encode(bytes).trim_end_matches('=').replace('+', "-").replace('/', "_")
}
pub(super) fn new_key() -> Result<Vec<u8>, Fault> {
    Ok(EcdsaKeyPair::generate_pkcs8(&ALG, &SystemRandom::new()).map_err(|_| "Could not make an alert key.")?.as_ref().into())
}
fn load(bytes: &[u8]) -> Result<EcdsaKeyPair, Fault> {
    EcdsaKeyPair::from_pkcs8(&ALG, bytes, &SystemRandom::new()).map_err(|_| denied())
}
pub(super) fn settings(ws: &Workspace, pin: &[u8]) -> Result<(String, bool), Fault> {
    let (key, on): (Vec<u8>, bool) =
        ws.store
            .read()
            .query_row("SELECT signing,endpoint IS NOT NULL FROM secret_phone WHERE pin=?", [pin], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok((encode(load(&key)?.public_key().as_ref()), on))
}
fn audience(endpoint: &str) -> Result<&str, Fault> {
    let allowed = ["https://fcm.googleapis.com", "https://web.push.apple.com"];
    allowed
        .into_iter()
        .find(|&origin| {
            endpoint.strip_prefix(origin).is_some_and(|s| {
                s.starts_with('/') && s.len() <= 2048 && s.bytes().all(|c| c.is_ascii_alphanumeric() || b"/-_.:=".contains(&c))
            })
        })
        .ok_or_else(|| Fault::new("unsupported", "Use Safari on iPhone or Chrome on Android for alerts."))
}
pub(super) fn subscribe(ws: &Workspace, pin: &[u8], a: &Value) -> Reply {
    let url = a["endpoint"].as_str().ok_or_else(denied)?;
    audience(url)?;
    ws.change(|db, c| {
        if db.execute("UPDATE secret_phone SET endpoint=? WHERE pin=? AND until>unixepoch()", params![url, pin])? != 1 {
            return Err(denied());
        }
        c.add("reach", "phone", "local", json!({"alerts":true}));
        Ok(json!({}))
    })
}

fn send(endpoint: &str, signing: &[u8], host: &str) -> Result<bool, Fault> {
    let aud = audience(endpoint)?;
    let claims = json!({"aud":aud,"exp":now() as i64+3600,"sub":format!("https://{host}/")});
    let jwt = format!("{}.{}", encode(br#"{"typ":"JWT","alg":"ES256"}"#), encode(claims.to_string().as_bytes()));
    let pair = load(signing)?;
    let sig = pair.sign(&SystemRandom::new(), jwt.as_bytes()).map_err(|_| denied())?;
    let auth = format!("vapid t={jwt}.{}, k={}", encode(sig.as_ref()), encode(pair.public_key().as_ref()));
    // Keep endpoint and authorization out of argv and logs. No redirects, config file or other destinations.
    let curl = if std::env::var_os("BLOODLINE_HOME").is_some() { paths::state().join("curl") } else { "curl".into() };
    let mut child = Command::new(curl)
        .args([
            "-q",
            "--silent",
            "--max-time",
            "10",
            "-o",
            "/dev/null",
            "-w",
            "%{http_code}",
            "-H",
            "TTL: 300",
            "-H",
            "Urgency: high",
            "-H",
            "Topic: workspace",
            "--data",
            "",
            "--config",
            "-",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Install curl for alerts.")?;
    let _ = writeln!(child.stdin.take().unwrap(), "url = \"{endpoint}\"\nheader = \"Authorization: {auth}\"");
    let out = child.wait_with_output().map_err(|_| "Could not reach the push service.")?;
    match out.stdout.first() {
        Some(b'2') => Ok(true),
        Some(b'4') if out.stdout != b"429" => Ok(false),
        _ => Err("The push service did not answer.".into()),
    }
}

/// A change is only a bell. Read the current set on connection, after a retry and after a burst.
pub(super) fn watch(ws: Arc<Workspace>, changes: Receiver<()>) {
    let mut previous = (String::new(), String::new());
    let mut retry = 1;
    loop {
        let pending = ws.store.read().query_row(
            "SELECT endpoint,signing,host,(SELECT group_concat(id) FROM ask WHERE state='open'),
                brief,(SELECT id FROM routine_digest ORDER BY rowid DESC LIMIT 1)
            FROM secret_phone WHERE endpoint IS NOT NULL AND until>unixepoch()",
            [],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, Vec<u8>>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                ))
            },
        );
        let mut failed = false;
        if let Ok((url, key, host, ids, last, brief)) = pending
            && away()
        {
            let new = !ids.is_empty() && (previous.0 != url || ids.split(',').any(|id| !previous.1.split(',').any(|old| id == old)));
            if new || brief != last {
                match send(&url, &key, &host) {
                    Ok(true) => {
                        if brief != last {
                            let _ =
                                ws.change(|db, _| Ok(db.execute("UPDATE secret_phone SET brief=? WHERE signing=?", params![brief, key])?));
                        }
                        previous = (url, ids)
                    }
                    Ok(false) => {
                        let _ = ws.change(|db, c| {
                            db.execute("UPDATE secret_phone SET endpoint=NULL WHERE endpoint=? AND signing=?", params![url, key])?;
                            c.add("reach", "phone", "local", json!({"alerts":false}));
                            Ok(())
                        });
                    }
                    Err(_) => failed = true,
                }
            }
        } else {
            previous = (String::new(), String::new())
        }
        if failed {
            // Task updates must not turn a delivery outage into a burst of retries.
            let until = Instant::now() + Duration::from_secs(retry);
            while Instant::now() < until {
                if changes.recv_timeout(until.saturating_duration_since(Instant::now())) == Err(RecvTimeoutError::Disconnected) {
                    return;
                }
            }
            retry = (retry * 2).min(300)
        } else {
            retry = 1;
            if changes.recv().is_err() {
                return;
            }
        }
    }
}
