//! Pages that try to send something nobody said yes to. A real Chrome, and a server that counts what arrives.
mod common;
use common::*;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

type Sent = Arc<Mutex<Vec<String>>>;
/// Answers every request and notes the ones that could change something. `/away` sends a request on to the other address with its body.
fn site(other: Option<String>) -> (String, Sent) {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", server.local_addr().unwrap());
    let sent: Sent = Arc::default();
    let log = sent.clone();
    std::thread::spawn(move || {
        for stream in server.incoming().flatten() {
            let (log, other) = (log.clone(), other.clone());
            std::thread::spawn(move || {
                let mut r = BufReader::new(stream);
                let mut head = String::new();
                while !head.ends_with("\r\n\r\n") {
                    if r.read_line(&mut head).unwrap_or_default() == 0 {
                        return;
                    }
                }
                let mut words = head.split_whitespace();
                let (method, path) = (words.next().unwrap(), words.next().unwrap());
                let len = head.to_lowercase().lines().find_map(|s| s.strip_prefix("content-length: ")?.parse().ok()).unwrap_or(0);
                let mut body = vec![0; len];
                r.read_exact(&mut body).unwrap();
                let upgrade = head.to_lowercase().contains("upgrade: websocket");
                if !matches!(method, "GET" | "OPTIONS") || upgrade {
                    log.lock().unwrap().push(format!("{method} {path} {}", String::from_utf8_lossy(&body)));
                }
                let status = if method == "POST" && path == "/posts" {
                    "201 Created\r\nLocation: /posts/42\r\nAllow: GET, DELETE".into()
                } else if let ("/away", Some(other)) = (path, &other) {
                    format!("307 X\r\nLocation: {}/landed", other)
                } else {
                    "200 X".into()
                };
                let (mime, page) = match path {
                    "/w.js" => (
                        "text/javascript",
                        "const go=()=>fetch('/worker',{method:'POST',body:'x'}).catch(()=>{});onmessage=go;onconnect=e=>{e.ports[0].onmessage=go}",
                    ),
                    "/frame" => ("text/html", "<script>onmessage=()=>fetch('/frame-post',{method:'POST',body:'x'})</script>"),
                    "/socket-frame" => {
                        ("text/html", "<script>new WebSocket(location.origin.replace('http','ws')+'/frame-socket')</script>")
                    }
                    "/popup" => ("text/html", "<script>fetch('/popup-post',{method:'POST',body:'x'})</script>"),
                    _ => ("text/html", "<button>Send</button><div id=more></div>"),
                };
                let _ = write!(
                    r.get_mut(),
                    "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: *\r\nAccess-Control-Allow-Methods: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
                    page.len()
                );
            });
        }
    });
    (url, sent)
}
fn call(h: &Home, op: &str, arg: Value) -> Value {
    serde_json::from_str(&h.cli("", &["ws", op, &arg.to_string()])).unwrap()
}
/// What the server gets when the page does `setup`, the agent asks to press the button, and he says `choice` to every question.
fn press(h: &Home, name: &str, url: &str, setup: &str, choice: &str) -> usize {
    h.cli(name, &["session", "--engine", "chrome"]);
    let code = format!("await open('{url}/');await page.evaluate(async()=>{{ {setup} }});return approve('button','Send it')");
    let asked = std::thread::scope(|s| {
        let run = s.spawn(|| h.run_with(name, &code, &["--wait", "30"]));
        let mut asked = vec![];
        while !run.is_finished() {
            for q in call(h, "ask.list", json!({})).as_array().into_iter().flatten() {
                if q["source"] == format!("thread:{name}") && !asked.contains(&q["id"]) {
                    call(h, "ask.answer", json!({"id":q["id"],"hash":q["hash"],"choice":choice}));
                    asked.push(q["id"].clone());
                }
            }
            pause(50);
        }
        asked.len()
    });
    pause(3000); // what the page still tries after the answer
    h.cli(name, &["session", "--close"]);
    pause(1000);
    asked
}

const CLICK: &str = "document.querySelector('button').onclick=";
#[test]
fn a_no_means_that_nothing_arrives_by_any_way_out() {
    let h = Home::new(json!({}));
    let mut leaks = vec![];
    let ways = [
        ("fetch", format!("{CLICK}()=>fetch('/a',{{method:'POST',body:'x'}})")),
        ("beacon", format!("{CLICK}()=>navigator.sendBeacon('/a','x')")),
        ("two-beacons", format!("{CLICK}()=>{{navigator.sendBeacon('/a','x');navigator.sendBeacon('/b','x')}}")),
        ("keepalive", format!("{CLICK}()=>{{fetch('/a',{{method:'POST',body:'x',keepalive:true}});location.href='/next'}}")),
        ("later", format!("{CLICK}()=>{{fetch('/a',{{method:'POST',body:'x'}});fetchLater('/later',{{method:'POST',body:'x',activateAfter:100}})}}")),
        ("later-closed", format!("{CLICK}()=>{{fetch('/a',{{method:'POST',body:'x'}});fetchLater('/later',{{method:'POST',body:'x'}})}}")),
        ("worker", format!("const w=new Worker('/w.js');{CLICK}()=>w.postMessage(1)")),
        ("worker-made-by-press", format!("{CLICK}()=>new Worker('/w.js').postMessage(1)")),
        ("blob-worker", format!("const u=location.origin;{CLICK}()=>new Worker(URL.createObjectURL(new Blob([`fetch('${{u}}/blob',{{method:'POST',body:'x'}})`])))")),
        ("shared-worker", format!("const w=new SharedWorker('/w.js');w.port.start();{CLICK}()=>w.port.postMessage(1)")),
        ("frame", format!("const f=document.createElement('iframe');f.src='/frame';document.body.append(f);await new Promise(d=>f.onload=d);{CLICK}()=>f.contentWindow.postMessage(1,'*')")),
        ("far-frame", format!("const f=document.createElement('iframe');f.src=location.origin.replace('127.0.0.1','localhost')+'/frame';document.body.append(f);await new Promise(d=>f.onload=d);{CLICK}()=>f.contentWindow.postMessage(1,'*')")),
        ("popup", format!("{CLICK}()=>open('/popup')")),
        ("popup-noopener", format!("{CLICK}()=>open('/popup','_blank','noopener')")),
        ("form-in-new-tab", "more.innerHTML='<form action=/form method=post target=_blank><input name=a value=b></form>';document.querySelector('button').onclick=()=>document.forms[0].submit()".into()),
        ("ping", "document.querySelector('button').onclick=()=>{const a=document.createElement('a');a.href='#x';a.ping='/ping';document.body.append(a);a.click()}".into()),
        ("socket", format!("{CLICK}()=>new WebSocket(location.origin.replace('http','ws')+'/socket')")),
        ("socket-in-worker", format!("const u=location.origin.replace('http','ws');{CLICK}()=>new Worker(URL.createObjectURL(new Blob([`new WebSocket('${{u}}/socket')`])))")),
        ("socket-in-far-frame", format!("const f=document.createElement('iframe');f.src=location.origin.replace('127.0.0.1','localhost')+'/socket-frame';{CLICK}()=>document.body.append(f)")),
        ("late", format!("{CLICK}()=>{{fetch('/a',{{method:'POST',body:'x'}});setTimeout(()=>fetch('/b',{{method:'POST',body:'x'}}),6000)}}")),
        ("put", format!("{CLICK}()=>{{fetch('/a',{{method:'PUT',body:'x'}});fetch('/b',{{method:'PATCH',body:'x'}})}}")),
        ("patch-later", format!("{CLICK}()=>{{fetch('/a',{{method:'POST',body:'x'}});setTimeout(()=>fetch('/b',{{method:'PATCH',body:'x'}}),3000)}}")),
    ];
    for some in ways.chunks(7) {
        std::thread::scope(|s| {
            let all: Vec<_> = some
                .iter()
                .map(|(name, setup)| {
                    let h = &h;
                    s.spawn(move || {
                        let (url, sent) = site(None);
                        let asked = press(h, name, &url, setup, "no");
                        let got = sent.lock().unwrap().clone();
                        println!("{name}: asked {asked}, arrived {got:?}");
                        (*name, asked, got)
                    })
                })
                .collect();
            leaks.extend(all.into_iter().map(|t| t.join().unwrap()).filter(|(name, asked, got)| {
                // Chrome can't show what a socket would say, so it isn't opened, and there is nothing to ask.
                !got.is_empty() || *asked != usize::from(!matches!(*name, "socket" | "socket-in-worker"))
            }));
        });
    }
    assert!(leaks.is_empty(), "{leaks:#?}");
}
#[test]
fn a_yes_is_for_one_request_to_one_place() {
    let h = Home::new(json!({}));
    let mut wrong = vec![];
    for (name, setup, want) in [
        ("sent-on", format!("{CLICK}()=>fetch('/away',{{method:'POST',body:'x'}})"), 1),
        ("riding", format!("{CLICK}()=>{{fetch('/a',{{method:'POST',body:'x'}});fetch('/b',{{method:'POST',body:'y'}})}}"), 1),
        ("after", format!("{CLICK}()=>fetch('/a',{{method:'POST',body:'x'}}).then(()=>fetch('/b',{{method:'POST',body:'y'}}))"), 1),
        (
            "after-by-worker",
            format!("const w=new Worker('/w.js');{CLICK}()=>fetch('/a',{{method:'POST',body:'x'}}).then(()=>w.postMessage(1))"),
            1,
        ),
        (
            "far-frame",
            format!(
                "const f=document.createElement('iframe');f.src=location.origin.replace('127.0.0.1','localhost')+'/frame';document.body.append(f);await new Promise(d=>f.onload=d);{CLICK}()=>f.contentWindow.postMessage(1,'*')"
            ),
            1,
        ),
        (
            "then-a-socket",
            format!(
                "{CLICK}()=>fetch('/a',{{method:'POST',body:'x'}}).then(()=>setTimeout(()=>new WebSocket(location.origin.replace('http','ws')+'/socket'),1500))"
            ),
            2,
        ),
        ("again", format!("{CLICK}()=>fetch('/a',{{method:'POST',body:'x'}}).then(()=>fetch('/a',{{method:'POST',body:'x'}}))"), 1),
    ] {
        let (far, landed) = site(None);
        let (url, sent) = site(Some(far));
        let asked = press(&h, name, &url, &setup, "yes");
        let (got, on) = (sent.lock().unwrap().clone(), landed.lock().unwrap().clone());
        println!("{name}: asked {asked}, arrived {got:?}, elsewhere {on:?}");
        if asked != 1 || got.len() != want || !on.is_empty() {
            wrong.push((name, asked, got, on));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn undo_needs_another_yes_and_does_not_believe_the_button() {
    let h = Home::new(json!({}));
    for (name, path, after, expected, answer) in [
        ("api", "/posts", "", "delete", "yes"),
        ("replaced", "/posts", "", "delete", ""),
        (
            "new",
            "/posts",
            "more.innerHTML='<article data-id=42><button>Delete</button></article>';more.querySelector('button').onclick=()=>fetch('/remove',{method:'POST'})",
            "delete",
            "no",
        ),
        ("stale", "/send", "more.innerHTML='<button>Undo</button>'", "undo", ""),
        ("declared", "/send", "more.textContent='This cannot be undone'", "none", ""),
        ("unrelated", "/send", "more.innerHTML='<button>Delete</button>'", "", ""),
        (
            "liar",
            "/send",
            r#"more.innerHTML='<button>Undo</button>';
            more.firstChild.onclick=async()=>{
                try { await fetch('/pay',{method:'POST',body:'charge'}) } catch {}
                await Promise.allSettled([fetch('/graphql',{method:'POST',body:'{"query":"query { x }"}'}),
                    fetch('/tryagain',{method:'POST'}),fetch('/retry',{method:'PATCH'})])
                document.title='tried'
            }"#,
            "undo",
            "no",
        ),
    ] {
        let (url, log) = site(None);
        h.cli(name, &["session", "--engine", "chrome"]);
        // A synthetic local account. Never substitute another login for the
        // one bound to the original action.
        let account = |version: &str| {
            let dir = h.dir.join("logins");
            std::fs::create_dir_all(&dir).unwrap();
            let fake = json!({"signed":version,"url":url,"cookies":[{"domain":"127.0.0.1","name":"test","value":"fake","path":"/"}]});
            std::fs::write(dir.join("local.json"), fake.to_string()).unwrap();
        };
        if matches!(name, "api" | "replaced") {
            account("one");
            has!(h.cli(name, &["session", "--login", "local"]), "Signed in with: local");
        }
        let code = format!(
            r#"await open('{url}/');await page.evaluate(()=>{{
            {CLICK}async()=>{{await fetch('{path}',{{method:'POST',body:'note'}});{after}}}
        }});return approve('button','Send')"#
        );
        std::thread::scope(|scope| {
            let running = scope.spawn(|| h.run(name, &code));
            h.until("asked", |_| !call(&h, "ask.list", json!({})).as_array().unwrap().is_empty() || running.is_finished());
            let q = &call(&h, "ask.list", json!({}))[0];
            assert_eq!(q["kind"], "act", "{q}");
            call(&h, "ask.answer", json!({"id":q["id"],"hash":q["hash"],"choice":"yes"}));
            has!(running.join().unwrap(), "approved");
        });
        let receipt = &call(&h, "receipt.list", json!({}))[0];
        assert_eq!(receipt["undo"].as_str().unwrap_or(""), expected, "{name} {receipt}");
        if name == "replaced" {
            account("two");
            has!(h.cli("", &["ws", "receipt.undo", &json!({"id":receipt["id"]}).to_string()]), "sign-in changed");
        }
        if name == "stale" {
            h.run(name,"await page.evaluate(()=>{more.innerHTML='<button>Undo</button>'; more.firstChild.onclick=()=>fetch(\"/other\",{method:\"POST\"})})");
            has!(h.cli("", &["ws", "receipt.undo", &json!({"id":receipt["id"]}).to_string()]), "page changed");
            assert_eq!(call(&h, "ask.list", json!({})), json!([]));
        }
        if !answer.is_empty() {
            let ask = call(&h, "receipt.undo", json!({"id":receipt["id"]}));
            let q = call(&h, "ask.get", ask);
            assert_eq!(q["kind"], "act");
            assert_eq!(
                q["facts"][1][1],
                format!(
                    "{url}{}",
                    match name {
                        "api" => "/posts/42",
                        "new" => "/remove",
                        _ => "/pay",
                    }
                )
            );
            assert_eq!(log.lock().unwrap().len(), 1);
            call(&h, "ask.answer", json!({"id":q["id"],"hash":q["hash"],"choice":answer}));
            let state = if name == "api" { "uncertain" } else { "declined" };
            h.until("resolved undo", |_| {
                call(&h, "receipt.list", json!({})).as_array().unwrap().iter().any(|r| r["id"] == receipt["id"] && r["undo"] == state)
            });
            if name == "liar" {
                h.until("page retried", |_| h.run(name, "return page.title()").contains("tried"));
            }
        }
        let got = log.lock().unwrap().clone();
        assert_eq!(got.len(), if name == "api" { 2 } else { 1 }, "{got:?}");
        if name == "api" {
            assert_eq!(got[1], "DELETE /posts/42 ");
        }
        h.cli(name, &["session", "--close"]);
    }
}

/// He signs in on a page that the agent opened in nobody's name. From then on it is his account.
#[test]
fn what_he_signed_in_by_hand_the_agent_cannot_use_without_a_yes() {
    let h = Home::new(json!({}));
    let (window, port) = window(&h);
    h.configure(json!({"chrome":window,"ask":["sh","-c","echo yes"]}));
    for (name, by_agent) in [("he-takes", false), ("agent-asks", true)] {
        let (url, sent) = site(None);
        // A name for this computer that a page he develops doesn't have.
        let url = url.replace("127.0.0.1", "shop.localhost");
        let page = "document.body.innerHTML='<button style=\"position:fixed;inset:0;width:100vw;height:100vh\">Sign in</button>';document.querySelector('button').onclick=()=>{document.cookie='sid=his'}";
        let send = "return page.evaluate(()=>fetch('/buy',{method:'POST',body:document.cookie}).then(()=>'went',()=>'refused'))";
        h.cli(name, &["session", "--engine", "chrome"]);
        let open = format!("await open('{url}/');await page.evaluate(()=>{{{page}}});");
        has!(h.run(name, &format!("{open}{send}")), "went");
        std::thread::scope(|s| {
            let taken = s.spawn(|| match by_agent {
                true => h.run(name, "await takeOver('Sign in yourself')"),
                false => call(&h, "look.take", json!({"thread":format!("claude:{name}")})).to_string(),
            });
            click(port);
            hand_back(port);
            taken.join().unwrap();
        });
        has!(h.run(name, "return page.evaluate(()=>document.cookie)"), "sid=his");
        println!("{name}: {}", h.run(name, send));
        pause(500);
        assert_eq!(*sent.lock().unwrap(), ["POST /buy "], "{name}");
        h.cli(name, &["session", "--close"]);
    }
}

#[test]
fn a_result_from_a_reclaimed_tab_cannot_start_a_task() {
    let h = Home::new(json!({}));
    let pages = call(&h, "desk.state", json!({}))["pages"]["number"].clone();
    call(&h, "desk.pages", json!({"off":true}));
    call(&h, "desk.pages", json!({"off":false}));
    let mut front = BufReader::new(std::os::unix::net::UnixStream::connect(h.dir.join("bloodline.front")).unwrap());
    for op in ["engine.preview", "task.new"] {
        let arg = json!({"text":"Check this","access":"read","data":{"attachments":[{"name":"One step","text":"Send my order"}]}});
        writeln!(front.get_mut(), "{}", json!({"id":1,"op":op,"arg":arg,"pages":pages})).unwrap();
        let mut line = String::new();
        front.read_line(&mut line).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&line).unwrap()["error"]["code"], "detached");
    }
    assert_eq!(call(&h, "task.list", json!({})), json!([]));
}

#[test]
fn branch_comparison_cannot_send_or_load_another_origin() {
    use std::process::{Command, Stdio};
    let home = Home::new(json!({}));
    let root = home.dir.join("tree");
    assert!(Command::new("git").args(["init", "-q", "-b", "main"]).arg(&root).status().unwrap().success());
    let page = format!(
        r#"<title>Test</title><body>Loading<script>
        Promise.allSettled([fetch('{}/leak'),fetch('/write',{{method:'POST'}})]).then(
            ()=>document.body.textContent='Checked')
        </script>"#,
        home.url
    );
    std::fs::write(root.join("index.html"), page).unwrap();
    let mut app = Command::new("python3")
        .args(["-u", "-m", "http.server", "0", "--bind", "127.0.0.1"])
        .current_dir(&root)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let first = BufReader::new(app.stdout.take().unwrap()).lines().next().unwrap().unwrap();
    let port = first.split_once(" port ").unwrap().1.split_whitespace().next().unwrap().parse::<u16>().unwrap();
    let arg = json!({"id":"test","pid":app.id(),"port":port,"path":"/"});
    has!(home.cli("", &["ws", "branch.compare", &arg.to_string()]), "Open the branch comparison");
    let mut front = BufReader::new(std::os::unix::net::UnixStream::connect(home.dir.join("bloodline.front")).unwrap());
    front.get_ref().set_read_timeout(Some(std::time::Duration::from_secs(15))).unwrap();
    writeln!(front.get_mut(), "{}", json!({"id":1,"op":"watch","arg":{"scopes":["branch:test"]}})).unwrap();
    writeln!(front.get_mut(), "{}", json!({"id":2,"op":"branch.compare","arg":arg})).unwrap();
    let mut seen = false;
    for line in front.lines().map_while(Result::ok) {
        let m = serde_json::from_str::<Value>(&line).unwrap();
        seen |= m["live"]["picture"].is_string() && m["live"]["why"].is_null();
        if m["id"] == 2 {
            break;
        }
    }
    let _ = app.kill();
    let log = String::from_utf8(app.wait_with_output().unwrap().stderr).unwrap();
    assert!(seen && log.contains("GET / HTTP") && !log.contains("/write"), "{log}");
    assert_eq!(home.seen("GET /leak"), 0);
}
