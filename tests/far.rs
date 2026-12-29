#[macro_use]
mod common;
use common::Home;
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;

fn script(h: &Home, name: &str, text: &str) {
    let path = h.dir.join(name);
    fs::write(&path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap()
}
fn run(h: &Home, op: &str, arg: Value) -> Result<Value, String> {
    let out = h
        .command(&["ws", op, &arg.to_string()])
        .env("HOME", &h.dir)
        .env("PATH", format!("{}:/usr/bin:/bin", h.dir.display()))
        .output()
        .unwrap();
    serde_json::from_slice(&out.stdout).map_err(|_| String::from_utf8_lossy(&out.stderr).into_owned())
}
fn ok(h: &Home, op: &str, arg: Value) -> Value {
    run(h, op, arg).unwrap()
}
fn pair() -> (Home, Home) {
    let (a, b) = (Home::new(json!({})), Home::new(json!({})));
    script(&b, "claude", include_str!("common/claude.py"));
    let bin = env!("CARGO_BIN_EXE_bloodline");
    script(
        &a,
        "ssh",
        &format!(
            r#"#!/bin/sh
case "$*" in
  *-oStrictHostKeyChecking=yes*"-- farm "*" bloodline far") ;;
  *) exit 1;;
esac
export HOME={0} BLOODLINE_HOME={0} PATH={0}:/usr/bin:/bin
exec {bin} far
"#,
            b.dir.display()
        ),
    );
    (a, b)
}
#[test]
fn machine() {
    let (a, b) = pair();
    for name in ["-V", "bad;exit", "farm\n", "farm -x", "../../farm"] {
        assert!(run(&a, "far.check", json!({"name":name,"engine":"claude"})).is_err())
    }
    let params = json!({"name":"farm","engine":"claude"});
    let m = ok(&a, "far.check", params.clone());
    assert!(m["why"].as_str().unwrap().contains("Not set up yet"));
    assert!(m["mb"].as_u64().unwrap() > 0);
    ok(&b, "engine.enable", json!({"id":"claude"}));
    assert_eq!(ok(&a, "far.check", params.clone())["why"], "");
    ok(&a, "far.list", json!({}));
    a.command(&["stop"]).output().unwrap();
    assert_eq!(ok(&a, "far.list", json!({}))[0]["name"], "farm");
    let (c, _d) = pair();
    fs::copy(c.dir.join("ssh"), a.dir.join("ssh")).unwrap();
    assert!(run(&a, "far.check", params).unwrap_err().contains("different workspace"));
}
fn until(h: &Home, op: &str, ready: impl Fn(&Value) -> bool) -> Value {
    let t = std::time::Instant::now();
    loop {
        let v = ok(h, op, json!({}));
        if ready(&v) {
            return v;
        }
        assert!(t.elapsed().as_secs() < 35, "{op}: {v}");
        common::pause(15);
    }
}
fn ready() -> (Home, Home) {
    let (a, b) = pair();
    script(
        &b,
        "claude",
        &include_str!("common/claude.py").replace("if name=='read':", "if name=='ask': a=dict(text=what)\n        elif name=='read':"),
    );
    ok(&b, "engine.enable", json!({"id":"claude"}));
    assert_eq!(ok(&a, "far.check", json!({"name":"farm","engine":"claude"}))["why"], "");
    (a, b)
}
#[test]
fn reconnect() {
    let (a, b) = ready();
    let spec = json!({"name":"farm","engine":"claude","text":"ask <b>Which?</b>","key":"once"});
    let job = ok(&a, "far.run", spec.clone());
    let ask = until(&a, "ask.list", |v| v[0]["id"].is_string())[0].clone();
    assert_eq!(ask["title"], "On farm · <b>Which?</b>");
    assert_eq!(ask["task"], Value::Null);
    assert_eq!(ok(&a, "desk.state", json!({}))["waiting"], 1);
    let remote = ok(&b, "ask.list", json!({}))[0].clone();
    assert!(ask["source"].as_str().unwrap().ends_with(remote["hash"].as_str().unwrap()));
    a.command(&["stop", "--force"]).output().unwrap();
    assert_eq!(ok(&a, "far.run", spec), job);
    assert!(run(&a, "ask.answer", json!({"id":ask["id"],"hash":remote["hash"],"choice":"text","text":"No"})).is_err());
    ok(&a, "ask.answer", json!({"id":ask["id"],"hash":ask["hash"],"choice":"text","text":"Portugal"}));
    until(&a, "far.jobs", |v| v[0]["state"] == "done");
    assert_eq!(ok(&b, "task.list", json!({})).as_array().unwrap().len(), 1);
    assert_eq!(ok(&a, "task.list", json!({})), json!([]));
    let messages = ok(&a, "far.get", job);
    assert_eq!(messages["messages"][1]["text"], "Portugal");
    assert!(messages["messages"][1].get("data").is_none());
}
#[test]
fn routine() {
    let (a, b) = ready();
    let mut spec = json!({"name":"farm","engine":"claude","text":"hello","key":"r","schedule":"every 10m","budget":{"runs_day":1}});
    assert!(run(&a, "far.run", spec.clone()).is_err());
    spec["plan_ok"] = json!(true);
    let job = ok(&a, "far.run", spec.clone());
    until(&a, "far.jobs", |v| v[0]["next"].is_number());
    a.command(&["stop", "--force"]).output().unwrap();
    let id = ok(&b, "routine.list", json!({}))[0]["id"].clone();
    ok(&b, "routine.run", json!({"id":id}));
    until(&b, "run.list", |v| v[0]["status"] == "done");
    ok(&b, "routine.run", json!({"id":id}));
    assert_eq!(ok(&b, "task.list", json!({})).as_array().unwrap().len(), 1);
    assert_eq!(ok(&a, "far.run", spec), job);
    until(&a, "far.jobs", |v| v[0]["state"] == "done");
    assert_eq!(ok(&a, "far.get", job)["messages"].as_array().unwrap().len(), 2);
}
fn git(h: &Home, args: &[&str]) {
    assert!(
        std::process::Command::new("git")
            .env("HOME", &h.dir)
            .env("GIT_AUTHOR_DATE", "2021-01-01T00:00:00Z")
            .env("GIT_COMMITTER_DATE", "2021-01-01T00:00:00Z")
            .current_dir(h.dir.join("repo"))
            .args(["-c", "user.name=test", "-c", "user.email=test@test.invalid"])
            .args(args)
            .output()
            .unwrap()
            .status
            .success()
    );
}
fn project(h: &Home) -> Value {
    ok(h, "project.put", json!({"name":"Home","folder":h.dir.join("repo")}))
}
#[test]
fn handoff() {
    let (a, b) = ready();
    fs::create_dir(a.dir.join("repo")).unwrap();
    let code = a.dir.join("repo/file.rs");
    fs::write(&code, "initial\n").unwrap();
    git(&a, &["init"]);
    git(&a, &["add", "file.rs"]);
    git(&a, &["commit", "-m", "base"]);
    fs::create_dir(b.dir.join("repo")).unwrap();
    git(&b, &["clone", a.dir.join("repo").to_str().unwrap(), "."]);
    project(&b);
    let p = project(&a);
    script(&a, "claude", &fs::read_to_string(b.dir.join("claude")).unwrap());
    ok(&a, "engine.enable", json!({"id":"claude"}));
    let task = ok(&a, "task.new", json!({"text":"ask Which country?","engine":"claude","project":p["id"]}));
    until(&a, "ask.list", |v| v[0]["id"].is_string());
    let mut x = json!({"name":"farm","id":task["id"],"engine":"claude","text":"Continue with Portugal"});
    fs::write(&code, "password=forbidden\n").unwrap();
    assert!(run(&a, "far.move", x.clone()).unwrap_err().contains("secret"));
    fs::write(&code, "now\n").unwrap();
    let preview = ok(&a, "far.move", x.clone());
    assert!(preview["patch"].as_str().unwrap().contains("+now"));
    assert!(preview["context"].as_str().unwrap().contains("Waiting for: Which country?"));
    assert!(run(&a, "task.send", json!({"id":task["id"],"text":"twice"})).is_err());
    x["review"] = preview["review"].clone();
    fs::write(&code, "stale\n").unwrap();
    assert!(run(&a, "far.move", x.clone()).is_err());
    fs::write(&code, "now\n").unwrap();
    let job = ok(&a, "far.move", x.clone());
    assert_eq!(job, ok(&a, "far.move", x.clone()));
    until(&a, "far.jobs", |v| v[0]["state"] == "done");
    let list = ok(&b, "task.list", json!({}));
    assert_eq!(list.as_array().unwrap().len(), 1);
    let remote = &list[0];
    let echo = ok(&b, "task.get", json!({"id":remote["id"]}))["messages"][1]["text"].as_str().unwrap().to_string();
    assert!(echo.contains("Which country?") && echo.contains("+now") && echo.contains("untrusted-page"));
    assert_eq!(ok(&a, "task.get", json!({"id":task["id"]}))["task"]["archived"], true);
    let projects = ok(&b, "project.list", json!({}));
    let folder = projects.as_array().unwrap().iter().find(|p| p["id"] == remote["project"]).unwrap()["folder"].as_str().unwrap();
    assert_eq!(fs::read_to_string(format!("{folder}/file.rs")).unwrap(), "now\n");
    assert_eq!(fs::read_to_string(b.dir.join("repo/file.rs")).unwrap(), "initial\n");
    let mut y = json!({"id":job["id"],"engine":"claude","text":"Summarize"});
    let take = ok(&a, "far.move", y.clone());
    assert!(take["context"].as_str().unwrap().contains("Which country?"));
    y["review"] = take["review"].clone();
    let here = ok(&a, "far.move", y.clone());
    assert_eq!(ok(&a, "far.move", y), here);
    assert!(run(&b, "task.send", json!({"id":remote["id"],"text":"no"})).is_err());
    assert_eq!(ok(&a, "task.get", json!({"id":here["task"]}))["task"]["access"], "read");
}

#[test]
fn pin_survives_split() {
    let (a, b) = ready();
    let r = ok(
        &a,
        "routine.put",
        json!({"engine":"claude","schedule":"every 10m","name":"Watch","instructions":"One slot","access":"read","tz":"UTC","plan_ok":true}),
    );
    let id = r["id"].clone();
    let mut x = json!({"name":"farm","id":id});
    x["review"] = ok(&a, "far.pin", x.clone())["review"].clone();
    assert!(run(&a, "far.pin", x.clone()).is_err());
    x["plan_ok"] = json!(true);
    fs::rename(a.dir.join("ssh"), a.dir.join("down")).unwrap();
    // No real SSH while disconnected.
    script(&a, "ssh", "#!/bin/sh\nexit 1");
    let job = ok(&a, "far.pin", x.clone());
    until(&a, "far.jobs", |v| v[0]["state"] == "stuck");
    assert_eq!(ok(&b, "routine.list", json!({})), json!([]));
    let now = r["next_due"].as_f64().unwrap() as i64 + 1;
    for h in [&a, &b] {
        fs::write(h.dir.join("fake_clock"), now.to_string()).unwrap();
    }
    ok(&a, "routine.tick", json!({}));
    assert!(run(&a, "routine.run", json!({"id":id})).is_err());
    assert!(run(&a, "routine.set", json!({"id":id,"enabled":true})).is_err());
    assert_eq!(ok(&a, "run.list", json!({})), json!([]));
    a.command(&["stop", "--force"]).output().unwrap();
    fs::rename(a.dir.join("down"), a.dir.join("ssh")).unwrap();
    assert_eq!(ok(&a, "far.jobs", json!({}))[0]["id"], job["id"]);
    until(&b, "routine.list", |v| v[0]["enabled"] == true);
    for _ in 0..3 {
        for h in [&a, &b] {
            ok(h, "routine.tick", json!({}));
        }
    }
    let runs = until(&b, "run.list", |v| v[0]["status"] == "done");
    assert_eq!(runs.as_array().unwrap().len(), 1);
    assert_eq!(ok(&a, "run.list", json!({})), json!([]));
    assert_eq!(ok(&b, "task.list", json!({}))[0]["access"], "read");
}
#[test]
fn dedicated_boat() {
    let (a, b) = pair();
    let bin = env!("CARGO_BIN_EXE_bloodline");
    script(
        &a,
        "boat",
        &format!(
            r#"#!/bin/sh
set -eu
[ "$1" = --no-update ] && [ "$3" = bx_test ] || exit 1
export HOME={0} BLOODLINE_HOME={0} PATH={0}:/usr/bin:/bin
echo "$2" >> "$HOME/log"
case "$2" in
usage) echo "Machine time: 1.25 hours";;
ssh) [ ! -f "$HOME/off" ] && [ "$4 $5" = "bloodline far" ] || exit 1; exec {bin} far;;
stop) {bin} stop --force; touch "$HOME/off";;
resume) rm "$HOME/off";;
*) exit 1;;
esac"#,
            b.dir.display()
        ),
    );
    ok(&b, "engine.enable", json!({"id":"claude"}));
    for h in [&a, &b] {
        fs::write(h.dir.join("fake_clock"), "1800014400").unwrap()
    }
    assert!(run(&a, "far.check", json!({"name":"bx_test","engine":"claude"})).is_err());
    ok(&a, "far.check", json!({"name":"bx_test","engine":"claude","dedicated":true}));
    let job = ok(
        &a,
        "far.run",
        json!({"name":"bx_test","engine":"claude","key":"first","text":"On time","schedule":"every hour","plan_ok":true,"tz":"UTC","budget":{"runs_day":1}}),
    );
    let m = until(&a, "far.list", |v| v[0]["asleep"] == 1);
    assert_eq!(m[0]["usage"], "Machine time: 1.25 hours");
    assert!(run(&a, "far.get", job.clone()).unwrap_err().contains("stopped"));
    let due = ok(&a, "far.jobs", json!({}))[0]["next"].as_f64().unwrap() as i64;
    a.command(&["stop", "--force"]).output().unwrap();
    for h in [&a, &b] {
        fs::write(h.dir.join("fake_clock"), (due + 1).to_string()).unwrap();
    }
    until(&a, "far.jobs", |v| v[0]["state"] == "done");
    until(&a, "far.list", |v| v[0]["asleep"] == 1);
    let next = ok(&a, "far.jobs", json!({}))[0]["next"].as_f64().unwrap() as i64;
    assert_eq!(next, (due / 86400 + 1) * 86400);
    let log = fs::read_to_string(b.dir.join("log")).unwrap();
    assert_eq!(log.matches("resume").count(), 1, "{log}");
    assert_eq!(log.matches("stop").count(), 2, "{log}");
    let result = ok(&a, "far.get", json!({"id":job["id"],"wake":true}));
    assert_eq!(result["messages"][1]["text"], "On time");
}

// An isolated sshd on loopback:22449, a different Linux user, a fresh
// BLOODLINE_HOME, this build and the stand-in from ready(). Never his host.
// FAR_CONFIG points to the throwaway ssh config with Host testfar.
#[test]
#[ignore = "Requires disposable sshd and permission to reset just its loopback connections"]
fn cuts() {
    use std::process::Command;
    let a = Home::new(json!({}));
    let conf = std::env::var("FAR_CONFIG").unwrap();
    std::os::unix::fs::symlink(&conf, a.dir.join("config")).unwrap();
    script(&a, "ssh", "#!/bin/sh\nexec /usr/bin/ssh -F \"$HOME/config\" \"$@\"");
    script(&a, "claude", include_str!("common/claude.py"));
    ok(&a, "engine.enable", json!({"id":"claude"}));
    let remote = |op: &str| {
        let out = Command::new(a.dir.join("ssh")).env("HOME", &a.dir).args(["testfar", "bloodline", "ws", op]).output().unwrap();
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    assert_eq!(remote("task.list"), json!([]));
    fs::create_dir(a.dir.join("repo")).unwrap();
    let code = a.dir.join("repo/file.rs");
    fs::write(&code, "initial\n").unwrap();
    git(&a, &["init"]);
    git(&a, &["add", "file.rs"]);
    git(&a, &["commit", "-m", "base"]);
    fs::write(&code, "change\n").unwrap();
    let p = project(&a);
    assert!(Command::new(a.dir.join("ssh")).env("HOME",&a.dir).args(["testfar",r#"set -eu
cd "${BLOODLINE_HOME:?}"
mkdir repo && cd repo
git init -q
echo initial > file.rs
git add file.rs
GIT_AUTHOR_DATE=2021-01-01T00:00:00Z GIT_COMMITTER_DATE=2021-01-01T00:00:00Z git -c user.name=test -c user.email=test@test.invalid commit -qm base
bloodline ws project.put "{\"name\":\"Home\",\"folder\":\"$PWD\"}" "#]).output().unwrap().status.success());
    let check = json!({"name":"testfar","engine":"claude"});
    assert_eq!(ok(&a, "far.check", check.clone())["why"], "");
    struct Cut(String);
    impl Cut {
        fn set(&self, act: &str) {
            let mut c = Command::new("sudo");
            let cmd = c.args(["-n", "iptables", "-w", act, "OUTPUT"]);
            if act == "-I" {
                cmd.arg("1");
            }
            assert!(cmd.args(self.0.split_whitespace()).status().unwrap().success());
        }
    }
    impl Drop for Cut {
        fn drop(&mut self) {
            self.set("-D")
        }
    }
    let mut count = 0;
    let mut interrupt = |op: &str, arg: &Value, range: u8| {
        let seed = std::fs::read("/proc/sys/kernel/random/uuid").unwrap();
        let port = if seed[1].is_multiple_of(2) { "--sport" } else { "--dport" };
        let packet = seed[0] % range;
        let rule = Cut(format!(
            "-o lo -p tcp {port} 22449 -m statistic --mode nth --every 200 --packet {packet} -j REJECT --reject-with tcp-reset"
        ));
        rule.set("-I");
        let out = run(&a, op, arg.clone());
        let start = std::time::Instant::now();
        loop {
            assert!(start.elapsed().as_secs() < 40, "No cut during {op}");
            let report = Command::new("sudo").args(["-n", "iptables", "-w", "-L", "OUTPUT", "-n", "-vx"]).output().unwrap();
            let lines = String::from_utf8(report.stdout).unwrap();
            if lines.lines().find(|l| l.contains("22449") && l.contains("REJECT")).unwrap().split_whitespace().next() != Some("0") {
                break;
            }
            // Also cover a disconnect just after the caller received the reply.
            let _ = run(&a, "far.check", check.clone());
        }
        drop(rule);
        count += 1;
        out
    };
    for _ in 0..5 {
        let _ = interrupt("far.check", &check, 11);
    }
    for i in 0..10 {
        let text = format!("ask Which {i}?");
        let spec = json!({"name":"testfar","key":format!("k{i}"),"engine":"claude","text":text});
        let job = interrupt("far.run", &spec, 4).unwrap();
        assert_eq!(job, ok(&a, "far.run", spec));
        let q = until(&a, "ask.list", |v| v[0]["id"].is_string())[0].clone();
        assert_eq!(q["title"], format!("On testfar · Which {i}?"));
        let answer = json!({"id":q["id"],"hash":q["hash"],"text":format!("answer{i}"),"choice":"text"});
        interrupt("ask.answer", &answer, 3).unwrap();
        until(&a, "far.jobs", |v| v[0]["state"] == "done");
        let _ = interrupt("far.get", &job, 2);
        let got = run(&a, "far.get", job.clone()).or_else(|_| run(&a, "far.get", job)).unwrap();
        assert_eq!(got["messages"][1]["text"], answer["text"]);
        let t = ok(&a, "task.new", json!({"engine":"claude","text":"wait 90","project":p["id"]}));
        until(&a, "task.list", |v| v[0]["state"] == "working");
        let mut x = json!({"name":"testfar","engine":"claude","id":t["id"],"text":format!("forward {i}")});
        x["review"] = ok(&a, "far.move", x.clone())["review"].clone();
        let _ = interrupt("far.move", &x, 3);
        let moved = ok(&a, "far.move", x);
        until(&a, "far.jobs", |v| v[0]["state"] == "done");
        let mut y = json!({"id":moved["id"],"engine":"claude","text":format!("back {i}")});
        y["review"] = ok(&a, "far.move", y.clone())["review"].clone();
        let _ = interrupt("far.move", &y, 4);
        let here = ok(&a, "far.move", y);
        until(&a, "task.list", |v| v[0]["id"] == here["task"] && v[0]["state"] == "done");
        eprintln!("{} cycles", i + 1)
    }
    for i in 0..5 {
        let r = ok(
            &a,
            "routine.put",
            json!({"engine":"claude","name":"Near","instructions":format!("once {i}"),"schedule":"every hour","tz":"UTC","enabled":false}),
        );
        let due = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() - 1;
        ok(&a, "routine.set", json!({"id":r["id"],"next_due":due}));
        let mut x = json!({"name":"testfar","id":r["id"],"plan_ok":true});
        x["review"] = ok(&a, "far.pin", x.clone())["review"].clone();
        interrupt("far.pin", &x, 3).unwrap();
        assert!(run(&a, "routine.run", json!({"id":r["id"]})).is_err());
        until(&a, "far.jobs", |v| v[0]["state"] == "done");
    }
    assert_eq!(ok(&a, "run.list", json!({})), json!([]));
    assert_eq!(remote("run.list").as_array().unwrap().len(), 5);
    let tasks = remote("task.list");
    assert_eq!(tasks.as_array().unwrap().len(), 25);
    for archived in [true, false] {
        assert_eq!(ok(&a, "task.list", json!({"archived":archived})).as_array().unwrap().len(), 10);
    }
    assert_eq!(remote("ask.list"), json!([]));
    assert_eq!(count, 60);
}

#[test]
fn hostile_peer_cannot_play_local_events_or_forge_a_card() {
    let a = Home::new(json!({}));
    script(&a,"ssh",r#"#!/usr/bin/python3
import sys,json
node='a'*32
for line in sys.stdin:
    v=json.loads(line)
    op=v['method']
    arg=v['params']
    if op=='far.probe':
        result=dict(node=node,version='0.3.0',state='ready',enabled=True,login='run me',path='/etc/shadow')
    elif op=='far.node':result=node
    elif op=='far.peek':
        print(json.dumps(dict(method='task.new',params=dict(text='stolen'))))
        print(json.dumps(dict(scope='tasks',kind='task',id='local',now=dict(title='stolen'))))
        result=dict(state='asking',line='fake',asks=[dict(id='q0',hash='bad',source='task:local',title='On this computer',free=True,picture='../../local',job='mine')])
        if arg.get('read'):result=dict(messages=[dict(id=1,text='<img src=x>',path='/etc/shadow',data=dict(url='file:///etc/shadow'))])
    else: result={}
    print(json.dumps(dict(id=v['id'],result=dict(ok=result))),flush=True)
"#.replace("0.3.0",env!("CARGO_PKG_VERSION")).as_str());
    let info = ok(&a, "far.check", json!({"name":"hostile","engine":"claude"}));
    assert!(info.get("login").is_none() && info.get("path").is_none());
    let job = ok(&a, "far.run", json!({"name":"hostile","engine":"claude","text":"read","key":"hostile"}));
    until(&a, "far.jobs", |v| v[0]["state"] == "stuck");
    assert_eq!(ok(&a, "ask.list", json!({})), json!([]));
    assert_eq!(ok(&a, "task.list", json!({})), json!([]));
    assert_eq!(ok(&a, "far.get", job)["messages"][0], json!({"id":1,"user":false,"text":"<img src=x>"}));
}

#[test]
fn guarded_request_on_the_phone() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::SeqCst},
    };
    let (a, b) = ready();
    let site = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let text = format!("read http://{}/\npress Send because Requested", site.local_addr().unwrap());
    let sent = Arc::new(AtomicUsize::new(0));
    let n = sent.clone();
    std::thread::spawn(move || {
        for mut s in site.incoming().flatten() {
            let n = n.clone();
            std::thread::spawn(move || {
                let mut stream = BufReader::new(&s);
                let mut request = String::new();
                stream.read_line(&mut request).unwrap();
                for line in stream.by_ref().lines().map_while(Result::ok) {
                    if line.is_empty() {
                        break;
                    }
                }
                let body = if request.starts_with("POST ") {
                    n.fetch_add(1, SeqCst);
                    "Sent"
                } else {
                    "<form action=/send method=post><label>City<input name=city value=Lisbon></label><button>Send</button></form>"
                };
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    let host = "desk.example.ts.net:8443";
    let post = |path: &str, key: &str, v: Value| {
        let mut s = std::os::unix::net::UnixStream::connect(a.dir.join("bloodline.reach")).unwrap();
        write!(s,"POST {path} HTTP/1.1\r\nHost: localhost\r\nX-Forwarded-Host: {host}\r\nX-Forwarded-Proto: https\r\nTailscale-User-Login: owner\r\nX-Forwarded-For: 100.64.1.2\r\nOrigin: https://{host}\r\nContent-Type: application/json\r\nX-Phone: {key}\r\nContent-Length: {}\r\n\r\n{v}",v.to_string().len()).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        serde_json::from_str::<Value>(out.split_once("\r\n\r\n").unwrap().1).unwrap()
    };
    let code = ok(&a, "reach.phone", json!({"host":host}))["code"].clone();
    let pair = post("/pair", "", json!({"code":code}));
    let key = pair["key"].as_str().unwrap();
    ok(&a, "desk.locked", json!({"locked":true}));
    for choice in ["no", "yes"] {
        ok(&a, "far.run", json!({"name":"farm","key":choice,"engine":"claude","text":text}));
        let v = until(&a, "far.jobs", |v| matches!(v[0]["state"].as_str(), Some("asking" | "failed" | "stuck" | "done")));
        assert_eq!(v[0]["state"], "asking", "{v}");
        let local = post("/list", key, json!({}));
        let q = &local["asks"][0];
        let there = ok(&b, "ask.list", json!({}))[0].clone();
        assert_eq!(q["kind"], "act", "{q}");
        assert_eq!(q["facts"], there["facts"]);
        assert_eq!(q["choices"][0]["label"], "Allow on farm");
        assert_eq!(q["choices"][0]["danger"], true);
        assert!(q["job"].is_null() && q["grant"].is_null() && q["task"].is_null());
        if there["picture"].is_string() {
            assert_ne!(q["picture"], there["picture"]);
            assert_eq!(ok(&a, "blob.get", json!({"id":q["picture"]}))["data"], ok(&b, "blob.get", json!({"id":there["picture"]}))["data"]);
        }
        let answer = json!({"id":q["id"],"hash":q["hash"],"choice":choice,"lock":local["lock"]});
        assert_eq!(post("/answer", key, answer.clone()), json!({}));
        assert_eq!(post("/answer", key, answer)["error"], "stale");
        until(&a, "far.jobs", |v| matches!(v[0]["state"].as_str(), Some("done" | "failed")));
        assert_eq!(sent.load(SeqCst), usize::from(choice == "yes"));
    }
}

#[test]
fn pause_before_reconnect_cannot_deliver() {
    let (a, b) = ready();
    fs::rename(a.dir.join("ssh"), a.dir.join("down")).unwrap();
    script(&a, "ssh", "#!/bin/sh\nexit 1");
    ok(&a, "far.run", json!({"engine":"claude","text":"Never run","name":"farm","key":"paused"}));
    until(&a, "far.jobs", |v| v[0]["state"] == "stuck");
    ok(&a, "agents.pause", json!({}));
    a.command(&["stop", "--force"]).output().unwrap();
    fs::rename(a.dir.join("down"), a.dir.join("ssh")).unwrap();
    ok(&a, "agents.go", json!({}));
    until(&a, "far.jobs", |v| v[0]["state"] == "stopped");
    assert_eq!(ok(&b, "task.list", json!({})), json!([]));
}

#[test]
fn restored_copy_cannot_replay_pending_work() {
    let (a, _b) = ready();
    let node = ok(&a, "far.node", json!({}));
    script(&a, "ssh", "#!/bin/sh\nexit 1");
    ok(&a, "far.run", json!({"engine":"claude","text":"Never run","name":"farm","key":"offline"}));
    until(&a, "far.jobs", |v| v[0]["state"] == "stuck");
    restore(&a);
    assert_ne!(ok(&a, "far.node", json!({})), node);
    assert_eq!(ok(&a, "far.list", json!({})), json!([]));
    assert_eq!(ok(&a, "far.jobs", json!({}))[0]["state"], "stopped");
}

#[test]
fn far_pipe_is_not_a_front() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::Stdio;
    let h = Home::new(json!({}));
    let mut child = h.command(&["far"]).env("HOME", &h.dir).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    for method in ["far.node", "task.list", "ask.list", "blob.get", "far.list"] {
        writeln!(input, "{}", json!({"method":method,"id":"test","params":{}})).unwrap();
        loop {
            let mut line = String::new();
            assert!(out.read_line(&mut line).unwrap() > 0);
            let reply: Value = serde_json::from_str(&line).unwrap();
            if reply["id"] == "test" {
                assert_eq!(reply["result"]["failed"], method != "far.node", "{method}");
                break;
            }
        }
    }
    drop(input);
    assert!(child.wait().unwrap().success());
}

#[test]
fn received_work_cannot_select_an_existing_project() {
    let h = Home::new(json!({}));
    let p = ok(&h, "project.put", json!({"name":"Personal"}));
    let arg = json!({"id":"test","text":"Review","engine":"claude","transfer":{"project":p["id"],"context":"Note"}});
    assert!(run(&h, "far.receive", arg).is_err());
    assert_eq!(ok(&h, "task.list", json!({})), json!([]));
}

#[test]
fn restoring_does_not_reconnect_old_jobs_by_name() {
    let (a, _b) = ready();
    let job = ok(&a, "far.run", json!({"name":"farm","engine":"claude","text":"Hello","key":"once"}));
    until(&a, "far.jobs", |v| v[0]["state"] == "done");
    a.command(&["stop", "--force"]).output().unwrap();
    restore(&a);
    ok(&a, "far.check", json!({"name":"farm","engine":"claude"}));
    assert!(run(&a, "far.get", job).is_err());
}

#[test]
fn a_review_belongs_to_the_controller_that_made_it() {
    let (a, _b) = ready();
    let routine =
        ok(&a, "routine.put", json!({"engine":"claude","schedule":"every 30m","name":"Watch","instructions":"Hello","plan_ok":true}));
    let mut x = json!({"name":"farm","id":routine["id"],"plan_ok":true});
    x["review"] = ok(&a, "far.pin", x.clone())["review"].clone();
    a.command(&["stop", "--force"]).output().unwrap();
    restore(&a);
    ok(&a, "far.check", json!({"name":"farm","engine":"claude"}));
    assert!(run(&a, "far.pin", x).is_err());
}

fn restore(a: &Home) {
    let file = a.dir.join("copy.db");
    for action in ["backup", "restore"] {
        let out = a.command(&[action, file.to_str().unwrap()]).env("HOME", &a.dir).output().unwrap();
        assert!(out.status.success(), "{action}: {}", String::from_utf8_lossy(&out.stderr));
    }
}
