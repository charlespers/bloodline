use super::*;
use crate::paths;
use std::time::Duration;
use wire::{Inbox, Wire};

/// `own` is the one tool of Claude Code's that it may have, or none.
pub(super) fn open(
    path: &str,
    model: Option<&str>,
    previous: Option<&str>,
    instructions: &str,
    mcp: Value,
    own: &str,
) -> Result<(Wire, Inbox, Value)> {
    let dir = paths::state().join("empty");
    paths::private_dir(&dir)?;
    // Keep project and memory text out of the process list.
    let temp = paths::TempDir::new()?;
    let prompt = temp.0.join("instructions");
    paths::write_private(&prompt, instructions.as_bytes())?;
    let mut c = plans::command(path);
    c.env("MCP_TOOL_TIMEOUT", "43300000").current_dir(dir).args([
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--replay-user-messages",
        "--restricted",
        "--tools",
        own,
        "--strict-mcp-config",
        "--mcp-config",
        &json!({"mcpServers":mcp}).to_string(),
        "--permission-mode",
        "manual",
        "--permission-prompt-tool",
        "stdio",
        "--system-prompt-file",
        prompt.to_str().ok_or("Invalid path.")?,
        "--system-prompt-snapshot",
        "off",
        "--effort",
        "low",
    ]);
    if let Some(name) = model {
        c.args(["--model", name]);
    }
    if let Some(id) = previous {
        c.args(["--resume", id]);
    }
    let w = Wire::open(c)?;
    let rx = w.listen("")?;
    let id = paths::random();
    w.send(json!({"type":"control_request","request_id":id,"request":{"subtype":"initialize"}}))?;
    let until = std::time::Instant::now() + Duration::from_secs(15);
    loop {
        let mut v = rx.events.recv_timeout(until.saturating_duration_since(std::time::Instant::now())).map_err(|e| match e {
            std::sync::mpsc::RecvTimeoutError::Timeout => plans::offline(),
            _ => plans::startup("claude"),
        })?;
        if v["type"] == "control_response" && v["response"]["request_id"] == id {
            if v["response"]["subtype"] != "success" {
                return Err(if plans::connection_error(v["response"]["error"].as_str().unwrap_or_default()) {
                    plans::offline()
                } else {
                    plans::startup("claude")
                });
            }
            return Ok((w, rx, v["response"]["response"].take()));
        }
    }
}

pub fn models(path: &str) -> Reply {
    let (_, _, init) = open(path, None, None, RULES, json!({}), "")?;
    Ok(init["models"].as_array().ok_or(wire::LOST)?.iter().filter_map(|m| m["value"].as_str()).collect())
}

struct Recent {
    engine: String,
    session: String,
    instructions: String,
    thread: String,
    task: String,
    model: Option<String>,
    path: String,
    key: String,
    at: Instant,
    wire: Wire,
    rx: Inbox,
}
static WARM: Mutex<Vec<Recent>> = Mutex::new(Vec::new());
pub fn sweep(pressure: bool) {
    WARM.lock().unwrap().retain(|r| !pressure && r.at.elapsed() < Duration::from_secs(60) && !r.wire.closed());
}
/// One for his tasks and one for questions outside them on each plan, and WARM_PLANS in all.
fn put_by(r: Recent) {
    let mut slots = WARM.lock().unwrap();
    slots.retain(|had| had.engine != r.engine || had.task.is_empty() != r.task.is_empty());
    slots.insert(0, r);
    slots.truncate(WARM_PLANS);
    warm()
}
/// Starts the program for a question outside any task that is about to come: see plain.rs. Nothing is asked yet.
pub(super) fn ready(engine: &str, path: &str, model: Option<&str>, rules: &str) -> Result<()> {
    let now = take(engine, path, model, rules);
    let (wire, rx) = match now {
        Some(r) => r,
        None => open(path, model, None, rules, json!({}), "").map(|(w, rx, _)| (w, rx))?,
    };
    let [engine, path, instructions] = [engine, path, rules].map(String::from);
    let [session, thread, task, key] = [const { String::new() }; 4];
    put_by(Recent { engine, session, instructions, thread, task, model: model.map(String::from), path, key, at: Instant::now(), wire, rx });
    Ok(())
}
pub(super) fn take(engine: &str, path: &str, model: Option<&str>, rules: &str) -> Option<(Wire, Inbox)> {
    let mut warm = WARM.lock().unwrap();
    let fits = |r: &Recent| {
        r.task.is_empty()
            && r.engine == engine
            && r.path == path
            && r.model.as_deref() == model
            && r.instructions == rules
            && !r.wire.closed()
    };
    let i = warm.iter().position(fits)?;
    let r = warm.remove(i);
    Some((r.wire, r.rx))
}
fn prepare(turn: &mut Turn) -> Result<(Wire, Inbox)> {
    let plan = plans::probe(&turn.engine)?;
    if plan["state"] == "missing" || plan["state"] == "blocked" {
        let why = plan["why"].as_str().unwrap_or_default();
        return Err(if why == plans::offline().message { plans::offline() } else { why.into() });
    }
    if plan["state"] != "ready" || plan["path"] != turn.path {
        return Err(plans::expired());
    }
    turn.verify(plan["account"].as_str().map(String::from))?;
    let recent = {
        let mut warm = WARM.lock().unwrap();
        warm.iter().position(|r| r.engine == turn.engine && r.task == turn.task).map(|i| warm.remove(i))
    };
    let (w, rx) = if let Some(r) = recent.filter(|r| {
        turn.previous.as_ref() == Some(&r.session)
            && r.thread == turn.run.thread
            && r.model == turn.model
            && r.instructions == turn.instructions
            && r.path == turn.path
            && r.at.elapsed() < Duration::from_secs(60)
            && !r.wire.closed()
    }) {
        tools::Scope::reuse(&mut turn.scope, r.key)?;
        (r.wire, r.rx)
    } else {
        let (w, rx, _) = open(
            &turn.path,
            turn.model.as_deref(),
            turn.previous.as_deref(),
            &turn.instructions,
            json!({"bloodline":turn.scope.config(&turn.ws)?}),
            "",
        )?;
        (w, rx)
    };
    Ok((w, rx))
}
pub fn run(turn: &mut Turn) -> Result<()> {
    let (w, rx) = plans::connect(turn, prepare)?;
    answer(turn, &w, &rx)?;
    let recent = Recent {
        engine: turn.engine.clone(),
        session: turn.data["session"].as_str().ok_or(wire::LOST)?.into(),
        instructions: turn.instructions.clone(),
        thread: turn.run.thread.clone(),
        wire: w,
        rx,
        model: turn.model.clone(),
        task: turn.task.clone(),
        path: turn.path.clone(),
        key: turn.scope.key.clone(),
        at: Instant::now(),
    };
    put_by(recent);
    Ok(())
}
fn answer(turn: &mut Turn, w: &Wire, rx: &Inbox) -> Result<()> {
    turn.check()?;
    let uuid = user(w, &turn.input)?;
    let mut pending = HashMap::new();
    let mut heard = false;
    let mut initial_model = Value::Null;
    let (mut input, mut output) = (0u64, 0u64);
    loop {
        let v = wire::receive(turn, rx, |_, n, text| {
            pending.insert(user(w, &text)?, n);
            Ok(())
        })
        .inspect_err(|_| {
            let _ = w.send(json!({"type":"control_request","request_id":paths::random(),"request":{"subtype":"interrupt"}}));
        })?;
        if v["type"] == "user"
            && let Some(n) = v["uuid"].as_str().and_then(|u| pending.remove(u))
        {
            turn.joined(n)?
        }
        if turn.data["session"].is_null()
            && let Some(id) = v["session_id"].as_str().filter(|i| !i.is_empty())
        {
            turn.session(id)?;
        }
        if !heard && (v["type"] == "assistant" || v["type"] == "stream_event" || (v["type"] == "user" && v["uuid"] == uuid)) {
            turn.delivered()?;
            heard = true;
        }
        match v["type"].as_str().unwrap_or_default() {
            "system" if v["subtype"] == "init" => initial_model = v["model"].clone(),
            "control_request" => tools::request(turn, w, &v)?,
            "control_cancel_request" => turn.scope.cancel(&turn.ws, &v["request_id"]),
            "stream_event" if v["event"]["type"] == "message_start" => {
                turn.whole = false;
                turn.answered_by(&v["event"]["message"]["model"]);
                input = input.saturating_add(inputs(&v["event"]["message"]["usage"]));
                turn.tokens(&json!(input), &json!(output), false)?;
            }
            "stream_event" if v["event"]["type"] == "message_delta" => {
                turn.whole |= v["event"]["delta"]["stop_reason"] == "end_turn";
                output = output.saturating_add(v["event"]["usage"]["output_tokens"].as_u64().unwrap_or_default());
                turn.tokens(&json!(input), &json!(output), false)?;
            }
            "stream_event" if v["event"]["delta"]["type"] == "text_delta" => {
                turn.text(v["event"]["delta"]["text"].as_str().unwrap_or_default(), false)?
            }
            "rate_limit_event" => {
                turn.usage(&v["rate_limit_info"])?;
                if v["rate_limit_info"]["status"] == "rejected" {
                    return Err(plans::limited());
                }
            }
            "assistant" => {
                if v["error"] == "authentication_failed" {
                    return Err(plans::expired());
                }
                if v["error"] == "rate_limit" {
                    return Err(plans::limited());
                }
                turn.answered_by(&v["message"]["model"]);
                if let Some(parts) = v["message"]["content"].as_array() {
                    let text: String = parts.iter().filter(|p| p["type"] == "text").filter_map(|p| p["text"].as_str()).collect();
                    turn.text(&text, true)?;
                    if parts.iter().any(|p| p["type"] == "tool_use") {
                        turn.status("Using the browser")?
                    }
                }
            }
            "result" if !pending.is_empty() => return Err("Could not confirm the correction. Check before sending again.".into()),
            "result" => {
                turn.whole = true;
                turn.tokens(&json!(inputs(&v["usage"])), &v["usage"]["output_tokens"], false)?;
                if v["subtype"] != "success"
                    || v["is_error"] == true
                    || v["session_id"] != turn.data["session"]
                    || turn.data["session"].is_null()
                {
                    return Err("Claude Code did not finish. Check your network and the conversation before trying again.".into());
                }
                // Some versions send just a result. Never guess between
                // multiple usage entries (which may include helper models).
                if turn.data["model"].is_null() {
                    if let Some(usage) = v["modelUsage"].as_object().filter(|u| u.len() == 1) {
                        turn.answered_by(&json!(usage.keys().next()));
                    } else {
                        turn.answered_by(&initial_model);
                        turn.answered_by(&v["model"]);
                    }
                }
                if turn.stream.text.is_empty() {
                    turn.text(v["result"].as_str().unwrap_or_default(), true)?
                }
                return Ok(());
            }
            _ => (),
        }
    }
}
pub(super) fn user(w: &Wire, text: &str) -> Result<String> {
    let id = paths::random() + &paths::random();
    let uuid = format!("{}-{}-4{}-8{}-{}", &id[..8], &id[8..12], &id[13..16], &id[17..20], &id[20..]);
    w.send(json!({"type":"user","message":{"role":"user","content":text},"parent_tool_use_id":null,"uuid":uuid}))?;
    Ok(uuid)
}

// Cached input is still part of the context and the run's token budget.
pub(super) fn inputs(usage: &Value) -> u64 {
    ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"]
        .into_iter()
        .filter_map(|k| usage[k].as_u64())
        .fold(0, u64::saturating_add)
}
