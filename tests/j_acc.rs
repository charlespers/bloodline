#![cfg(target_os = "linux")]
mod common;

use common::Home;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::fs;

fn cli(h: &Home, words: &[&str]) -> (bool, String) {
    let output = h.command(words).env("HOME", &h.dir).output().unwrap();
    (output.status.success(), String::from_utf8([output.stdout, output.stderr].concat()).unwrap())
}
fn call(h: &Home, op: &str, arg: Value) -> Value {
    let (ok, text) = cli(h, &["ws", op, &arg.to_string()]);
    assert!(ok, "{text}");
    serde_json::from_str(&text).unwrap()
}

#[test]
fn two_tenants_are_not_one_site_and_a_dot_does_not_hide_a_plan() {
    let h = Home::new(json!({}));
    let folder = h.dir.join(".mozilla/firefox");
    let profile = folder.join("random.release");
    fs::create_dir_all(&profile).unwrap();
    fs::write(folder.join("profiles.ini"), "[Profile0]\nName=Work\nPath=random.release\n").unwrap();
    let db = Connection::open(profile.join("cookies.sqlite")).unwrap();
    db.execute_batch("CREATE TABLE moz_cookies(id INTEGER PRIMARY KEY,originAttributes TEXT DEFAULT '',host TEXT,name TEXT,value TEXT,path TEXT DEFAULT '/',isSecure INTEGER DEFAULT 1,isHttpOnly INTEGER DEFAULT 1,sameSite INTEGER DEFAULT 1,expiry INTEGER DEFAULT 4102444800000);
        INSERT INTO moz_cookies(host,name,value) VALUES ('one.blogspot.com','sid','one'),('two.blogspot.com','sid','two'),('auth.openai.com.','sid','no');").unwrap();
    let profiles = call(&h, "history.chrome", json!({}));
    assert_eq!(profiles[0]["browser"], "firefox");
    let (ok, listed) = cli(&h, &["login", "--from", "firefox", "--profile", "Work"]);
    assert!(ok && listed.contains("one.blogspot.com") && listed.contains("two.blogspot.com") && !listed.contains("openai"), "{listed}");
    assert!(!cli(&h, &["login", "--from", "zen", "--profile", "Work"]).0);
}

#[test]
fn browser_moves_require_an_unlocked_screen() {
    let h = Home::new(json!({}));
    call(&h, "desk.locked", json!({"locked":true}));
    let (ok, said) = cli(&h, &["ws", "desk.move", r#"{"action":"skip"}"#]);
    assert!(!ok && said.contains("Unlock"), "{said}");
    assert!(!h.dir.join(".local/share/bloodline/browser").exists());
}

#[test]
fn visits_counted_by_site_include_live_wal_and_do_not_mix_similar_hosts() {
    let h = Home::new(json!({}));
    let profile = h.dir.join(".config/google-chrome/Default");
    fs::create_dir_all(&profile).unwrap();
    let db = Connection::open(profile.join("History")).unwrap();
    db.execute_batch(
        "PRAGMA journal_mode=WAL;CREATE TABLE urls(url,visit_count,hidden);
        INSERT INTO urls VALUES ('https://app.site.example/one',3,0),('http://site.example/',4,0),
        ('https://site.example:8080/two',5,0),('https://site.example.net/',9,0),('https://site.example/hidden',10,1);",
    )
    .unwrap();
    Connection::open(profile.join("Cookies"))
        .unwrap()
        .execute_batch(
            "CREATE TABLE cookies(host_key,is_secure,is_httponly,last_access_utc);
        INSERT INTO cookies VALUES('.site.example',1,1,1);",
        )
        .unwrap();
    let visits = || call(&h, "login.chrome", json!({"profile":profile}))["sites"][0]["visits"].clone();
    assert_eq!(visits(), 12);
    drop(db);
    assert_eq!(visits(), 12);
}

#[test]
fn old_chrome_spelling_cannot_silently_select_another_browser() {
    let h = Home::new(json!({}));
    let folder = h.dir.join(".config/BraveSoftware/Brave-Browser/Default");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("Bookmarks"), "{}").unwrap();
    assert!(cli(&h, &["login", "--from", "brave", "--profile", "Default"]).0);
    assert!(!cli(&h, &["login", "--from-chrome"]).0);
}

#[test]
fn zen_bookmarks_move_but_sqlite_sign_ins_do_not() {
    let h = Home::new(json!({}));
    let profile = h.dir.join(".zen/work");
    fs::create_dir_all(&profile).unwrap();
    let db = Connection::open(profile.join("places.sqlite")).unwrap();
    db.execute_batch(
        "CREATE TABLE moz_bookmarks(id,type,fk,title);CREATE TABLE moz_places(id,url,title);
      INSERT INTO moz_places VALUES(1,'https://example.test/','Website'),(2,'javascript:alert(1)','Bad');
      INSERT INTO moz_bookmarks VALUES(1,1,1,'Work'),(2,1,2,'Bad');",
    )
    .unwrap();
    let moved = call(&h, "desk.move", json!({"action":"bring","profile":profile}));
    assert_eq!(moved["counts"], json!({"Bookmarks":1}));
    let to = h.dir.join(".local/share/bloodline/browser/Default");
    assert!(!to.join("Cookies").exists());
    let data = fs::read_to_string(to.join("Bookmarks")).unwrap();
    assert!(data.contains("Work") && !data.contains("Bad"));
}

#[test]
fn a_second_move_invalidates_open_panels_and_reclaims_an_interrupted_copy() {
    let h = Home::new(json!({}));
    call(&h, "desk.move", json!({"action":"skip"}));
    let state = call(&h, "desk.move", json!({}));
    let mut undo = json!({"action":"undo"});
    if let Some(id) = state.get("revision") {
        undo["revision"] = id.clone();
    }
    call(&h, "desk.move", undo.clone());
    let stage = h.dir.join(".local/share/bloodline/browser.moving");
    fs::create_dir_all(stage.join("Default")).unwrap();
    fs::write(stage.join("move-id"), "interrupted").unwrap();
    fs::write(stage.join("Default/partial"), "fixture").unwrap();
    call(&h, "desk.move", json!({"action":"skip"}));
    assert!(!cli(&h, &["ws", "desk.move", &undo.to_string()]).0);
    assert!(!stage.exists());
    assert_eq!(call(&h, "desk.move", json!({}))["installed"], true);
}
