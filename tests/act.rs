#[macro_use]
mod common;
use common::Home;
use serde_json::json;

#[test]
fn row_keys_are_exact_and_ambiguity_shows_both_records() {
    let h = Home::new(json!({}));
    for engine in ["blood", "chrome"] {
        h.cli(engine, &["session", "--engine", engine]);
        let out=h.run(engine,r#"await open('SITE'); await page.evaluate(()=> {
            document.body.innerHTML='<table><tr><td>A10<td>Lee<td><button>Review</button><tr><td>A1<td>Lee<td><button>Review</button></table>';
            document.onclick=e=>document.title=e.target.closest('tr').cells[0].textContent
        }); await page.getByRole('button',{name:'Review'}).click()"#);
        has!(out, "matches 2 elements", "A10", "A1 ", "row:");
        has!(h.run(engine, "await page.getByRole('button',{name:'Review',row:'Lee'}).click()"), "matches 2");
        has!(h.run(engine, "await page.getByRole('button',{name:'Review',row:'A1'}).click();return page.title()"), "A1\n");
    }
}

#[test]
fn invoices_use_headers_and_exact_minor_units_and_explain_gaps() {
    let h = Home::new(json!({}));
    for engine in ["blood", "chrome"] {
        h.cli(engine, &["session", "--engine", engine]);
        let out=h.run(engine,r#"await open('SITE'); await page.evaluate(()=>document.body.innerHTML=
            '<table><tr><th>Amount<th>Status<th>ID<tr><td>0.10<td>Due<td>A<tr><td>0.20<td>Due<td>B<tr><td>9007199254740993.01<td>Due<td>C<tr><td>100<td>Paid<td>D<tr><td><td>Due<td>E</table>');
            return snap({table:'table',where:{Status:'Due'},sum:'Amount',key:'ID',columns:['ID']})"#);
        has!(
            out,
            r#""total":"9007199254740993.31""#,
            r#""count":4"#,
            r#""largest":{"ID":"C""#,
            "1 of 4 rows had no Amount",
            r#""rows":[{"ID":"A"},{"ID":"B"},{"ID":"C"}]"#
        );
        has!(h.run(engine, "snap({table:'table',sum:'Missing'})"), "Missing", "Amount");
        has!(
            h.run(
                engine,
                "await page.evaluate(()=>document.querySelector('td').textContent='€1.20'); return snap({table:'table',sum:'Amount'})"
            ),
            "currency"
        );
    }
}

#[test]
fn report_waits_for_all_conditions_on_one_view_or_stops_at_the_first_failure() {
    let h = Home::new(json!({}));
    let out = h.run(
        "a",
        r#"await open('SITE');await page.evaluate(()=>{
   document.body.innerHTML='<b>Yesterday</b><output>10</output>';
   setTimeout(()=>{document.querySelector('output').innerText='20'},90)
 });await snap({expect:{output:'20',b:'Today'},timeout:350});return 'continued'"#,
    );
    has!(out, "b", "Today", "Yesterday", "0.35 s");
    assert!(!out.contains("continued"));
    has!(h.run("a",r#"await page.evaluate(()=>{setTimeout(()=>document.querySelector('b').innerText='Today',90)}); return snap({expect:{b:'Today',output:/^2/}})"#),r#""output":"20""#);
}

#[test]
fn form_is_reviewed_before_any_input_and_does_not_submit_or_autosave() {
    let h = Home::new(json!({"ask":["sh","-c","echo no"]}));
    h.cli("a", &["session", "--engine", "chrome"]);
    h.run(
        "a",
        r#"await open('SITE');await page.evaluate(()=>{
  document.oninput=e=>{document.title='edited';fetch('/save',{method:'POST'}).catch(()=>{});if(e.target.name==='p')e.target.value='9'}
 })"#,
    );
    let draft = r#"approve({fields:{'[name=n]':'Jo','[name=p]':'9.99'}},'Prepare quote')"#;
    has!(h.run("a", draft), "not applied");
    has!(h.run("a", "page.title()"), "Shop");
    h.configure(json!({"ask":["sh","-c","echo yes"]}));
    has!(h.run("a", draft), "Price", "9.99", "now", "9");
    has!(h.run("a", "page.inputValue('[name=n]')"), "Jo");
    assert_eq!(h.seen("POST"), 0);
    assert_eq!(h.seen("GET /done"), 0);
}

#[test]
fn comparison_cites_each_source_once_and_keeps_failures() {
    let h = Home::new(json!({"ask":["sh","-c","echo yes"]}));
    let out = h.run(
        "a",
        r#"const sources=Array.from({length:11},(_,i)=>'SITE/v'+i);sources.push(sources[2],'SITE/moody');
 return snap({sources,expect:{h1:/./}})"#,
    );
    has!(out, "/v10", "403", "gap", "12/12");
    assert_eq!(out.matches("\"h1\":\"Shop\"").count(), 11, "{out}");
    assert_eq!(h.seen_exactly("GET /v2"), 1);
    assert_eq!(h.seen_exactly("GET /moody"), 1);
}

#[test]
fn overlapping_virtual_rows_are_counted_once_and_a_loop_is_not_completion() {
    let h = Home::new(json!({"ask":["sh","-c","echo yes"]}));
    h.cli("a", &["session", "--engine", "chrome"]);
    let out=h.run("a",r#"await open('SITE');await page.evaluate(()=>{
 document.body.innerHTML='<div style="height:70px;overflow:auto"><table style="height:360px"><tr><th>ID<th>Amount<tr><td>A<td>2<tr><td>B<td>4</table></div>';
 document.querySelector('div').onscroll=()=>{document.querySelector('table').innerHTML='<tr><th>ID<th>Amount<tr><td>B<td>4<tr><td>C<td>5'}
 });return snap({table:'table',key:'ID',sum:'Amount',scroll:'div',expected:10})"#);
    has!(out, r#""count":3"#, r#""total":"11.00""#, r#""complete":false"#, "expected 10", "repeated");
}

#[test]
fn a_read_rebinds_but_redraw_does_not_retarget_or_replay_a_write() {
    let h = Home::new(json!({}));
    for engine in ["blood", "chrome"] {
        h.cli(engine, &["session", "--engine", engine]);
        let out = h.run(
            engine,
            r#"await open('SITE');await page.evaluate(()=>{
      document.body.innerHTML='<table><tr><td>K<td><button disabled>View</button></table>';
      document.onclick=()=>document.title='clicked';
      setTimeout(()=>document.querySelector('tr').innerHTML='<td>K<td><button>View</button>',600)
    });await page.getByRole('button',{row:'K'}).click({timeout:2000})"#,
        );
        has!(out, "changed");
        has!(h.run(engine, r#"return [await page.title(),await page.getByRole('button',{row:'K'}).innerText()]"#), "Shop", "View");
        has!(
            h.run(engine, r#"await page.locator('button').evaluate(el=>{el.title+='x'; throw Error('detached')},null,{timeout:240})"#),
            "detached"
        );
        assert_eq!(h.run(engine, "page.getAttribute('button','title')").lines().next(), Some("x"));
    }
}

#[test]
fn approval_reports_the_actual_reply_and_unreviewed_posts_do_not_escape() {
    let h = Home::new(json!({"ask":["sh","-c","echo yes"]}));
    h.cli("a", &["session", "--engine", "chrome"]);
    let out = h.run(
        "a",
        r#"await open('SITE');await page.evaluate(()=>{
   document.querySelector('#add').onclick=()=>fetch('/send',{method:'POST',body:'ok'})
 }); await approve('#add','Send the test message')"#,
    );
    has!(out, "HTTP 200");
    assert_eq!(h.seen("POST /send"), 1);
    h.run("a", "await page.evaluate(()=>fetch('/again',{method:'POST'}))");
    assert_eq!(h.seen("POST /again"), 0);
}

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
struct Site {
    url: String,
    hits: Arc<Mutex<Vec<String>>>,
}
impl Site {
    fn new(body: impl Fn(&str, &str) -> (u16, String, String) + Send + Sync + 'static) -> Self {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.local_addr().unwrap());
        let hits = Arc::new(Mutex::new(vec![]));
        let requests = hits.clone();
        let body = Arc::new(body);
        std::thread::spawn(move || {
            for mut s in server.incoming().flatten() {
                let body = body.clone();
                let hits = requests.clone();
                std::thread::spawn(move || {
                    let mut buf = [0; 8192];
                    let n = s.read(&mut buf).unwrap_or_default();
                    let head = String::from_utf8_lossy(&buf[..n]);
                    let Some(path) = head.split_whitespace().nth(1) else { return };
                    hits.lock().unwrap().push(path.to_owned());
                    let (status, headers, text) = body(path, &head);
                    let _ =
                        write!(s, "HTTP/1.1 {status} X\r\n{headers}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{text}", text.len());
                });
            }
        });
        Self { url, hits }
    }
    fn count(&self, path: &str) -> usize {
        self.hits.lock().unwrap().iter().filter(|p| *p == path).count()
    }
}
#[test]
fn a_missing_public_field_retries_clean_but_a_refusal_never_does() {
    let h = Home::new(json!({"ask":["sh","-c","echo yes"]}));
    let site = Site::new(|path, head| {
        let text = if head.contains("HeadlessChrome") && !head.to_lowercase().contains("cookie:") {
            "<h1>Ready</h1>".into()
        } else {
            "Loading. ".repeat(300)
        };
        (if path == "/slow" { 429 } else { 200 }, "Content-Type: text/html".into(), text)
    });
    let out = h.run(
        "a",
        &format!(
            r#"await open('SITE');await page.evaluate(()=>document.cookie='personal=1');
 return snap({{sources:['{0}/shell','{0}/slow'],selector:'h1',timeout:250}})"#,
            site.url
        ),
    );
    has!(out, "Chrome", "Ready", "429");
    assert_eq!(site.count("/shell"), 2);
    assert_eq!(site.count("/slow"), 1);
}

#[test]
fn downloads_have_task_specific_bytes_even_when_names_collide() {
    let h = Home::new(json!({"ask":["sh","-c","echo yes"]}));
    let site = Site::new(|path, _| {
        (200, "Content-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=same.bin".into(), path.into())
    });
    std::thread::scope(|s| {
        for t in ["one", "two"] {
            let url = format!("{}/{t}", site.url);
            let h = &h;
            s.spawn(move || {
                h.cli(t, &["session", "--engine", "chrome"]);
                let out = h.run(
                    t,
                    &format!(
                        r#"await open('SITE/links');await page.evaluate(url=>document.querySelector('a').href=url,'{url}');
       return approve('a','Get report',{{download:true}})"#
                    ),
                );
                has!(out, "same.bin", r#""bytes":4"#, url);
                let v: serde_json::Value = serde_json::from_str(out.lines().next().unwrap()).unwrap();
                assert_eq!(std::fs::read_to_string(v["path"].as_str().unwrap()).unwrap(), format!("/{t}"));
            });
        }
    });
}

#[test]
fn only_a_user_picked_file_reaches_the_approved_input() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let h = Home::new(json!({"ask":["sh","-c","sleep .4; echo yes"]}));
    let picker = h.dir.join("zenity");
    fs::write(&picker, "#!/bin/sh\necho \"$BLOODLINE_HOME/sample.txt\"\n").unwrap();
    fs::set_permissions(&picker, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(h.dir.join("sample.txt"), "demo").unwrap();
    h.command(&["ws", "ask.list"]).env("PATH", format!("{}:{}", h.dir.display(), std::env::var("PATH").unwrap())).output().unwrap();
    h.cli("a", &["session", "--engine", "chrome"]);
    let start = r#"await open('SITE');await page.evaluate(()=>{document.body.innerHTML='<input type=file>';document.onchange=async e=>document.title=await e.target.files[0].text()});"#;
    let step = "await approve('input','Attach report',{file:true});await sleep(60);return page.title()";
    has!(h.run("a", &format!("{start}await page.setInputFiles('input','/tmp/no')")), "approve");
    has!(h.run("a", &format!("{start}{step}")), "demo");
    let out = h.run("a", &format!("{start}await page.evaluate(()=>{{setTimeout(()=>location.href='about:blank',150)}});{step}"));
    has!(out, "Error:");
    assert!(!out.contains("demo"));
}

#[test]
fn temporary_sign_in_is_a_separate_window_and_never_resumes() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let h = Home::new(json!({}));
    let window = h.dir.join("chrome");
    let about = h.cli("a", &["doctor"]);
    let chrome = about.lines().find_map(|l| l.strip_prefix("ok   chrome: ")).unwrap();
    fs::write(&window, format!("#!/bin/sh\nexec '{chrome}' --headless=new \"$@\"\n")).unwrap();
    fs::set_permissions(&window, fs::Permissions::from_mode(0o755)).unwrap();
    h.configure(json!({"chrome":window,"ask":["sh","-c","sleep .6;echo yes"]}));
    let out = h.run(
        "a",
        r#"await open('SITE');await page.evaluate(()=>{document.cookie='main=a'});
 const other=await signIn({temporary:true},'SITE/sign-in');
 return [await other.evaluate(()=>document.cookie),await page.evaluate(()=>document.cookie)]"#,
    );
    has!(out, r#"["sid=7","main=a"]"#);
    h.cli("a", &["stop"]);
    has!(h.run("a", "page.evaluate(()=>document.cookie)"), "main=a\n");
    assert!(!h.cli("a", &["session"]).contains("sign-in"));
}

#[test]
fn only_the_reviewed_embedded_origin_is_read_and_navigation_voids_consent() {
    let h = Home::new(json!({"ask":["sh","-c","sleep .35; echo yes"]}));
    let other = Site::new(|path, _| (200, "Content-Type: text/html".into(), format!("<h1>inside {path}</h1>")));
    let third = Site::new(|_, _| (200, "Content-Type: text/html".into(), "<h1>private</h1>".into()));
    h.cli("a", &["session", "--engine", "chrome"]);
    let out=h.run("a",&format!(r#"await open('SITE');await page.evaluate(()=>document.body.innerHTML='<iframe id=a src="{}/one"></iframe><iframe src="{}"></iframe>');await sleep(180);return snap()"#,other.url,third.url));
    assert!(!out.contains("private") && !out.contains("inside"), "{out}");
    let out = h.run("a", "snap({frame:'#a',selector:'h1'})");
    has!(out, "inside /one", other.url);
    assert!(!out.contains("private"));
    let out = h
        .run("a", "await page.evaluate(()=>{setTimeout(()=>document.querySelector('#a').src='SITE/links',140)});return snap({frame:'#a'})");
    has!(out, "changed");
}

#[test]
fn a_named_lookup_survives_restart_but_not_schema_drift() {
    let h = Home::new(json!({"ask":["sh","-c","echo yes"]}));
    let site = Site::new(|path, _| {
        (
            200,
            "Content-Type: text/html".into(),
            if path == "/bad" { "<b>gone</b>".into() } else { format!("<h1>Record</h1><output>{path}</output>") },
        )
    });
    let out = h
        .run("a", &format!(r#"snap({{save:'invoice',source:'{}/{{id}}',params:{{id:'a'}},expect:{{h1:'Record',output:/./}}}})"#, site.url));
    has!(out, "invoice", "/a", r#"{id}"#);
    h.cli("a", &["stop"]);
    has!(h.run("a", "snap({lookup:'invoice',params:{id:'b'}})"), r#""output":"/b""#);
    has!(h.run("a", "snap({lookup:'invoice',params:{id:'bad'},timeout:150})"), "disabled", "h1");
    has!(h.run("a", "snap({lookup:'invoice',params:{id:'b'}})"), "disabled");
    assert_eq!(site.count("/b"), 1);
}

#[test]
fn opt_in_feed_must_agree_with_the_page_and_keep_its_schema() {
    let h = Home::new(json!({"ask":["sh","-c","echo yes"]}));
    let site = Site::new(|path, _| {
        if let Some(id) = path.strip_prefix("/api/") {
            (200, "Content-Type: application/json".into(), if id == "3" { r#"{"new":3}"#.into() } else { format!(r#"{{"id":"{id}"}}"#) })
        } else {
            (200, "Content-Type: text/html".into(), format!("<h1>{}</h1>", &path[1..]))
        }
    });
    let out=h.run("a",&format!(r#"snap({{save:'items',source:'{0}/{{id}}',params:{{id:'1'}},expect:{{h1:/./}},feed:{{source:'{0}/api/{{id}}',docs:'{0}/docs',fields:{{h1:'id'}}}}}})"#,site.url));
    has!(out, "/api/");
    has!(h.run("a", "snap({lookup:'items',params:{id:'2'}})"), "/api/2", r#""h1":"2""#);
    assert_eq!(site.count("/2"), 0);
    has!(h.run("a", "snap({lookup:'items',params:{id:'3'}})"), "schema", "page:true");
    has!(h.run("a", "snap({lookup:'items',params:{id:'3'},page:true})"), r#""h1":"3""#);
}

#[test]
fn shared_login_refreshes_both_threads_without_serializing_a_second_copy() {
    use std::fs;
    let h = Home::new(json!({}));
    fs::create_dir(h.dir.join("logins")).unwrap();
    let login = |v: &str| {
        let mut cookies = vec![json!({"name":"sid","value":v,"domain":"127.0.0.1","path":"/"})];
        if v == "dummy-one" {
            cookies.push(json!({"name":"old","value":"unused","domain":"127.0.0.1","path":"/"}))
        }
        fs::write(h.dir.join("logins/test.json"), json!({"signed":v,"cookies":cookies,"url":h.url}).to_string()).unwrap()
    };
    login("dummy-one");
    for t in ["a", "b"] {
        h.cli(t, &["session", "--login", "test"]);
        has!(h.run(t, "await open('SITE/links');return page.evaluate(()=>document.cookie)"), "dummy-one");
    }
    login("dummy-two");
    for t in ["a", "b"] {
        let out = h.run(t, "page.evaluate(()=>document.cookie)");
        has!(out, "dummy-two");
        assert!(!out.contains("unused"), "{out}");
    }
    h.cli("a", &["stop"]);
    for file in fs::read_dir(h.dir.join("threads")).unwrap() {
        let saved = fs::read_to_string(file.unwrap().path()).unwrap();
        assert!(!saved.contains("dummy-"));
    }
    has!(h.run("a", "page.evaluate(()=>document.cookie)"), "dummy-two");
}

#[test]
fn one_reviewed_window_supplies_the_selected_threads() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let h = Home::new(json!({}));
    let window = h.dir.join("chrome");
    let about = h.cli("a", &["doctor"]);
    let chrome = about.lines().find_map(|l| l.strip_prefix("ok   chrome: ")).unwrap();
    fs::write(&window, format!("#!/bin/sh\nexec '{chrome}' --headless=new \"$@\"\n")).unwrap();
    fs::set_permissions(&window, fs::Permissions::from_mode(0o755)).unwrap();
    h.configure(json!({"chrome":window,"ask":["sh","-c","sleep .8;echo yes"]}));
    has!(h.run("a", "signIn('work','SITE/sign-in',{threads:['b','c']})"), "signed in as");
    for t in ["b", "c"] {
        has!(h.run(t, "await open('SITE/links');return page.evaluate(()=>document.cookie)"), "sid=7");
    }
    assert!(!h.run("other", "await open('SITE/links');return page.evaluate(()=>document.cookie)").contains("sid=7"));
}

#[test]
fn reconnect_names_everyone_who_waits_once_and_all_but_a_cancelled_one_continue() {
    use std::{fs, os::unix::fs::PermissionsExt};
    let h = Home::new(json!({}));
    let window = h.dir.join("chrome");
    let about = h.cli("a", &["doctor"]);
    let chrome = about.lines().find_map(|l| l.strip_prefix("ok   chrome: ")).unwrap();
    fs::write(&window, format!("#!/bin/sh\nexec '{chrome}' --headless=new \"$@\"\n")).unwrap();
    fs::set_permissions(&window, fs::Permissions::from_mode(0o755)).unwrap();
    h.configure(json!({"chrome":window}));
    fs::create_dir_all(h.dir.join("logins")).unwrap();
    fs::write(h.dir.join("logins/work.json"), json!({"url":format!("{}/sign-in",h.url),"signed":"dummy"}).to_string()).unwrap();
    for t in ["a", "b", "c"] {
        h.cli(t, &["session", "--login", "work"]);
        has!(h.run(t, "await open('SITE/login')"), "looks like a sign-in");
    }
    let jobs: Vec<_> = ["a", "b", "c"]
        .map(|t| common::job(&h.run_with(t, "await signIn('work','SITE/login');return 'continued'", &["--background"])))
        .into();
    let next = || {
        for _ in 0..100 {
            let raw = h.command(&["ws", "ask.list"]).output().unwrap();
            let list: serde_json::Value = serde_json::from_slice(&raw.stdout).unwrap();
            if !list[0].is_null() {
                assert_eq!(list.as_array().unwrap().len(), 1);
                return list[0].clone();
            }
            common::pause(80);
        }
        panic!("No question");
    };
    let named = |q: &serde_json::Value, t: &str| q["facts"].to_string().contains(&format!("An agent, {t}\""));
    let mut q = next();
    while !["a", "b", "c"].iter().all(|t| named(&q, t)) {
        q = next();
    }
    // Whoever he stops meanwhile is off the card, and doesn't go on.
    h.cli("a", &["job", "cancel", &jobs[0]]);
    while named(&q, "a") {
        q = next();
    }
    let answer = |q: serde_json::Value| {
        let req = json!({"id":q["id"],"hash":q["hash"],"choice":"yes"});
        assert!(h.command(&["ws", "ask.answer", &req.to_string()]).output().unwrap().status.success())
    };
    let first = q["id"].clone();
    answer(q);
    let mut q = next();
    while q["id"] == first {
        q = next();
    }
    common::pause(550);
    answer(q);
    for (i, j) in jobs.iter().enumerate() {
        let out = h.cli(["a", "b", "c"][i], &["job", "wait", j]);
        assert_eq!(out.contains("continued"), i != 0, "{out}");
    }
}

#[test]
fn filtered_snapshot_keeps_the_keys_beside_repeated_buttons() {
    let h = Home::new(json!({}));
    for engine in ["blood", "chrome"] {
        h.cli(engine, &["session", "--engine", engine]);
        let out=h.run(engine,r#"await open('SITE');await page.evaluate(()=>document.body.innerHTML='<table><tr><th>ID<th>Action<tr><td>P27<td><button>Pick</button><tr><td>R22<td><button>Pick</button></table>');return snap({find:'Pick'})"#);
        has!(out, "P27", "R22", "Pick");
    }
}

#[test]
fn an_out_of_process_frame_needs_its_own_document_and_review() {
    let h = Home::new(json!({"ask":["sh","-c","echo yes"]}));
    let site = Site::new(|_, _| (200, "Content-Type: text/html".into(), "<h1>In another site</h1>".into()));
    h.cli("a", &["session", "--engine", "chrome"]);
    let origin = site.url.replace("127.0.0.1", "localhost");
    let out=h.run("a",&format!(r#"await open('SITE');await page.evaluate(()=>new Promise(resolve=>{{const f=document.createElement('iframe');f.onload=()=>resolve();f.src='{origin}';document.body.append(f)}}));return snap({{frame:'iframe',selector:'h1'}})"#));
    has!(out, origin, "In another site");
}

#[test]
fn a_public_read_must_not_follow_a_redirect_to_an_unlisted_document() {
    let h = Home::new(json!({"ask":["sh","-c","echo yes"]}));
    let site = Site::new(|path, _| {
        if path == "/redirect" {
            (302, "Location: /outside".into(), String::new())
        } else {
            (200, "Content-Type: text/html".into(), "<h1>Unlisted</h1>".into())
        }
    });
    for t in ["chrome", "blood"] {
        h.cli(t, &["session", "--engine", t]);
        let out = h.run(t, &format!("snap({{sources:['{}/redirect']}})", site.url));
        has!(out, "gap");
        assert_eq!(site.count("/outside"), 0, "{t}: {out}");
    }
}

#[test]
fn changing_the_destination_voids_a_yes_even_if_the_fields_match() {
    let h = Home::new(json!({"ask":["sh","-c","sleep 1.6; echo yes"]}));
    // The page changes once the button has lost its outline: the question is made then, and not yet answered.
    for t in ["blood", "chrome"] {
        h.cli(t, &["session", "--engine", t]);
        let out=h.run(t,"await open('SITE');await page.evaluate(()=>{const b=document.querySelector('form button');new MutationObserver((_,o)=>{if(b.dataset.bloodline===undefined){o.disconnect();setTimeout(()=>document.querySelector('form').action='/elsewhere',100)}}).observe(b,{attributes:true})});return approve('form button','Send form')");
        has!(out, "changed");
        assert_eq!(h.seen("GET /elsewhere"), 0);
    }
}

#[test]
fn locator_filters_are_not_silently_discarded() {
    let h = Home::new(json!({}));
    for engine in ["blood", "chrome"] {
        h.cli(engine, &["session", "--engine", engine]);
        let out=h.run(engine,r#"await open('SITE');await page.evaluate(()=>document.body.innerHTML='<ul><li><b>Fox</b><button>View</button><li><b>Finch</b><button>View</button></ul>');
   const target=page.locator('li',{has:page.getByText('Finch',{exact:true})});
   return [await target.count(),await page.locator('li',{hasText:'Fox'}).locator('button:has-text("View")').count(),await target.innerText()]"#);
        has!(out, "[1,1,", "Finch");
        has!(h.run(engine, "page.locator('li',{unsupported:true}).first().click()"), "unsupported");
    }
}
