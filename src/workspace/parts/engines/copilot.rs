//! Only a user-started developer task. ACP accepts BYOK sessions too;
//! remove provider overrides before even probing for the seat.
use super::*;
use crate::paths;
use wire::{Inbox, Wire};

fn open(path: &str, folder: &std::path::Path) -> Result<(Wire, Inbox, Value)> {
    let dir = paths::TempDir::new()?;
    let mut c = plans::command(path);
    c.current_dir(folder)
        .env("COPILOT_AUTO_UPDATE", "false")
        .env("COPILOT_PLUGIN_DIR_ONLY", "true")
        .env("COPILOT_PROVIDERS_CONFIG", dir.0.join("no-providers.json"))
        .args([
            "--acp",
            "--stdio",
            "--no-auto-update",
            "--disable-client-telemetry",
            "--disable-builtin-mcps",
            "--no-custom-instructions",
            "--available-tools=view,grep,glob",
        ]);
    let w = Wire::open(c)?;
    let rx = w.listen("")?;
    let init =
        w.acp("initialize", json!({"protocolVersion":1,"clientCapabilities":{"_meta":{"github.com/copilot":{"interactive":true}}}}))?;
    if init["protocolVersion"] != 1 || init["agentInfo"]["name"] != "Copilot" {
        return Err("Update GitHub Copilot CLI.".into());
    }
    let mut session = w
        .acp("session/new", json!({"cwd":folder,"mcpServers":[]}))
        .map_err(|_| "Sign in with copilot login and check your seat policy.")?;
    let models = session["models"]["availableModels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["modelId"].as_str())
        .filter(|m| {
            m.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b))
                && (*m == "auto" || ["gpt-", "claude-", "gemini-"].iter().any(|p| m.starts_with(p)))
        })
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
    if turn.scope.access(&turn.ws) != "full" || turn.previous.is_some() {
        return Err("Start a new full-access project task for Copilot.".into());
    }
    let folder: String = turn
        .ws
        .store
        .read()
        .query_row(
            "SELECT p.folder FROM task t JOIN project p ON t.project=p.id WHERE t.id=? AND t.source='user' AND t.access='full'",
            [&turn.task],
            |r| r.get(0),
        )
        .map_err(|_| "Choose a project folder for Copilot.")?;
    let (w, rx, s) = open(&turn.path, folder.as_ref())?;
    turn.verify(None)?;
    let model = turn.model.as_deref().unwrap_or("auto").to_owned();
    if !s["choices"].as_array().unwrap().iter().any(|m| m == model.as_str()) {
        return Err("Choose an available Copilot model.".into());
    }
    let id = s["sessionId"].as_str().ok_or(wire::LOST)?;
    w.acp("session/set_model", json!({"sessionId":id,"modelId":model}))?;
    turn.session(id)?;
    turn.data["model"] = json!(model);
    turn.input = format!("{}\n\n{}", turn.instructions, turn.input);
    agy::prompt(turn, w, rx, id)
}
