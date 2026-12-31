#[macro_use]
mod common;
use common::{Home, pause};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

fn call(h: &Home, op: &str, arg: Value) -> Value {
    let o = h.command(&["ws", op, &arg.to_string()]).output().unwrap();
    assert!(o.status.success(), "{op}: {}", String::from_utf8_lossy(&o.stderr));
    serde_json::from_slice(&o.stdout).unwrap()
}
fn until(mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(30));
        pause(40);
    }
}
fn fake(h: &Home, program: &str) {
    let n = h.dir.join("notify-send");
    fs::write(&n, format!("#!/bin/sh\necho \"$*\" >> \"$BLOODLINE_HOME/notices\"\n{program}\n")).unwrap();
    fs::set_permissions(n, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        h.command(&["ws", "ask.list"])
            .env("PATH", format!("{}:{}", h.dir.display(), std::env::var("PATH").unwrap()))
            .output()
            .unwrap()
            .status
            .success()
    );
}
fn sign(h: &Home, t: &str) {
    h.run_with(t, "await signIn('shop','SITE')", &["--wait", "0.6"]);
    until(|| list(h).as_array().unwrap().iter().any(|q| q["source"] == format!("thread:{t}")));
}
fn list(h: &Home) -> Value {
    call(h, "ask.list", json!({}))
}
fn decide(h: &Home, q: &Value, choice: &str) {
    call(h, "ask.answer", json!({"id":q["id"],"hash":q["hash"],"choice":choice}));
}
#[test]
fn expiry_is_not_an_answer() {
    let h = Home::new(json!({}));
    fake(&h, "echo 17");
    sign(&h, "one");
    let q = &list(&h)[0];
    assert_eq!(q["kind"], "sign-in");
    let notices = || fs::read_to_string(h.dir.join("notices")).unwrap_or_default().lines().count();
    until(|| notices() == 1);
    assert_eq!(list(&h)[0], *q);
    // He has put it away. It waits in the panel, and only another question raises another notification.
    pause(6000);
    assert_eq!(notices(), 1);
    sign(&h, "two");
    until(|| notices() == 2);
    pause(6000);
    assert_eq!(notices(), 2);
    let other = list(&h).as_array().unwrap().iter().find(|q| q["source"] == "thread:two").unwrap().clone();
    decide(&h, &other, "no");
    pause(3000);
    assert_eq!(notices(), 2);
    let bad = h.command(&["ws", "ask.answer", &json!({"id":q["id"],"hash":"wrong","choice":"yes"}).to_string()]).output().unwrap();
    assert!(!bad.status.success());
    decide(&h, q, "no");
    assert_eq!(list(&h), json!([]));
    assert_eq!(call(&h, "ask.get", json!({"id":q["id"]}))["choice"], "no");
}
#[test]
fn restart_withdraws_only_jobs_that_lost_their_page() {
    let h = Home::new(json!({}));
    sign(&h, "one");
    let q = list(&h)[0]["id"].clone();
    let db = rusqlite::Connection::open(h.dir.join("workspace.db")).unwrap();
    db.execute("INSERT INTO ask(id,source,made,hash,body) VALUES('qother','external',1,'hash','{}')", []).unwrap();
    unsafe {
        libc::kill(h.status()["pid"].as_i64().unwrap() as i32, libc::SIGKILL);
    }
    pause(200);
    h.run("start", "1");
    assert_eq!(list(&h)[0]["id"], "qother");
    let old = call(&h, "ask.get", json!({"id":q}));
    assert_eq!(old["state"], "withdrawn");
    has!(old["text"], "restarted");
}

#[test]
fn review_does_not_answer() {
    let h = Home::new(json!({"review":["sh","-c","touch \"$BLOODLINE_HOME/reviewed\""]}));
    fake(&h, "echo review");
    sign(&h, "one");
    until(|| h.dir.join("reviewed").exists());
    let notice = fs::read_to_string(h.dir.join("notices")).unwrap();
    has!(notice, "review=Review", "no=No");
    assert!(!notice.contains("yes"));
    assert_eq!(list(&h)[0]["state"], "open");
}

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

struct Site {
    task: String,
    url: String,
    sent: Arc<Mutex<Vec<String>>>,
}
impl Site {
    fn new(h: &Home) -> Self {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.local_addr().unwrap());
        let sent: Arc<Mutex<Vec<String>>> = Arc::default();
        let log = sent.clone();
        std::thread::spawn(move || {
            for stream in server.incoming().flatten() {
                let log = log.clone();
                std::thread::spawn(move || {
                    let mut r = BufReader::new(stream);
                    let mut head = String::new();
                    while !head.ends_with("\r\n\r\n") {
                        if r.read_line(&mut head).unwrap_or_default() == 0 {
                            return;
                        }
                    }
                    let mut request = head.split_whitespace();
                    let (method, path) = (request.next().unwrap(), request.next().unwrap());
                    let len = head.to_lowercase().lines().find_map(|s| s.strip_prefix("content-length: ")?.parse().ok()).unwrap_or(0);
                    let mut body = vec![0; len];
                    r.read_exact(&mut body).unwrap();
                    if method != "GET" {
                        log.lock().unwrap().push(format!("{method} {path} {}", String::from_utf8(body).unwrap()));
                        if path == "/gone" {
                            return;
                        }
                    }
                    let (mime, page) = match path {
                        "/sw.js" => (
                            "text/javascript",
                            "onactivate=e=>e.waitUntil(clients.claim());onmessage=e=>e.waitUntil(fetch('/worker',{method:'POST',body:'Hi'}))",
                        ),
                        "/pay" => (
                            "text/html",
                            "<form action=/charge method=post><input type=hidden name=amount value=49><button>Pay</button></form>",
                        ),
                        _ => ("text/html", "<input name=text value=Hi><button>Send</button>"),
                    };
                    let status = if path == "/error" { 500 } else { 200 };
                    let _ = write!(
                        r.get_mut(),
                        "HTTP/1.1 {status} X\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
                        page.len()
                    );
                });
            }
        });
        let task = call(h, "task.new", json!({}))["id"].as_str().unwrap().to_string();
        has!(h.cli(&task, &["session", "--engine", "chrome"]), "Engine: chrome");
        Site { url, sent, task }
    }
    fn run(&self, h: &Home, path: &str, setup: &str) -> String {
        let code =
            format!("await open('{}{path}');await page.evaluate(async()=>{{ {setup} }});return approve('button','Send it')", self.url);
        h.run_with(&self.task, &code, &["--wait", "0.5"])
    }
    fn press(&self, h: &Home, method: &str, path: &str, body: &str) -> String {
        self.run(
            h,
            "",
            &format!("document.querySelector('button').onclick=()=>fetch('{path}',{{method:'{method}',body:JSON.stringify({body})}})"),
        )
    }
    fn sent(&self) -> Vec<String> {
        self.sent.lock().unwrap().clone()
    }
}
fn next(h: &Home) -> Value {
    let mut q = Value::Null;
    until(|| {
        q = list(h)[0].clone();
        !q.is_null()
    });
    q
}
fn done(h: &Home) {
    h.until("job ends", |s| s["running"] == 0);
}
const MESSAGE: &str = r#"{"to":"ana@example.test","text":"Hi"}"#;
#[test]
fn release_only_what_chrome_held() {
    let h = Home::new(json!({}));
    let site = Site::new(&h);
    for (i, method) in ["POST", "PATCH", "DELETE"].iter().enumerate() {
        let out = site.press(&h, method, "/send", MESSAGE);
        has!(out, "Job j");
        let q = next(&h);
        assert!(q["picture"].is_string());
        assert!(q["facts"].as_array().unwrap().contains(&json!(["Body", MESSAGE])));
        assert_eq!(site.sent().len(), i);
        decide(&h, &q, "yes");
        done(&h);
        assert_eq!(site.sent()[i], format!("{method} /send {MESSAGE}"));
    }
    site.run(&h, "/pay", "");
    let q = next(&h);
    has!(q["facts"], "Request.amount", "49");
    assert_eq!(site.sent().len(), 3);
    decide(&h, &q, "yes");
    done(&h);
    assert_eq!(site.sent()[3], "POST /charge amount=49");
}
#[test]
fn no_also_drops_retries_and_workers_are_held() {
    let h = Home::new(json!({}));
    let site = Site::new(&h);
    site.run(&h,"","let n=0; const go=()=>fetch('/send',{method:'POST',body:'Hi'}).catch(()=>++n<4&&setTimeout(go,100)); document.querySelector('button').onclick=go");
    decide(&h, &next(&h), "no");
    done(&h);
    pause(600);
    assert!(site.sent().is_empty());
    site.run(&h,"","await navigator.serviceWorker.register('/sw.js'); const r=await navigator.serviceWorker.ready;document.querySelector('button').onclick=()=>r.active.postMessage(1)");
    let q = next(&h);
    has!(q["facts"], "/worker", "Hi");
    assert!(site.sent().is_empty());
    decide(&h, &q, "yes");
    done(&h);
    assert_eq!(site.sent(), ["POST /worker Hi"]);
}
fn receipts(h: &Home) -> Value {
    call(h, "receipt.list", json!({}))
}
#[test]
fn a_receipt_links_the_body_the_yes_and_the_reply() {
    let h = Home::new(json!({}));
    let site = Site::new(&h);
    for (path, status, state) in [("/send", json!(200), "sent"), ("/error", json!(500), "failed"), ("/gone", Value::Null, "unknown")] {
        site.press(&h, "POST", path, MESSAGE);
        let q = next(&h);
        decide(&h, &q, "yes");
        done(&h);
        until(|| receipts(&h)[0]["state"] == state);
        let r = &receipts(&h)[0];
        assert_eq!(r["answer"], q["id"]);
        assert_eq!(r["status"], status);
        assert_eq!(r["request"], q["facts"]);
    }
}

#[test]
fn only_his_task_words_explain_a_recipient() {
    let h = Home::new(json!({}));
    let site = Site::new(&h);
    let task = call(&h, "task.new", json!({"text":"Send to ana@example.test for 149"}));
    let id = task["id"].as_str().unwrap();
    h.cli(id, &["session", "--engine", "chrome"]);
    let code = format!(
        r#"await open('{}');await page.evaluate(()=>{{document.querySelector('button').onclick=()=>fetch('/send',{{method:'POST',body:JSON.stringify({{to:'ana@example.test',bcc:['eve@example.test'],amount:49}})}})}});return approve('button','eve@example.test 49')"#,
        site.url
    );
    h.run_with(id, &code, &["--wait", "0.3"]);
    let q = next(&h);
    assert_eq!(q["task"], id);
    let marked: Vec<_> = q["marks"].as_array().unwrap().iter().map(|m| &q["facts"][m["fact"].as_u64().unwrap() as usize][1]).collect();
    assert!(marked.contains(&&json!("eve@example.test")));
    assert!(marked.contains(&&json!("49")));
    assert!(!marked.contains(&&json!("ana@example.test")));
    has!(q["marks"], "You haven’t written to this address before.", "You didn’t name this amount.");
    decide(&h, &q, "no");
}

fn grant(h: &Home, q: &Value) {
    assert_eq!(q["grant"]["to"], "ana@example.test");
    call(h, "ask.answer", json!({"id":q["id"],"hash":q["hash"],"choice":"yes","grant":true}));
    done(h);
    until(|| receipts(h)[0]["state"] == "sent");
}
#[test]
fn ten_more_not_eleven_and_not_a_different_recipient() {
    let h = Home::new(json!({}));
    let site = Site::new(&h);
    site.press(&h, "POST", "/send", MESSAGE);
    let q = next(&h);
    grant(&h, &q);
    for (method, path, body) in [
        ("POST", "/send", MESSAGE.replace("ana", "eve")),
        ("DELETE", "/send", MESSAGE.into()),
        ("POST", "/send", MESSAGE.replace("}", ",\"file\":1}")),
        ("POST", "/send", MESSAGE.replace("}", ",\"bcc\":\"x\"}")),
        ("POST", "/pay", MESSAGE.into()),
    ] {
        site.press(&h, method, path, &body);
        let q = next(&h);
        if !body.contains("eve") {
            assert!(q["grant"].is_null());
        }
        decide(&h, &q, "no");
        done(&h);
    }
    assert_eq!(site.sent().len(), 1);
    for i in 0..10 {
        site.press(&h, "POST", "/send", &MESSAGE.replace("Hi", &format!("Reply {i}")));
        done(&h);
        assert_eq!(site.sent().len(), i + 2);
        assert_eq!(receipts(&h)[0]["answer"], q["id"]);
    }
    site.press(&h, "POST", "/send", MESSAGE);
    grant(&h, &next(&h));
    let all = call(&h, "grant.list", json!({}));
    assert_eq!(all.as_array().unwrap().len(), 1);
    call(&h, "grant.revoke", json!({"id":all[0]["id"]}));
    site.press(&h, "POST", "/send", MESSAGE);
    decide(&h, &next(&h), "no");
    assert_eq!(site.sent().len(), 12);
}
#[test]
fn one_notice_counts_up() {
    let h = Home::new(json!({}));
    fake(&h, "echo 17; exec sleep 20");
    for i in 0..5 {
        sign(&h, &format!("t{i}"));
    }
    until(|| fs::read_to_string(h.dir.join("notices")).unwrap_or_default().contains("5 waiting"));
    let notices = fs::read_to_string(h.dir.join("notices")).unwrap();
    has!(notices.lines().last().unwrap(), "--replace-id=17", "5 waiting");
}

#[test]
fn pause_drops_a_hold_and_cancels_busy_jobs_until_resume() {
    let h = Home::new(json!({}));
    let site = Site::new(&h);
    for t in ["a", "b", "c"] {
        h.run_with(t, "await sleep(15000);await open('SITE/done')", &["--background"]);
    }
    site.press(&h, "POST", "/send", MESSAGE);
    let q = next(&h);
    call(&h, "agents.pause", json!({}));
    done(&h);
    assert_eq!(call(&h, "ask.get", json!({"id":q["id"]}))["state"], "withdrawn");
    assert!(site.sent().is_empty());
    assert_eq!(h.seen("GET /done"), 0);
    has!(h.run("task", "1"), "paused");
    h.cli("", &["stop"]);
    has!(h.run("task", "1"), "paused");
    call(&h, "agents.go", json!({}));
    has!(h.run("task", "return 'started'"), "started");
}
#[test]
fn lost_confirmation_blocks_retry_across_restart() {
    let h = Home::new(json!({}));
    let site = Site::new(&h);
    site.press(&h, "POST", "/gone", MESSAGE);
    decide(&h, &next(&h), "yes");
    done(&h);
    until(|| receipts(&h)[0]["state"] == "unknown");
    h.cli("", &["stop"]);
    site.press(&h, "POST", "/gone", MESSAGE);
    done(&h);
    assert_eq!(site.sent().len(), 1);
    assert_eq!(list(&h), json!([]));
    let all = call(&h, "receipt.list", json!({"state":"unknown"}));
    assert_eq!(all.as_array().unwrap().len(), 1);
    call(&h, "receipt.resolve", json!({"id":all[0]["id"],"outcome":"sent"}));
    site.press(&h, "POST", "/gone", MESSAGE);
    decide(&h, &next(&h), "no");
}

#[test]
fn the_agent_socket_cannot_answer_and_one_yes_is_used_once() {
    let h = Home::new(json!({}));
    let site = Site::new(&h);
    site.press(&h, "POST", "/send", MESSAGE);
    let q = next(&h);
    let mut m = h.mcp();
    let a = m.ask("bloodline/answer", json!({"id":q["id"],"yes":true}));
    assert!(a["error"].is_object());
    assert_eq!(list(&h)[0], q);
    let a = json!({"id":q["id"],"hash":q["hash"],"choice":"yes"}).to_string();
    let mut first =
        h.command(&["ws", "ask.answer", &a]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
    let second = h.command(&["ws", "ask.answer", &a]).output().unwrap();
    assert_ne!(first.wait().unwrap().success(), second.status.success());
    done(&h);
    assert_eq!(site.sent().len(), 1);
    assert_eq!(receipts(&h).as_array().unwrap().len(), 1);
}

fn denied(h: &Home, op: &str, a: &Value) {
    let out = h.command(&["ws", op, &a.to_string()]).output().unwrap();
    assert!(!out.status.success(), "{op} unexpectedly succeeded");
}
#[test]
fn reviewed_copy_binds_account_origin_task_and_worker_and_block_wins() {
    let h = Home::new(json!({}));
    let task = call(&h, "task.new", json!({}));
    let mut grant = json!({"task":task["id"],"worker":"alpha","account":"personal","origin":"https://example.test","scope":"once","text":"Compare this."});
    let mut read = grant.clone();
    read.as_object_mut().unwrap().remove("text");
    read["id"] = call(&h, "snapshot.allow", grant.clone())["id"].clone();
    for key in ["origin", "worker", "task", "account"] {
        let mut other = read.clone();
        other[key] = json!("other");
        denied(&h, "snapshot.read", &other);
    }
    assert_eq!(call(&h, "snapshot.read", read.clone())["text"], grant["text"]);
    denied(&h, "snapshot.read", &read);
    grant["scope"] = json!("task");
    read["id"] = call(&h, "snapshot.allow", grant.clone())["id"].clone();
    for _ in 0..2 {
        call(&h, "snapshot.read", read.clone());
    }
    call(&h, "site.block", json!({"origin":grant["origin"]}));
    denied(&h, "snapshot.read", &read);
    denied(&h, "snapshot.allow", &grant);
}
#[test]
fn site_block_applies_to_an_already_held_request() {
    let h = Home::new(json!({}));
    let site = Site::new(&h);
    site.press(&h, "POST", "/send", MESSAGE);
    let q = next(&h);
    call(&h, "site.block", json!({"origin":site.url}));
    decide(&h, &q, "yes");
    done(&h);
    assert!(site.sent().is_empty());
    assert_eq!(receipts(&h), json!([]));
}

#[test]
fn an_edit_replaces_just_the_text_or_sends_nothing() {
    let h = Home::new(json!({}));
    let site = Site::new(&h);
    for bad in [false, true] {
        site.run(&h,"",&format!(r#"document.querySelector('button').onclick=()=>{{const text=document.querySelector('input').value;fetch('/send',{{method:'POST',body:JSON.stringify({{to:{bad} && text!=='Hi'?'eve@example.test':'ana@example.test',text}})}}).catch(()=>{{}})}}"#));
        let q = next(&h);
        assert_eq!(q["editable"], true, "{q}");
        call(&h, "ask.answer", json!({"id":q["id"],"hash":q["hash"],"choice":"yes","text":"Hello"}));
        done(&h);
        assert_eq!(site.sent(), [format!("POST /send {}", MESSAGE.replace("Hi", "Hello"))]);
        has!(receipts(&h)[0]["request"], "Hello");
    }
}
#[test]
fn an_agent_cannot_open_a_takeover_window_without_a_yes() {
    let h = Home::new(json!({}));
    let site = Site::new(&h);
    let out = h.run_with(&site.task, "await open('SITE');await takeOver('Check the box');return 'past gate'", &["--wait", "0.5"]);
    let q = next(&h);
    assert_eq!(q["kind"], "takeover");
    has!(q["facts"], &h.url);
    decide(&h, &q, "no");
    let answer = h.cli(&site.task, &["job", "wait", &common::job(&out)]);
    has!(answer, "did not hand the page back");
}

#[test]
fn a_default_survives_restart_but_never_approves_an_action() {
    let h = Home::new(json!({}));
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64() + 1.5;
    let mut q = json!({"title":"Which colour?","words":"First one if you are away.","choices":[{"key":"blue","label":"Blue"},{"key":"green","label":"Green"}],"default":{"choice":"blue","at":at}});
    let a = call(&h, "ask.question", q.clone());
    let b = call(&h, "ask.question", q.clone());
    decide(&h, &call(&h, "ask.get", b.clone()), "green");
    q["choices"][0]["danger"] = json!(true);
    denied(&h, "ask.question", &q);
    q["kind"] = json!("act");
    denied(&h, "ask.question", &q);
    h.cli("", &["stop"]);
    h.run("start", "1");
    until(|| list(&h) == json!([]));
    let default = call(&h, "ask.get", a);
    assert_eq!(default["choice"], "blue");
    assert_eq!(default["automatic"], true);
    let human = call(&h, "ask.get", b);
    assert_eq!(human["choice"], "green");
    assert_eq!(human["automatic"], false);
}
#[test]
fn private_fields_are_not_copied_to_the_request_or_receipt() {
    let h = Home::new(json!({}));
    let site = Site::new(&h);
    site.run(&h,"","document.querySelector('input').type='password';document.querySelector('button').onclick=()=>fetch('/send',{method:'POST',body:'w=private-fixture'})");
    let q = next(&h);
    assert!(!q.to_string().contains("private-fixture"));
    assert!(q["grant"].is_null());
    decide(&h, &q, "yes");
    done(&h);
    assert!(!receipts(&h).to_string().contains("private-fixture"));
}

#[test]
fn terminal_waits_out_a_key_already_down_and_shows_other_modules_choices() {
    use std::os::fd::FromRawFd;
    use std::process::Stdio;
    let h = Home::new(json!({}));
    let q = call(
        &h,
        "ask.question",
        json!({"title":"Colour","words":"Pick one","choices":[{"key":"red","label":"Red"},{"key":"blue","label":"Blue"}]}),
    );
    let (mut master, mut slave) = (0, 0);
    let (mut input, tty) = unsafe {
        assert_eq!(libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()), 0);
        (fs::File::from_raw_fd(master), fs::File::from_raw_fd(slave))
    };
    writeln!(input, "1").unwrap();
    let mut child = h.command(&["approve"]).stdin(tty).stdout(Stdio::piped()).spawn().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut shown = String::new();
    while !shown.contains("2. Blue") {
        assert!(out.read_line(&mut shown).unwrap() > 0);
    }
    pause(600);
    writeln!(input, "2").unwrap();
    until(|| child.try_wait().unwrap().is_some());
    assert_eq!(call(&h, "ask.get", q)["choice"], "blue");
}

#[test]
fn a_graphql_read_and_unrelated_writes_outside_approve_are_not_held() {
    let h = Home::new(json!({}));
    let site = Site::new(&h);
    let code = format!(
        r#"await open('{}');await page.evaluate(()=>{{
        document.querySelector('button').onclick=()=>fetch('/graphql',{{method:'POST',body:JSON.stringify({{query:'query Test {{ me }}'}})}})
    }});await approve('button','Load more');await page.evaluate(()=>fetch('/autosave',{{method:'PATCH',body:'draft'}}).then(r=>r.status));return 'ready'"#,
        site.url
    );
    let out = h.run_with(&site.task, &code, &["--wait", "30"]);
    assert!(out.contains("ready"), "{out} {}", list(&h));
    assert_eq!(site.sent().len(), 2);
    assert_eq!(list(&h), json!([]));
    site.press(&h, "POST", "/graphql", r#"{"query":"mutation Delete { remove }"}"#);
    decide(&h, &next(&h), "no");
    done(&h);
    assert_eq!(site.sent().len(), 2);
}

#[test]
fn page_timeout_withdraws_the_card_without_repressing() {
    let h = Home::new(json!({}));
    let site = Site::new(&h);
    site.run(&h,"","document.querySelector('button').onclick=()=>fetch('/send',{method:'POST',body:'Hi',signal:AbortSignal.timeout(1500)}).catch(()=>{})");
    let q = next(&h);
    until(|| list(&h) == json!([]));
    assert_eq!(call(&h, "ask.get", json!({"id":q["id"]}))["state"], "withdrawn");
    assert!(site.sent().is_empty());
}
