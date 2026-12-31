//! Advisory leases. Holders renew by asking again; a dead process never owns a resource forever.
use crate::{
    jobs::now,
    paths,
    workspace::{Caller, Changes, Fault, Reply, Workspace},
};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use tungstenite::http::Uri;

fn resource(s: &str) -> Result<String, Fault> {
    if s.starts_with('/') {
        let path = Path::new(s).canonicalize().map_err(|_| "Give an existing folder.")?;
        if path.is_dir() {
            return path.to_str().map(String::from).ok_or("Give a folder name in UTF-8.".into());
        }
    }
    if let Some(name) = s.strip_prefix("login:") {
        paths::safe_name(name)?;
        return Ok(s.into());
    }
    let invalid = "Give a site URL, login:name or an absolute folder.";
    let uri = s.parse::<Uri>().map_err(|_| invalid)?;
    let scheme = uri.scheme_str().filter(|s| matches!(*s, "http" | "https")).ok_or(invalid)?;
    let host = uri.host().ok_or(invalid)?.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || uri.authority().is_none_or(|a| a.as_str().contains('@')) {
        return Err(invalid.into());
    }
    let port = match (scheme, uri.port_u16()) {
        ("https", Some(443)) | ("http", Some(80)) | (_, None) => String::new(),
        (_, Some(n)) => format!(":{n}"),
    };
    Ok(format!("{scheme}://{host}{port}"))
}
fn all(db: &Connection) -> Result<Vec<Value>, Fault> {
    let mut q = db.prepare("SELECT resource,owner,expires,waiting FROM agent_claim WHERE expires>? ORDER BY resource")?;
    Ok(q.query_map([now()], |r| {
        let waiting: Value = serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default();
        Ok(json!({"resource":r.get::<_,String>(0)?,"owner":r.get::<_,String>(1)?,"expires":r.get::<_,f64>(2)?,"waiting":waiting}))
    })?
    .collect::<Result<_, _>>()?)
}
pub fn list(ws: &Arc<Workspace>, _: Caller, _: Value) -> Reply {
    Ok(all(&ws.store.read())?.into())
}
pub fn expire(db: &Connection, changes: &mut Changes) -> Result<(), Fault> {
    let mut rows = db.prepare("DELETE FROM agent_claim WHERE expires<=? RETURNING resource")?;
    for key in rows.query_map([now()], |r| r.get::<_, String>(0))? {
        changes.add("threads", "claim", &key?, Value::Null);
    }
    Ok(())
}
pub fn change(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    let key = resource(arg["resource"].as_str().ok_or("Give a site or folder.")?)?;
    let owner = arg["owner"].as_str().filter(|v| !v.is_empty() && v.len() <= 300).ok_or("Give the owner.")?;
    let reply = ws.change(|tx, changes| {
        expire(tx, changes)?;
        if arg["release"] == true {
            let released = tx.execute("DELETE FROM agent_claim WHERE resource=? AND owner=?", params![key, owner])? == 1;
            if released {
                changes.add("threads", "claim", &key, Value::Null);
            }
            return Ok(json!({"released":released}));
        }
        for mut claim in all(tx)? {
            let other = claim["resource"].as_str().unwrap_or_default().to_owned();
            let overlap = key == other
                || (key.starts_with('/')
                    && other.starts_with('/')
                    && (Path::new(&key).starts_with(&other) || Path::new(&other).starts_with(&key)));
            if overlap && claim["owner"] != owner {
                if let Some(waiting) = claim["waiting"].as_array_mut()
                    && waiting.len() < 50
                    && !waiting.iter().any(|v| v == owner)
                {
                    waiting.push(json!(owner));
                    tx.execute("UPDATE agent_claim SET waiting=? WHERE resource=?", params![claim["waiting"].to_string(), other])?;
                    changes.add("threads", "claim", &other, claim.clone());
                }
                claim["held"] = false.into();
                return Ok(claim);
            }
        }
        tx.execute(
            "INSERT INTO agent_claim(resource,owner,expires) VALUES (?,?,?)
            ON CONFLICT(resource) DO UPDATE SET expires=excluded.expires",
            params![key, owner, now() + 600.],
        )?;
        let mut claim = all(tx)?.into_iter().find(|c| c["resource"] == key).ok_or("The claim expired.")?;
        changes.add("threads", "claim", &key, claim.clone());
        claim["held"] = true.into();
        Ok(claim)
    });
    super::wake();
    reply
}
