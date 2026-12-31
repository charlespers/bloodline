use super::super::asks::{Ask, Choice};
use super::*;
use crate::paths;
use wire::{Inbox, Wire};

fn open(path: &str, dir: &std::path::Path) -> Result<(Wire, Inbox, Value)> {
    let mut c = plans::command(path);
    c.current_dir(dir).args([
        "--no-auto-update",
        "--no-memory",
        "--disable-web-search",
        "--no-subagents",
        "--sandbox",
        "strict",
        "--deny",
        "MCPTool",
        "--max-turns",
        "1",
        "--tools",
        "",
        "agent",
        "stdio",
    ]);
    let w = Wire::open(c)?;
    let rx = w.listen("")?;
    let init = w.acp("initialize", json!({"protocolVersion":1,"clientCapabilities":{}}))?;
    if init["protocolVersion"] != 1
        || !init["authMethods"].as_array().is_some_and(|methods| methods.iter().any(|m| m["id"] == "cached_token"))
    {
        return Err(plans::expired());
    }
    w.acp("authenticate", json!({"methodId":"cached_token","_meta":{"headless":true}}))?;
    let mut session = w.acp("session/new", json!({"cwd":dir,"mcpServers":[]}))?;
    let models = session["models"]["availableModels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["modelId"].as_str())
        .filter(|m| matches!(*m, "grok-4.7" | "grok-4.6" | "grok-4.5"))
        .collect::<Vec<_>>();
    session["choices"] = json!(models);
    Ok((w, rx, session))
}
pub fn models(path: &str) -> Reply {
    let dir = paths::TempDir::new()?;
    let (_, _, mut s) = open(path, &dir.0)?;
    Ok(s["choices"].take())
}
pub fn run(turn: &mut Turn) -> Result<()> {
    let user: bool =
        turn.ws.store.read().query_row("SELECT source='user' AND access='full' FROM task WHERE id=?", [&turn.task], |r| r.get(0))?;
    if !user || turn.scope.access(&turn.ws) != "full" || turn.previous.is_some() {
        return Err("Start a new full-access personal task for Grok.".into());
    }
    let model = turn.model.clone().ok_or("Choose a Grok model.")?;
    let dir = paths::TempDir::new()?;
    let (w, rx, s) = open(&turn.path, &dir.0)?;
    turn.verify(None)?;
    if !s["choices"].as_array().unwrap().iter().any(|m| m == model.as_str()) {
        return Err("Choose an included Grok model.".into());
    }
    let id = s["sessionId"].as_str().ok_or(wire::LOST)?;
    w.acp("session/set_model", json!({"sessionId":id,"modelId":model}))?;
    // ACP does not report the remaining included pool or on-demand switch.
    let ask = Ask {
        title: format!("Use {model} for one turn?"),
        words: "Check that your plan includes this model and extra spending is off. Bloodline cannot check the remaining allowance.".into(),
        choices: [("yes", "I checked. Continue"), ("no", "Cancel")]
            .into_iter()
            .map(|(key, label)| Choice { key: key.into(), label: label.into(), danger: false })
            .collect(),
        ..Default::default()
    };
    turn.scope.confirm(&turn.ws, ask)?;
    turn.verify(None)?;
    turn.session(id)?;
    turn.data["model"] = json!(model);
    turn.input = format!("{}\n\n{}", turn.instructions, turn.input);
    agy::prompt(turn, w, rx, id)
}
