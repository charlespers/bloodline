#![cfg(target_os = "linux")]
mod common;

use common::{Home, pause};
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::PermissionsExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn the_stop_hook_keeps_changed_pages_and_only_new_errors() {
    let h = Home::new(json!({}));
    // A server connection can close before the renderer has painted. Observe
    // the end of the actual capture browser instead.
    let chrome = h.dir.join("chrome");
    fs::write(
        &chrome,
        r#"#!/bin/sh
echo $$ > "$HOME/browser.pid"
exec google-chrome-stable "$@"
"#,
    )
    .unwrap();
    fs::set_permissions(&chrome, fs::Permissions::from_mode(0o700)).unwrap();
    h.configure(json!({"chrome":chrome}));
    let done = || {
        fs::read_to_string(h.dir.join("browser.pid"))
            .is_ok_and(|pid| !pid.trim().is_empty() && !std::path::Path::new("/proc").join(pid.trim()).join("exe").exists())
    };
    let ws = |op: &str, arg: Value| -> Value {
        let out = h.command(&["ws", op, &arg.to_string()]).env("HOME", &h.dir).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };
    let mut server = Server(
        Command::new("python3")
            .current_dir(&h.dir)
            .env("CLAUDE_CODE_SESSION_ID", "desk-test")
            // Under T3 Code a server belongs to the T3 thread.
            .env_remove("T3CODE_THREAD_ID")
            .args([
                "-c",
                r#"
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import os
OTHER=os.environ["OTHER"]
class Page(BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    def do_GET(self):
        changed = Path("next").exists()
        body = f'''<h1>{'Second' if changed else 'First'}</h1>
          <script>console.error("always")
            fetch('/no',{{method:'POST'}})
            fetch('{OTHER}/no')
          </script>'''
        if changed: body += '<script>console.error("new <button>");console.error("password=hidden")</script>'
        body=body.encode()
        self.send_response(200)
        self.send_header("Content-Type","text/html")
        self.send_header("Content-Length",str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def do_POST(self): Path("post").touch()
s=ThreadingHTTPServer(('127.0.0.1',0),Page)
print(s.server_port,flush=True)
s.serve_forever()"#,
            ])
            .env("OTHER", &h.url)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut port = String::new();
    BufReader::new(server.0.stdout.take().unwrap()).read_line(&mut port).unwrap();
    let hook = |name: &str| {
        ws("thread.hook", json!({"vendor":"claude","event":{"hook_event_name":name,"session_id":"desk-test","prompt":"Restyle"}}))
    };
    let wait = |what: &str, done: &dyn Fn() -> bool| {
        let end = Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(Instant::now() < end, "{what}");
            pause(40)
        }
    };
    hook("UserPromptSubmit");
    wait("first page closed", &done);
    fs::write(h.dir.join("next"), "").unwrap();
    hook("Stop");
    wait("proof task", &|| !ws("task.list", json!({}))[0]["id"].is_null());
    let task = ws("task.list", json!({}))[0].clone();
    assert_eq!(task["source"], "agent:claude:desk-test");
    let get = || ws("task.get", json!({"id":task["id"]}))["messages"][0].clone();
    wait("pictures", &|| !get().is_null());
    let note = get();
    let text = note["text"].as_str().unwrap();
    assert!(text.contains(port.trim()) && text.contains("new <button>") && !text.contains("always") && !text.contains("hidden"), "{note}");
    let images = note["data"]["pictures"].as_array().unwrap();
    assert_eq!(images.len(), 2);
    let load = |i: usize| ws("blob.get", json!({"id":images[i]["blob"]}))["data"].clone();
    assert_ne!(load(0), load(1));
    assert!(!h.dir.join("post").exists());
    assert_eq!(h.seen("GET /no"), 0);
    fs::remove_file(h.dir.join("browser.pid")).unwrap();
    hook("UserPromptSubmit");
    wait("unchanged baseline", &done);
    hook("Stop");
    let unchanged = || {
        let id = ws("task.list", json!({}))[0]["id"].clone();
        if id == task["id"] {
            return Value::Null;
        }
        ws("task.get", json!({"id":id}))["messages"][0].clone()
    };
    wait("unchanged report", &|| !unchanged().is_null());
    let note = unchanged();
    assert!(note["text"].as_str().unwrap().contains("No visible change"), "{note}");
}
