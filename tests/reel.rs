//! What is said in a video, for agents: through `read`, and in a task of his. The pages are those of reel.mjs.
#[macro_use]
mod common;
use common::Home;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{fs, path::Path, thread};

type Asked = Arc<Mutex<Vec<String>>>;
fn answer(mut to: TcpStream, asked: &Asked) -> Option<()> {
    let mut lines = BufReader::new(to.try_clone().ok()?).lines().map_while(|l| l.ok());
    let first = lines.next()?;
    lines.take_while(|l| !l.is_empty()).for_each(drop);
    let path = first.split(' ').nth(1)?.split('?').next()?.trim_start_matches('/').to_string();
    asked.lock().unwrap().push(path.clone());
    let kind = match path.rsplit('.').next()? {
        "html" => "text/html; charset=utf-8",
        "vtt" => "text/vtt",
        "webm" => "video/webm",
        _ => "application/x-mpegurl",
    };
    let body = fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/reel").join(&path)).ok();
    let status = if body.is_some() { "200 OK" } else { "404 No" };
    let body = body.unwrap_or_default();
    write!(to, "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).ok()?;
    to.write_all(&body).ok()
}
fn site() -> (String, Asked) {
    let site = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", site.local_addr().unwrap());
    let asked = Asked::default();
    let log = asked.clone();
    thread::spawn(move || {
        for to in site.incoming().flatten() {
            let log = log.clone();
            thread::spawn(move || answer(to, &log));
        }
    });
    (url, asked)
}

#[test]
fn an_agent_reads_what_is_said_without_the_video() {
    let h = Home::new(json!({}));
    let (url, asked) = site();
    let said = h.cli("a", &["read", &format!("{url}lesson.html"), "--max", "20000"]);
    has!(said, "# What bees know about cities", "This page has a video", "[0:02] Good evening", "[1:24] Decisions are made by the crowd.");
    has!(said, "A talk in the library, recorded for the course.");
    assert!(!said.contains("Guten Abend"), "one language is enough: {said}");
    // The rest of a long one is there without loading the page again.
    let loads = |a: &Asked| a.lock().unwrap().iter().filter(|p| *p == "lesson.html").count();
    let part = h.cli("a", &["read", &format!("{url}lesson.html"), "--max", "500"]);
    let before = loads(&asked);
    let at = part.rsplit(' ').next().unwrap().to_string();
    has!(h.cli("a", &["read", &format!("{url}lesson.html"), "--offset", &at, "--max", "300"]), "] ");
    assert_eq!(loads(&asked), before);
    // A part he names is that part alone.
    let named = h.cli("a", &["read", &format!("{url}lesson.html"), "--selector", "h1"]);
    assert!(!named.contains("Good evening"), "{named}");
}
#[test]
fn a_player_that_comes_late_is_waited_for_and_none_is_said() {
    let h = Home::new(json!({}));
    let (url, asked) = site();
    let [stream, bare, article] = ["stream.html", "bare.html", "article.html"].map(|p| h.cli("a", &["read", &format!("{url}{p}")]));
    has!(stream, "[0:01] The first line of the stream.", "[0:28] This one stands in both files.", "And this is the last line.");
    assert_eq!(stream.matches("stands in both files").count(), 1, "{stream}");
    has!(bare, "The video on this page", "names no captions, so there is no text of it.");
    assert!(!article.contains("captions"), "a clip in an article is no news: {article}");
    // Only the short lists and texts, and never the stream itself.
    assert!(!asked.lock().unwrap().iter().any(|p| p == "video.m3u8" || p == "audio.m3u8"));
}
#[test]
fn a_task_gets_the_captions_too_and_can_read_on_in_them() {
    let h = Home::new(json!({}));
    let (url, _) = site();
    let plan = h.dir.join("claude");
    let text = include_str!("common/claude.py")
        .replace("if name=='read':", "if name=='more': name,a='read',dict(attachment=1,query=what)\n        elif name=='read':");
    fs::write(&plan, text).unwrap();
    fs::set_permissions(&plan, fs::Permissions::from_mode(0o700)).unwrap();
    let ws = |op: &str, arg: Value| -> Value {
        let path = format!("{}:{}", h.dir.display(), std::env::var("PATH").unwrap());
        let out = h.command(&["ws", op, &arg.to_string()]).env("HOME", &h.dir).env("PATH", path).output().unwrap();
        serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{op}: {}", String::from_utf8_lossy(&out.stderr)))
    };
    ws("engine.enable", json!({"id":"claude"}));
    let task = ws("task.new", json!({"text":format!("read {url}lesson.html\nmore varroa"),"engine":"claude","access":"read"}));
    let end = Instant::now() + Duration::from_secs(40);
    let said = loop {
        let got = ws("task.get", json!({"id":task["id"]}));
        if !matches!(got["task"]["state"].as_str(), Some("queued" | "working")) {
            break got["messages"].to_string();
        }
        assert!(Instant::now() < end, "{got}");
        thread::sleep(Duration::from_millis(150));
    };
    has!(said, "Captions of the video on", "[0:02] Good evening", "It is called varroa");
}
