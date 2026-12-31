mod common;
use common::Home;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

fn call(h: &Home, op: &str, arg: Value) -> Value {
    let out = h.command(&["ws", op, &arg.to_string()]).output().unwrap();
    assert!(out.status.success(), "{op}: {}", String::from_utf8_lossy(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn unchanged_drafts_and_read_marks_make_no_events() {
    let h = Home::new(json!({}));
    let t = call(&h, "task.new", json!({"title":"Unread"}));
    let seen = json!({"id":t["id"], "seen":true});
    let marked = call(&h, "task.set", seen.clone());
    assert!(marked["seen"].as_f64().unwrap() >= t["changed"].as_f64().unwrap());
    assert_eq!(call(&h, "task.set", seen), marked);
    for text in ["", "notes", "notes", "edited", "edited", "", ""] {
        call(&h, "draft.put", json!({"place":"new","text":text}));
    }
    let data = json!({"place":"new","data":{"tab":2}});
    call(&h, "draft.put", data.clone());
    call(&h, "draft.put", data);
    assert_eq!(call(&h, "draft.get", json!({"place":"new"})), json!({"text":"","data":{"tab":2}}));
    let db = rusqlite::Connection::open(h.dir.join("workspace.db")).unwrap();
    let count = |scope| db.query_row("SELECT count(*) FROM event WHERE scope=?", [scope], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(count("tasks"), 2);
    assert_eq!(count("drafts"), 4);
}

#[test]
fn confirmed_changes_and_retry_keys_survive_a_kill() {
    let h = Home::new(json!({}));
    let arg = json!({"title":"Check quartz","key":"keep"});
    let task = call(&h, "task.new", arg.clone());
    let pid = h.status()["pid"].as_i64().unwrap() as i32;
    assert!(pid > 1);
    let mut next = UnixStream::connect(h.dir.join("bloodline.front")).unwrap();
    call(&h, "draft.put", json!({"place":"new","text":"kept"}));
    // Let more writes race the kill. The acknowledged draft is in a different place.
    for i in 0..32 {
        writeln!(next, "{}", json!({"op":"draft.put","arg":{"place":"next","text":i.to_string()}})).unwrap();
    }
    assert_eq!(unsafe { libc::kill(pid, libc::SIGKILL) }, 0);
    let _ = next.read_to_end(&mut Vec::new());
    // Its sockets close one after the other. A call in between is cut off, as it should be.
    while UnixStream::connect(h.dir.join("bloodline.front")).is_ok() || UnixStream::connect(h.dir.join("bloodline.sock")).is_ok() {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(call(&h, "task.new", arg), task);
    assert_eq!(call(&h, "draft.get", json!({"place":"new"}))["text"], "kept");
    assert_eq!(call(&h, "memory.search", json!({"query":"quartz"}))["hits"][0]["id"], task["id"]);
}

#[test]
fn ranking_and_reading_use_one_snapshot_and_forget_ends_it() {
    let h = Home::new(json!({}));
    let t = call(&h, "task.new", json!({"title":"Jasper"}));
    let search = || call(&h, "memory.search", json!({"query":"jasper"}))["hits"].take();
    assert_eq!(search()[0]["id"], t["id"]);
    std::thread::scope(|s| {
        s.spawn(|| {
            for title in ["Opal", "Jasper"].into_iter().cycle().take(20) {
                call(&h, "task.set", json!({"id":t["id"], "title":title}));
            }
        });
        for _ in 0..20 {
            let hits = search();
            assert!(hits == json!([]) || hits[0]["title"] == "Jasper", "{hits}");
        }
    });
    assert_eq!(search()[0]["id"], t["id"]);
    assert_eq!(call(&h, "history.forget", json!({"query":"jasper"}))["forgotten"], true);
    assert_eq!(search(), json!([]));
}
