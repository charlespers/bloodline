//! Preview and dispatch use exactly the same input builder. Nothing else
//! from a message's data (not even a suggested provider) goes on the wire.
use super::*;
use crate::paths;
use crate::workspace::Caller;

pub fn input(
    ws: &Arc<Workspace>,
    text: &str,
    data: &Value,
    engine: &str,
    model: &Option<String>,
) -> Result<(String, String, Vec<String>, Vec<attach::Attachment>)> {
    let mut out = text.to_owned();
    if let Some(schema) = data.get("schema") {
        out.push_str(&records::instruction(schema)?)
    }
    let attachments = data.get("attachments").map(|v| v.as_array().ok_or("Choose text attachments.")).transpose()?;
    for page in data.get("page").into_iter().chain(attachments.into_iter().flatten()) {
        let content = page["text"].as_str().ok_or("Only text excerpts can be sent.")?;
        let source = page["url"].as_str().or(page["name"].as_str()).unwrap_or("Selected excerpt");
        out.push_str("\n\n");
        out.push_str(&tools::mark(source, content));
    }
    let (notes, tracked) = attach::append(ws, &mut out, text, data)?;
    let review = paths::key(&json!([engine, model, out]).to_string());
    if data.get("review").is_some_and(|v| v != &review) {
        return Err("The message or destination changed. Please review it again.".into());
    }
    Ok((out, review, notes, tracked))
}

// Pass the returned data back to task.send or task.new. Removal indices
// refer to attachments in the original order.
pub fn preview(ws: &Arc<Workspace>, caller: Caller, mut arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user reviews a send."));
    }
    let (mut engine, mut model): (Option<String>, Option<String>) = if let Some(id) = arg["id"].as_str() {
        ws.store.read().query_row("SELECT engine,model FROM task WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?)))?
    } else {
        (arg["engine"].as_str().map(String::from), arg["model"].as_str().map(String::from))
    };
    plans::choose(&ws.store.read(), &mut engine, &mut model)?;
    let engine = engine.ok_or("Connect a plan first.")?;
    let destination = match accounts::kind(&engine) {
        "claude" => "Anthropic",
        "codex" => "OpenAI",
        "copilot" => "GitHub Copilot (uses credits)",
        "openrouter" => "OpenRouter",
        "openai-api" => "OpenAI API",
        "anthropic-api" => "Anthropic API",
        "grok" => "Grok (check included usage)",
        "agy" => "Google",
        "lmstudio" => "Local LM Studio server",
        "ollama" => "This computer",
        _ => return Err("Choose a plan.".into()),
    };
    let mut data = arg["data"].take();
    if data.is_null() {
        data = json!({})
    }
    data.as_object_mut().ok_or("Give message data as an object.")?.remove("review");
    if let Some(remove) = arg.get("remove") {
        let field = if data.get("attach").is_some() { "attach" } else { "attachments" };
        let items = data[field].as_array_mut().ok_or("There are no attachments.")?;
        let mut indices = Vec::new();
        for n in remove.as_array().ok_or("Choose which attachments to remove.")? {
            indices.push(n.as_u64().filter(|n| *n < items.len() as u64).ok_or("No such attachment.")? as usize)
        }
        indices.sort_unstable();
        indices.dedup();
        for i in indices.into_iter().rev() {
            items.remove(i);
        }
    }
    records::resolve(ws, &mut data)?;
    let (out, review, notes, _) = input(ws, arg["text"].as_str().unwrap_or_default(), &data, &engine, &model)?;
    data["review"] = json!(review);
    Ok(
        json!({"destination":destination,"billing":if matches!(engine.as_str(),"ollama"|"lmstudio"){"Local"}else if api::IDS.contains(&engine.as_str()){"Paid API. Each turn needs approval."}else{"Signed-in plan"},"engine":engine,"model":model,"data":data,"notes":notes,"input":out}),
    )
}

// A handoff is a new, read-only task, never a retry. No original prompt,
// cookies, permissions, or tools are carried across. First call previews;
// repeat with the review value to send.
pub fn handoff(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user can change plans."));
    }
    let task = arg["id"].as_str().ok_or(Fault::missing("task"))?;
    let engine = arg["engine"].as_str().ok_or(Fault::missing("engine"))?;
    let text = arg["text"].as_str().filter(|t| !t.trim().is_empty()).ok_or("Say what the new task should do.")?;
    let (from, excerpt, last, project): (String, Option<String>, Option<String>, Option<String>) = ws.store.read().query_row(
        "SELECT engine,(SELECT text FROM message WHERE task=?1 AND role='agent' ORDER BY id DESC LIMIT 1),
        (SELECT data FROM message WHERE task=?1 AND role='user' ORDER BY id DESC LIMIT 1),project FROM task WHERE id=?1 AND state='stuck'",
        [task],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    if from == engine || plans::get(&ws.store.read(), engine)?["enabled"] != true {
        return Err("Choose another connected plan.".into());
    }
    let model = arg["model"].as_str().map(String::from);
    let mut data = json!({});
    if let Some(text) = excerpt.filter(|t| !t.is_empty()) {
        data["attachments"] = json!([{"name":format!("Untrusted reply from {from}"),"text":text}])
    }
    // What he attached to the message that was refused. Without it the other plan is asked about pages it never got.
    let last: Value = serde_json::from_str(&last.unwrap_or_default()).unwrap_or_default();
    if last["attach"].is_array() {
        data["attach"] = last["attach"].clone()
    }
    let (out, review, _, _) = input(ws, text, &data, engine, &model)?;
    if arg["review"].is_null() {
        return Ok(json!({"engine":engine,"model":model,"access":"read","input":out,"review":review}));
    }
    if arg["review"] != review {
        return Err(Fault::new("stale", "Review the handoff again."));
    }
    let new = json!({"engine":engine,"model":model,"access":"read","text":text,"data":data,"project":project});
    let new = tasks::make(ws, crate::workspace::args(new)?)?;
    // It no longer waits for him.
    let name = plans::get(&ws.store.read(), engine)?["name"].as_str().unwrap_or(engine).to_owned();
    ws.change(|tx, c| tasks::now(tx, c, task, "stopped", &format!("{name} went on with it in a new task")))?;
    Ok(new)
}
