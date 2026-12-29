//! What he is told outside the panel: a notification that says what it is about and goes when it is answered, and a terminal's question.
mod common;
use common::Home;
use serde_json::{Value, json};
use std::io::Write;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};
use std::{fs, os::unix::fs::PermissionsExt};

fn ws(h: &Home, op: &str, arg: Value) -> Value {
    serde_json::from_slice(&h.command(&["ws", op, &arg.to_string()]).output().unwrap().stdout).unwrap_or_default()
}
fn until(what: &str, mut f: impl FnMut() -> bool) {
    let start = Instant::now();
    while !f() {
        assert!(start.elapsed() < Duration::from_secs(12), "never: {what}");
        std::thread::sleep(Duration::from_millis(40));
    }
}
fn hook(h: &Home, more: Value, interactive: bool) -> Child {
    let mut event = json!({"session_id":"demo","cwd":"/home/x/shop"});
    event.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    if interactive {
        let arg = json!({"vendor":"claude","event":event,"interactive":true,"pid":std::process::id()});
        return h.command(&["ws", "thread.hook", &arg.to_string()]).stdout(Stdio::null()).spawn().unwrap();
    }
    let mut child = h.command(&["hook", "claude"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(event.to_string().as_bytes()).unwrap();
    child
}
#[test]
fn a_notification_names_the_command_and_is_taken_back_once_it_is_answered() {
    let h = Home::new(json!({}));
    for (name, text) in [
        ("notify-send", "echo \"$*\" >> \"$BLOODLINE_HOME/notices\"\necho 17; exec sleep 20"),
        ("busctl", "echo \"$*\" >> \"$BLOODLINE_HOME/back\""),
    ] {
        fs::write(h.dir.join(name), format!("#!/bin/sh\n{text}\n")).unwrap();
        fs::set_permissions(h.dir.join(name), fs::Permissions::from_mode(0o755)).unwrap();
    }
    let path = format!("{}:{}", h.dir.display(), std::env::var("PATH").unwrap());
    h.command(&["ws", "ask.list"]).env("PATH", path).output().unwrap();
    let mut asks =
        hook(&h, json!({"hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"git push origin main"}}), false);
    let read = |name: &str| fs::read_to_string(h.dir.join(name)).unwrap_or_default();
    until("the notification", || read("notices").contains("Run git push origin main"));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(read("back"), "");
    let q = ws(&h, "ask.list", json!({}))[0].take();
    ws(&h, "ask.answer", json!({"id":q["id"],"hash":q["hash"],"choice":"no"}));
    until("it is gone", || read("back").contains("CloseNotification u 17"));
    asks.wait().unwrap();
}
#[test]
fn a_question_in_a_terminal_is_there_in_its_own_words() {
    let h = Home::new(json!({}));
    hook(&h, json!({"hook_event_name":"UserPromptSubmit","prompt":"Fix total()"}), true).wait().unwrap();
    let input =
        json!({"questions":[{"question":"Should total() use Decimal or float?","options":[{"label":"Decimal"},{"label":"float"}]}]});
    hook(&h, json!({"hook_event_name":"PreToolUse","tool_name":"AskUserQuestion","tool_input":input}), true).wait().unwrap();
    let t = ws(&h, "thread.list", json!({}))[0].take();
    assert_eq!((t["state"].as_str(), t["title"].as_str()), (Some("asking"), Some("Fix total()")), "{t}");
    assert!(t["line"].as_str().unwrap().starts_with("Should total() use Decimal or float? Decimal / float · Answer in "), "{t}");
}
