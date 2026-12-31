mod common;

use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::time::{Duration, Instant};

#[test]
fn a_task_can_start_another_turn_during_an_update() {
    let h = common::Home::new(json!({"idleMinutes":0.04}));
    let dir = h.dir.join(".local/bin");
    fs::create_dir_all(&dir).unwrap();
    let bin = dir.join("bloodline");
    fs::copy(h.command(&[]).get_program(), &bin).unwrap();
    let previous = dir.join(".bloodline.previous");
    fs::copy(&bin, &previous).unwrap();
    let run = |args: &[&str]| {
        Command::new(&bin)
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", dir.display()))
            .env("HOME", &h.dir)
            .env("BLOODLINE_HOME", &h.dir)
            .args(args)
            .output()
            .unwrap()
    };
    let ws = |op: &str, arg: Value| -> Value {
        let out = run(&["ws", op, &arg.to_string()]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        serde_json::from_slice(&out.stdout).unwrap()
    };
    // A local plan waiting for the test's go-ahead.
    let fake = dir.join("claude");
    fs::write(
        &fake,
        r#"#!/usr/bin/python3
import json,sys,time,pathlib
if sys.argv[1]=='auth':
    print('{"loggedIn":true,"authMethod":"claude.ai","email":"test@example.test"}')
    sys.exit()
def send(**v): print(json.dumps(v),flush=True)
for line in sys.stdin:
    v=json.loads(line)
    if v['type']=='control_request':
        send(type='control_response',response=dict(request_id=v['request_id'],subtype='success',response=dict(models=[])))
    elif v['type']=='user':
        send(type='system',subtype='init',session_id='test',model='sonnet')
        send(type='user',isReplay=True,message=v['message'],uuid=v['uuid'])
        while not (pathlib.Path.home()/'go').exists(): time.sleep(.02)
        send(type='result',subtype='success',is_error=False,session_id='test',result='Finished')
"#,
    )
    .unwrap();
    fs::set_permissions(fake, fs::Permissions::from_mode(0o700)).unwrap();
    ws("engine.enable", json!({"id":"claude"}));
    let first = ws("task.new", json!({"engine":"claude","text":"First"}));
    let pid = h.status()["pid"].clone();
    fs::create_dir_all(h.dir.join("asks")).unwrap();
    let picture = h.dir.join("asks/card.png");
    fs::write(&picture, b"held").unwrap();
    assert!(run(&["daemon"]).status.success());
    assert!(picture.exists(), "a rival launcher must not remove live question pictures");

    fs::copy(&bin, dir.join("next")).unwrap();
    fs::rename(dir.join("next"), &bin).unwrap();
    let other = ws("task.new", json!({"engine":"claude","text":"Second"}));
    assert!(!run(&["rollback"]).status.success());
    assert!(previous.exists());
    assert_eq!(h.status()["pid"], pid);
    fs::write(h.dir.join("go"), "").unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let tasks = ws("task.list", json!({}));
        assert!(Instant::now() < end, "{tasks}");
        if tasks.as_array().unwrap().iter().all(|t| t["state"] == "done") {
            break;
        }
        common::pause(50);
    }
    assert!(!run(&["rollback", "--help"]).status.success());
    assert!(run(&["rollback"]).status.success());
    for task in [first, other] {
        let got = ws("task.get", json!({"id":task["id"]}));
        assert_eq!(got["messages"].as_array().unwrap().len(), 2);
        assert_eq!(got["messages"][1]["text"], "Finished");
    }
    assert_ne!(h.status()["pid"], pid);
    assert!(!previous.exists());
}
