//! The existing LM Studio server, not a second copy of the user's models.
//! Ask lms which port it owns. Never take a URL or model path from a task.
use super::*;
use crate::paths;

fn loaded(path: &str) -> Result<(String, Vec<String>)> {
    let dir = paths::TempDir::new()?;
    let start = Instant::now();
    let out = paths::output(plans::command(path).current_dir(dir.0.as_path()).args(["server", "status", "--json", "--quiet"]), || {
        start.elapsed() > Duration::from_secs(5)
    })
    .map_err(|_| "Could not run lms.")?;
    let status: Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    let port = status["port"]
        .as_u64()
        .filter(|p| (1024..=65535).contains(p) && status["running"] == true && out.status.success())
        .ok_or("Start the local server with lms server start.")?;
    let url = format!("http://127.0.0.1:{port}/api/v1");
    let list = http::request(&format!("{url}/models"), None, None)?;
    let names = list["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["type"] == "llm")
        .flat_map(|m| m["loaded_instances"].as_array().into_iter().flatten())
        .filter_map(|m| m["id"].as_str())
        .filter(|s| !s.is_empty() && s.len() <= 256 && !s.contains("://"))
        .map(String::from)
        .collect();
    Ok((url, names))
}

pub fn models(path: &str) -> Reply {
    Ok(json!(loaded(path)?.1))
}

pub fn run(turn: &mut Turn) -> Result<()> {
    let model = turn.model.clone().ok_or("Choose a loaded model.")?;
    let (url, models) = loaded(&turn.path)?;
    if !models.contains(&model) {
        return Err("Load this model in LM Studio first.".into());
    }
    turn.verify(None)?;
    turn.session(&format!("studio-{}", turn.task))?;
    // Keep storage off on the local server. A new process can still follow
    // the conversation using the same short history as Ollama.
    if turn.previous.is_some() {
        let history = tools::marked("untrusted-history", "Previous messages", &json!(local::history(turn)?).to_string());
        turn.input = format!("{history}\n\n{}", turn.input);
    }
    let mut body =
        json!({"model":model,"store":false,"stream":false,"integrations":[],"system_prompt":turn.instructions,"input":turn.input});
    if let Some(n) = turn.run.limit {
        body["max_output_tokens"] = json!(n)
    }
    turn.data["model"] = json!(model);
    turn.delivered()?;
    let answer = http::request(&format!("{url}/chat"), Some(body), Some(turn))?;
    if answer["model_instance_id"] != model {
        return Err("LM Studio changed the model.".into());
    }
    let text: String = answer["output"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|o| o["type"] == "message")
        .filter_map(|o| o["content"].as_str())
        .collect();
    if text.is_empty() {
        return Err("LM Studio returned no text.".into());
    }
    turn.text(&text, true)?;
    turn.tokens(&answer["stats"]["input_tokens"], &answer["stats"]["total_output_tokens"], false)
}
