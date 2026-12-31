mod common;
use common::*;
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::process::Command;

fn installed() -> bool {
    Command::new("firefox").arg("--version").output().is_ok_and(|o| o.status.success())
}
fn fox(h: &Home, t: &str) {
    has!(h.cli(t, &["session", "--engine", "firefox"]), "Engine: firefox");
}

#[test]
fn separate_pages_and_public_reads() {
    if !installed() {
        return;
    }
    let h = Home::new(json!({}));
    fox(&h, "a");
    let outline = h.run("a", "await open('SITE');return snap()");
    has!(outline, "Shop", "textbox", "Name", "Add");
    let button = outline.lines().find(|line| line.contains("Add")).unwrap().split("[e").nth(1).unwrap().split(']').next().unwrap();
    let path = h.dir.join("page.png");
    let got = h.run(
        "a",
        &format!(
            r#"
        await ref('e{button}').click()
        await page.getByLabel("Name").fill('Zoë')
        await page.getByLabel("Name").press('x')
        await page.screenshot({{path:{}}})
        await page.evaluate("document.cookie='test=one';localStorage.a='in a'")
        return [await page.locator('#count').innerText(),await page.getByLabel("Name").inputValue(),await snap({{selector:'form'}})]"#,
            json!(path)
        ),
    );
    has!(got, "1", "Zoëx", "Name");
    assert!(std::fs::read(path).unwrap().starts_with(b"\x89PNG"));
    fox(&h, "b");
    let other =
        h.run("b", "await open('SITE');return page.evaluate(()=>[document.cookie,localStorage.a,navigator.userAgent.includes('Firefox')])");
    has!(other, r#"["",null,true]"#);
    has!(h.cli("a", &["session", "stop"]), "saved");
    has!(h.run("a", "return page.evaluate(()=>[document.cookie,localStorage.a])"), "test=one", "in a");
    has!(h.cli("a", &["read", &h.url]), "Shop");
}
#[test]
fn direct_download() {
    if !installed() {
        return;
    }
    let h = Home::new(json!({"ask":["sh","-c","echo yes"]}));
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in server.incoming().flatten() {
            let mut r = BufReader::new(&stream);
            let mut line = String::new();
            while !line.ends_with("\r\n\r\n") && r.read_line(&mut line).unwrap_or_default() > 0 {}
            let (mime, body) = if line.starts_with("GET /file ") {
                ("application/octet-stream\r\nContent-Disposition: attachment; filename=demo.txt", "hello")
            } else {
                (
                    "text/html",
                    if line.contains("Firefox/") {
                        "<h1>Firefox</h1><a href=/file>Save</a><p style='visibility:hidden'>Hidden</p>"
                    } else {
                        "<h1>Other</h1>"
                    },
                )
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    fox(&h, "a");
    let got = h.run("a", &format!("await open('{url}');return approve('a','Save this file',{{download:true}})"));
    has!(got, "demo.txt", "bytes");
    has!(h.cli("a", &["read", &url]), "# Firefox", "Save");
    let outline = h.run("a", "return snap()");
    has!(outline, "Firefox");
    assert!(!outline.contains("Hidden"));
    let sources = h.run("a", &format!("return snap({{sources:['{url}'],expect:{{h1:'Firefox'}}}})"));
    has!(sources, "Firefox", "h1");
    let files = std::fs::read_dir(h.dir.join("downloads")).unwrap().flatten().collect::<Vec<_>>();
    assert_eq!(files.len(), 1);
    assert_eq!(std::fs::read(files[0].path()).unwrap(), b"hello");
}

fn front(h: &Home, op: &str, arg: serde_json::Value) -> serde_json::Value {
    let reply = h.cli("", &["ws", op, &arg.to_string()]);
    serde_json::from_str(&reply).unwrap_or_else(|_| panic!("{op}: {reply}"))
}

#[test]
fn the_held_body_and_one_release_even_with_a_retry() {
    if !installed() {
        return;
    }
    let h = Home::new(json!({}));
    for choice in ["no", "yes"] {
        fox(&h, choice);
        let code = r#"await open("SITE")
        await page.evaluate(()=>{
            document.querySelector('form').remove()
            document.querySelector('#add').onclick=async()=>{
                try {await fetch('/send',{method:'POST',body:'review me'})} catch {}
                try {await fetch('/retry',{method:'PATCH',body:'retry'})} catch {}
                document.title='tried'
            }
        })
        return approve('#add','Review this request')"#;
        std::thread::scope(|scope| {
            let run = scope.spawn(|| h.run(choice, code));
            h.until("approval", |_| run.is_finished() || front(&h, "ask.list", json!({}))[0].is_object());
            let q = &front(&h, "ask.list", json!({}))[0];
            if q.is_null() {
                panic!("Missing review: {}", run.join().unwrap())
            }
            let before = h.seen("POST");
            front(&h, "ask.answer", json!({"id":q["id"],"hash":q["hash"],"choice":choice}));
            let answer = run.join().unwrap();
            assert_eq!(before, 0);
            has!(q["facts"], "review me", "/send", "POST");
            if choice == "yes" { has!(answer, "approved", "HTTP 200") } else { has!(answer, "said no") }
        });
        has!(h.run(choice, "await page.waitForFunction(()=>document.title==='tried'); return page.title()"), "tried");
        assert_eq!(h.seen("PATCH"), 0);
        assert_eq!(h.seen("POST"), usize::from(choice == "yes"));
    }
}

#[test]
fn no_shared_worker_escape_through_a_fresh_frame() {
    if !installed() {
        return;
    }
    let h = Home::new(json!({}));
    fox(&h, "a");
    has!(h.cli("a", &["session", "--read-only"]), "read-only");
    let result = h.run(
        "a",
        r#"await open("SITE")
        return page.evaluate(async()=>{
            const f=document.createElement("iframe")
            document.body.append(f)
            const blank=typeof f.contentWindow.SharedWorker
            const ready=new Promise(r=>f.onload=r)
            f.srcdoc="<h1>frame</h1>"
            await ready
            const contexts=[window,f.contentWindow,window.open("about:blank")]
            for(const w of contexts){
                if(w.SharedWorker){
                    new w.SharedWorker(URL.createObjectURL(new Blob(["fetch('/leak',{method:'POST'})"])))
                    throw Error('A shared worker could send')
                }
            }
            await Promise.allSettled([fetch('/leak',{method:'POST'}),fetch('/leak',{method:'PATCH'})])
            return [blank,typeof navigator.serviceWorker,typeof WebTransport,typeof RTCPeerConnection].join(',')
        })"#,
    );
    has!(result, "undefined,undefined,undefined,undefined", "Read-only: blocked");
    assert_eq!(h.seen("POST") + h.seen("PATCH"), 0);
}

fn run_at(h: &Home, words: &[&str]) -> String {
    let path = format!("{}:{}", h.dir.display(), std::env::var("PATH").unwrap());
    let out = h.command(words).env("HOME", &h.dir).env("PATH", path).output().unwrap();
    String::from_utf8([out.stdout, out.stderr].concat()).unwrap()
}
#[test]
fn only_named_firefox_sites_go_to_the_vault() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    let h = Home::new(json!({}));
    let p = h.dir.join(".mozilla/firefox/shop");
    fs::create_dir_all(&p).unwrap();
    let db = rusqlite::Connection::open(p.join("cookies.sqlite")).unwrap();
    db.execute_batch("PRAGMA journal_mode=WAL;
      CREATE TABLE moz_cookies(id INTEGER PRIMARY KEY,originAttributes TEXT DEFAULT '',host TEXT,name TEXT,value TEXT,path TEXT DEFAULT '/',
        isSecure INTEGER DEFAULT 0,isHttpOnly INTEGER DEFAULT 1,sameSite INTEGER DEFAULT 256,expiry INTEGER DEFAULT 4102444800000,isPartitionedAttributeSet INTEGER DEFAULT 0);
      INSERT INTO moz_cookies(host,name,value,isPartitionedAttributeSet) VALUES('127.0.0.1','partitioned','other',1);
      INSERT INTO moz_cookies(host,name,value) VALUES ('127.0.0.1','color','violet'),('.chatgpt.com','plan','fake'),('private.example','no','fake');
      INSERT INTO moz_cookies(host,name,value,originAttributes) VALUES('127.0.0.1','container','other','^userContextId=2');
      INSERT INTO moz_cookies(host,name,value,expiry) VALUES ('127.0.0.1','ended','stale',100),('127.0.0.1','size','large',4102444800);").unwrap();
    let keyring = h.dir.join("secret-tool");
    fs::write(&keyring, "#!/bin/sh\ncase $1 in store) cat > \"$0.key\";; lookup) cat \"$0.key\";; esac\n").unwrap();
    fs::set_permissions(keyring, fs::Permissions::from_mode(0o700)).unwrap();
    let run = |args: &[&str]| run_at(&h, args);
    has!(run(&["login", "--from", "firefox"]), "Firefox", "shop");
    has!(run(&["ws", "login.bring", &json!({"profile":p,"sites":["127.0.0.1"]}).to_string()]), "login.protect");
    run(&["ws", "site.block", r#"{"origin":"https://private.example"}"#]);
    let saved = run(&["login", "--from", "firefox", "127.0.0.1", "chatgpt.com", "private.example"]);
    has!(saved, "agents can use it as 127.", "AI plan", "blocked");
    assert!(!saved.contains("violet"));
    let again = run(&["ws", "login.bring", &json!({"profile":p,"sites":["127.0.0.1"]}).to_string()]);
    has!(again, "\"cookies\": 2");
    if installed() {
        has!(run(&["session", "--engine", "firefox", "--login", "127", "--thread", "a"]), "Signed in with: 127");
        let page = run(&["run", &format!("await open('{}');return (await context.cookies()).map(c=>c.name)", h.url), "--thread", "a"]);
        has!(page, "color", "size");
        assert!(!page.contains("stale") && !page.contains("container") && !page.contains("plan"));
    }
    assert_eq!(db.query_row("SELECT count(*) FROM moz_cookies", [], |r| r.get::<_, i64>(0)).unwrap(), 7);
}

#[test]
fn places_from_zen_go_through_history_privacy_and_forgetting() {
    let h = Home::new(json!({}));
    let p = h.dir.join(".zen/shop");
    std::fs::create_dir_all(&p).unwrap();
    let db = rusqlite::Connection::open(p.join("places.sqlite")).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode=WAL;
      CREATE TABLE moz_places(id INTEGER PRIMARY KEY,url TEXT,title TEXT,visit_count INTEGER,last_visit_date INTEGER,hidden INTEGER);
      CREATE TABLE moz_bookmarks(id INTEGER PRIMARY KEY,type INTEGER,fk INTEGER,parent INTEGER,title TEXT,dateAdded INTEGER);
      INSERT INTO moz_places VALUES(1,'https://shop.example/shop','Peach',4,unixepoch()*1000000,0),
      (2,'https://shop.example/jam','Jam',0,NULL,0),
      (3,'https://shop.example/login','Private',1,unixepoch()*1000000,0),
      (4,'https://private.example/','Hidden',1,unixepoch()*1000000,0);
      INSERT INTO moz_bookmarks VALUES(1,2,NULL,NULL,'Recipes',NULL),(2,1,2,1,'Apricot',unixepoch()*1000000);",
    )
    .unwrap();
    let run = |op: &str, arg: serde_json::Value| -> serde_json::Value {
        let text = run_at(&h, &["ws", op, &arg.to_string()]);
        serde_json::from_str(&text).unwrap_or_else(|_| panic!("{op}: {text}"))
    };
    has!(run("history.chrome", json!({})), "Zen");
    run("memory.privacy.set", json!({"block":"private.example"}));
    let import = || run("history.import_firefox", json!({"profile":p}));
    assert_eq!(import(), json!({"imported_history":1,"imported_bookmarks":1,"skipped":2}));
    has!(run("history.search", json!({"query":"Apricot"})), "bookmark", "/jam");
    has!(run("history.search", json!({"query":"Peach"})), "/shop");
    run("history.forget", json!({"url":"https://shop.example/shop"}));
    assert_eq!(import()["imported_history"], 0);
    assert_eq!(run("history.search", json!({"query":"Peach"}))["hits"], json!([]));
}

#[test]
fn snapshot_after_following_a_link_reads_the_new_document() {
    if !installed() {
        return;
    }
    let h = Home::new(json!({}));
    fox(&h, "a");
    has!(h.run("a", "await open('SITE/links'); await page.getByRole('link',{name:'Go'}).click(); return snap()"), "Here");
}

#[test]
fn batch_reads_keep_each_firefox_page_until_its_text_is_in() {
    if !installed() {
        return;
    }
    let h = Home::new(json!({}));
    fox(&h, "a");
    let mut m = h.mcp();
    let urls: Vec<_> = (0..20).map(|i| format!("{}/done?item={i}", h.url)).collect();
    let result = m.ask("tools/call", json!({"name":"read","arguments":{"urls":urls,"selector":"pre"},"_meta":{"threadId":"a"}}));
    let text = result["result"]["content"][0]["text"].as_str().unwrap();
    assert_eq!(text.matches("# Done").count(), 20, "{text}");
    assert!(!text.contains("selected browser"), "{text}");
}
