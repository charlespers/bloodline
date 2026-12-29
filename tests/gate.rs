mod common;
use common::Home;
use serde_json::{Value, json};
use std::{
    fs,
    time::{Duration, Instant},
};

fn ws(h: &Home, op: &str, arg: Value) -> Value {
    let out = h.command(&["ws", op, &arg.to_string()]).output().unwrap();
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn a_no_on_renewal_survives_a_concurrent_replacement() {
    // The question may be gone before the no: then he wasn't asked, and there is nothing to keep.
    assert!((0..5).any(|_| a_no_came_first()));
}
fn a_no_came_first() -> bool {
    let h = Home::new(json!({}));
    fs::create_dir_all(h.dir.join("logins")).unwrap();
    let account = |s: &str| fs::write(h.dir.join("logins/demo.json"), json!({"url":h.url,"signed":s}).to_string()).unwrap();
    account("first");
    h.cli("work", &["session", "--login", "demo"]);
    h.run("work", "await open('SITE/login')");
    let job = common::job(&h.run_with("work", "await signIn('demo','SITE/login');return 'continued'", &["--background"]));
    let end = Instant::now() + Duration::from_secs(10);
    let q = loop {
        let q = ws(&h, "ask.list", json!({}))[0].clone();
        if q["id"].is_string() {
            break q;
        }
        assert!(Instant::now() < end);
        common::pause(15);
    };
    account("second");
    let no = json!({"id":q["id"],"hash":q["hash"],"choice":"no"}).to_string();
    if !h.command(&["ws", "ask.answer", &no]).output().unwrap().status.success() {
        return false;
    }
    let out = h.cli("work", &["job", "wait", &job]);
    assert!(!out.contains("continued"), "{out}");
    true
}

#[test]
fn a_returning_roster_is_a_new_review() {
    let h = Home::new(json!({}));
    fs::create_dir_all(h.dir.join("logins")).unwrap();
    fs::write(h.dir.join("logins/demo.json"), json!({"url":h.url,"signed":"first"}).to_string()).unwrap();
    let wait = |thread| {
        h.cli(thread, &["session", "--login", "demo"]);
        h.run(thread, "await open('SITE/login')");
        common::job(&h.run_with(thread, "await signIn('demo','SITE/login')", &["--background"]))
    };
    let roster = |n| {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let q = ws(&h, "ask.list", json!({}))[0].clone();
            if q["facts"].as_array().is_some_and(|v| v.len() == n) {
                break q;
            }
            assert!(Instant::now() < end);
            common::pause(20);
        }
    };
    wait("first");
    let old = roster(2);
    let job = wait("second");
    roster(3);
    h.cli("second", &["job", "cancel", &job]);
    let now = roster(2);
    assert_eq!(old["id"], now["id"]);
    assert_eq!(old["facts"], now["facts"]);
    assert_ne!(old["hash"], now["hash"]);
    ws(&h, "ask.answer", json!({"id":now["id"],"hash":now["hash"],"choice":"no"}));
}

#[test]
fn free_text_is_not_an_extra_choice() {
    let h = Home::new(json!({}));
    let id = ws(&h, "thread.ask", json!({"source":"thread:one","text":"Which city?"}));
    let q = ws(&h, "ask.get", json!({"id":id["id"]}));
    let mut a = json!({"id":q["id"],"hash":q["hash"],"choice":"yes","text":"Rome"});
    assert!(!h.command(&["ws", "ask.answer", &a.to_string()]).output().unwrap().status.success());
    a["choice"] = json!("text");
    ws(&h, "ask.answer", a);
}
