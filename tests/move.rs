mod common;
use common::Home;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::fs;

struct Desk(Home);
impl Desk {
    fn new() -> Self {
        let home = Home::new(json!({}));
        let h = &home;
        let source = h.dir.join(".config/google-chrome");
        fs::create_dir_all(source.join("Default")).unwrap();
        fs::write(source.join("Local State"), r#"{"profile":{"info_cache":{"Default":{"name":"Desk"}}}}"#).unwrap();
        let db = |name: &str, sql: &str| Connection::open(source.join("Default").join(name)).unwrap().execute_batch(sql).unwrap();
        db("History", "CREATE TABLE urls(hidden); INSERT INTO urls VALUES(0),(1)");
        db("Cookies","CREATE TABLE cookies(host_key,top_frame_site_key DEFAULT '',has_expires DEFAULT 0,expires_utc DEFAULT 0,name DEFAULT 'sid',value,path DEFAULT '/',last_update_utc,is_httponly DEFAULT 1); CREATE UNIQUE INDEX cookies_unique_index ON cookies(host_key,name,path);
          INSERT INTO cookies(host_key,value,last_update_utc) VALUES('shop.example','private',10),('.chatgpt.com','excluded',30),('auth.claude.ai','excluded',20)");
        db(
            "Login Data For Account",
            "CREATE TABLE logins(origin_url,signon_realm,blacklisted_by_user);INSERT INTO logins VALUES('https://shop.example/','https://shop.example/',0),('https://auth.openai.com','',0)",
        );
        Self(home)
    }
    fn call(&self, arg: Value) -> Result<Value, String> {
        let out = self.0.command(&["ws", "desk.move", &arg.to_string()]).env("HOME", &self.0.dir).output().unwrap();
        if out.status.success() {
            Ok(serde_json::from_slice(&out.stdout).unwrap())
        } else {
            Err(String::from_utf8_lossy(&out.stderr).into())
        }
    }
}
#[test]
fn first_copy_is_all_or_nothing_and_discloses_only_counts() {
    let d = Desk::new();
    let state = d.call(json!({})).unwrap();
    let profile = &state["profiles"][0]["path"];
    let from = d.0.dir.join(".config/google-chrome/Default");
    let to = d.0.dir.join(".local/share/bloodline/browser/Default");
    let old = fs::read(from.join("Cookies")).unwrap();
    assert!(d.call(json!({"action":"bring","profile":"/tmp"})).is_err());
    let ask = |action: &str| d.call(json!({"action":action,"profile":profile}));
    let preview = ask("preview").unwrap();
    assert_eq!(preview["counts"]["Sites with cookies"], 1);
    assert_eq!(preview["counts"]["Saved passwords"], 1);
    assert_eq!(preview["counts"]["History pages"], 1);
    assert!(!preview.to_string().contains("private"));
    assert!(!to.exists());
    fs::write(from.join("Bookmarks"), "bad").unwrap();
    assert!(ask("bring").is_err());
    assert!(!to.exists());
    fs::remove_file(from.join("Bookmarks")).unwrap();
    assert_eq!(ask("bring").unwrap(), preview);
    assert_eq!(fs::read(from.join("Cookies")).unwrap(), old);
    assert_eq!(d.call(json!({})).unwrap()["result"], preview);
    assert!(ask("bring").is_err());
    assert!(ask("skip").is_err());
    assert!(!fs::read(to.join("Cookies")).unwrap().windows(8).any(|s| s == b"excluded"));
}

#[test]
fn session_text_is_never_an_order_or_a_secret_to_replay() {
    let d = Desk::new();
    let dir = d.0.dir.join(".config/google-chrome/Default/Sessions");
    fs::create_dir(&dir).unwrap();
    let mut log = b"SNSS\x03\0\0\0".to_vec();
    for (id, url) in [
        "https://shop.example/read",
        "javascript:alert(1)",
        "file:///etc/hosts",
        "https://user:pass@shop.example/",
        "https://auth.openai.com/",
        "https://shop.example/login",
        "https://shop.example/#access_token=secret",
    ]
    .iter()
    .enumerate()
    {
        let n = url.len() as u32;
        log.extend(((n + 17) as u16).to_le_bytes());
        log.push(6);
        for word in [n + 12, id as u32, 0, n] {
            log.extend(word.to_le_bytes());
        }
        log.extend(url.as_bytes());
    }
    fs::write(dir.join("Session_123"), log).unwrap();
    let state = d.call(json!({})).unwrap();
    d.call(json!({"action":"bring","profile":state["profiles"][0]["path"]})).unwrap();
    assert_eq!(d.call(json!({"action":"tabs"})).unwrap(), json!([{"url":"https://shop.example/read","group":null}]));
    d.call(json!({"action":"forgetTabs"})).unwrap();
    assert_eq!(d.call(json!({"action":"tabs"})).unwrap(), json!([]));
    assert!(d.call(json!({"action":"forgetTabs"})).is_err());
}

#[test]
fn extensions_are_an_inventory_not_instructions() {
    let d = Desk::new();
    let from = d.0.dir.join(".config/google-chrome/Default");
    let id = "c".repeat(32);
    let folder = from.join("Extensions").join(&id).join("1");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("icon.png"), include_bytes!("../ext/icons/48.png")).unwrap();
    fs::write(folder.join("manifest.json"), r#"{"name":"<img onerror=alert()>","icons":{"48":"icon.png"}}"#).unwrap();
    let bad = "d".repeat(32);
    fs::write(
        from.join("Preferences"),
        json!({"extensions":{"pinned_extensions":[id],"settings":{
            (bad.clone()):{"path":"../","manifest":{"name":"Not a store app","icons":{"16":"../../anything"}},"state":0},
            (id.clone()):{"path":format!("{id}/1"),"from_webstore":true},
            "../bad":{"from_webstore":true}
        }}})
        .to_string(),
    )
    .unwrap();
    let profile = d.call(json!({})).unwrap()["profiles"][0]["path"].clone();
    assert_eq!(d.call(json!({"action":"bring","profile":profile})).unwrap()["extensions"], 2);
    let list = d.call(json!({"action":"extensions"})).unwrap();
    assert_eq!(list[0]["id"], id);
    assert_eq!(list[0]["status"], "Pinned");
    assert_eq!(list[0]["store"], true);
    assert!(list[0]["icon"].is_string());
    assert_eq!(list[1]["status"], "Off");
    assert!(list[1]["icon"].is_null());
    assert!(!d.0.dir.join(".local/share/bloodline/browser/Default/Extensions").exists());
}

#[test]
fn refresh_and_undo_skip_newer_cookies_and_do_not_change_anything_else() {
    let d = Desk::new();
    let from = d.0.dir.join(".config/google-chrome/Default");
    let origin = Connection::open(from.join("Cookies")).unwrap();
    origin.execute_batch("INSERT INTO cookies(host_key,last_update_utc) VALUES('keep.test',5),('gone.test',5),('rotate.test',5)").unwrap();
    let to = d.0.dir.join(".local/share/bloodline/browser/Default");
    let act = |action: &str| d.call(json!({"action":action})).unwrap_or_else(|e| panic!("{action}: {e}"));
    let p = act("list")["profiles"][0]["path"].clone();
    d.call(json!({"action":"bring","profile":p})).unwrap();
    assert_eq!(act("again")["changed"], 0);
    assert_eq!(act("list")["changes"]["undo"], false);
    fs::write(to.join("Bookmarks"), "new here").unwrap();
    let here = Connection::open(to.join("Cookies")).unwrap();
    here.execute_batch("UPDATE cookies SET last_update_utc=50 WHERE host_key='keep.test'; DELETE FROM cookies WHERE host_key='gone.test'")
        .unwrap();
    origin
        .execute_batch(
            "UPDATE cookies SET last_update_utc=30;
        INSERT INTO cookies(host_key,last_update_utc,is_httponly) VALUES ('new.test',90000000000000000,1),('not.test',90000000000000000,0)",
        )
        .unwrap();
    assert_eq!(act("again")["changed"], 3);
    let time = |host: &str| here.query_row("SELECT last_update_utc FROM cookies WHERE host_key=?", [host], |r| r.get::<_, i64>(0)).ok();
    assert_eq!(time("shop.example"), Some(30));
    assert_eq!(time("keep.test"), Some(50));
    assert_eq!(time("not.test"), None);
    assert_eq!(time("gone.test"), None);
    assert_eq!(time(".chatgpt.com"), None);
    assert!(time("new.test").is_some());
    here.execute_batch("UPDATE cookies SET last_update_utc=80 WHERE host_key='rotate.test'").unwrap();
    assert_eq!(act("undoAgain")["changed"], 2);
    assert_eq!(time("rotate.test"), Some(80));
    assert_eq!(time("shop.example"), Some(10));
    assert_eq!(time("keep.test"), Some(50));
    assert_eq!(time("new.test"), None);
    drop(here);
    let aside = act("undo");
    assert!(!to.exists());
    assert_eq!(fs::read_to_string(std::path::Path::new(aside["aside"].as_str().unwrap()).join("Default/Bookmarks")).unwrap(), "new here");
    assert_eq!(act("list")["installed"], false);
    assert!(from.join("Cookies").exists());
}

#[test]
fn no_write_while_the_destination_has_a_lock_even_without_a_socket() {
    let d = Desk::new();
    let dir = d.0.dir.join(".local/share/bloodline/browser");
    let act = |action: &str| d.call(json!({"action":action})).unwrap();
    let profile = act("list")["profiles"][0]["path"].clone();
    d.call(json!({"action":"bring","profile":profile})).unwrap();
    std::os::unix::fs::symlink("machine-99", dir.join("SingletonLock")).unwrap();
    assert_eq!(act("undo")["pending"], "undo");
    assert!(dir.join("Default/Cookies").is_file());
    assert!(d.call(json!({"action":"again"})).is_err());
    assert_eq!(act("list")["changes"]["pending"], "undo");
    act("cancel");
    assert!(act("list")["changes"]["pending"].is_null());
    assert!(dir.join("Default/Cookies").is_file());
}

#[test]
fn other_browsers_do_not_supply_encrypted_logins() {
    let d = Desk::new();
    let config = d.0.dir.join(".config");
    fs::rename(config.join("google-chrome"), config.join("chromium")).unwrap();
    let profile = d.call(json!({})).unwrap()["profiles"][0]["path"].clone();
    let report = d.call(json!({"action":"bring","profile":profile})).unwrap();
    let to = d.0.dir.join(".local/share/bloodline/browser/Default");
    assert!(to.join("History").is_file());
    assert!(!to.join("Cookies").exists());
    assert!(!to.join("Login Data").exists());
    assert!(report["notes"].to_string().contains("different key"));
}
