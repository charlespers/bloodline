use super::super::asks::{self, Ask, Choice, Kind};
use crate::workspace::{Caller, Fault, Reply, Workspace};
use serde_json::{Value, json};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::Relaxed},
    mpsc,
};
use std::time::{Duration, Instant};

pub(super) const INTERRUPTED: &str = "You interrupted it";

/// He may answer in the terminal, and Claude Code leaves our hook waiting then. What comes next says that the question is over: the tool
/// has run, or the turn has ended.
fn answered_there(ws: &Arc<Workspace>, source: &str, name: &str, tool: &str, input: &Value, helper: bool) {
    let ended = !helper && matches!(name, "Stop" | "UserPromptSubmit" | "Interrupt" | "SessionEnd");
    if !ended && !matches!(name, "PostToolUse" | "PostToolUseFailure") {
        return;
    }
    let part = ["command", "file_path", "path"].iter().find_map(|k| input[k].as_str());
    let Ok(Value::Array(open)) = ws.call(Caller::Front, "ask.list", json!({})) else { return };
    for q in open.iter().filter(|q| q["source"] == source && q["kind"] == "act") {
        let same = q["title"] == format!("Allow {tool} once?")
            && part.is_some_and(|part| {
                let quoted = Value::from(part).to_string();
                q["facts"].as_array().into_iter().flatten().any(|f| f[1] == part || f[1].as_str().is_some_and(|v| v.contains(&quoted)))
            });
        if (ended || same)
            && let Some(id) = q["id"].as_str()
        {
            let _ = asks::withdraw(ws, id, "Answered in the terminal.");
        }
    }
}

pub fn restart(ws: &Arc<Workspace>) {
    if let Ok(Value::Array(open)) = ws.call(Caller::Front, "ask.list", json!({})) {
        for q in open {
            if q["source"].as_str().is_some_and(|s| s.starts_with("claude:") || s.starts_with("codex:"))
                && let Some(id) = q["id"].as_str()
            {
                let _ = asks::withdraw(ws, id, "Answer in the terminal. The daemon restarted.");
            }
        }
    }
}

pub(super) fn choice(key: &str, label: &str, danger: bool) -> Choice {
    Choice { key: key.into(), label: label.into(), danger }
}
pub(super) fn questions(source: &str, input: &Value) -> Option<Vec<Ask>> {
    let mut batch = vec![];
    for q in input["questions"].as_array()? {
        let title = q["question"].as_str()?;
        if title.trim().is_empty() || batch.iter().any(|a: &Ask| a.title == title) {
            return None;
        }
        let mut ask = Ask { source: source.into(), title: title.into(), free: true, ..Ask::default() };
        if q["multiSelect"] == true {
            ask.words.push_str("For several choices, type their names separated by commas.\n");
        }
        for (i, opt) in q["options"].as_array()?.iter().enumerate() {
            let label = opt["label"].as_str()?;
            ask.choices.push(choice(&i.to_string(), label, false));
            if let Some(desc) = opt["description"].as_str() {
                ask.words.push_str(&format!("{label}: {desc}\n"));
            }
        }
        batch.push(ask);
    }
    (1..=4).contains(&batch.len()).then_some(batch)
}

// A mirror, not a second answer route. Codex does not accept answers
// through the hook and Claude may already be asking in its own UI.
fn summary(input: &Value, location: &str) -> String {
    let mut parts = Vec::new();
    for q in input["questions"].as_array().into_iter().flatten() {
        let Some(title) = q["question"].as_str() else { continue };
        let labels = q["options"].as_array().into_iter().flatten().filter_map(|o| o["label"].as_str()).collect::<Vec<_>>();
        parts.push(format!("{} {}", title, labels.join(" / ")));
    }
    let mut text = parts.join(" · ").split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() || crate::hooks::sensitive(&text) {
        return location.into();
    }
    if text.len() > 800 {
        text.truncate(text.floor_char_boundary(800));
        text.push('…');
    }
    format!("{text} · {location}")
}

pub fn event(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    let e = &arg["event"];
    let vendor = arg["vendor"].as_str().unwrap_or_default();
    let session = e["session_id"].as_str().unwrap_or_default();
    if caller != Caller::Front || !matches!(vendor, "claude" | "codex") || session.is_empty() || session.len() > 200 {
        return Err(Fault::new("arguments", "A hook needs its terminal session."));
    }
    let source = format!("{vendor}:{session}");
    let name = e["hook_event_name"].as_str().unwrap_or_default();
    let tool = e["tool_name"].as_str().unwrap_or_default();
    let input = &e["tool_input"];
    let folder = e["cwd"].as_str().filter(|s| s.len() < 1024).unwrap_or_default();
    if name == "Idle" {
        // It has rested since before, and only remembers where the agent was then.
        let at: String = ws.store.read().query_row("SELECT folder FROM agent WHERE id=?", [&source], |r| r.get(0))?;
        return super::page::event(ws, &source, &at, name, "");
    }
    answered_there(ws, &source, name, tool, input, !e["agent_id"].is_null());
    if name == "SessionEnd" {
        // One he opened and never wrote to leaves nothing behind.
        ws.change(|tx, changes| {
            if tx.execute("DELETE FROM agent WHERE id=? AND title=id", [&source])? == 1 {
                changes.add("threads", "thread", &source, Value::Null);
            }
            Ok(())
        })?;
        return Ok(Value::Null);
    }
    let message = |key: &str, fallback: &str| {
        let line = super::short(e[key].as_str().unwrap_or_default(), 180);
        if line.is_empty() { fallback.to_owned() } else { line }
    };
    let hook = arg["pid"].as_i64().and_then(|n| i32::try_from(n).ok()).filter(|n| *n > 1);
    let question = matches!(tool, "AskUserQuestion" | "request_user_input") && matches!(name, "PreToolUse" | "PermissionRequest");
    let window =
        if matches!(name, "PermissionRequest" | "Notification") || question { hook.and_then(super::act::window_title) } else { None };
    let location = format!("Answer in {}. {}", window.as_deref().filter(|t| !t.is_empty()).unwrap_or("the terminal"), folder);
    // Keep the text when Claude follows PreToolUse with a generic alert.
    if name == "Notification"
        && e["notification_type"] == "permission_prompt"
        && ws.store.read().query_row(
            "SELECT EXISTS(SELECT 1 FROM agent WHERE id=? AND state='asking' AND line LIKE '%Answer in %')",
            [&source],
            |r| r.get::<_, bool>(0),
        )?
    {
        return Ok(Value::Null);
    }
    // It says only that a minute has passed. What the agent said last stays, its question too. A permission he left there is over.
    if name == "Notification" && e["notification_type"] == "idle_prompt" {
        let sql = "SELECT EXISTS(SELECT 1 FROM agent WHERE id=? AND (state='done' OR step='?'))";
        if ws.store.read().query_row(sql, [&source], |r| r.get::<_, bool>(0))? {
            return Ok(Value::Null);
        }
    }
    let last = e["last_assistant_message"].as_str().unwrap_or_default().trim();
    let (state, line) = match name {
        "SessionStart" => ("idle", "Ready".into()),
        // Claude Code calls it a prompt too when it is woken. What he wrote with the page is what it works on.
        "UserPromptSubmit" if e["prompt"].as_str().is_some_and(|p| p.starts_with("<task-notification>")) => {
            ("working", super::page::words(ws, &source).unwrap_or_else(|| "Went on by itself".into()))
        }
        "UserPromptSubmit" => ("working", message("prompt", "Started work")),
        "Stop" if last.ends_with('?') && !crate::hooks::sensitive(last) => {
            ("asking", format!("{} · {location}", last.split_whitespace().collect::<Vec<_>>().join(" ")))
        }
        "Stop" => ("done", message("last_assistant_message", "Finished")),
        "Interrupt" => ("idle", INTERRUPTED.into()),
        "Notification" => (
            match e["notification_type"].as_str() {
                Some("permission_prompt") => "asking",
                Some("idle_prompt") => "idle",
                _ => "working",
            },
            if e["notification_type"] == "permission_prompt" { location.clone() } else { message("message", "Check the terminal") },
        ),
        "PreToolUse" | "PermissionRequest" | "PostToolUse" | "PostToolUseFailure" => {
            let detail = ["description", "file_path", "path", "command"].iter().find_map(|k| input[k].as_str()).unwrap_or_default();
            ("working", format!("{tool} {}", super::short(detail, 140)))
        }
        _ => return Ok(Value::Null),
    };
    let title = if name == "UserPromptSubmit" { line.as_str() } else { "" };
    let repeat = match name {
        "PostToolUse" | "PostToolUseFailure" => arg["repeat"].as_str(),
        "PreToolUse" | "PermissionRequest" | "Notification" => None,
        "Stop" if state == "asking" => Some("?"),
        _ => Some(""),
    };
    super::update(ws, &source, title, folder, state, &line, repeat)?;
    super::act::seen(ws, &source, vendor, hook);
    if matches!(name, "UserPromptSubmit" | "PostToolUse" | "Stop") {
        // A Codex subagent can share the session id of its parent. Only a
        // new user prompt unambiguously belongs to the chosen conversation.
        if !e["agent_id"].is_null() || (vendor == "codex" && name == "PostToolUse") {
            return Ok(Value::Null);
        }
        return super::page::event(ws, &source, folder, name, e["last_assistant_message"].as_str().unwrap_or_default());
    }
    // PermissionRequest runs alongside Claude's own permission prompt.
    // PreToolUse runs *before* its question UI and would hide it for 55 s.
    let terminal_question = vendor == "claude" && name == "PreToolUse" && tool == "AskUserQuestion" && arg["interactive"] == true;
    let fallback = if question { summary(input, &location) } else { location };
    let terminal_only =
        move |ws: &Workspace| terminal_question && !ws.hub.watched("terminal") && super::super::desk::quiet() != Some("away");
    let batch = match name {
        "PermissionRequest" if !question && !matches!(tool, "" | "ExitPlanMode") && !input.is_null() => {
            let details = input.to_string();
            if details.len() > 16000 {
                return Ok(Value::Null);
            }
            let mut facts = vec![("Folder".into(), folder.into())];
            if let Some(window) = window {
                facts.push(("Terminal".into(), window))
            }
            if tool == "Bash"
                && input.as_object().is_some_and(|o| o.keys().all(|k| k == "command" || k == "description"))
                && let Some(cmd) = input["command"].as_str()
            {
                facts.push(("Command".into(), cmd.into()))
            } else {
                facts.push(("Input".into(), details))
            }
            vec![Ask {
                kind: Kind::Act,
                source: source.clone(),
                title: format!("Allow {tool} once?"),
                facts,
                choices: vec![choice("yes", "Allow once", true), choice("no", "Deny", false)],
                ..Ask::default()
            }]
        }
        "PreToolUse" if tool == "AskUserQuestion" && vendor == "claude" => questions(&source, input).unwrap_or_default(),
        _ => vec![],
    };
    if question && (terminal_only(ws) || batch.is_empty() || hook.is_none()) {
        super::update(ws, &source, "", folder, "asking", &fallback, None)?;
        return Ok(Value::Null);
    }
    if batch.is_empty() {
        return Ok(Value::Null);
    }
    let pid = hook.ok_or("Missing hook process.")?;
    let limit = Instant::now() + crate::hooks::wait(vendor, name);
    let _hold = ws.hold("terminal question");
    let gone = Arc::new(AtomicBool::new(false));
    #[cfg(target_os = "linux")]
    let ended = gone.clone();
    let (_open, closed) = mpsc::channel::<()>();
    let live = ws.clone();
    std::thread::spawn(move || {
        // Permission dialogs can close in the terminal first. On Linux
        // sleep until the hook exits, including before its parent reaps it.
        #[cfg(target_os = "linux")]
        if !terminal_question {
            let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) } as i32;
            if fd >= 0 {
                let mut event = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
                let ms = limit.saturating_duration_since(Instant::now()).as_millis() as i32;
                let ready = unsafe { libc::poll(&mut event, 1, ms) };
                unsafe { libc::close(fd) };
                if ready >= 0 {
                    ended.store(true, Relaxed);
                    asks::moved();
                    return;
                }
            }
        }
        while closed.recv_timeout(Duration::from_millis(500)) == Err(mpsc::RecvTimeoutError::Timeout) {
            if terminal_only(&live) || Instant::now() >= limit || unsafe { libc::kill(pid, 0) } != 0 {
                asks::moved();
                break;
            }
        }
    });
    let ended = || gone.load(Relaxed) || Instant::now() >= limit || unsafe { libc::kill(pid, 0) } != 0;
    let over = || ended() || terminal_only(ws);
    let mut ids = Vec::new();
    let mut collect = || -> Reply {
        for ask in &batch {
            ids.push(asks::open(ws, ask.clone())?);
        }

        let mut answers = json!({});
        for (ask, id) in batch.iter().zip(&ids) {
            let Some(answer) = asks::wait(ws, id, over).filter(|_| !ended()) else { return Ok(Value::Null) };
            if ask.kind == Kind::Act {
                let behavior = match answer.choice.as_str() {
                    "yes" => "allow",
                    "no" => "deny",
                    _ => return Ok(Value::Null),
                };
                return Ok(json!({"hookSpecificOutput":{"hookEventName":name,"decision":{"behavior":behavior}}}));
            }
            let label = ask.choices.iter().find(|c| c.key == answer.choice).map(|c| c.label.clone());
            let Some(text) = answer.text.or(label) else { return Ok(Value::Null) };
            answers[&ask.title] = text.into();
        }
        let mut updated = input.clone();
        updated["answers"] = answers;
        Ok(json!({"hookSpecificOutput":{"hookEventName":name,"permissionDecision":"allow","updatedInput":updated}}))
    };
    let reply = collect();
    if !matches!(&reply, Ok(Value::Object(_))) {
        for id in ids {
            let _ = asks::withdraw(ws, &id, "Answer in the terminal.");
        }
        if question || Instant::now() >= limit {
            super::update(ws, &source, "", folder, "asking", &fallback, None)?;
        }
    }

    reply
}
