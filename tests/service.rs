#[macro_use]
mod common;
use common::{Home, hello, pause};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

fn browsers(daemon: &Value) -> Vec<String> {
    let out = Command::new("ps").args(["-A", "-o", "pid=,ppid=,args="]).output().unwrap();
    let (rows, pid) = (String::from_utf8(out.stdout).unwrap(), daemon.to_string());
    rows.lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>())
        .filter(|r| r[1] == pid && r[2].contains("blood-browser"))
        .map(|r| r[0].to_string())
        .collect()
}

#[test]
fn clients_that_start_together_share_one_daemon() {
    let h = Home::new(json!({}));
    let pids: HashSet<_> = thread::scope(|s| {
        let all: Vec<_> = (0..8)
            .map(|i| {
                let h = &h;
                s.spawn(move || {
                    has!(h.run(&format!("t{i}"), "1"), "1");
                    h.status()["pid"].as_u64().unwrap()
                })
            })
            .collect();
        all.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert_eq!(pids.len(), 1);
}
#[test]
fn mcp_keeps_codex_threads_in_one_process_apart_and_sends_pictures_as_pictures() {
    let h = Home::new(json!({}));
    let mut c = h.mcp();
    assert_eq!(c.ask("server/discover", json!({}))["error"]["code"], -32601); // makes Codex fall back to initialize
    assert_eq!(c.ask("initialize", json!({ "protocolVersion": "2025-06-18" }))["result"]["protocolVersion"], "2025-06-18");
    let tools = c.ask("tools/list", json!({}))["result"]["tools"].take();
    assert_eq!(
        tools.as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect::<Vec<_>>(),
        ["read", "run", "job", "session"]
    );
    assert!(tools.to_string().len() < 3300, "descriptions cost every session tokens");
    for t in ["one", "two"] {
        c.run(&format!("await open('{}/{t}')", h.url), t);
    }
    has!(c.run("page.url()", "one")["content"][0]["text"].as_str().unwrap(), "/one");
    let shot = c.run("page.screenshot()", "two");
    assert_eq!(shot["content"][1]["mimeType"], "image/png");
    assert!(shot["content"][1]["data"].as_str().unwrap().starts_with("iVBOR"));
    assert_eq!(c.run("throw new Error('no')", "one")["isError"], true);
}
#[test]
fn an_agent_outlives_the_daemon() {
    let h = Home::new(json!({}));
    let mut c = h.mcp();
    c.run(&format!("await open('{}/kept')", h.url), "t");
    c.send("tools/call", json!({ "name": "run", "arguments": { "code": "await sleep(60000)" }, "_meta": { "threadId": "u" } }));
    pause(300);
    let pid = h.status()["pid"].to_string();
    pause(4000); // saved a second after a job, later on a busy machine
    Command::new("kill").args(["-9", &pid]).status().unwrap();
    has!(c.next().to_string(), "The bloodline daemon stopped. Try again.");
    has!(c.run("page.url()", "t")["content"][0]["text"].as_str().unwrap(), "/kept\nNote: This tab was reopened");
}
#[test]
fn being_told_to_end_saves_first() {
    let h = Home::new(json!({}));
    h.run("a", "await open('SITE/term'); state.v = 3");
    Command::new("kill").arg(h.status()["pid"].to_string()).status().unwrap();
    pause(500);
    has!(h.cli("a", &["status"]), "not running");
    has!(h.run("a", "page.url() + state.v"), "/term3");
}
#[test]
fn read_goes_on_where_it_stopped_and_uses_chrome_when_blood_is_refused() {
    let h = Home::new(json!({}));
    let long = format!("{}/long", h.url);
    let first = h.cli("a", &["read", &long, "--max", "500"]);
    let next = first.split("with offset ").nth(1).unwrap();
    has!(h.cli("a", &["read", &long, "--max", "500", "--offset", next]), "Paragraph 5");
    assert_eq!(h.seen("GET /long"), 1);
    has!(h.cli("a", &["read", &format!("{}/chrome-only", h.url)]), "(read with Chrome: status 403)", "For Chrome");
    has!(h.cli("a", &["read", "file:///etc/passwd"]), "Error: read takes http");
}
#[test]
fn a_browser_that_dies_is_replaced() {
    let h = Home::new(json!({}));
    h.run("a", "await open('SITE/alive')");
    pause(1500);
    let all = browsers(&h.status()["pid"]);
    assert_eq!(all.len(), 1);
    Command::new("kill").args(["-9", &all[0]]).status().unwrap();
    // Caught in the act, it says so. It never answers from a page that isn't there.
    let now = h.run("a", "page.url()");
    assert!(now.contains("/alive") || now.contains("stopped"), "{now}");
    pause(100);
    has!(h.run("a", "await page.title(); return page.url()"), "/alive");
}
#[test]
fn idle_threads_are_put_away_with_their_browsers() {
    let h = Home::new(json!({ "idleMinutes": 0.02 }));
    h.run("a", "await open('SITE/idle')");
    let pid = h.status()["pid"].clone();
    h.until("asleep", |now| now["threads"] == json!([]) && now["engines"] == json!([]));
    assert!(browsers(&pid).is_empty());
    has!(h.run("a", "page.url()"), "/idle\nNote: This tab was reopened");
}
#[test]
fn over_the_memory_budget_idle_threads_are_put_away_before_their_time() {
    let h = Home::new(json!({ "memoryMb": 1, "spareSeconds": 0 }));
    h.run("a", "await open('SITE/tight'); state.v = 7");
    h.until("asleep", |now| now["threads"] == json!([]));
    has!(h.run("a", "page.url() + state.v"), "/tight7");
}
#[test]
fn a_wrong_configuration_is_named() {
    let h = Home::new(json!({ "maxJob": 1 }));
    has!(h.cli("a", &["doctor"]), "FAIL config", "maxJob");
}
#[test]
fn a_call_is_answered_once_when_the_daemon_is_replaced() {
    let h = Home::new(json!({}));
    let mut c = h.mcp();
    let run = |code: &str| json!({ "name": "run", "arguments": { "code": code, "max": 900000 } });
    c.send("tools/call", run("'a'.repeat(800000)")); // more than a pipe holds, so its reader is stuck
    while !h.cli("", &["status"]).starts_with('{') {
        pause(20);
    }
    pause(500);
    let pid = h.status()["pid"].to_string();
    h.cli("a", &["stop", "--force"]);
    // Until it is gone, or it takes the call and drops it.
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while Command::new("kill").args(["-0", &pid]).stderr(std::process::Stdio::null()).status().unwrap().success() {
        assert!(std::time::Instant::now() < end, "it never ended");
        pause(10)
    }
    let second = c.send("tools/call", run("await sleep(700); return 'second'"));
    pause(300);
    c.next();
    let answer = c.next();
    assert_eq!(answer["id"], second);
    has!(answer, "second");
    let third = c.send("ping", json!({}));
    assert_eq!(c.next()["id"], third);
}
#[test]
fn only_a_newer_version_takes_over_and_only_when_nothing_is_under_way() {
    let h = Home::new(json!({}));
    h.run("a", "1");
    assert!(hello(&h, "0.0.9"));
    thread::scope(|s| {
        let read = s.spawn(|| h.cli("a", &["read", &format!("{}/slow", h.url)]));
        // The page takes 400 ms. Its request says that the reading is under way.
        while h.seen("GET /slow") == 0 {
            pause(10);
        }
        assert!(hello(&h, "99.0.0"));
        has!(read.join().unwrap(), "Here");
    });
    assert!(!hello(&h, "99.0.0"));
}
#[test]
fn an_agent_leaves_no_dead_daemons_behind() {
    let h = Home::new(json!({}));
    let mut c = h.mcp();
    for _ in 0..3 {
        c.ask("ping", json!({}));
        h.cli("a", &["stop"]);
    }
    pause(300);
    let out = Command::new("ps").args(["-A", "-o", "ppid=,stat="]).output().unwrap();
    let mine = c.pid().to_string();
    let dead = String::from_utf8(out.stdout).unwrap().lines().filter(|l| l.split_whitespace().next() == Some(&mine)).count();
    assert_eq!(dead, 0);
}
#[test]
fn threads_that_read_the_same_page_each_go_on_in_their_own_copy() {
    let h = Home::new(json!({}));
    let page = format!("{}/edition", h.url);
    let first = h.cli("a", &["read", &page, "--max", "200"]);
    has!(h.cli("b", &["read", &page, "--max", "200"]), "Edition 2");
    has!(h.cli("a", &["read", &page, "--offset", first.split("with offset ").nth(1).unwrap()]), "Edition 1");
    has!(h.cli("a", &["read", &format!("{}/moody", h.url)]), "Welcome");
}
#[test]
fn a_browser_that_dies_does_not_take_saved_addresses_with_it() {
    let h = Home::new(json!({}));
    h.run("a", "await open('SITE/kept')");
    pause(1500);
    h.run("a", "state.x = 2");
    Command::new("kill").args(["-9", &browsers(&h.status()["pid"])[0]]).status().unwrap();
    pause(1500);
    h.cli("a", &["stop"]);
    has!(h.run("a", "page.url() + state.x"), "/kept2\n");
}
#[test]
fn a_person_signs_in_once_and_agents_start_signed_in() {
    let h = Home::new(json!({}));
    // The real thing opens a window.
    let chrome = h.dir.join("chrome");
    let found = h.cli("a", &["doctor"]);
    let real = found.lines().find_map(|l| l.strip_prefix("ok   chrome: ")).expect("Chrome is installed");
    fs::write(&chrome, format!("#!/bin/sh\nexec '{real}' --headless=new \"$@\"\n")).unwrap();
    fs::set_permissions(&chrome, fs::Permissions::from_mode(0o700)).unwrap();
    h.configure(json!({ "chrome": chrome }));
    let mut login =
        h.command(&["login", "shop", &format!("{}/sign-in", h.url)]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    while h.seen("GET /done") == 0 {
        assert!(Instant::now() < end, "the sign-in page never opened");
        pause(50);
    }
    pause(200);
    login.stdin.take().unwrap().write_all(b"\n").unwrap();
    has!(String::from_utf8(login.wait_with_output().unwrap().stdout).unwrap(), "Saved 1 cookies");
    h.cli("a", &["session", "--login", "shop"]);
    has!(h.run("a", "await open('SITE'); return page.evaluate(() => document.cookie + localStorage.token)"), "sid=7t\n");
}
#[test]
fn an_agent_started_before_an_update_can_start_the_new_version() {
    let h = Home::new(json!({}));
    let (program, next) = (h.dir.join("bloodline"), h.dir.join("next"));
    std::fs::copy(h.command(&[]).get_program(), &program).unwrap();
    std::fs::copy(&program, &next).unwrap();
    let mut m = h.mcp_of(&program);
    std::fs::rename(&next, &program).unwrap();
    has!(m.run("return 'still here'", "a"), "still here");
}

#[test]
fn terminal_errors_lead_to_a_working_example() {
    let h = Home::new(json!({}));
    let unknown = h.cli("a", &["bogus"]);
    assert!(unknown.contains("bloodline --help") && unknown.len() < 100);
    has!(h.cli("a", &["run", "--help"]), "bloodline --help");
    has!(h.cli("a", &["run"]), "await open", "return snap()");
    has!(h.cli("a", &["help"]), "JavaScript", "return snap()", "approve(locator,reason)");
}
