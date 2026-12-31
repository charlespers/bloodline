//! An authenticated bell, not a way to send text or choose options for a task.
//! The run ledger owns the nonce. A duplicate cannot create another task, even after restart.
use super::*;
use ring::hmac;

pub(super) const TABLES: &str = "
CREATE TABLE secret_hook(routine TEXT PRIMARY KEY REFERENCES routine ON DELETE CASCADE, host TEXT NOT NULL, secret TEXT NOT NULL);
CREATE TABLE secret_nonce(routine TEXT REFERENCES secret_hook ON DELETE CASCADE, slot TEXT, until INTEGER, PRIMARY KEY(routine,slot));
CREATE TRIGGER end_hook AFTER UPDATE ON routine WHEN NOT new.enabled OR new.deleted
    OR new.made != old.made OR new.instructions != old.instructions OR new.access != old.access
    OR new.engine IS NOT old.engine OR new.project IS NOT old.project OR new.target_task IS NOT old.target_task
    BEGIN DELETE FROM secret_hook WHERE routine=new.id; END;";

pub(super) fn configure(ws: &Arc<Workspace>, caller: Caller, a: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can set up a trigger."));
    }
    let id = a["id"].as_str().ok_or_else(|| Fault::missing("routine"))?;
    let host = a["host"].as_str().unwrap_or("");
    if !host.is_empty() {
        check_host(host)?;
    }
    let secret = format!("{}{}{}{}", paths::random(), paths::random(), paths::random(), paths::random());
    let off = a["off"] == true;
    ws.change(|db, c| {
        if off {
            db.execute("DELETE FROM secret_hook WHERE routine=?", [id])?;
        } else if db.execute(
            "INSERT OR REPLACE INTO secret_hook SELECT id,?,? FROM routine WHERE id=?
            AND enabled AND NOT deleted AND kind!='wait' AND proposal_ask IS NULL",
            params![host, secret, id],
        )? == 0
        {
            return Err("Choose an enabled routine.".into());
        }
        c.add("reach", "hook", id, if off { Value::Null } else { json!({"enabled":true}) });
        Ok(())
    })?;
    http::sync(ws)?;
    if off {
        return Ok(json!({}));
    }
    Ok(json!({"path":format!("/hook/{id}"),"socket":socket()?,"secret":secret,
        "url":(!host.is_empty()).then(||format!("https://{host}/hook/{id}"))}))
}

pub(super) fn receive(
    ws: &Arc<Workspace>,
    host: &str,
    path: &str,
    time: &str,
    nonce: &str,
    hex: &str,
    body: &[u8],
) -> Option<(u16, Value)> {
    let id = path.strip_prefix("/hook/")?;
    if time.parse::<u64>().ok()?.abs_diff(now() as u64) > 120
        || nonce.len() < 16
        || paths::safe_name(nonce).is_err()
        || hex.len() != 64
        || !hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let mut tag = [0; 32];
    for (i, b) in tag.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?
    }
    let secret: String = ws
        .store
        .read()
        .query_row("SELECT secret FROM secret_hook WHERE routine=? AND (?2='' OR host=?2)", params![id, host], |r| r.get(0))
        .ok()?;
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let mut signed = format!("POST\n{path}\n{time}\n{nonce}\n").into_bytes();
    signed.extend_from_slice(body);
    hmac::verify(&key, &signed, &tag).ok()?;
    let slot = format!("webhook:{nonce}");
    // Reserve before any page probe. Even a signal received while paused must not become usable later.
    let fresh = ws
        .change(|db, _| {
            // Kept far longer than a signature is good for: the clock may be set back.
            db.execute("DELETE FROM secret_nonce WHERE until<unixepoch()-30*86400", [])?;
            Ok(db.execute(
                "INSERT OR IGNORE INTO secret_nonce SELECT routine,?,unixepoch()+240 FROM secret_hook
            WHERE routine=? AND secret=? AND NOT EXISTS(SELECT 1 FROM routine_run WHERE routine=?2 AND slot_key=?1)",
                params![slot, id, secret],
            )? == 1)
        })
        .ok()?;
    if !fresh {
        return Some((409, json!({"error":"Already used or revoked."})));
    }
    let result = super::super::routines::webhook(ws, id, &slot, |db| {
        Ok(db.prepare("SELECT 1 FROM secret_hook WHERE routine=? AND secret=?")?.exists(params![id, secret])?)
    });
    Some(match result {
        // A digest trigger returns the finished brief, not the run. Never send its text back.
        Ok(brief) if brief["run_count"].is_u64() => (202, json!({"status":"done"})),
        Ok(run) if run["status"] != "deduped" => (202, json!({"status":run["status"]})),
        _ => (409, json!({"error":"Not started. Check the routine and event id."})),
    })
}
