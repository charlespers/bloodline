#[macro_use]
mod common;
use common::{Home, job, pause};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

fn state(h: &Home, id: &str) -> Value {
    let output = h.command(&["ws", "look.job", &json!({"id":id}).to_string()]).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    serde_json::from_slice::<Value>(&output.stdout).unwrap()["state"].take()
}

#[test]
fn foreground_jobs_wait_without_opening_pages_and_can_be_cancelled() {
    // Room for just one script. A page that hasn't loaded holds that place.
    let h = Home::new(json!({"memoryMb":256}));
    let first = job(&h.run_with("first", "await open('SITE/never')", &["--wait", "0"]));
    let end = Instant::now() + Duration::from_secs(20);
    while h.seen("GET /never") == 0 {
        assert!(Instant::now() < end);
        pause(20);
    }
    let second = job(&h.run_with("second", "await open('SITE/must-not-open')", &["--wait", "0"]));
    let third = job(&h.run_with("third", "await open('SITE/third');return page.title()", &["--wait", "0"]));
    assert_eq!(state(&h, &first), "running");
    assert_eq!(state(&h, &second), "queued");
    assert_eq!(state(&h, &third), "queued");
    let list = h.command(&["ws", "look.list"]).output().unwrap();
    let sessions: Vec<Value> = serde_json::from_slice(&list.stdout).unwrap();
    assert!(sessions.iter().any(|s| s["thread"] == "third" && s["queued"] == true && s["open"] == false));
    has!(h.cli("third", &["job", "list"]), "queued");
    has!(h.cli("second", &["job", "cancel", &second]), "cancelled before it started");
    has!(h.cli("first", &["job", "cancel", &first]), "cancelled");
    has!(h.cli("third", &["job", "wait", &third]), "Shop");
    assert_eq!(h.seen("GET /must-not-open"), 0);
}

#[test]
fn fifty_threads_keep_their_own_state() {
    isolate("blood");
}

#[test]
#[ignore = "opens fifty Chrome contexts; run separately on a machine with room"]
fn fifty_chrome_threads_keep_their_own_state() {
    isolate("chrome");
}

fn isolate(engine: &str) {
    let h = Home::new(json!({}));
    if engine == "chrome" {
        for n in 1..=50 {
            has!(h.cli(&format!("thread{n}"), &["session", "--engine", engine]), "Engine: chrome");
        }
    }
    let mut mcp = h.mcp();
    for write in [true, false] {
        for n in 1..=50 {
            let code = if write {
                format!(
                    "await open('{}/{}'); state.n={n}; await page.evaluate(()=>{{document.cookie='n={n}'; localStorage.n='{n}'}});return 'ready'",
                    h.url, n
                )
            } else {
                "return [state.n, await page.evaluate(()=>document.cookie),await page.evaluate(()=>localStorage.n),page.url()].join('|')"
                    .into()
            };
            mcp.send("tools/call", json!({"name":"run","arguments":{"code":code},"_meta":{"threadId":format!("thread{n}")}}));
        }
        for _ in 1..=50 {
            let reply = mcp.next();
            let n = (reply["id"].as_u64().unwrap() - 1) % 50 + 1;
            let expected = if write { "ready".into() } else { format!("{n}|n={n}|{n}|{}/{n}", h.url) };
            assert_eq!(reply["result"]["content"][0]["text"].as_str().unwrap().lines().next().unwrap(), expected);
        }
    }
}
