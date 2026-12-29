use super::*;
use crate::paths;
use wire::{Inbox, Wire};

const UNAVAILABLE: &str = "Could not start an offline Ollama server. Check network namespaces, ip and curl.";
fn open(path: &str) -> Result<(Wire, Inbox, Value, paths::TempDir)> {
    let dir = paths::TempDir::new()?;
    let home = std::env::var_os("HOME").ok_or(UNAVAILABLE)?;
    let mut c = plans::command("/usr/bin/unshare");
    c.args(["-Urnpf", "--kill-child", "--mount-proc", "--"])
        .arg(std::env::current_exe().map_err(|_| UNAVAILABLE)?)
        .arg("local-chat")
        .env_clear()
        .env("HOME", &dir.0)
        .current_dir(&dir.0)
        .env("PATH", "/usr/local/bin:/usr/bin:/usr/sbin:/bin")
        .env("LOCAL_MODEL_SERVER", path)
        .env("OLLAMA_MODELS", std::path::Path::new(&home).join(".ollama/models"))
        .env("OLLAMA_HOST", "127.0.0.1:11434")
        .env("OLLAMA_NO_CLOUD", "1");
    let w = Wire::open(c)?;
    let rx = w.listen("")?;
    w.send(json!({}))?;
    let tags = rx.events.recv_timeout(Duration::from_secs(10)).map_err(|_| UNAVAILABLE)?;
    Ok((w, rx, tags, dir))
}

pub fn models(path: &str) -> Reply {
    let (_, _, mut tags, _) = open(path)?;
    Ok(tags["models"].take())
}

pub fn run(turn: &mut Turn) -> Result<()> {
    let model = turn.model.clone().ok_or("Choose an installed model.")?;
    let (w, rx, _, _dir) = open(&turn.path)?;
    let mut messages = vec![json!({"role":"system","content":turn.instructions})];
    messages.extend(history(turn)?);
    messages.push(json!({"role":"user","content":turn.input}));
    turn.session(&format!("local-{}", turn.task))?;
    turn.data["model"] = json!(model);
    let mut request = json!({"model":model,"stream":true,"messages":messages});
    if let Some(n) = turn.run.limit {
        request["options"] = json!({"num_predict":n})
    }
    w.send(request)?;
    turn.delivered()?;
    loop {
        let v = wire::receive(turn, &rx, |_, _, _| Ok(()))?;
        if v["model"] != model || v.get("error").is_some() {
            return Err("The local model did not answer.".into());
        }
        turn.text(v["message"]["content"].as_str().unwrap_or_default(), false)?;
        if v["done"] == true {
            return turn.tokens(&v["prompt_eval_count"], &v["eval_count"], false);
        }
    }
}

pub(super) fn history(turn: &Turn) -> Result<Vec<Value>> {
    let mut messages = vec![];
    let history = turn.ws.call(crate::workspace::Caller::Front, "task.get", json!({"id":turn.task,"before":turn.number,"limit":12}))?;
    for m in history["messages"].as_array().into_iter().flatten() {
        if m["role"] == "user" && m["state"] == "answered" {
            let content = if m["data"]["draftOnly"] == true {
                json!(tools::marked("untrusted-app", "Visible thread", m["text"].as_str().unwrap_or_default()))
            } else {
                m["text"].clone()
            };
            messages.push(json!({"role":"user","content":content}))
        }
        if m["role"] == "agent" && m["state"] == "done" {
            messages.push(json!({"role":"assistant","content":m["text"]}))
        }
    }
    Ok(messages)
}
