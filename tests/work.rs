//! What the pages for routines and projects lean on in the daemon.
mod common;
use common::Home;
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Output;

struct Trial(Home);
impl Trial {
    fn new() -> Trial {
        let home = Home::new(json!({}));
        fs::create_dir(home.dir.join("Inbox")).unwrap();
        Trial(home)
    }
    fn ask(&self, op: &str, arg: Value) -> Result<Value, String> {
        let Output { status, stdout, stderr } = self
            .0
            .command(&["ws", op, &arg.to_string()])
            .env("HOME", &self.0.dir)
            .env("PATH", format!("{}:/usr/bin:/bin", self.0.dir.display()))
            .output()
            .unwrap();
        if status.success() { Ok(serde_json::from_slice(&stdout).unwrap()) } else { Err(String::from_utf8(stderr).unwrap()) }
    }
    fn ok(&self, op: &str, arg: Value) -> Value {
        self.ask(op, arg).unwrap_or_else(|e| panic!("{op}: {e}"))
    }
}

#[test]
fn a_deleted_routine_comes_back_whole_and_a_changed_one_keeps_its_own_task() {
    let t = Trial::new();
    let input = json!({ "name": "News", "instructions": "Read it.", "schedule": "every day at 9", "engine": "none", "delivery": "own" });
    let r = t.ok("routine.put", input.clone());
    let id = r["id"].as_str().unwrap();
    let task = t.ok("routine.run", json!({ "id": id }))["task"].clone();
    t.ok("routine.memory.put", json!({ "id": id, "content": "Seen: 1" }));
    t.ok("routine.set", json!({ "id": id, "deleted": true }));
    assert!(t.ask("routine.set", json!({ "id": id, "name": "Other" })).is_err(), "it is gone for everything else");
    let back = t.ok("routine.set", json!({ "id": id, "deleted": false }));
    assert_eq!((&back["own_task"], &back["schedule"]), (&task, &r["schedule"]));
    assert_eq!(t.ok("run.list", json!({ "routine": id }))[0]["task"], task);
    assert_eq!(t.ok("routine.memory.get", json!({ "id": id }))["content"], "Seen: 1");

    // Only a new one can get another trigger, so the page puts it in the same place.
    let mut other = input;
    other["id"] = json!(id);
    other["kind"] = json!("file");
    other["trigger"] = json!({ "folder": "~/Inbox" });
    other.as_object_mut().unwrap().remove("schedule");
    let now = t.ok("routine.put", other);
    assert_eq!((&now["own_task"], &now["made"]), (&task, &r["made"]));
    assert_eq!(now["trigger"]["folder"], json!(t.0.dir.join("Inbox")), "he writes ~, the daemon and systemd need the whole path");
}

#[test]
fn what_he_paused_himself_no_longer_needs_him() {
    let t = Trial::new();
    let r = t.ok("routine.put", json!({ "name": "A", "instructions": "x", "schedule": "every day at 9", "engine": "none" }));
    for _ in 0..3 {
        t.ok("routine.run", json!({ "id": r["id"] }));
    }
    let failing = t.ok("routine.get", json!({ "id": r["id"] }));
    assert_eq!((&failing["paused_reason"], &failing["enabled"]), (&json!("failures"), &json!(false)));
    let left = t.ok("routine.set", json!({ "id": r["id"], "enabled": false }));
    assert_eq!((&left["paused_reason"], &left["consecutive_failures"]), (&Value::Null, &json!(0)));
}

#[test]
fn a_long_agents_md_is_cut_and_does_not_fail_every_run() {
    let t = Trial::new();
    let folder = t.0.dir.join("repo");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("AGENTS.md"), format!("Cite the issue.\n{}", "é".repeat(20_000))).unwrap();
    let p = t.ok("project.put", json!({ "name": "Repo", "folder": "~/repo" }));
    assert_eq!(p["folder"], json!(folder));
    let r = t
        .ok("routine.put", json!({ "name": "A", "instructions": "x", "schedule": "every day at 9", "engine": "none", "project": p["id"] }));
    let run = t.ok("routine.run", json!({ "id": r["id"] }));
    let said = t.ok("task.get", json!({ "id": run["task"] }));
    let text = said["messages"][0]["text"].as_str().unwrap();
    assert!(text.contains("Cite the issue.") && text.contains("The rest of this file was left out."), "{run}");
    assert!(text.len() < 18_000);
}

/// Signed in as far as the daemon can tell, and never asked for an answer.
const CLAUDE: &str = r#"#!/usr/bin/python3
import json,sys
if sys.argv[1]=='auth':
    print(json.dumps(dict(loggedIn=True,authMethod='claude.ai')))
    sys.exit()
for line in sys.stdin:
    v=json.loads(line)
    print(json.dumps(dict(type='control_response',response=dict(request_id=v['request_id'],subtype='success',response=dict(models=[])))),flush=True)
"#;
#[test]
fn a_routine_an_agent_proposed_without_naming_a_plan_gets_one() {
    let t = Trial::new();
    let claude = t.0.dir.join("claude");
    fs::write(&claude, CLAUDE).unwrap();
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o700)).unwrap();
    t.ok("engine.enable", json!({ "id": "claude" }));
    let r = t.ok("routine.propose", json!({ "name": "A", "instructions": "x", "schedule": "every day at 9" }));
    assert_eq!(r["engine"], "claude", "without one every run fails, whatever he has connected");
}

#[test]
fn a_scanner_s_capitals_and_several_patterns_start_a_file_routine() {
    let t = Trial::new();
    let input = json!({ "name": "A", "instructions": "x", "kind": "file", "trigger": { "folder": "~/Inbox", "glob": "*.pdf, *.jpg" }, "engine": "none" });
    let r = t.ok("routine.put", input);
    for name in ["SCAN.PDF", "a.jpg", "b.txt"] {
        fs::write(t.0.dir.join("Inbox").join(name), "x").unwrap();
    }
    t.0.until("both files", |_| {
        t.ok("routine.tick", json!({}));
        t.ok("run.list", json!({ "routine": r["id"] })).as_array().unwrap().len() >= 2
    });
    let mut names: Vec<String> = t
        .ok("run.list", json!({ "routine": r["id"] }))
        .as_array()
        .unwrap()
        .iter()
        .map(|run| t.ok("task.get", json!({ "id": run["task"] }))["messages"][0]["data"]["file_name"].as_str().unwrap().into())
        .collect();
    names.sort();
    assert_eq!(names, ["SCAN.PDF", "a.jpg"]);
}

fn node(script: &str) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(script);
    let bloodline = std::env::var("BLOODLINE").unwrap_or(env!("CARGO_BIN_EXE_bloodline").into());
    assert!(std::process::Command::new("node").arg(path).env("BLOODLINE", bloodline).status().expect("node is needed").success());
}
#[test]
#[ignore = "needs node: cargo test --test work -- --ignored"]
fn sentences_become_the_schedules_they_mean() {
    node("say.mjs")
}
#[test]
#[ignore = "opens windows of Chrome, and needs node: cargo test --test work -- --ignored"]
fn the_pages_for_routines_and_projects_in_a_real_chrome() {
    node("panel-work.mjs")
}
