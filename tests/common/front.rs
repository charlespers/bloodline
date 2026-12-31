//! A workspace connection, without starting a browser session.
use crate::common::Home;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

pub struct Front(BufReader<UnixStream>, u64);
impl Front {
    pub fn new(h: &Home) -> Front {
        Self::with_home(h, &h.dir)
    }
    pub fn with_home(h: &Home, home: &Path) -> Front {
        assert!(h.command(&["ws", "task.list"]).env("HOME", home).output().unwrap().status.success());
        let link = UnixStream::connect(h.dir.join("bloodline.front")).unwrap();
        link.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        Front(BufReader::new(link), 0)
    }
    pub fn ask(&mut self, op: &str, arg: Value) -> Value {
        self.1 += 1;
        let id = self.1;
        writeln!(self.0.get_mut(), "{}", json!({ "id": id, "op": op, "arg": arg })).unwrap();
        loop {
            let mut line = String::new();
            self.0.read_line(&mut line).unwrap();
            let got: Value = serde_json::from_str(&line).unwrap();
            if got["id"] == id {
                return got;
            }
        }
    }
    pub fn ok(&mut self, op: &str, arg: Value) -> Value {
        let mut got = self.ask(op, arg);
        assert!(got.get("error").is_none(), "{op}: {got}");
        got["ok"].take()
    }
}
