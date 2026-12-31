//! ACP has no switch equivalent to Claude's --tools "". Don't offer it
//! read or guard work, or assume that a Google sign-in covers inference.
use super::*;
use crate::paths;
use wire::{Inbox, Wire};

/// One of its own commands, answered as JSON. None of them sends a message to a model.
fn ask(path: &str, args: &[&str]) -> Option<Value> {
    let dir = paths::TempDir::new().ok()?;
    let start = Instant::now();
    let out =
        paths::output(plans::command(path).current_dir(dir.0.as_path()).args(args), || start.elapsed() > Duration::from_secs(12)).ok()?;
    out.status.success().then(|| serde_json::from_slice(&out.stdout).ok())?
}
fn tier(path: &str) -> Option<String> {
    let dir = paths::TempDir::new().ok()?;
    let mut c = plans::command(path);
    c.current_dir(&dir.0).args(["acp", "--stdio", "--sandbox", "--disable-telemetry", "--include-default-customizations=false"]);
    let w = Wire::open(c).ok()?;
    w.acp("initialize", json!({"protocolVersion":1,"clientCapabilities":{}})).ok()?;
    let v = w.acp("authenticate", json!({"methodId":"oauth-personal"})).ok()?;
    Some(v["_meta"]["antigravity"]["tier"]["name"].as_str()?.to_owned())
}
/// What is left of the plan, when a turn can't cost more than the plan: no paid credits are left, or he turned them off.
pub fn eligible(path: &str) -> Option<Value> {
    let (tier, credits, usage) = thread::scope(|s| {
        let tier = s.spawn(|| tier(path));
        let credits = s.spawn(|| ask(path, &["-p", "/credits", "--output-format", "json"]));
        let usage = ask(path, &["usage", "--json"]);
        (tier.join().ok().flatten(), credits.join().ok().flatten(), usage)
    });
    let settings = std::fs::read(paths::home().join(".gemini/antigravity-cli/settings.json")).unwrap_or_default();
    let off = serde_json::from_slice::<Value>(&settings).is_ok_and(|v| v["enableAiCredits"] == false);
    if !matches!(tier?.as_str(), "Google AI Pro" | "Google AI Ultra") || !(off || credits?["command"]["data"]["remaining_credits"] == 0) {
        return None;
    }
    let usage = usage.unwrap_or_default();
    let groups = usage["command"]["data"]["groups"].as_array();
    let window = |id: &str, minutes: u64| {
        let all = groups.into_iter().flatten().filter_map(|g| g["buckets"].as_array()).flatten();
        let b = all.into_iter().find(|b| b["id"] == id)?;
        let reset = b["reset_time"].as_str().and_then(|t| t.parse::<jiff::Timestamp>().ok()).map(|t| t.as_second());
        Some(json!({"usedPercent":(1.0 - b["remaining_fraction"].as_f64()?) * 100.0,"resetsAt":reset,"windowDurationMins":minutes}))
    };
    Some(json!({"primary":window("gemini-5h", 300),"secondary":window("gemini-weekly", 10080)}))
}
fn open(path: &str, dir: &std::path::Path, previous: Option<&str>, instructions: &str, mcp: Value) -> Result<(Wire, Inbox, Value)> {
    let mut c = plans::command(path);
    c.current_dir(dir).args(["acp", "--stdio", "--sandbox", "--disable-telemetry", "--include-default-customizations=false"]);
    let w = Wire::open(c)?;
    let rx = w.listen("")?;
    let init = w.acp("initialize", json!({"protocolVersion":1,"clientCapabilities":{}}))?;
    if init["protocolVersion"] != 1 {
        return Err("Unsupported Antigravity protocol.".into());
    }
    let mut args = json!({"cwd":dir,"mcpServers":mcp,"_meta":{"antigravity":{"systemPrompt":{"append":instructions}}}});
    let mut session = if let Some(id) = previous {
        if init["agentCapabilities"]["loadSession"] != true {
            return Err("Antigravity cannot resume this task.".into());
        }
        args["sessionId"] = json!(id);
        let mut v = w.acp("session/load", args)?;
        v["sessionId"] = json!(id);
        v
    } else {
        w.acp("session/new", args)?
    };
    let choices = session["models"]["availableModels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["modelId"].as_str())
        .filter(|n| n.to_ascii_lowercase().starts_with("gemini"))
        .collect::<Vec<_>>();
    session["choices"] = json!(choices);
    Ok((w, rx, session))
}
pub fn models(path: &str) -> Reply {
    let d = paths::TempDir::new()?;
    let (_, _, mut s) = open(path, &d.0, None, RULES, json!([]))?;
    Ok(s["choices"].take())
}
pub fn run(turn: &mut Turn) -> Result<()> {
    let model = turn.model.as_deref().ok_or("Choose a Gemini model.")?.to_owned();
    if turn.scope.access(&turn.ws) != "full" {
        return Err("Antigravity needs a full-access project task.".into());
    }
    let folder:String=turn.ws.store.read().query_row("SELECT p.folder FROM task t JOIN project p ON t.project=p.id WHERE t.id=? AND t.source='user' AND t.access='full' AND p.folder IS NOT NULL",[&turn.task],|r|r.get(0))
        .map_err(|_|"Choose a project folder for Antigravity.")?;
    let plan = plans::probe("agy")?;
    if plan["state"] != "ready" || plan["path"] != turn.path {
        return Err(plans::expired());
    }
    turn.verify(plan["account"].as_str().map(String::from))?;
    let mut config = turn.scope.config(&turn.ws)?;
    config["name"] = json!("bloodline");
    config["env"] = config["env"].as_object().unwrap().iter().map(|(k, v)| json!({"name":k,"value":v})).collect();
    let (w, rx, s) = open(&turn.path, folder.as_ref(), turn.previous.as_deref(), &turn.instructions, json!([config]))?;
    let id = s["sessionId"].as_str().ok_or(wire::LOST)?;
    turn.session(id)?;
    w.acp("session/set_model", json!({"sessionId":id,"modelId":model}))?;
    turn.data["model"] = json!(model);
    prompt(turn, w, rx, id)
}

pub(super) fn prompt(turn: &mut Turn, w: Wire, rx: Inbox, id: &str) -> Result<()> {
    // Discard history replayed during session/load, not answer chunks.
    while rx.events.try_recv().is_ok() {}
    turn.check()?;
    w.send(
        json!({"jsonrpc":"2.0","id":1,"method":"session/prompt","params":{"sessionId":id,"prompt":[{"type":"text","text":turn.input}]}}),
    )?;
    turn.delivered()?;
    loop {
        let msg = wire::receive(turn, &rx, |_, _, _| Ok(())).inspect_err(|_| {
            let _ = w.send(json!({"jsonrpc":"2.0","method":"session/cancel","params":{"sessionId":id}}));
        })?;
        let u = &msg["params"]["update"];
        if msg["method"] == "session/update" && msg["params"]["sessionId"] == id && u["sessionUpdate"] == "agent_message_chunk" {
            turn.text(u["content"]["text"].as_str().unwrap_or_default(), false)?
        } else if !msg["id"].is_null() && !msg["method"].is_null() {
            let mut reply = json!({"jsonrpc":"2.0","id":msg["id"]});
            if msg["method"] == "session/request_permission" {
                reply["result"] = json!({"outcome":{"outcome":"cancelled"}})
            } else {
                reply["error"] = json!({"code":-32601,"message":"Not available."})
            }
            w.send(reply)?;
        } else if msg["id"] == 1 {
            if msg["result"]["stopReason"] == "end_turn" {
                return Ok(());
            }
            return Err("The agent did not finish.".into());
        }
    }
}
