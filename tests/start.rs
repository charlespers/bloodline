#[macro_use]
mod common;
use common::Home;
use serde_json::json;
use std::fs;

#[test]
fn only_the_lock_holder_cleans_old_approval_pictures() {
    let h = Home::new(json!({}));
    has!(h.cli("", &["ws", "task.list"]), "[]");
    let pics = h.dir.join("asks");
    fs::create_dir_all(&pics).unwrap();
    let file = pics.join("current.png");
    fs::write(&file, b"still needed").unwrap();
    assert!(h.command(&["daemon"]).status().unwrap().success());
    assert!(file.exists());
    has!(h.cli("", &["stop"]), "Stopped");
    has!(h.cli("", &["ws", "task.list"]), "[]");
    assert!(!file.exists());
}

#[test]
fn a_failed_upgrade_does_not_leave_half_the_new_tables() {
    let h = Home::new(json!({}));
    let db = rusqlite::Connection::open(h.dir.join("workspace.db")).unwrap();
    // A later module cannot be installed.
    db.execute_batch("CREATE TABLE ask(id TEXT)").unwrap();
    drop(db);
    assert!(!h.command(&["daemon"]).output().unwrap().status.success());
    let db = rusqlite::Connection::open(h.dir.join("workspace.db")).unwrap();
    assert!(!db.table_exists(None, "task").unwrap());
    db.execute_batch("DROP TABLE ask").unwrap();
    has!(h.cli("", &["ws", "task.list"]), "[]");
}

#[test]
fn restored_items_stay_with_their_origin_and_are_ready_for_the_first_read() {
    let h = Home::new(json!({}));
    let second = Home::new(json!({}));
    fs::create_dir(h.dir.join("logins")).unwrap();
    let items = |prefix| (0..259).map(|i| (i.to_string(), format!("{prefix} {i} 'é"))).collect::<std::collections::BTreeMap<_, _>>();
    let login = json!({"url":h.url, "signed":"mock", "storage": {h.url.as_str():items("red"), second.url.as_str():items("blue")}});
    fs::write(h.dir.join("logins/mock.json"), login.to_string()).unwrap();
    for engine in ["chrome", "blood"] {
        has!(h.cli(engine, &["session", "--engine", engine, "--login", "mock"]), "Signed in with: mock");
        let read = |url: &str, prefix: &str| {
            let code = format!(
                r#"await open('{url}/read'); return page.evaluate(() =>
                    localStorage.length === 259 && Array.from({{length:259}}, (_,i) => localStorage[i] === "{prefix} "+i+" 'é").every(Boolean))"#
            );
            has!(h.run(engine, &code), "true\n");
        };
        read(&h.url, "red");
        has!(h.cli(engine, &["session", "stop"]), "saved");
        read(&second.url, "blue");
        has!(h.run("unrelated", "await open('SITE/read'); return page.evaluate(() => localStorage.length)"), "0\n");
    }
    assert_eq!(h.seen_exactly("GET /"), 0);
    assert_eq!(second.seen_exactly("GET /"), 0);
}

#[test]
fn an_incomplete_restore_never_becomes_a_live_session() {
    let h = Home::new(json!({}));
    fs::create_dir(h.dir.join("logins")).unwrap();
    let fixture = |origin: &str| {
        let login = json!({"url":h.url, "signed":"mock", "storage": {origin:{"item":"ready"}}});
        fs::write(h.dir.join("logins/mock.json"), login.to_string()).unwrap();
    };
    fixture(&format!("{}/not-an-origin", h.url));
    has!(h.cli("a", &["session", "--engine", "chrome", "--login", "mock"]), "Signed in with: mock");
    has!(h.run("a", "1"), "could not restore storage");
    assert_eq!(h.status()["threads"], json!([]));
    fixture(&h.url);
    has!(h.cli("a", &["session", "--login", "mock"]), "Signed in with: mock");
    has!(h.run("a", "await open('SITE/read'); return page.evaluate(() => localStorage.item)"), "ready\n");
    assert_eq!(h.seen_exactly("GET /"), 0);
}

#[test]
fn the_first_headless_request_installs_the_guard_without_a_version_probe() {
    use std::os::unix::fs::PermissionsExt;
    for engine in ["blood", "chrome"] {
        let h = Home::new(json!({}));
        let stub = h.dir.join("browser");
        fs::write(
            &stub,
            r#"#!/usr/bin/python3
import json, os
msg = json.loads(os.read(3, 65536).split(b'\0')[0])
os.write(4, json.dumps(dict(id=msg['id'], error=dict(message='first: '+msg['method']))).encode()+b'\0')
"#,
        )
        .unwrap();
        fs::set_permissions(&stub, fs::Permissions::from_mode(0o700)).unwrap();
        h.configure(json!({engine:stub}));
        let answer = if engine == "blood" { h.run("a", "1") } else { h.cli("a", &["session", "--engine", engine]) };
        has!(answer, "first: Target.setAutoAttach");
    }
}
