use super::super::blobs;
use super::*;
use rusqlite::OptionalExtension;

// Rebuild, don't forward. A job, grant or picture id there could name
// something entirely different here. A local answer is our durable outbox.
pub(super) fn sync(ws: &Arc<Workspace>, link: &Wire, name: &str, id: &str, v: &Value) -> Result<(), Fault> {
    let prefix = format!("far:{name}:{id}:");
    let stale = ws
        .store
        .read()
        .prepare("SELECT id,source FROM ask WHERE state='open' AND source GLOB ?")?
        .query_map([format!("{prefix}*")], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let cards = v["asks"].as_array().filter(|a| a.len() <= 12).ok_or("Check the questions there.")?;
    for (q, source) in stale {
        if !cards.iter().any(|v| matches!((v["id"].as_str(),v["hash"].as_str()),(Some(k),Some(h)) if source==format!("{prefix}{k}:{h}"))) {
            asks::withdraw(ws, &q, "The question closed there.")?;
        }
    }
    for q in cards {
        let key = paths::safe_name(field(q, "id")?)?;
        let hash = paths::safe_name(field(q, "hash")?)?;
        let mut card: asks::Ask = serde_json::from_value(q.clone())?;
        if !matches!(card.kind, asks::Kind::Act | asks::Kind::Question) || paths::key(&format!("{key} {}", json!(card))) != hash {
            return Err("Review this question there.".into());
        }
        let source = format!("{prefix}{key}:{hash}");
        let local: Option<Value> = ws
            .store
            .read()
            .query_row("SELECT json_object('state',state,'choice',choice,'text',text) FROM ask WHERE source=?", [&source], |r| r.get(0))
            .optional()?;
        if let Some(a) = local {
            if a["state"] == "answered" && (!asks::paused() || a["choice"] == "no") {
                call(link, "far.peek", json!({"id":id,"question":key,"answer":{"hash":hash,"choice":a["choice"],"text":a["text"]}}))?;
            }
            continue;
        }
        if asks::paused() {
            continue;
        }
        // Leave room for local questions in Chrome's one-megabyte reply.
        let used: i64 = ws.store.read().query_row(
            "SELECT coalesce(sum(length(cast(body AS blob))+256),0) FROM ask WHERE state='open' AND source GLOB 'far:*'",
            [],
            |r| r.get(0),
        )?;
        if used + q.to_string().len() as i64 > 256 * 1024 {
            return Err("Review the remaining questions there.".into());
        }
        // A matching hash only tells us which remote card this is. Do
        // not let the peer name our buttons, shortcuts or editing fields.
        match card.choices.as_mut_slice() {
            [] if card.kind == asks::Kind::Question && card.free => (),
            [yes, no] if !card.free && no.key == "no" && yes.key == "yes" => {
                yes.label = format!("Allow on {name}");
                yes.danger = true;
                no.label = "No".into();
                no.danger = false;
                card.kind = asks::Kind::Act;
            }
            [seen, no] if card.kind == asks::Kind::Question && !card.free && seen.key == "seen" && no.key == "no" => {
                seen.label = "Reviewed".into();
                no.label = "Dismiss".into();
            }
            _ => return Err("Review this question there.".into()),
        }
        card.editable = false;
        card.picture = card.picture.map(|_| picture(ws, link, id, key)).transpose()?;
        card.source = source;
        card.task = None;
        card.job = None;
        card.default = None;
        card.grant = None;
        card.title = format!("On {name} · {}", card.title);
        asks::open(ws, card)?;
    }
    Ok(())
}
fn picture(ws: &Workspace, link: &Wire, id: &str, question: &str) -> Result<String, Fault> {
    let mut data = vec![];
    loop {
        let p = call(link, "far.peek", json!({"id":id,"question":question,"at":data.len()}))?;
        let part = crate::script::decode(field(&p, "data")?)?;
        if part.is_empty() || (p["last"] != true && part.len() != 128 * 1024) || data.len() + part.len() > 4 << 20 {
            return Err("Check the picture there.".into());
        }
        data.extend(part);
        if p["last"] == true {
            break;
        }
    }
    let kind = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if data.starts_with(b"\xff\xd8") {
        "image/jpeg"
    } else {
        return Err("Unknown picture.".into());
    };
    blobs::keep(ws, kind, "Review", &data, false)
}
