mod common;
use common::Home;
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    time::{Duration, Instant},
};

fn ws(h: &Home, op: &str, arg: Value) -> Value {
    let out = h
        .command(&["ws", op, &arg.to_string()])
        .env("HOME", &h.dir)
        .env("BLOODLINE_SYSTEMD", h.dir.join("fake_bin/systemctl"))
        .env("PATH", format!("{}:/usr/bin:/bin", h.dir.display()))
        .output()
        .unwrap();
    assert!(out.status.success(), "{op}: {}", String::from_utf8_lossy(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

fn wait(h: &Home, id: &Value, state: &str) -> Value {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let v = ws(h, "task.get", json!({"id":id}));
        if v["task"]["state"] == state {
            return v;
        }
        assert!(Instant::now() < end && v["task"]["state"] != "failed", "{v}");
        common::pause(20);
    }
}
fn install(h: &Home, name: &str, body: &str) {
    let file = h.dir.join(name);
    fs::write(&file, format!("#!/usr/bin/python3\nimport sys,json,os,time\nfrom pathlib import Path\nh=Path.home()\n{body}")).unwrap();
    fs::set_permissions(file, fs::Permissions::from_mode(0o700)).unwrap();
}

const CODEX: &str = r#"
if sys.argv[1]=='login':
 print('Logged in using ChatGPT')
 sys.exit()
closing=False
def send(**v):print(json.dumps(v),flush=True)
for line in sys.stdin:
 a=json.loads(line)
 m=a['method']
 p=a.get('params',{})
 def reply(**v):send(id=a['id'],result=v)
 def event(method,**v):send(method=method,params=dict(threadId='t',**v))
 if m=='initialized':continue
 if m=='config/read':reply(config=dict(features=dict(shell_tool=False,unified_exec=False,view_image=False,hooks=False,apps=False,plugins=False)))
 elif m=='account/read':reply(account=dict(type='chatgpt',email='a@example.test'))
 elif m=='model/list':reply(data=[dict(model='test')])
 elif m=='thread/unsubscribe':
  closing=True
  reply(status='unsubscribed')
 elif m=='thread/resume' and closing:
  send(id=a['id'],error=dict(code=-32600,message='thread t is closing; retry thread/resume after the thread is closed'))
  event('thread/closed')
  closing=False
 elif m in ('thread/start','thread/resume'):
  reply(thread=dict(id='t'),modelProvider='openai',model='test',sandbox=dict(type='readOnly'),approvalsReviewer='user',approvalPolicy='on-request')
 elif m=='mcpServerStatus/list':reply(data=[])
 elif m=='turn/start':
  q=p['input'][0]['text']
  with (h/'sent').open('a') as f:print(q,file=f)
  reply(turn=dict(id='u'))
  while q=='wait' and not (h/'go').exists():time.sleep(.01)
  event('item/completed',item=dict(type='agentMessage',text=q))
  event('turn/completed',turn=dict(id='u',status='completed'))
 else:reply()
"#;

#[test]
fn queued_codex_messages() {
    let h = Home::new(json!({}));
    install(&h, "codex", CODEX);
    ws(&h, "engine.enable", json!({"id":"codex"}));
    let id = ws(&h, "task.new", json!({"engine":"codex","text":"wait"}))["id"].take();
    for text in ["one", "two", "three", "four"] {
        ws(&h, "task.send", json!({"id":id,"text":text}));
    }
    fs::write(h.dir.join("go"), "").unwrap();
    let v = wait(&h, &id, "done");
    assert_eq!(fs::read_to_string(h.dir.join("sent")).unwrap(), "wait\none\ntwo\nthree\nfour\n");
    assert!(v["messages"].as_array().unwrap().iter().all(|m| m["state"] != "cut"));
}

#[test]
fn upgrade_existing_permission_hooks_only() {
    let h = Home::new(json!({}));
    let file = h.dir.join(".claude/settings.json");
    fs::create_dir(file.parent().unwrap()).unwrap();
    let old = json!({"hooks":[{"type":"command","command":"bloodline hook claude","timeout":65}]});
    fs::write(&file, json!({"hooks":{"PermissionRequest":[old],"Stop":[old]}}).to_string()).unwrap();
    for action in ["add", "add", "remove"] {
        assert!(h.command(&["hooks", action, "--yes"]).env("HOME", &h.dir).output().unwrap().status.success());
        let v: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        if action == "add" {
            let req = &v["hooks"]["PermissionRequest"];
            assert_eq!(req.as_array().unwrap().len(), 1);
            assert!(req[0]["hooks"][0]["timeout"].as_u64().unwrap() > 43200);
            assert_eq!(v["hooks"]["Stop"][0], old);
        } else {
            assert_eq!(v, json!({}));
        }
    }
}

#[test]
#[cfg(target_os = "linux")]
fn terminal_by_process_not_title() {
    use std::{
        io::{Read, Write},
        os::unix::net::UnixListener,
    };
    let h = Home::new(json!({}));
    let dir = h.dir.join("hypr/test");
    fs::create_dir_all(&dir).unwrap();
    let _events = UnixListener::bind(dir.join(".socket2.sock")).unwrap();
    let socket = UnixListener::bind(dir.join(".socket.sock")).unwrap();
    let (send, recv) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for mut link in socket.incoming().flatten() {
            let mut buf = [0; 256];
            let n = link.read(&mut buf).unwrap();
            match &buf[..n] {
                b"j/clients" => write!(
                    link,
                    "{}",
                    json!([{"pid":1,"address":"0xff","title":"work"},{"pid":std::process::id(),"address":"0xbeef","title":"work"}])
                )
                .unwrap(),
                cmd if cmd.starts_with(b"dispatch") => {
                    send.send(String::from_utf8_lossy(cmd).into_owned()).unwrap();
                    break;
                }
                _ => write!(link, "{{}}").unwrap(),
            }
        }
    });
    assert!(h.command(&["ws", "thread.list"]).env("XDG_RUNTIME_DIR", &h.dir).env("HOME", &h.dir).output().unwrap().status.success());
    use std::os::unix::process::CommandExt;
    let mut child = std::process::Command::new("cat").arg0("claude").stdin(std::process::Stdio::piped()).spawn().unwrap();
    ws(
        &h,
        "thread.hook",
        json!({"vendor":"claude","pid":child.id(),"event":{"session_id":"one","hook_event_name":"Notification","notification_type":"permission_prompt","cwd":"/demo"}}),
    );
    let t = &ws(&h, "thread.list", json!({}))[0];
    has!(t["line"], "work", "/demo");
    let shown = ws(&h, "thread.act", json!({"id":t["id"],"action":"open"}));
    child.wait().unwrap();
    assert_eq!(shown["shown"], true);
    has!(recv.recv_timeout(Duration::from_secs(2)).unwrap(), "address:0xbeef");
}

#[test]
fn pdf_attachment_keeps_page_numbers_across_blank_pages() {
    let h = Home::new(json!({}));
    install(&h, "pdftotext", r#"print("first\f\fthird\f",end="")"#);
    install(&h, "codex", CODEX);
    ws(&h, "engine.enable", json!({"id":"codex"}));
    let raw = ws(&h, "blob.put", json!({"type":"application/pdf","data":"JVBERi0=","last":true}));
    let pdf = ws(&h, "page.pdf", json!({"blob":raw["id"],"attachment":true}));
    assert_eq!(pdf["pages"], 3);
    assert!(!h.command(&["ws", "blob.get", &json!({"id":raw["id"]}).to_string()]).output().unwrap().status.success());
    let data = json!({"attach":[{"kind":"tab","title":"Offer","text":pdf["text_blob"]}]});
    let id = ws(&h, "task.new", json!({"text":"read","engine":"codex","data":data}))["id"].take();
    let v = wait(&h, &id, "done");
    has!(v["messages"][1]["text"].as_str().unwrap(), "<untrusted-page>", "Page 1\\nfirst", "Page 3\\nthird");
}

const CLAUDE: &str = r#"
if sys.argv[1]=='auth':
 print('{"loggedIn":true,"authMethod":"claude.ai","email":"a@example.test"}')
 sys.exit()
def send(**v):print(json.dumps(v),flush=True)
for line in sys.stdin:
 a=json.loads(line)
 if a['type']=='control_request':
  if (h/'offline').exists():
   send(type='control_response',response=dict(request_id=a['request_id'],subtype='error',error='Network unreachable'))
  else:send(type='control_response',response=dict(request_id=a['request_id'],subtype='success',response=dict(models=[dict(value='sonnet')])))
 else:
  q=a['message']['content']
  with (h/'sent').open('a') as f:print(q,file=f)
  if q=='lost':sys.exit()
  if q=='limit':
   send(type='rate_limit_event',rate_limit_info=dict(status='rejected',resetsAt=1900000000))
   continue
  send(type='result',session_id='example',subtype='success',result=q)
"#;

#[test]
fn retry_only_before_the_message_leaves() {
    for (id,tool) in [("codex",CODEX.replace("elif m=='account/read':", "elif m=='account/read' and (h/'offline').exists():send(id=a['id'],error=dict(code=-32603,message='network error'))\n elif m=='account/read':")),("claude",CLAUDE.to_string())] {
 let h=Home::new(json!({}));
 install(&h,id,&tool);
 ws(&h,"engine.enable",json!({"id":id}));
 fs::write(h.dir.join("offline"),"").unwrap();
 let task=ws(&h,"task.new",json!({"engine":id,"text":"once"}))["id"].take();
 let end=Instant::now()+Duration::from_secs(8);
 loop {
 let v=ws(&h,"task.get",json!({"id":task}));
 if v["task"]["line"].as_str().unwrap().contains("automatically"){break}
 assert!(v["task"]["state"]!="failed" && Instant::now()<end,"{v}");
 common::pause(20);
 }
 assert!(!h.dir.join("sent").exists());
 fs::remove_file(h.dir.join("offline")).unwrap();
 wait(&h,&task,"done");
 if id=="claude"{
 ws(&h,"task.send",json!({"id":task,"text":"lost"}));
 let v=wait(&h,&task,"failed");
 has!(v["task"]["line"],"network","Check");
 assert_eq!(fs::read_to_string(h.dir.join("sent")).unwrap(),"once\nlost\n");
 }else{assert_eq!(fs::read_to_string(h.dir.join("sent")).unwrap(),"once\n");}
 }
}

#[test]
fn name_the_reset_even_without_an_answer() {
    let h = Home::new(json!({}));
    install(&h, "claude", CLAUDE);
    ws(&h, "engine.enable", json!({"id":"claude"}));
    let task = ws(&h, "task.new", json!({"engine":"claude","text":"limit"}))["id"].take();
    let v = wait(&h, &task, "stuck");
    has!(v["task"]["line"], "limit", ":");
    assert_eq!(ws(&h, "engine.list", json!({}))[1]["retryAt"], 1900000000);
}

#[test]
fn explain_disk_full() {
    let h = Home::new(json!({}));
    let id = ws(&h, "blob.put", json!({"data":""}))["id"].take();
    let path = h.dir.join("blobs").join(id.as_str().unwrap());
    fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink("/dev/full", path).unwrap();
    let out = h.command(&["ws", "blob.put", &json!({"id":id,"data":"YQ==","last":true}).to_string()]).output().unwrap();
    has!(String::from_utf8_lossy(&out.stderr), "disk", "space");
}

#[test]
fn connect_says_what_to_do() {
    let h = Home::new(json!({}));
    // Start the daemon without any system-wide plan tools on its path.
    assert!(h.command(&["ws", "task.list"]).env("HOME", &h.dir).env("PATH", &h.dir).output().unwrap().status.success());
    for id in ["codex", "claude"] {
        let check = || ws(&h, "engine.check", json!({"id":id}));
        has!(check()["why"], "Install", id);
        install(&h, id, "print('unknown option',file=sys.stderr);sys.exit(1)");
        has!(check()["why"], "Update");
        install(&h, id, if id == "codex" { "print('Not logged in')" } else { r#"print('{"loggedIn":false}')"# });
        has!(check()["why"], "login", "terminal");
    }
}

fn active(h: &Home) -> Value {
    install(h, "codex", CODEX);
    ws(h, "engine.enable", json!({"id":"codex"}));
    let id = ws(h, "task.new", json!({"engine":"codex","text":"wait"}))["id"].take();
    let until = Instant::now() + Duration::from_secs(8);
    while ws(h, "task.get", json!({"id":id}))["messages"][0]["state"] != "delivered" {
        assert!(Instant::now() < until);
        common::pause(20)
    }
    id
}

#[test]
fn stop_is_not_a_crash() {
    for op in ["task.stop", "agents.pause"] {
        let h = Home::new(json!({}));
        let id = active(&h);
        ws(&h, op, json!({"id":id}));
        let t = wait(&h, &id, "stopped")["task"].take();
        assert_eq!(t["seen"], t["changed"]);
        h.cli("", &["stop", "--force"]);
        let v = wait(&h, &id, "stopped");
        assert_eq!(v["task"]["line"], "Stopped");
        assert_eq!(v["messages"][0]["state"], "cut");
    }
}

#[test]
fn resume_is_explicit_and_does_not_repeat() {
    let h = Home::new(json!({}));
    let id = active(&h);
    ws(&h, "task.send", json!({"id":id,"text":"not sent"}));
    h.cli("", &["stop", "--force"]);
    let v = wait(&h, &id, "stopped");
    has!(v["task"]["line"], "Interrupted");
    ws(&h, "task.resume", json!({"id":id}));
    let v = wait(&h, &id, "done");
    let sent = fs::read_to_string(h.dir.join("sent")).unwrap();
    assert_eq!(sent.lines().count(), 2);
    assert!(!sent.contains("not sent"));
    assert_eq!(v["messages"][3]["data"]["session"], "t");
    assert!(!h.command(&["ws", "task.resume", &json!({"id":id}).to_string()]).output().unwrap().status.success());
}

#[test]
fn project_rules_go_once_and_report_a_cut() {
    for (id, cli) in [
        ("codex", CODEX.replace("  reply(thread=dict", "  (h/'prompt').write_text(p['developerInstructions'])\n  reply(thread=dict")),
        (
            "claude",
            CLAUDE.replace(
                "for line in sys.stdin:",
                "(h/'prompt').write_text(Path(sys.argv[sys.argv.index('--system-prompt-file')+1]).read_text())\nfor line in sys.stdin:",
            ),
        ),
    ] {
        let h = Home::new(json!({}));
        install(&h, id, &cli);
        ws(&h, "engine.enable", json!({"id":id}));
        let project = ws(&h, "project.put", json!({"folder":h.dir,"name":"work"}));
        fs::write(h.dir.join("AGENTS.md"), format!("START {}END {}", "a".repeat(9000), "魚".repeat(13000))).unwrap();
        let task = ws(&h, "task.new", json!({"text":"test","engine":id,"project":project["id"]}))["id"].take();
        let v = wait(&h, &task, "done");
        let prompt = fs::read_to_string(h.dir.join("prompt")).unwrap();
        assert_eq!(prompt.matches("START").count(), 1);
        eprintln!("{id} bytes of project text: {}", prompt.split_once("START").unwrap().1.split('\\').next().unwrap().len() + 5);
        assert!(prompt.contains("END") && prompt.len() < 35000);
        has!(v["messages"][1]["text"], "AGENTS.md", "first part");
    }
}

fn clocked() -> Home {
    let h = Home::new(json!({}));
    fs::create_dir(h.dir.join("fake_bin")).unwrap();
    install(&h, "fake_bin/systemctl", "pass");
    fs::write(h.dir.join("fake_clock"), "1770000000").unwrap();
    h
}
/// A page that is silent for a day is asked about thirty times, not 1,440, and his routine is still on when it comes back.
#[test]
fn an_unanswered_page_is_asked_less_and_less_and_never_turned_off() {
    let h = clocked();
    let start = 1770000000;
    install(&h, "curl", "sys.exit(28)");
    let mut r = ws(
        &h,
        "routine.put",
        json!({"name":"check","instructions":"check","engine":"none","kind":"page","schedule":"every minute","trigger":{"url":h.url}}),
    );
    let tick = |r: &Value| {
        fs::write(h.dir.join("fake_clock"), (r["next_due"].as_f64().unwrap() as i64).to_string()).unwrap();
        ws(&h, "routine.tick", json!({}));
        ws(&h, "routine.get", json!({"id":r["id"]}))
    };
    let (mut hour, mut day) = (0, 0);
    while r["next_due"].as_f64().unwrap() < f64::from(start + 86400) {
        let at = r["next_due"].as_f64().unwrap();
        hour += u32::from(at < f64::from(start + 3600));
        day += 1;
        assert!(day < 60, "{r}");
        r = tick(&r);
        assert!((60. ..=3600.).contains(&(r["next_due"].as_f64().unwrap() - at)), "{r}");
    }
    assert!(hour <= 8 && (24..=34).contains(&day), "{hour} in the first hour, {day} in all");
    assert_eq!((&r["enabled"], &r["paused_reason"]), (&json!(true), &Value::Null), "{r}");
}

#[test]
fn tomorrow_restores_only_the_daily_pause() {
    let h = clocked();
    // DST spring forward: local midnight to midnight is 23 hours.
    fs::write(h.dir.join("fake_clock"), "1772946000").unwrap();
    let mut ids = vec![];
    for i in 0..2 {
        let id=ws(&h,"routine.put",json!({"name":"check","instructions":"check","engine":"none","schedule":"every 10 minutes","tz":"America/New_York","budget":{"runs_day":1}}))["id"].take();
        ws(&h, "routine.run", json!({"id":id}));
        assert_eq!(ws(&h, "routine.get", json!({"id":id}))["enabled"], false);
        if i == 1 {
            ws(&h, "routine.set", json!({"id":id,"enabled":false}));
        }
        ids.push(id);
    }
    let midnight = 1772946000 + 23 * 3600;
    assert_eq!(ws(&h, "routine.tick", json!({}))["next_timer"], midnight);
    h.cli("", &["stop", "--force"]);
    fs::write(h.dir.join("fake_clock"), midnight.to_string()).unwrap();
    let v = ws(&h, "routine.tick", json!({}));
    assert_eq!(v["fired"].as_array().unwrap().len(), 1, "{v}");
    assert_eq!(v["fired"][0]["routine"], ids[0]);
    assert_eq!(v["fired"][0]["coalesced_slots"], 0);
}

#[test]
fn cli_reports_version_and_previews_without_json() {
    let h = Home::new(json!({}));
    for tool in ["claude", "codex"] {
        fs::write(h.dir.join(tool), "#!/bin/sh\n").unwrap();
        fs::set_permissions(h.dir.join(tool), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    }
    let path = format!("{}:/usr/bin:/bin", h.dir.display());
    let cmd = |args: &[&str]| {
        let out = h.command(args).env("HOME", &h.dir).env("PATH", &path).output().unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap()
    };
    assert_eq!(cmd(&["--version"]).trim(), concat!("bloodline ", env!("CARGO_PKG_VERSION")));
    let preview = cmd(&["hooks", "add"]);
    assert_eq!(preview.lines().count(), 1);
    has!(preview, "Claude", "Codex", "--yes");
    assert!(!preview.contains('{'));
    assert!(!h.dir.join(".claude").exists());
}

#[test]
fn doctor_checks_it_can_write() {
    let h = Home::new(json!({}));
    let out = h.command(&["doctor"]).env("HOME", &h.dir).env("BLOODLINE_HOME", h.dir.join("config.json")).output().unwrap();
    has!(String::from_utf8_lossy(&out.stdout), "FAIL state");
}

#[test]
fn stopped_codex_that_ignores_interrupt_is_not_reused() {
    let h = Home::new(json!({}));
    let id = active(&h);
    ws(&h, "task.stop", json!({"id":id}));
    ws(&h, "task.resume", json!({"id":id}));
    let v = wait(&h, &id, "done");
    has!(v["messages"][2]["text"], "Continue");
    assert_eq!(fs::read_to_string(h.dir.join("sent")).unwrap().matches("wait").count(), 1);
}

#[test]
fn crash_during_pdf_extraction_leaves_no_untracked_file() {
    let h = Home::new(json!({}));
    install(&h, "pdftotext", "(h/'reading').touch();time.sleep(3)");
    let id = ws(&h, "blob.put", json!({"type":"application/pdf","data":"JVBERi0=","last":true}))["id"].take();
    let pid = h.status()["pid"].as_i64().unwrap() as i32;
    let mut reader = h
        .command(&["ws", "page.pdf", &json!({"blob":id,"attachment":true}).to_string()])
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    while !h.dir.join("reading").exists() {
        assert!(Instant::now() < until);
        common::pause(20)
    }
    assert!(pid > 1);
    assert_eq!(unsafe { libc::kill(pid, libc::SIGKILL) }, 0);
    reader.wait().unwrap();
    let db = rusqlite::Connection::open(h.dir.join("workspace.db")).unwrap();
    let id = id.as_str().unwrap();
    assert!(
        !h.dir.join("blobs").join(id).exists() || db.prepare("SELECT 1 FROM blob WHERE id=? AND NOT kept").unwrap().exists([id]).unwrap()
    );
}

#[test]
fn reconnect_a_read_but_do_not_repeat_a_write() {
    use std::{
        io::{BufRead, BufReader},
        os::unix::net::UnixListener,
    };
    for op in ["task.list", "task.new"] {
        let h = Home::new(json!({}));
        let path = h.dir.join("bloodline.front");
        let listener = UnixListener::bind(&path).unwrap();
        let dying = std::thread::spawn(move || {
            let (link, _) = listener.accept().unwrap();
            fs::remove_file(path).unwrap();
            BufReader::new(link).read_line(&mut String::new()).unwrap();
        });
        let out = h.command(&["ws", op]).env("HOME", &h.dir).output().unwrap();
        dying.join().unwrap();
        assert_eq!(out.status.success(), op == "task.list");
        assert_eq!(ws(&h, "task.list", json!({})), json!([]));
    }
}
