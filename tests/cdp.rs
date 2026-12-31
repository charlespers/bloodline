//! Exercise the real front, Chrome, and the WebSocket as an untrusted client.
mod common;
use common::Home;
use serde_json::{Value, json};
use std::net::TcpStream;
use std::time::Duration;
use tungstenite::{
    Message, WebSocket,
    client::{IntoClientRequest, client},
};

struct Client {
    ws: WebSocket<TcpStream>,
    next: u64,
    page: String,
    heard: Vec<Value>,
}
fn stream(url: &str) -> TcpStream {
    let addr = url.strip_prefix("ws://127.0.0.1:").unwrap().split_once('/').unwrap();
    let tcp = TcpStream::connect(("127.0.0.1", addr.0.parse().unwrap())).unwrap();
    tcp.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
    tcp
}
impl Client {
    fn new(url: &str) -> Self {
        let ws = client(url, stream(url)).unwrap().0;
        Self { ws, next: 0, page: String::new(), heard: vec![] }
    }
    fn send(&mut self, method: &str, params: Value) -> u64 {
        self.next += 1;
        let mut v = json!({"id":self.next,"method":method,"params":params});
        if !self.page.is_empty() {
            v["sessionId"] = json!(self.page);
        }
        self.ws.send(Message::text(v.to_string())).unwrap();
        self.next
    }
    fn wait(&mut self, id: u64) -> Value {
        loop {
            let frame = self.ws.read().unwrap();
            let v: Value = serde_json::from_slice(&frame.into_data()).unwrap();
            if v["id"] == id {
                return v;
            }
            self.heard.push(v);
        }
    }
    fn call(&mut self, method: &str, params: Value) -> Value {
        let id = self.send(method, params);
        let v = self.wait(id);
        assert!(v["error"].is_null(), "{method}: {v}");
        v["result"].clone()
    }
    fn denied(&mut self, method: &str, params: Value) {
        let id = self.send(method, params);
        assert!(self.wait(id)["error"].is_object(), "{method}")
    }
    fn main(&mut self) -> Value {
        let targets = self.call("Target.getTargets", json!({}));
        targets["targetInfos"].as_array().unwrap().iter().find(|t| t["type"] == "page").unwrap().clone()
    }
    fn attach(&mut self) {
        let tab = self.main();
        self.attach_to(&tab)
    }
    fn attach_to(&mut self, tab: &Value) {
        let session = self.call("Target.attachToTarget", json!({"targetId":tab["targetId"],"flatten":true}));
        self.page = session["sessionId"].as_str().unwrap().into();
    }
    fn goto(&mut self, url: &str) {
        self.call("Page.enable", json!({}));
        self.call("Page.navigate", json!({"url":url}));
        while !self.heard.iter().any(|e| e["method"] == "Page.loadEventFired") {
            self.heard.push(serde_json::from_slice(&self.ws.read().unwrap().into_data()).unwrap());
        }
    }
}

#[test]
fn the_client_cannot_reach_a_neighbours_tab_or_unwrap_another_protocol() {
    let h = Home::new(json!({}));
    let mut a = Client::new(&h.cli("a", &["cdp"]));
    let tab = a.main();
    let mut b = Client::new(&h.cli("b", &["cdp", "--engine", "chrome"]));
    assert_ne!(b.main()["browserContextId"], tab["browserContextId"]);
    b.call("Target.setDiscoverTargets", json!({"discover":true}));
    let id = tab["targetId"].as_str().unwrap();
    assert!(!json!(b.heard).to_string().contains(id));
    b.denied("Target.attachToTarget", json!({"targetId":id,"flatten":true}));
    b.denied("Target.createTarget", json!({"url":"about:blank","browserContextId":tab["browserContextId"]}));
    b.denied("Target.sendMessageToTarget", json!({"targetId":id,"message":"{}"}));
    b.denied("Target.attachToBrowserTarget", json!({}));
    b.denied("Target.createTarget", json!({"url":"file:///"}));
    b.attach();
    b.denied("Page.navigate", json!({"url":"chrome://settings"}));
    b.denied("DOM.setFileInputFiles", json!({"files":[]}));
    b.denied("Fetch.disable", json!({}));
    assert_eq!(a.main(), tab);
}

#[test]
fn only_the_exact_local_address_and_no_origin_then_stop_revokes_it() {
    let h = Home::new(json!({}));
    let url = h.cli("local", &["cdp"]);
    let (host, secret) = url.strip_prefix("ws://").unwrap().split_once('/').unwrap();
    assert!(secret.len() >= 32);
    let port = host.parse::<std::net::SocketAddrV4>().unwrap().port();
    assert!(port > 1023);
    // A successful loopback connection alone would not detect a wildcard bind.
    #[cfg(target_os = "linux")]
    {
        let sockets = std::fs::read_to_string("/proc/net/tcp").unwrap();
        let addr = format!("0100007F:{port:04X}");
        assert!(sockets.lines().any(|l| l.split_whitespace().nth(1) == Some(&addr) && l.split_whitespace().nth(3) == Some("0A")));
    }
    assert!(client(format!("{url}?more").as_str(), stream(&url)).is_err());
    let mut req = url.as_str().into_client_request().unwrap();
    req.headers_mut().insert("Origin", "http://127.0.0.1".parse().unwrap());
    assert!(client(req, stream(&url)).is_err());
    let mut req = url.as_str().into_client_request().unwrap();
    req.headers_mut().insert("Host", "some.page".parse().unwrap());
    assert!(client(req, stream(&url)).is_err());
    for path in ["", "json/version", "guess"] {
        let wrong = format!("{}/{path}", url.rsplit_once('/').unwrap().0);
        assert!(client(wrong.as_str(), stream(&url)).is_err())
    }
    let mut a = Client::new(&url);
    a.main();
    has!(h.cli("local", &["session", "stop"]), "stopped");
    assert!(a.ws.read().is_err());
    assert!(TcpStream::connect(url[5..].split('/').next().unwrap()).is_err());
}

fn front(h: &Home, op: &str, arg: Value) -> Value {
    // A daemon that was just killed can still be mid-handoff: wait for the new one, not a fixed pause.
    let start = std::time::Instant::now();
    loop {
        let v = h.cli("", &["ws", op, &arg.to_string()]);
        match serde_json::from_str(&v) {
            Ok(v) => return v,
            Err(_) if start.elapsed() < Duration::from_secs(10) => common::pause(25),
            Err(_) => panic!("{op}: {v}"),
        }
    }
}
fn until(h: &Home, op: &str, test: impl Fn(&Value) -> bool) -> Value {
    let start = std::time::Instant::now();
    loop {
        let v = front(h, op, json!({}));
        if test(&v) {
            return v;
        }
        assert!(start.elapsed() < Duration::from_secs(12), "{op}: {v}");
        common::pause(25);
    }
}
const FAKE: &str = "FAKE-COOKIE-FOR-THIS-TEST";
fn signed(h: &Home) -> Client {
    let cookie = json!({"name":"sid","value":FAKE,"path":"/","domain":"127.0.0.1"});
    let login = json!({"signed":"a","url":h.url,"cookies":[cookie]});
    std::fs::create_dir_all(h.dir.join("logins")).unwrap();
    std::fs::write(h.dir.join("logins/shop.json"), login.to_string()).unwrap();
    let mut c = Client::new(&h.cli("shopper", &["cdp", "--login", "shop"]));
    assert_eq!(c.call("Storage.getCookies", json!({})), json!({"cookies":[]}));
    c.attach();
    c.call("Network.enable", json!({}));
    c.goto(&h.url);
    assert_eq!(c.eval("document.cookie.startsWith('sid=')"), true);
    c
}
impl Client {
    fn eval(&mut self, code: &str) -> Value {
        let got = self.call("Runtime.evaluate", json!({"expression":code,"returnByValue":true,"awaitPromise":true}));
        assert!(got["exceptionDetails"].is_null(), "{got}");
        got["result"]["value"].clone()
    }
    fn post(&mut self, method: &str, path: &str) -> u64 {
        let text = format!("fetch('/{path}',{{method:'{method}',body:'sample'}}).then(r=>r.status,()=>0)");
        self.send("Runtime.evaluate", json!({"expression":text,"awaitPromise":true}))
    }
}
fn answer(h: &Home, choice: &str) {
    let q = &until(h, "ask.list", |v| v[0]["kind"] == "act")[0];
    assert_eq!(q["source"], "thread:shopper");
    has!(q["facts"], "sample", "shop");
    front(h, "ask.answer", json!({"id":q["id"],"hash":q["hash"],"choice":choice}));
}

#[test]
fn no_saved_jar_even_in_events_and_only_the_reviewed_request_leaves() {
    let h = Home::new(json!({}));
    let mut c = signed(&h);
    has!(h.cli("other", &["cdp", "--login", "shop"]), "in use");
    for method in ["Storage.getCookies", "Network.getCookies", "Network.getAllCookies"] {
        assert_eq!(c.call(method, json!({"urls":[h.url]})), json!({"cookies":[]}));
    }
    assert!(!c.eval("document.cookie").to_string().contains(FAKE));
    assert!(!json!(c.heard).to_string().contains(FAKE));
    for method in [
        "Fetch.disable",
        "Fetch.continueRequest",
        "Network.setRequestInterception",
        "Network.emulateNetworkConditionsByRule",
        "Network.loadNetworkResource",
        "Storage.setCookies",
        "Target.sendMessageToTarget",
    ] {
        c.denied(method, json!({}));
    }
    let id = c.post("POST", "send");
    until(&h, "ask.list", |v| v[0]["kind"] == "act");
    assert_eq!(h.seen("POST"), 0);
    answer(&h, "yes");
    assert_eq!(c.wait(id)["result"]["result"]["value"], 200);
    assert_eq!(h.seen("POST /send"), 1);
    until(&h, "receipt.list", |v| v[0]["state"] == "sent");
    let id = c.post("PATCH", "again");
    answer(&h, "no");
    assert_eq!(c.wait(id)["result"]["result"]["value"], 0);
    assert_eq!(c.eval("fetch('/delayed',{method:'PUT'}).then(()=>1,()=>0)"), 0);
    assert_eq!(h.seen("PUT") + h.seen("PATCH"), 0);
    assert_eq!(h.seen("POST"), 1);
}
#[test]
fn revocation_drops_a_held_write_and_withdraws_the_card() {
    let h = Home::new(json!({}));
    let mut c = signed(&h);
    c.post("PUT", "held");
    until(&h, "ask.list", |v| v[0]["kind"] == "act");
    front(&h, "login.lock", json!({}));
    until(&h, "ask.list", |v| v == &json!([]));
    while c.ws.read().is_ok() {}
    assert_eq!(h.seen("PUT"), 0);
}
#[test]
fn a_signed_in_page_cannot_send_by_socket_or_beacon() {
    let h = Home::new(json!({}));
    let mut c = signed(&h);
    assert_eq!(c.eval("new Promise(r=>{let s=new WebSocket(location.origin.replace('http','ws')+'/socket');s.onerror=()=>r(true);s.onopen=()=>r(false)})"),true);
    assert_eq!(c.eval("navigator.sendBeacon('/beacon','x');fetch('/check').then(r=>r.status)"), 200);
    assert_eq!(h.seen("GET /socket") + h.seen("POST /beacon"), 0);
}

#[test]
fn the_thread_goes_back_to_the_agent_without_a_second_writer() {
    let h = Home::new(json!({}));
    h.cli("mine", &["session", "--engine", "chrome"]);
    has!(h.run("mine", r#"await open("SITE/before");await page.evaluate(()=>localStorage.mark="before");return 42"#), "42");
    let address = h.cli("mine", &["cdp"]);
    let mut c = Client::new(&address);
    has!(h.cli("mine", &["cdp"]), "already in use");
    c.attach();
    assert_eq!(c.eval("localStorage.mark"), "before");
    assert_eq!(c.eval("localStorage.mark='returned'"), "returned");
    assert!(TcpStream::connect(address[5..].split('/').next().unwrap()).is_err());
    c.ws.close(None).unwrap();
    drop(c);
    has!(h.run("mine", "return page.evaluate(()=>[location.pathname,localStorage.mark])"), "/before", "returned");
    has!(h.run("someone-else", "await open('SITE');return page.evaluate(()=>localStorage.mark||'empty')"), "empty");
}

#[test]
fn stopping_an_unused_address_and_global_pause_revoke_access() {
    let h = Home::new(json!({}));
    let address = h.cli("empty", &["cdp"]);
    let mut unfinished = stream(&address);
    has!(h.cli("empty", &["session", "--close"]), "closed");
    assert!(client(address.as_str(), &mut unfinished).is_err());
    let other = h.cli("active", &["cdp"]);
    let mut c = Client::new(&other);
    c.main();
    front(&h, "agents.pause", json!({}));
    assert!(c.ws.read().is_err());
    has!(h.cli("new", &["cdp"]), "paused");
}

#[test]
fn read_only_includes_extra_tabs_and_patch_requests() {
    let h = Home::new(json!({"access":"read"}));
    let mut c = Client::new(&h.cli("reader", &["cdp"]));
    let ctx = c.call("Target.createBrowserContext", json!({}));
    let t = c.call("Target.createTarget", json!({"url":"about:blank","browserContextId":ctx["browserContextId"]}));
    c.attach_to(&t);
    c.goto(&h.url);
    let id = c.post("PATCH", "write");
    assert_eq!(c.wait(id)["result"]["result"]["value"], 0);
    assert_eq!(h.seen("PATCH"), 0);
    assert_eq!(front(&h, "ask.list", json!({})), json!([]));
}

#[test]
fn switching_from_light_keeps_the_read_boundary() {
    if !std::env::split_paths(&std::env::var_os("PATH").unwrap()).any(|p| p.join("lightpanda").is_file()) {
        return;
    }
    let h = Home::new(json!({}));
    has!(h.cli("reader", &["session", "--engine", "lightpanda"]), "read-only");
    has!(h.run("reader", "await open('SITE'); return page.title()"), "Shop");
    let mut c = Client::new(&h.cli("reader", &["cdp"]));
    c.attach();
    let id = c.post("POST", "write");
    assert_eq!(c.wait(id)["result"]["result"]["value"], 0);
    assert_eq!(h.seen("POST"), 0);
    assert_eq!(front(&h, "ask.list", json!({})), json!([]));
}

#[test]
fn even_a_fresh_script_waits_and_disconnect_is_not_consent() {
    let h = Home::new(json!({}));
    let mut c = Client::new(&h.cli("fresh", &["cdp"]));
    c.attach();
    c.goto(&h.url);
    c.post("POST", "write");
    until(&h, "ask.list", |v| v[0]["kind"] == "act" || h.seen("POST") > 0);
    assert_eq!(h.seen("POST"), 0);
    drop(c);
    until(&h, "ask.list", |v| v == &json!([]));
    assert_eq!(h.seen("POST"), 0);
}

#[test]
fn stop_saves_what_is_open_not_what_was_lent() {
    let h = Home::new(json!({}));
    let mut c = Client::new(&h.cli("work", &["cdp"]));
    let tab = c.call("Target.createTarget", json!({"url":"about:blank"}));
    c.attach_to(&tab);
    c.goto(&format!("{}/later", h.url));
    assert_eq!(c.eval("location.pathname"), "/later");
    has!(h.cli("work", &["session", "stop"]), "stopped");
    has!(h.cli("work", &["session"]), "/later");
}

#[test]
fn an_unused_address_cannot_deadlock_an_agent() {
    let h = Home::new(json!({"idleMinutes":0.02}));
    let address = h.cli("idle", &["cdp"]);
    assert!(address.starts_with("ws:"));
    has!(h.run_with("idle", "return 923", &["--wait", "40"]), "923\n");
    assert!(TcpStream::connect(address[5..].split('/').next().unwrap()).is_err());
}

#[test]
fn preflight_is_not_permission_to_send_a_body() {
    let h = Home::new(json!({}));
    let mut c = signed(&h);
    let id = c.post("OPTIONS", "body");
    assert_eq!(c.wait(id)["result"]["result"]["value"], 0);
    assert_eq!(h.seen("OPTIONS /body"), 0);
}

#[test]
fn an_unanswered_request_dies_with_the_daemon() {
    let h = Home::new(json!({}));
    let mut c = signed(&h);
    c.post("POST", "pending");
    let q = until(&h, "ask.list", |v| v[0]["kind"] == "act");
    let pid = h.status()["pid"].as_i64().unwrap();
    assert_eq!(unsafe { libc::kill(pid as i32, libc::SIGKILL) }, 0);
    while c.ws.read().is_ok() {}
    assert_eq!(front(&h, "ask.get", json!({"id":q[0]["id"]}))["state"], "withdrawn");
    assert_eq!(h.seen("POST"), 0);
}
