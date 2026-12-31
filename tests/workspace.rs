#[macro_use]
mod common;
use common::Home;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::process::Stdio;
use std::time::Duration;

struct Front(BufReader<UnixStream>, u64, Vec<Value>);
impl Front {
    fn new(h: &Home) -> Front {
        h.run("start", "1");
        let link = UnixStream::connect(h.dir.join("bloodline.front")).unwrap();
        link.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        Front(BufReader::new(link), 0, vec![])
    }
    fn read(&mut self) -> Value {
        let mut line = String::new();
        self.0.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
    /// The answer. Changes that come before it are kept.
    fn ask(&mut self, op: &str, arg: Value) -> Value {
        self.1 += 1;
        let id = self.1;
        self.0.get_mut().write_all((json!({ "id": id, "op": op, "arg": arg }).to_string() + "\n").as_bytes()).unwrap();
        loop {
            let got = self.read();
            if got["id"] == id {
                return got;
            }
            self.2.push(got)
        }
    }
    fn ok(&mut self, op: &str, arg: Value) -> Value {
        let mut got = self.ask(op, arg);
        assert!(got.get("error").is_none(), "{op}: {got}");
        got["ok"].take()
    }
}

#[test]
fn a_task_is_kept_and_everyone_watching_hears_of_it() {
    let h = Home::new(json!({}));
    let (mut a, mut b) = (Front::new(&h), Front::new(&h));
    b.ok("watch", json!({ "scopes": ["tasks"] }));
    let task = a.ok("task.new", json!({ "text": "Compare three hotels\nin Lisbon", "engine": "none" }));
    assert_eq!(task["title"], "Compare three hotels");
    let heard = b.read();
    assert_eq!((&heard["kind"], &heard["now"]["id"]), (&json!("task"), &task["id"]));
    let got = a.ok("task.get", json!({ "id": task["id"] }));
    assert_eq!(got["messages"][0]["text"], "Compare three hotels\nin Lisbon");
    h.command(&["stop"]).output().unwrap();
    let list = Front::new(&h).ok("task.list", json!({}));
    assert_eq!(list[0]["id"], task["id"], "it survives the daemon");
}
#[test]
fn the_same_request_twice_is_done_once() {
    let h = Home::new(json!({}));
    let mut a = Front::new(&h);
    let first = a.ok("task.new", json!({ "title": "Once", "key": "k1" }));
    assert_eq!(a.ok("task.new", json!({ "title": "Once", "key": "k1" })), first);
    assert_eq!(a.ask("task.new", json!({ "title": "Other", "key": "k1" }))["error"]["code"], "conflict");
    assert_eq!(a.ok("task.list", json!({})).as_array().unwrap().len(), 1);
}
#[test]
fn changes_come_in_order_and_a_front_end_that_does_not_read_is_cut_off() {
    let h = Home::new(json!({}));
    let (mut a, mut quick, mut slow) = (Front::new(&h), Front::new(&h), Front::new(&h));
    quick.ok("watch", json!({ "scopes": ["draft*"] }));
    slow.ok("watch", json!({ "scopes": ["*"] }));
    let text = "x".repeat(2000);
    let reader = std::thread::spawn(move || (0..4000).map(|_| quick.read()["seq"].as_i64().unwrap()).collect::<Vec<_>>());
    for i in 0..4000 {
        a.ok("draft.put", json!({ "place": "new", "text": format!("{i} {text}") }));
    }
    let seen = reader.join().unwrap();
    assert!(seen.windows(2).all(|w| w[0] < w[1]));
    let mut rest = Vec::new();
    slow.0.read_to_end(&mut rest).expect("it ends, and doesn't wait for ever");
    assert!(a.ok("draft.get", json!({ "place": "new" }))["text"].as_str().unwrap().starts_with("3999 "));
}
#[test]
fn chrome_reaches_it_through_the_native_host() {
    let h = Home::new(json!({}));
    let mut host = h.command(&["native-host"]).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let (mut to, mut from) = (host.stdin.take().unwrap(), host.stdout.take().unwrap());
    let mut ask = |message: Value| {
        let text = message.to_string();
        to.write_all(&(text.len() as u32).to_ne_bytes()).and_then(|_| to.write_all(text.as_bytes())).unwrap();
        let mut size = [0; 4];
        from.read_exact(&mut size).unwrap();
        let mut answer = vec![0; u32::from_ne_bytes(size) as usize];
        from.read_exact(&mut answer).unwrap();
        serde_json::from_slice::<Value>(&answer).unwrap()
    };
    assert_eq!(ask(json!({ "id": 1, "op": "watch", "arg": { "scopes": ["tasks"] } }))["ok"]["protocol"], 1);
    assert_eq!(ask(json!({ "id": 2, "op": "no.such", "arg": {} }))["error"]["code"], "unknown");
    let part = ask(json!({ "id": 3, "op": "blob.put", "arg": { "type": "text/plain", "data": "aGk=", "last": true } }));
    let got = ask(json!({ "id": 4, "op": "blob.get", "arg": { "id": part["ok"]["id"] } }));
    assert_eq!((&got["ok"]["data"], &got["ok"]["last"]), (&json!("aGk="), &json!(true)));
    drop(to);
    assert!(host.wait().unwrap().success());
}

#[test]
fn a_picture_with_a_missing_piece_is_not_complete() {
    let h = Home::new(json!({}));
    let mut a = Front::new(&h);
    let id = a.ok("blob.put", json!({"data":"YWI="}))["id"].clone();
    assert!(a.ask("blob.put", json!({"id":id,"data":"Y2Q=","at":5,"last":true})).get("error").is_some());
    a.ok("blob.put", json!({"id":id,"data":"Y2Q=","at":2,"last":true}));
    assert_eq!(a.ok("blob.get", json!({"id":id}))["data"], "YWJjZA==");
    std::fs::write(h.dir.join("blobs").join(id.as_str().unwrap()), b"ab").unwrap();
    assert!(a.ask("blob.get", json!({"id":id})).get("error").is_some());
}
