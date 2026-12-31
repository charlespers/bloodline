use super::super::asks::{self, Ask};
use crate::workspace::hub::Line;
use crate::workspace::{Caller, Fault, Reply, Workspace, args};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader},
    os::unix::net::UnixStream,
    sync::Arc,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Question {
    text: String,
    #[serde(default)]
    choices: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Batch {
    source: String,
    text: Option<String>,
    choices: Option<Vec<String>>,
    #[serde(default)]
    questions: Vec<Question>,
}

pub fn ask(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    let Batch { source, text, choices, mut questions } = args(arg)?;
    if !source.starts_with("thread:") || source.len() > 300 {
        return Err("Give a thread.".into());
    }
    if questions.is_empty() {
        questions.push(Question { text: text.ok_or("Give a question.")?, choices: choices.unwrap_or_default() });
    } else if text.is_some() || choices.is_some() {
        return Err("Give one question or a list, not both.".into());
    }
    if questions.len() > 6
        || questions.iter().any(|q| {
            q.text.trim().is_empty()
                || q.text.len() > 500
                || q.choices.len() > 10
                || q.choices.iter().any(|s| s.trim().is_empty() || s.len() > 100 || s.contains(['\n', '\r']))
        })
    {
        return Err("Give up to six short questions with up to ten short choices each.".into());
    }
    let mut card = Ask { source: source.clone(), free: true, ..Ask::default() };
    if questions.len() == 1 {
        let q = questions.remove(0);
        card.title = q.text;
        card.choices = q.choices.iter().enumerate().map(|(i, s)| super::terminal::choice(&i.to_string(), s, false)).collect();
    } else {
        card.title = format!("{} questions before work starts", questions.len());
        for (i, q) in questions.iter().enumerate() {
            card.words.push_str(&format!("{}. {}\n{}\n", i + 1, q.text, q.choices.join(" / ")));
        }
    }
    let id = asks::open(ws, card)?;
    // A standalone MCP client may have no terminal hook. Do not duplicate a known session.
    let known =
        ws.store
            .read()
            .query_row("SELECT EXISTS(SELECT 1 FROM agent WHERE substr(id,instr(id,':')+1)=?)", [&source[7..]], |r| r.get::<_, bool>(0))?;
    if !known {
        super::update(ws, &source, "", "", "idle", "Asked a question", None)?;
    }
    Ok(json!({"id":id,"state":"open"}))
}
pub fn check(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    let q = ws.call(Caller::Agent, "ask.get", json!({"id":arg["id"]}))?;
    if q["kind"] != "question" || q["source"] != arg["source"] || !q["source"].as_str().is_some_and(|s| s.starts_with("thread:")) {
        return Err(Fault::missing("question"));
    }
    let label = q["choices"].as_array().and_then(|a| a.iter().find(|c| c["key"] == q["choice"])).map(|c| &c["label"]);
    Ok(json!({"id":q["id"],"state":q["state"],"choice":q["choice"],"label":label,"text":q["text"]}))
}

// Questions can close in any order, in another front end and even after the
// agent disconnects. Follow the committed changes, not just wait() returns.
pub fn watch(ws: &Arc<Workspace>) {
    let Ok((to, from)) = UnixStream::pair() else { return };
    let line = Line::new(to);
    ws.hub.watch(&line, vec!["asks".into()]);
    let ws = ws.clone();
    std::thread::spawn(move || {
        for event in BufReader::new(from).lines().map_while(Result::ok) {
            let Ok(event) = serde_json::from_str::<Value>(&event) else { continue };
            let Some(id) = event["id"].as_str() else { continue };
            let _ = ws.change(|tx, changes| {
                let source: String = tx.query_row("SELECT source FROM ask WHERE id=?", [id], |r| r.get(0))?;
                let mut q = tx.prepare("SELECT id FROM agent WHERE id=?1 OR ('thread:'||substr(id,instr(id,':')+1))=?1")?;
                for id in q.query_map([source], |r| r.get::<_, String>(0))? {
                    super::tell(tx, changes, &id?)?;
                }
                Ok(())
            });
        }
        ws.hub.forget(&line);
        if ws.daemon().is_ok_and(|daemon| !daemon.leaving()) {
            watch(&ws);
        }
    });
}
