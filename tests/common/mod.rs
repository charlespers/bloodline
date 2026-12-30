//! A site and a daemon of its own for each test.
#![allow(dead_code)]
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use std::{env, fs, process, thread};

const FORM: &str = r#"<title>Shop</title><h1>Shop</h1><form action="/done" method="get"><label>Name <input name="n"></label><label>Price <input type="number" step=".01" name="p"></label>
<label>Password <input type="password" name="w"></label><label>Size <select name="s"><option>S<option>M</select></label><label><input type="checkbox" name="c"> Agree</label><button>Send</button></form><p id="who"></p><button id="add" type="button" onclick="document.querySelector('#count').textContent++">Add</button><output id="count">0</output>
<script>document.querySelector('#who').textContent = document.cookie || 'nobody'</script>"#;

pub struct Home {
    pub dir: PathBuf,
    pub url: String,
    seen: Arc<Mutex<Vec<String>>>,
}
fn answer(mut to: TcpStream, seen: &Mutex<Vec<String>>) -> Option<()> {
    let mut lines = BufReader::new(to.try_clone().ok()?).lines().map_while(|l| l.ok());
    let first = lines.next()?;
    let head: String = lines.take_while(|l| !l.is_empty()).collect::<Vec<_>>().join("\n");
    let (method, path) = first.strip_suffix(" HTTP/1.1")?.split_once(' ')?;
    seen.lock().unwrap().push(format!("{method} {path}"));
    let (status, body) = match path {
        "/chrome-only" if !head.contains("HeadlessChrome") => (403, "no".into()),
        "/chrome-only" => (200, format!("<h1>For Chrome</h1><p>{}</p>", "Readable text. ".repeat(20))),
        "/long" => (200, format!("<h1>Long</h1>{}", (0..300).map(|i| format!("<p>Paragraph {i}</p>")).collect::<String>())),
        "/frame" => (200, "<h1>Outer</h1><iframe src=\"/\"></iframe>".into()),
        "/late" => (200, "<script>setTimeout(() => document.body.innerHTML = '<button disabled>Go</button>', 200); setTimeout(() => { const b = document.querySelector('button'); b.disabled = false; b.onclick = () => document.title = 'went' }, 500)</script>".into()),
        "/never" => {
            thread::sleep(Duration::from_secs(60));
            return None;
        }
        p if p.starts_with("/slow") => {
            thread::sleep(Duration::from_millis(400));
            (200, "<title>Slow</title><h1>Here</h1>".into())
        }
        "/links" => (200, "<a href=\"/slow\">Go</a> <form action=\"/slow\"><input name=\"q\"></form>".into()),
        "/sign-in" => (200, "<script>document.cookie = 'sid=7'; localStorage.token = 't'; fetch('/done')</script>".into()),
        "/popup" => (200, "<a target=\"_blank\" href=\"/\">Open</a>".into()),
        "/tricky" => (200, "<button>Plain</button><fieldset disabled><input id=\"f\"></fieldset><button id=\"b\" aria-disabled=\"true\">Off</button><div aria-hidden=\"true\"><button>Hidden</button></div><div id=\"h\"></div><script>document.querySelector('#h').attachShadow({ mode: 'open' }).innerHTML = '<button>Shadow</button>'</script>".into()),
        "/edition" => {
            let n = seen.lock().unwrap().iter().filter(|r| r.ends_with("/edition")).count();
            (200, format!("<p>Edition {n} has a good deal of text in it.</p>").repeat(30))
        }
        "/moody" if !head.contains("HeadlessChrome") => (403, "<p>Denied. </p>".repeat(100)),
        "/moody" => (200, "<p>Welcome</p>".into()),
        "/undrawn" => (200, "<p style='height: 9000px'>Top</p><div style='content-visibility: auto'>Far below</div>".into()),
        p if p.starts_with("/done") => (200, format!("<title>Done</title><pre>{p}</pre>")),
        _ => (200, FORM.into()),
    };
    write!(to, "HTTP/1.1 {status} X\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).ok()
}
impl Home {
    pub fn new(config: Value) -> Home {
        static LAST: AtomicU32 = AtomicU32::new(0);
        let dir = env::temp_dir().join(format!("bl-{}-{}", process::id(), LAST.fetch_add(1, Relaxed)));
        fs::create_dir_all(&dir).unwrap();
        let site = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", site.local_addr().unwrap());
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let log = seen.clone();
        thread::spawn(move || {
            for to in site.incoming().flatten() {
                let log = log.clone();
                thread::spawn(move || answer(to, &log));
            }
        });
        let home = Home { dir, url, seen };
        home.configure(config);
        home
    }
    pub fn configure(&self, config: Value) {
        fs::write(self.dir.join("config.json"), config.to_string()).unwrap();
    }
    pub fn seen(&self, request: &str) -> usize {
        self.seen.lock().unwrap().iter().filter(|r| r.starts_with(request)).count()
    }
    pub fn seen_exactly(&self, request: &str) -> usize {
        self.seen.lock().unwrap().iter().filter(|r| *r == request).count()
    }
    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env::var("BLOODLINE").unwrap_or_else(|_| env!("CARGO_BIN_EXE_bloodline").into()));
        command.args(args).env_clear().envs(["PATH", "HOME"].map(|k| (k, env::var(k).unwrap()))).env("BLOODLINE_HOME", &self.dir);
        command
    }
    pub fn cli(&self, thread: &str, args: &[&str]) -> String {
        let Output { stdout, stderr, .. } = self.command(args).args(["--thread", thread]).output().unwrap();
        [stdout, stderr].map(|b| String::from_utf8(b).unwrap()).concat().trim().into()
    }
    pub fn run_with(&self, thread: &str, code: &str, more: &[&str]) -> String {
        self.cli(thread, &[&["run", &code.replace("SITE", &self.url)], more].concat())
    }
    pub fn run(&self, thread: &str, code: &str) -> String {
        self.run_with(thread, code, &[])
    }
    pub fn status(&self) -> Value {
        serde_json::from_str(&self.cli("", &["status"])).unwrap()
    }
    /// Waits for the status to get there.
    pub fn until(&self, what: &str, test: impl Fn(&Value) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !test(&self.status()) {
            assert!(Instant::now() < end, "{what}: {}", self.status());
            pause(200);
        }
    }
    pub fn mcp(&self) -> Mcp {
        self.mcp_from(self.command(&["mcp"]))
    }
    /// The same from another copy of the program.
    pub fn mcp_of(&self, program: &std::path::Path) -> Mcp {
        let mut command = Command::new(program);
        command.arg("mcp").env_clear().envs(self.command(&[]).get_envs().filter_map(|(k, v)| Some((k, v?))));
        self.mcp_from(command)
    }
    fn mcp_from(&self, mut command: Command) -> Mcp {
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        Mcp { to: child.stdin.take().unwrap(), from: BufReader::new(child.stdout.take().unwrap()), child, last: 0 }
    }
}
impl Drop for Home {
    fn drop(&mut self) {
        self.cli("", &["stop", "--force"]);
        let _ = fs::remove_dir_all(&self.dir);
    }
}
/// Connects as another version would, and says whether it was let in.
pub fn hello(home: &Home, version: &str) -> bool {
    let mut socket = UnixStream::connect(home.dir.join("bloodline.sock")).unwrap();
    writeln!(socket, "{}", json!({ "version": version, "thread": "other", "fixed": true })).unwrap();
    let mut line = String::new();
    BufReader::new(socket).read_line(&mut line).unwrap();
    line.contains("true")
}
pub fn pause(ms: u64) {
    thread::sleep(Duration::from_millis(ms));
}
pub fn job(text: &str) -> String {
    text.split([' ', '.', '\n']).find(|w| w.len() == 9 && w.starts_with('j')).unwrap_or_else(|| panic!("no job in {text}")).into()
}
/// A Chrome whose windows for him open unseen, and the port that they are reached by.
pub fn window(h: &Home) -> (PathBuf, u16) {
    use std::os::unix::fs::PermissionsExt;
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let about = h.cli("a", &["doctor"]);
    let real = about.lines().find_map(|l| l.strip_prefix("ok   chrome: ")).unwrap();
    let window = h.dir.join("window");
    let script = format!(
        "#!/bin/sh\ncase \"$*\" in *--headless*) exec '{real}' \"$@\";; esac\nexec '{real}' --headless=new --remote-debugging-port={port} \"$@\"\n"
    );
    fs::write(&window, script).unwrap();
    fs::set_permissions(&window, fs::Permissions::from_mode(0o755)).unwrap();
    (window, port)
}
/// The window he took a page over in, once it is there.
fn taken(port: u16) -> impl FnMut(&str, Value) {
    let get = || -> Option<Value> {
        let mut s = TcpStream::connect(("127.0.0.1", port)).ok()?;
        s.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
        write!(s, "GET /json HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").ok()?;
        let mut text = vec![];
        let _ = s.read_to_end(&mut text);
        let text = String::from_utf8_lossy(&text).into_owned();
        let all: Value = serde_json::from_str(&text[text.find("\r\n\r\n")?..]).ok()?;
        all.as_array()?.iter().find(|t| t["type"] == "page" && t["title"].as_str().is_some_and(|t| t.starts_with("Take over"))).cloned()
    };
    let page = until("the window", get)["webSocketDebuggerUrl"].as_str().unwrap().to_string();
    let link = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let (mut socket, _) = tungstenite::client(page, link).unwrap();
    move |method, params| {
        socket.send(json!({"id":1,"method":method,"params":params}).to_string().into()).unwrap();
        let _ = socket.read(); // the window may be gone by then
    }
}
/// One click of his in the middle of the page.
pub fn click(port: u16) {
    let mut tell = taken(port);
    pause(1000); // until the picture of the page is there
    for kind in ["mousePressed", "mouseReleased"] {
        tell("Input.dispatchMouseEvent", json!({"type":kind,"x":400,"y":400,"button":"left","clickCount":1}));
    }
}
pub fn hand_back(port: u16) {
    taken(port)("Runtime.evaluate", json!({"expression":"document.querySelector('button').click()"}));
}
pub fn until<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(Instant::now() < end, "{what}");
        pause(50);
    }
}
#[macro_export]
macro_rules! has {
    ($text:expr, $($part:expr),+) => {{ let text = $text.to_string(); $(assert!(text.contains(&$part[..]), "{:?} isn't in: {text}", $part);)+ }};
}

pub struct Mcp {
    child: Child,
    to: ChildStdin,
    from: BufReader<ChildStdout>,
    last: u64,
}
impl Mcp {
    pub fn send(&mut self, method: &str, params: Value) -> u64 {
        self.last += 1;
        writeln!(self.to, "{}", json!({ "jsonrpc": "2.0", "id": self.last, "method": method, "params": params })).unwrap();
        self.last
    }
    pub fn next(&mut self) -> Value {
        let mut line = String::new();
        self.from.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    }
    pub fn ask(&mut self, method: &str, params: Value) -> Value {
        self.send(method, params);
        self.next()
    }
    pub fn reply(&mut self, id: &Value, result: Value) {
        writeln!(self.to, "{}", json!({ "jsonrpc": "2.0", "id": id, "result": result })).unwrap();
    }
    pub fn pid(&self) -> u64 {
        self.child.id().into()
    }
    pub fn run(&mut self, code: &str, thread: &str) -> Value {
        self.ask("tools/call", json!({ "name": "run", "arguments": { "code": code }, "_meta": { "threadId": thread } }))["result"].take()
    }
}
impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
