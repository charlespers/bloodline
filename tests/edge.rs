//! What the panel needs of the daemon, through the front socket, the task's own tools, Chrome and a local site. Only the plan is a
//! stand-in: it makes the calls written in the message, one per line, and answers with what they said.
mod common;
use common::{Home, pause};
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CLAUDE: &str = include_str!("common/claude.py");

struct Front(BufReader<UnixStream>);
impl Front {
    fn new(h: &Home) -> Self {
        let path = h.dir.join("claude");
        fs::write(&path, CLAUDE).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        let mut first = h.command(&["ws", "task.list"]);
        first.env("HOME", &h.dir).env("PATH", format!("{}:/usr/local/bin:/usr/bin:/bin", h.dir.display()));
        assert!(first.output().unwrap().status.success());
        let link = UnixStream::connect(h.dir.join("bloodline.front")).unwrap();
        link.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let mut f = Self(BufReader::new(link));
        f.ok("engine.enable", json!({"id":"claude"}));
        f
    }
    fn call(&mut self, op: &str, arg: Value) -> Value {
        writeln!(self.0.get_mut(), "{}", json!({"id":1,"op":op,"arg":arg})).unwrap();
        let mut line = String::new();
        self.0.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
    fn ok(&mut self, op: &str, arg: Value) -> Value {
        let mut v = self.call(op, arg);
        assert!(v.get("ok").is_some(), "{op}: {v}");
        v["ok"].take()
    }
    fn until(&mut self, op: &str, arg: Value, test: impl Fn(&Value) -> bool) -> Value {
        let start = Instant::now();
        loop {
            let v = self.ok(op, arg.clone());
            if test(&v) {
                return v;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "{op}: {v}");
            pause(20);
        }
    }
    fn asked(&mut self) -> Value {
        self.until("ask.list", json!({}), |v| !v[0].is_null())[0].take()
    }
    fn answer(&mut self, q: &Value, more: Value) {
        let mut a = json!({"id":q["id"],"hash":q["hash"],"choice":"yes"});
        a.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        self.ok("ask.answer", a);
    }
    fn done(&mut self, id: &Value) -> Value {
        // A routine's task is done a moment before its answer is.
        let whole = |v: &Value| v["messages"].as_array().unwrap().last().is_some_and(|m| m["role"] == "agent" && m["state"] == "done");
        let v = self.until("task.get", json!({"id":id}), |v| v["task"]["state"] == "done" && whole(v));
        v["messages"].as_array().unwrap().last().unwrap()["text"].clone()
    }
}

/// A mail page as most are written: a form without a method, sent by a script. /to/NAME writes to that person.
struct Mail {
    url: String,
    sent: Arc<Mutex<Vec<String>>>,
}
fn mail() -> Mail {
    let on = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", on.local_addr().unwrap());
    let sent: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = sent.clone();
    std::thread::spawn(move || {
        for stream in on.incoming().flatten() {
            let log = log.clone();
            std::thread::spawn(move || {
                let mut r = BufReader::new(stream);
                let (mut first, mut length) = (String::new(), 0);
                r.read_line(&mut first).unwrap_or_default();
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or_default() <= 2 {
                        break;
                    }
                    if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap()
                    }
                }
                let path = first.split(' ').nth(1).unwrap_or_default().to_string();
                if first.starts_with("POST") {
                    let mut body = vec![0; length];
                    r.read_exact(&mut body).unwrap();
                    log.lock().unwrap().push(String::from_utf8(body).unwrap());
                }
                let who = path.strip_prefix("/to/").unwrap_or("ana");
                let form = r#"<meta charset=utf-8><title>Mail</title><form method=post action=/mail><input name=to value="ana@example.test">
                    <input name=subject value="Your order"><textarea name=message>Hi
Ana</textarea><button>Send reply</button></form>"#;
                let page = if path == "/form" {
                    form.to_string()
                } else {
                    format!(
                        r#"<title>Mail</title><form><label>To <input name=to value="{who}@example.test"></label>
                    <label>Text <textarea name=text>Hi</textarea></label><button>Send</button></form>
                    <script>document.forms[0].onsubmit=e=>{{e.preventDefault();const f=e.target;fetch('/send',{{method:'POST',
                    body:JSON.stringify({{to:f.to.value,text:f.text.value}})}})}}</script>"#
                    )
                };
                let _ = write!(
                    r.get_mut(),
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
                    page.len()
                );
            });
        }
    });
    Mail { url, sent }
}

#[test]
fn a_task_sends_five_more_on_one_yes_and_asks_for_anyone_else() {
    let h = Home::new(json!({}));
    let mut f = Front::new(&h);
    let m = mail();
    let one = |who: &str, why: &str| format!("read {}/to/{who}\npress Send because {why}\n", m.url);
    let text = format!("{}{}{}{}", one("ana", "First"), one("ana", "Second, in other words"), one("ana", "Third"), one("eve", "Now Eve"));
    let id = f.ok("task.new", json!({"engine":"claude","text":text}))["id"].take();

    let q = f.asked();
    assert_eq!(q["kind"], "act", "he gave the address himself, so reading it is no question: {q}");
    assert!(q["title"].as_str().unwrap().starts_with("Send on 127.0.0.1:"), "{q}");
    assert_eq!(q["choices"][0]["label"], "Send");
    assert_eq!(q["grant"]["to"], "ana@example.test");
    assert_eq!(q["editable"], true, "a label around the field doesn't make the draft part of its name: {q}");
    // He named the site and asked to send something. The person is another matter.
    let marked: Vec<_> =
        q["marks"].as_array().unwrap().iter().map(|k| q["facts"][k["fact"].as_u64().unwrap() as usize][0].as_str().unwrap()).collect();
    assert_eq!(marked, ["Request.to"]);
    f.answer(&q, json!({"grant":5}));

    // The second and third went without a question, and nor was reading their pages.
    let q = f.until("ask.list", json!({}), |v| v[0]["kind"] == "act")[0].take();
    assert_eq!(q["grant"]["to"], "eve@example.test", "{q}");
    assert_eq!(m.sent.lock().unwrap().len(), 3);
    assert_eq!(f.ok("grant.list", json!({"task":id}))[0]["remaining"], 3);
    f.answer(&q, json!({"choice":"no"}));

    let v = f.until("task.get", json!({"id":id}), |v| v["task"]["state"] == "failed");
    assert_eq!(v["task"]["line"], "Earlier requests sent: 3. Not sent: you said no.");
    assert_eq!(m.sent.lock().unwrap().len(), 3);
    let all = f.ok("receipt.list", json!({"task":id}));
    let ids: std::collections::HashSet<_> = all.as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap()).collect();
    assert_eq!(ids.len(), 3, "each send has its own receipt");
}

#[test]
fn an_edited_text_goes_out_and_the_agent_is_told() {
    let h = Home::new(json!({}));
    let mut f = Front::new(&h);
    let m = mail();
    let id = f.ok("task.new", json!({"engine":"claude","text":format!("read {}/\npress Send because Asked to", m.url)}))["id"].take();
    let q = f.asked();
    f.answer(&q, json!({"text":"Hello Ana"}));
    let said = f.done(&id);
    assert_eq!(*m.sent.lock().unwrap(), [r#"{"to":"ana@example.test","text":"Hello Ana"}"#]);
    assert!(said.as_str().unwrap().contains(r#""text_the_user_sent_instead":"Hello Ana""#), "{said}");
}

#[test]
fn the_list_says_what_came_of_a_task() {
    let h = Home::new(json!({}));
    let mut f = Front::new(&h);
    let id = f.ok("task.new", json!({"engine":"claude","text":"# A **short** answer"}))["id"].take();
    assert_eq!(f.done(&id), "# A **short** answer");
    assert_eq!(f.ok("task.get", json!({"id":id}))["task"]["line"], "A short answer");
}

fn thread_row(f: &mut Front, state: &str) -> Value {
    f.until("thread.list", json!({}), |v| v[0]["state"] == state)[0].take()
}
/// Answers as T3 Code 0.1.18 does. The commands are those of its own contract, orchestrationV2.ts.
#[test]
fn a_t3_thread_is_stopped_nudged_and_opened_where_it_lives() {
    use tungstenite::Message;
    let h = Home::new(json!({}));
    let secret = h.dir.join("secret-tool");
    fs::write(&secret, "#!/bin/sh\necho test-only\n").unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o700)).unwrap();
    let mut f = Front::new(&h);
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    let (tx, commands) = std::sync::mpsc::channel::<Value>();
    std::thread::spawn(move || {
        let (mut first, _) = server.accept().unwrap();
        let _ = first.read(&mut [0u8; 2048]);
        let body = json!({"serverVersion":"0.1.18","orchestrationProtocolVersion":2,"environmentId":"local"}).to_string();
        write!(first, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        drop(first);
        let mut s = tungstenite::accept(server.accept().unwrap().0).unwrap();
        while let Ok(m) = s.read() {
            let Ok(text) = m.to_text() else { continue };
            let Ok(r) = serde_json::from_str::<Value>(text) else { continue };
            let say = |v: Value| Message::text(v.to_string());
            if r["tag"] == "orchestration.subscribeShell" {
                let thread = json!({"id":"abc","projectId":"p","title":"Loop","status":"running","pendingRuntimeRequest":null});
                let all = json!({"kind":"snapshot","snapshot":{"projects":[{"id":"p","workspaceRoot":"/project"}],"threads":[thread]}});
                s.send(say(json!({"_tag":"Chunk","requestId":r["id"],"values":[all]}))).unwrap();
            } else if r["tag"] == "orchestration.dispatchCommand" {
                let refused = r["payload"]["text"] == "refuse";
                let _ = tx.send(r["payload"].clone());
                s.send(say(
                    json!({"_tag":"Exit","requestId":r["id"],"exit":{"_tag":if refused{"Failure"}else{"Success"},"value":{"sequence":1}}}),
                ))
                .unwrap();
            }
        }
    });
    f.ok("t3.connect", json!({"port":port}));
    let row = thread_row(&mut f, "working");
    assert_eq!(row["id"], "t3:abc");
    f.until("t3.status", json!({}), |v| v["state"] == "connected");
    let act = |f: &mut Front, action: &str, text: Option<&str>| f.call("thread.act", json!({"id":"t3:abc","action":action,"text":text}));
    assert_eq!(act(&mut f, "open", None)["ok"]["url"], format!("http://127.0.0.1:{port}/local/abc"));
    act(&mut f, "stop", None)["ok"].as_object().unwrap();
    let c = commands.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!((&c["type"], &c["threadId"]), (&json!("thread.stop"), &json!("abc")));
    assert_eq!(act(&mut f, "nudge", Some(" "))["error"]["message"], "Write what to tell it.");
    act(&mut f, "nudge", Some("Try the other way"))["ok"].as_object().unwrap();
    let c = commands.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!((&c["type"], &c["text"], &c["createdBy"]), (&json!("message.dispatch"), &json!("Try the other way"), &json!("user")));
    // A refusal is told, and the connection lasts.
    assert!(act(&mut f, "nudge", Some("refuse"))["error"]["message"].as_str().unwrap().contains("didn’t take it"));
    act(&mut f, "stop", None)["ok"].as_object().unwrap();
}

#[test]
#[cfg(target_os = "linux")]
fn a_terminal_agent_comes_forward_or_says_how_to_go_on() {
    use std::os::unix::net::UnixListener;
    use std::process::{Command, Stdio};
    let h = Home::new(json!({}));
    // A Hyprland with one window: that of this test, from which the agent is started.
    let hypr = h.dir.join("run/hypr/one");
    fs::create_dir_all(&hypr).unwrap();
    fs::write(hypr.join("hyprland.lock"), "").unwrap();
    let _events = UnixListener::bind(hypr.join(".socket2.sock")).unwrap();
    let on = UnixListener::bind(hypr.join(".socket.sock")).unwrap();
    let (tx, asked) = std::sync::mpsc::channel::<String>();
    let me = std::process::id();
    std::thread::spawn(move || {
        for mut link in on.incoming().flatten() {
            let mut b = [0; 512];
            let n = link.read(&mut b).unwrap_or(0);
            let what = String::from_utf8_lossy(&b[..n]).to_string();
            let clients = json!([{"pid":me,"address":"0xabc","class":"Alacritty","title":"x"}]).to_string();
            let _ = link.write_all(if what == "j/clients" { clients.as_bytes() } else { b"{}" });
            let _ = tx.send(what);
        }
    });
    let mut start = h.command(&["ws", "thread.list"]);
    assert!(start.env("XDG_RUNTIME_DIR", h.dir.join("run")).output().unwrap().status.success());
    let link = UnixStream::connect(h.dir.join("bloodline.front")).unwrap();
    link.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let mut f = Front(BufReader::new(link));
    let agent = h.dir.join("claude");
    fs::write(&agent, "#!/bin/sh\nprintf '%s' \"$EVENT\" | \"$BIN\" hook claude\nsleep 20\n").unwrap();
    fs::set_permissions(&agent, fs::Permissions::from_mode(0o700)).unwrap();
    let event = json!({"hook_event_name":"UserPromptSubmit","session_id":"s1","cwd":"/tmp/it's","prompt":"Fix it"});
    let bin = std::env::var("BLOODLINE").unwrap_or_else(|_| env!("CARGO_BIN_EXE_bloodline").into());
    let mut child = Command::new(&agent)
        .env("EVENT", event.to_string())
        .env("BIN", bin)
        .env("BLOODLINE_HOME", &h.dir)
        .env_remove("T3CODE_THREAD_ID")
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    thread_row(&mut f, "working");
    let open = |f: &mut Front| f.call("thread.act", json!({"id":"claude:s1","action":"open"}));
    // The row is there a moment before the process it belongs to.
    f.until("thread.act", json!({"id":"claude:s1","action":"open"}), |v| *v == json!({"shown":true}));
    let mut last = String::new();
    while let Ok(what) = asked.recv_timeout(Duration::from_secs(5)) {
        last = what;
        if last.contains("focus") {
            break;
        }
    }
    assert!(last.contains("address:0xabc"), "{last}");
    assert_eq!(f.call("thread.act", json!({"id":"claude:s1","action":"stop"}))["error"]["code"], "blocked");
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(open(&mut f)["ok"]["command"], r"cd '/tmp/it'\''s' && claude --resume s1");
}

fn page(f: &mut Front, text: &str) -> Value {
    use std::process::{Command, Stdio};
    let mut b = Command::new("base64").arg("-w0").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    b.stdin.take().unwrap().write_all(text.as_bytes()).unwrap();
    let data = String::from_utf8(b.wait_with_output().unwrap().stdout).unwrap();
    f.ok("blob.put", json!({"type":"text/plain","name":"page","data":data,"last":true}))["id"].take()
}
#[test]
fn a_refused_turn_goes_on_at_the_reset_with_its_pages_or_moves_to_the_other_plan() {
    let h = Home::new(json!({}));
    let mut f = Front::new(&h);
    let blob = page(&mut f, "Bairro costs 95");
    let reset = bloodline_now() as i64 + 3;
    let data = json!({"attach":[{"kind":"tab","title":"Hotels","url":"http://127.0.0.1/hotels","text":blob}]});
    let id = f.ok("task.new", json!({"engine":"claude","text":format!("limit {reset}"),"data":data}))["id"].take();
    f.until("task.get", json!({"id":id}), |v| v["task"]["state"] == "stuck");
    // Claude Code gave a time and no share. The time is what counts.
    assert_eq!(f.ok("engine.list", json!({})).as_array().unwrap().iter().find(|e| e["id"] == "claude").unwrap()["retryAt"], reset);

    // The other plan would get the page too, and he sees that before.
    let db = rusqlite::Connection::open(h.dir.join("workspace.db")).unwrap();
    db.execute("UPDATE task SET engine='codex' WHERE id=?", [id.as_str()]).unwrap();
    let seen = f.ok("engine.handoff", json!({"id":id,"engine":"claude","text":"Which is cheapest?"}));
    assert!(seen["input"].as_str().unwrap().contains("Bairro costs 95"), "{seen}");
    db.execute("UPDATE task SET engine='claude' WHERE id=?", [id.as_str()]).unwrap();

    let at = f.ok("engine.later", json!({"id":id}))["at"].as_f64().unwrap();
    assert!(at >= reset as f64 + 60. && at <= reset as f64 + 120., "{at} after {reset}");
    assert_eq!(f.ok("engine.later", json!({"id":id}))["at"], at, "twice is once");
    let task = f.ok("task.get", json!({"id":id}));
    assert_eq!(task["task"]["state"], "idle", "it doesn't wait for him any more");
    f.ok("engine.later", json!({"id":id,"cancel":true}));
    assert_eq!(f.ok("routine.list", json!({"task":id})), json!([]));
    db.execute("UPDATE task SET state='stuck' WHERE id=?", [id.as_str()]).unwrap();
    f.ok("engine.later", json!({"id":id}));

    while bloodline_now() < reset as f64 {
        pause(50)
    }
    fs::write(h.dir.join("free"), "").unwrap();
    let routine = f.ok("routine.list", json!({"task":id}))[0].take();
    f.ok("routine.set", json!({"id":routine["id"],"next_due":bloodline_now() - 1.}));
    f.ok("routine.tick", json!({}));
    let said = f.done(&id);
    assert!(said.as_str().unwrap().contains("Bairro costs 95"), "{said}");
    assert_eq!(f.ok("routine.list", json!({"task":id,"enabled":true})), json!([]), "once");
}
fn bloodline_now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs_f64()
}

#[test]
fn a_plain_mail_form_can_be_edited_too_with_its_subject_left_alone() {
    let h = Home::new(json!({}));
    let mut f = Front::new(&h);
    let m = mail();
    let id =
        f.ok("task.new", json!({"engine":"claude","text":format!("read {}/form\npress Send reply because Asked to", m.url)}))["id"].take();
    let q = f.asked();
    assert!(q["title"].as_str().unwrap().starts_with("Send reply on 127.0.0.1:"), "{q}");
    assert_eq!(q["editable"], true, "{q}");
    assert!(q["grant"].is_null(), "a form with more in it than a message asks each time");
    f.answer(&q, json!({"text":"Dear Ana,\nit costs 5 € & ships today."}));
    let said = f.done(&id);
    assert_eq!(
        *m.sent.lock().unwrap(),
        ["to=ana%40example.test&subject=Your+order&message=Dear+Ana%2C%0D%0Ait+costs+5+%E2%82%AC+%26+ships+today."],
        "{said}"
    );
}

/// Each turn of a task has a browser of its own. He looks at the task, and must not have to know that.
#[test]
fn a_tasks_page_is_seen_and_listed_under_the_task() {
    let h = Home::new(json!({}));
    let mut f = Front::new(&h);
    let m = mail();
    let id = f.ok("task.new", json!({"engine":"claude","text":format!("read {}/to/ana\nwait 30", m.url)}))["id"].take();
    let thread = format!("task-{}", id.as_str().unwrap());
    let own = |v: &Value| v.as_array().unwrap().iter().any(|s| s["thread"] == *thread && s["open"] == true && !s["tabs"].is_null());
    f.until("look.list", json!({}), own);
    let mut eye = BufReader::new(UnixStream::connect(h.dir.join("bloodline.front")).unwrap());
    eye.get_ref().set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    writeln!(eye.get_mut(), "{}", json!({"id":1,"op":"watch","arg":{"scopes":[format!("look:{thread}")]}})).unwrap();
    let mut line = String::new();
    eye.read_line(&mut line).unwrap();
    assert_eq!(f.ok("look.start", json!({"task":id}))["key"], *thread);
    // Before that it may say there is no page yet, or show the empty one.
    while !(line.contains("\"picture\"") && line.contains("/to/ana")) {
        line.clear();
        assert_ne!(eye.read_line(&mut line).unwrap(), 0);
    }
}
