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

#[cfg(target_os = "linux")]
#[test]
fn when_disk_and_log_fill_the_daemon_retries_without_another_turn() {
    let h = Home::new(json!({}));
    let log = std::fs::OpenOptions::new().write(true).open("/dev/full").unwrap();
    let mut child = h.command(&["daemon"]).stderr(log).spawn().unwrap();
    common::until("daemon", || h.dir.join("bloodline.front").exists().then_some(()));
    has!(h.run("one", "return 123"), "123");
    let threads = h.dir.join("threads");
    std::fs::rename(&threads, h.dir.join("before")).unwrap();
    std::fs::write(&threads, "").unwrap();
    pause(2300);
    std::fs::remove_file(&threads).unwrap();
    std::fs::rename(h.dir.join("before"), &threads).unwrap();
    let start = Instant::now();
    while std::fs::read_dir(&threads).unwrap().next().is_none() {
        assert!(child.try_wait().unwrap().is_none());
        if start.elapsed() > Duration::from_secs(6) {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("session never saved");
        }
        pause(50);
    }
    h.cli("", &["stop", "--force"]);
    assert!(child.wait().unwrap().success());
}

#[test]
fn a_returned_state_change_survives_an_immediate_kill() {
    let h = Home::new(json!({}));
    has!(h.run("one", "await open('SITE/here');state.next=12;return state.next"), "12");
    let pid = h.status()["pid"].as_i64().unwrap() as i32;
    assert!(pid > 1);
    assert_eq!(unsafe { libc::kill(pid, libc::SIGKILL) }, 0);
    has!(h.run("one", "return [state.next,page.url()].join()"), &format!("12,{}/here", h.url));
}
#[test]
fn closed_threads_stay_forgotten_after_autosave_and_shutdown() {
    let h = Home::new(json!({}));
    has!(h.run("one", "return 123"), "123");
    has!(h.cli("one", &["session", "--close"]), "Session closed");
    pause(2200);
    assert_eq!(h.status()["saved"], 0);
    h.cli("", &["stop", "--force"]);
    assert_eq!(std::fs::read_dir(h.dir.join("threads")).unwrap().count(), 0);
}

#[test]
fn stop_does_not_claim_unsaved_sessions_were_saved() {
    let h = Home::new(json!({}));
    has!(h.run("one", "return 123"), "123");
    let threads = h.dir.join("threads");
    std::fs::rename(&threads, h.dir.join("before")).unwrap();
    std::fs::write(&threads, "").unwrap();
    let out = h.command(&["stop", "--force"]).output().unwrap();
    assert!(!out.status.success());
    has!(String::from_utf8_lossy(&out.stderr), "not saved");
}

#[cfg(target_os = "linux")]
#[test]
fn thirty_agents_and_fronts_need_one_descriptor_per_connection() {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;

    let h = Home::new(json!({}));
    h.cli("", &["ws", "task.list"]);
    let pid = h.status()["pid"].as_u64().unwrap();
    let count = || std::fs::read_dir(format!("/proc/{pid}/fd")).unwrap().count();
    let before = count();
    let mut open = Vec::new();
    for (file, message) in [
        ("bloodline.front", json!({"id":1,"op":"task.list"})),
        ("bloodline.sock", json!({"version":"0.0.1","thread":"agent","fixed":true})),
    ] {
        for _ in 0..30 {
            let mut link = UnixStream::connect(h.dir.join(file)).unwrap();
            writeln!(link, "{message}").unwrap();
            assert!(BufReader::new(&link).read_line(&mut String::new()).unwrap() > 0);
            open.push(link);
        }
    }
    // Allow for transient files during startup.
    let extra = count().saturating_sub(before);
    assert!(extra <= open.len() + 8, "{extra} descriptors for {} connections", open.len());
}

#[cfg(target_os = "linux")]
#[test]
fn a_killed_daemon_does_not_leave_a_secret_command_running() {
    let h = Home::new(json!({}));
    let marker = h.dir.join("waiting");
    let command = json!(["sh", "-c", "echo $$ > \"$1\"; exec sleep 60", "test", marker]);
    h.configure(json!({"ask":["echo","yes"],"secrets":{"PW":{"origin":h.url,"command":command}}}));
    h.run_with("a", "await open('SITE/test/login'); await fillSecret('[name=w]', 'PW')", &["--background"]);
    let pid = h.status()["pid"].as_i64().unwrap() as i32;
    let child: i32 = common::until("secret command", || std::fs::read_to_string(&marker).ok()?.trim().parse().ok());
    assert!(pid > 1 && child > 1);
    assert_eq!(unsafe { libc::kill(pid, libc::SIGKILL) }, 0);
    for _ in 0..100 {
        let status = std::fs::read_to_string(format!("/proc/{child}/status")).unwrap_or_default();
        if status.is_empty() || status.contains("State:\tZ") {
            return;
        }
        pause(20);
    }
    unsafe { libc::kill(child, libc::SIGKILL) };
    panic!("secret command still running");
}
