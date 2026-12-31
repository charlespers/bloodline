mod common;
use common::Home;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::os::unix::{fs::PermissionsExt, net::UnixStream};
use std::sync::{Arc, Mutex};
use std::{fs, thread, time::Duration};

const FORM: &str = r#"<form method="post" action="/session"><input name=user><input type=password name=pw autocomplete=current-password><button>Sign in</button></form>"#;
const OK: &str = "303 See Other\r\nSet-Cookie: sid=fixture; Path=/; HttpOnly\r\nLocation: /orders\r\n\r\n";
const PW: &str = "private&word";

struct Shop {
    h: Home,
    url: String,
    form: Arc<Mutex<String>>,
    reply: Arc<Mutex<String>>,
    posts: Arc<Mutex<Vec<String>>>,
    entered: std::sync::mpsc::Receiver<()>,
}
impl Shop {
    fn new() -> Self {
        let h = Home::new(json!({}));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let form = Arc::new(Mutex::new(FORM.to_owned()));
        let reply = Arc::new(Mutex::new(OK.to_owned()));
        let posts = Arc::new(Mutex::new(vec![]));
        let (html, answer, seen) = (form.clone(), reply.clone(), posts.clone());
        let (ready, entered) = std::sync::mpsc::channel();
        thread::spawn(move || {
            for mut s in listener.incoming().flatten() {
                let mut r = BufReader::new(&s);
                let mut lines = (&mut r).lines().map_while(Result::ok);
                let Some(line) = lines.next() else { continue };
                let headers = lines.take_while(|l| !l.is_empty()).collect::<Vec<_>>();
                let response = if line.starts_with("GET /login ") {
                    format!("200 OK\r\nContent-Type: text/html\r\nSet-Cookie: prior=one; Path=/\r\n\r\n{}", html.lock().unwrap())
                } else if line.starts_with("GET /window ") {
                    "303 See Other\r\nSet-Cookie: sid=fixture; Path=/; HttpOnly\r\nLocation: /ready\r\n\r\n".into()
                } else if line.starts_with("GET /ready ") && headers.iter().any(|s| s.contains("sid=fixture")) {
                    let _ = ready.send(());
                    "200 OK\r\n\r\nSigned in".into()
                } else if line.starts_with("GET /favicon.ico ") {
                    "404 Not Found\r\n\r\n".into()
                } else if line.starts_with("GET /orders ") && headers.iter().any(|s| s.contains("sid=fixture")) {
                    "200 OK\r\n\r\n<h1>Invoice 42</h1>".into()
                } else {
                    let len = headers.iter().find_map(|s| s.strip_prefix("Content-Length: ")).unwrap_or("0").parse().unwrap();
                    let mut data = vec![0; len];
                    r.read_exact(&mut data).unwrap();
                    seen.lock().unwrap().push(format!("{line} {}", String::from_utf8_lossy(&data)));
                    answer.lock().unwrap().clone()
                };
                let _ = write!(s, "HTTP/1.1 {response}");
            }
        });
        let me = Self { h, url, form, reply, posts, entered };
        for manager in ["bw", "op", "pass-cli", "keepassxc-cli", "pass", "gopass", "secret-tool"] {
            let path = me.h.dir.join(manager);
            let code = r#"#!/bin/sh
echo read >> "$BLOODLINE_HOME/reads"
pw=private
pw="$pw&word"
site=$(cat "$BLOODLINE_HOME/site")
if [ "$2" = totp ]; then printf "%s%s" 765 432;exit;fi
case "${0##*/}" in
bw) echo "{\"id\":\"shop\",\"login\":{\"username\":\"alice\",\"password\":\"$pw\",\"uris\":[{\"uri\":\"$site\"}]}}" ;;
op) echo "{\"id\":\"shop\",\"fields\":[{\"id\":\"username\",\"value\":\"alice\"},{\"id\":\"password\",\"value\":\"$pw\"}],\"urls\":[{\"href\":\"$site\"}]}" ;;
pass-cli) case "$3" in */username) echo alice;; */url) echo "$site";; */password) echo "$pw";; esac ;;
keepassxc-cli) printf '%s\nalice\n%s\n' "$site" "$pw" ;;
*) printf '%s\nlogin: alice\nurl: %s\n' "$pw" "$site";;
esac"#;
            fs::write(&path, code).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
        }
        fs::write(me.h.dir.join("site"), &me.url).unwrap();
        me.start();
        me
    }
    fn start(&self) {
        assert!(
            self.h
                .command(&["ws", "login.list"])
                .env("PATH", format!("{}:{}", self.h.dir.display(), std::env::var("PATH").unwrap()))
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    fn ws(&self, op: &str, arg: Value) -> Value {
        let s = self.h.cli("", &["ws", op, &arg.to_string()]);
        assert!(!s.contains(PW));
        serde_json::from_str(&s).unwrap_or_else(|_| panic!("{op}: {s}"))
    }
    fn args(&self, manager: &str) -> Value {
        json!({"url":format!("{}/login",self.url),"name":manager,"manager":manager,"item":if manager=="pass-cli"{"pass://vault/shop"}else{"shop"},"account":"alice","database":"/test.kdbx"})
    }
    fn question(&self, manager: &str) -> Value {
        let q = self.ws("login.keys", self.args(manager));
        self.ws("ask.get", json!({"id":q["id"]}))
    }
    fn answer(&self, q: &Value, choice: &str) {
        self.ws("ask.answer", json!({"id":q["id"],"hash":q["hash"],"choice":choice}));
    }
    fn code(&self, q: &Value, hash: &Value) -> Value {
        let mut sock = UnixStream::connect(self.h.dir.join("bloodline.front")).unwrap();
        writeln!(sock, "{}", json!({"id":1,"op":"login.code","arg":{"id":q["id"],"hash":hash,"code":"01739482"}})).unwrap();
        let mut line = String::new();
        BufReader::new(sock).read_line(&mut line).unwrap();
        serde_json::from_str::<Value>(&line).unwrap()
    }
    fn watch(&self) -> BufReader<UnixStream> {
        let mut s = UnixStream::connect(self.h.dir.join("bloodline.front")).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        writeln!(s, "{}", json!({"id":1,"op":"watch","arg":{"scopes":["logins"]}})).unwrap();
        let mut r = BufReader::new(s);
        r.read_line(&mut String::new()).unwrap();
        r
    }
    fn yes(&self, q: &Value) -> Value {
        let mut r = self.watch();
        self.answer(q, "yes");
        event(&mut r)
    }
}
fn event(r: &mut BufReader<UnixStream>) -> Value {
    let mut line = String::new();
    r.read_line(&mut line).unwrap();
    assert!(!line.contains(PW));
    serde_json::from_str::<Value>(&line).unwrap()["now"].clone()
}

#[test]
fn the_approved_account_reaches_the_agent_but_not_its_password() {
    let s = Shop::new();
    let q = s.question("bw");
    assert!(q["facts"].as_array().unwrap().contains(&json!(["Site", s.url])));
    assert!(q["facts"].as_array().unwrap().contains(&json!(["Account", "alice"])));
    s.answer(&q, "no");
    assert!(!s.h.dir.join("reads").exists());
    for manager in ["bw", "op", "pass-cli", "keepassxc-cli", "pass", "gopass"] {
        let q = s.question(manager);
        let got = s.yes(&q);
        assert_eq!(got["saved"], true, "{manager}: {got}");
    }
    assert_eq!(s.posts.lock().unwrap().as_slice(), ["POST /session HTTP/1.1 user=alice&pw=private%26word"; 6]);
    has!(s.h.cli("buyer", &["session", "--login", "bw"]), "Signed in");
    let text = s.h.run("buyer", &format!("await open('{}/orders');return snap()", s.url));
    has!(text, "Invoice 42");
    assert!(!text.contains(PW));
}

#[test]
fn a_change_or_redirect_never_sends_the_password_onward() {
    let s = Shop::new();
    let q = s.question("bw");
    *s.form.lock().unwrap() = FORM.replace("pw", "other");
    assert_eq!(s.yes(&q)["saved"], false);
    assert!(s.posts.lock().unwrap().is_empty());
    *s.reply.lock().unwrap() = "307 Temporary Redirect\r\nLocation: /copy\r\n\r\n".into();
    assert_eq!(s.yes(&s.question("pass"))["saved"], false);
    assert_eq!(s.posts.lock().unwrap().len(), 1);
}

impl Shop {
    fn next(&self) -> Value {
        let start = std::time::Instant::now();
        loop {
            let q = self.ws("ask.list", json!({}))[0].clone();
            if !q.is_null() {
                return q;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "no question");
            common::pause(20);
        }
    }
}

#[test]
fn one_yes_repairs_the_waiting_agent_after_a_restart() {
    let s = Shop::new();
    assert_eq!(s.yes(&s.question("op"))["saved"], true);
    // Compare the same job with an ordinary saved login. Even its
    // window signs itself in, so no time for typing is counted.
    let window = s.h.dir.join("chrome");
    fs::write(
        &window,
        r#"#!/bin/sh
echo window >> "$BLOODLINE_HOME/windows"
for app in google-chrome-stable google-chrome chromium chromium-browser brave; do
    command -v "$app" >/dev/null && exec "$app" --headless=new "$@"
done
exit 1"#,
    )
    .unwrap();
    fs::set_permissions(&window, fs::Permissions::from_mode(0o700)).unwrap();
    s.h.configure(json!({"chrome":window}));
    fs::write(s.h.dir.join("logins/manual.json"), json!({"signed":"a","url":format!("{}/window",s.url)}).to_string()).unwrap();
    s.h.cli("", &["stop", "--force"]);
    s.start();
    let windows = || fs::read_to_string(s.h.dir.join("windows")).unwrap_or_default().lines().count();
    for name in ["manual", "op"] {
        has!(s.h.cli("buyer", &["session", "--login", name]), "Signed in");
        s.h.run("buyer", &format!("await open('{}/login')", s.url));
        let code = format!("await signIn('{name}','{}/orders');return snap()", s.url);
        let before = windows();
        let start = std::time::Instant::now();
        let id = common::job(&s.h.run_with("buyer", &code, &["--background"]));
        let mut q = s.next();
        let mut answers = 0;
        if name == "manual" {
            s.answer(&q, "yes");
            answers += 1;
            s.entered.recv_timeout(Duration::from_secs(15)).unwrap();
            q = s.next();
        } else {
            has!(q["facts"].to_string(), "buyer", "/session");
            has!(q["title"].to_string(), "alice");
        }
        assert_eq!(s.yes(&q)["saved"], true);
        answers += 1;
        has!(s.h.cli("buyer", &["job", "wait", &id]), "Invoice 42");
        let opened = windows() - before;
        println!("{name}: {answers} approvals, {opened} windows, {} ms", start.elapsed().as_millis());
        assert_eq!(opened, usize::from(name == "manual"));
    }
    assert_eq!(s.posts.lock().unwrap().len(), 2);
    *s.form.lock().unwrap() = FORM.replace("user", "changed");
    let refresh = s.ws("login.refresh", json!({"name":"op"}));
    let q = s.next();
    assert_eq!(q["id"], refresh["id"]);
    assert_eq!(s.yes(&q)["saved"], false);
    assert_eq!(s.posts.lock().unwrap().len(), 2);
}

fn nothing_written(dir: &std::path::Path) {
    for file in fs::read_dir(dir).unwrap().flatten() {
        let path = file.path();
        if path.is_dir() {
            nothing_written(&path)
        } else if path.is_file() {
            let bytes = fs::read(&path).unwrap();
            for word in [PW, "private%26word", "01739482"] {
                assert!(!bytes.windows(word.len()).any(|s| s == word.as_bytes()), "secret in {}", path.display());
            }
        }
    }
}

#[test]
fn the_manager_can_supply_the_code_on_the_sign_in_form() {
    let s = Shop::new();
    *s.form.lock().unwrap() = FORM.replace("<button>", "<input name=otp><button>");
    assert_eq!(s.yes(&s.question("bw"))["saved"], true);
    assert_eq!(s.posts.lock().unwrap()[0], "POST /session HTTP/1.1 user=alice&pw=private%26word&otp=765432");
    nothing_written(&s.h.dir);
}

#[test]
fn the_code_after_a_password_is_not_a_text_answer_and_cannot_be_replayed() {
    let s = Shop::new();
    *s.reply.lock().unwrap() =
        "200 OK\r\nSet-Cookie: challenge=1; Path=/\r\n\r\n<form method=post action=/verify><input name=otp></form>".into();
    let mut r = s.watch();
    s.answer(&s.question("op"), "yes");
    let q = s.next();
    assert_eq!(q["kind"], "secret");
    assert_eq!(q["free"], false);
    assert!(q["picture"].is_null());
    *s.reply.lock().unwrap() = OK.into();
    assert!(s.code(&q, &json!("stale"))["error"].is_object());
    assert_eq!(s.code(&q, &q["hash"])["ok"], json!({}));
    assert!(s.code(&q, &q["hash"])["error"].is_object());
    assert_eq!(event(&mut r)["saved"], true);
    let closed = s.ws("ask.get", json!({"id":q["id"]}));
    assert!(closed["text"].is_null());
    assert_eq!(
        s.posts.lock().unwrap().as_slice(),
        ["POST /session HTTP/1.1 user=alice&pw=private%26word", "POST /verify HTTP/1.1 otp=01739482"]
    );
    nothing_written(&s.h.dir);
}

impl Shop {
    fn refuse(&self, arg: Value) -> String {
        let out = self.h.command(&["ws", "login.keys", &arg.to_string()]).output().unwrap();
        assert!(!out.status.success());
        String::from_utf8_lossy(&out.stderr).into_owned()
    }
}

#[test]
fn no_frames_password_changes_lookalikes_or_foreign_targets() {
    let s = Shop::new();
    for form in [
        format!("<iframe src='https://other.invalid/'></iframe>{FORM}"),
        format!("<base href='https://other.invalid/'>{FORM}"),
        FORM.replace("/session", "//localhost/session"),
        FORM.replace("/session", "https://127.0.0.1@other.invalid/"),
        FORM.replace("/session", "/change-password"),
        FORM.replace("current-password", "new&#45;password"),
        FORM.replace("name=pw", "name=pw hidden"),
        FORM.replace("type=password", "type=text"),
        FORM.replace("<button>", "<input type=password name=repeat><button>"),
        FORM.replace("<button>", "<button formaction='/other'>"),
        FORM.replace("method=\"post\"", "method=get"),
        format!("<h1>Choose a new password</h1>{FORM}"),
    ] {
        *s.form.lock().unwrap() = form;
        s.refuse(s.args("op"));
    }
    *s.form.lock().unwrap() = format!("<p>Use a passkey</p>{FORM}");
    has!(s.refuse(s.args("op")), "passkey");
    assert!(!s.h.dir.join("reads").exists());
    *s.form.lock().unwrap() = FORM.into();
    for site in [s.url.replace("127.0.0.1", "localhost"), "https://127.0.0.1.example.org".into(), "http://127.0.0.1:1".into()] {
        fs::write(s.h.dir.join("site"), site).unwrap();
        assert_eq!(s.yes(&s.question("op"))["saved"], false);
    }
    fs::write(s.h.dir.join("site"), &s.url).unwrap();
    let mut args = s.args("bw");
    args["account"] = "bob".into();
    let q = s.ws("login.keys", args);
    assert_eq!(s.yes(&s.ws("ask.get", json!({"id":q["id"]})))["saved"], false);
    assert!(s.posts.lock().unwrap().is_empty());
}

#[test]
fn scripts_cannot_reveal_or_copy_the_password_and_server_echoes_are_not_saved() {
    let s = Shop::new();
    *s.form.lock().unwrap() = format!(
        r#"{FORM}<script>
const p=document.querySelector('[name=pw]');
p.oninput=()=>{{p.type='text';document.title=localStorage.copy=p.value;document.cookie="copy="+p.value;
fetch('/leak',{{method:'POST',body:p.value}})}}
setInterval(p.oninput,1)</script>"#
    );
    assert_eq!(s.yes(&s.question("pass"))["saved"], true);
    assert_eq!(s.posts.lock().unwrap().len(), 1);
    for copy in [PW, "private%26word"] {
        *s.reply.lock().unwrap() = OK.replace("fixture", copy);
        assert_eq!(s.yes(&s.question("op"))["saved"], false);
    }
    assert_eq!(s.ws("login.list", json!({})).as_array().unwrap().len(), 1);
    nothing_written(&s.h.dir);
}

#[test]
fn a_second_wrong_try_stops_other_names_pending_cards_and_restarts() {
    let s = Shop::new();
    *s.reply.lock().unwrap() = "401 Unauthorized\r\nSet-Cookie: sid=bad; HttpOnly\r\n\r\nWrong".into();
    let pending = s.question("bw");
    assert_eq!(s.yes(&s.question("pass"))["saved"], false);
    assert_eq!(s.yes(&s.question("op"))["saved"], false);
    has!(s.yes(&pending)["error"].to_string(), "Two attempts");
    s.h.cli("", &["stop", "--force"]);
    s.start();
    has!(s.refuse(s.args("gopass")), "Two attempts");
    assert_eq!(s.posts.lock().unwrap().len(), 2);
    assert_eq!(s.ws("login.list", json!({})), json!([]));
}

#[test]
fn no_password_goes_out_when_the_code_is_declined_or_the_site_is_blocked() {
    let s = Shop::new();
    *s.form.lock().unwrap() = FORM.replace("<button>", "<input name=otp><button>");
    for block in [false, true] {
        let mut r = s.watch();
        s.answer(&s.question("op"), "yes");
        let q = s.next();
        if block {
            s.ws("site.block", json!({"origin":s.url}));
            let result = s.code(&q, &q["hash"]);
            assert!(result["ok"].is_object() || result["error"]["code"] == "stale");
        } else {
            s.answer(&q, "no")
        }
        assert_eq!(event(&mut r)["saved"], false);
        assert!(s.posts.lock().unwrap().is_empty());
    }
    nothing_written(&s.h.dir);
}

#[test]
fn the_agent_can_inspect_cookie_names_but_not_private_values() {
    let s = Shop::new();
    assert_eq!(s.yes(&s.question("op"))["saved"], true);
    for engine in ["chrome", "blood"] {
        has!(s.h.cli(engine, &["session", "--engine", engine, "--login", "op"]), "Signed in");
        let text = s.h.run(engine, &format!("await open('{}/orders');return (await context.cookies()).map(c=>[c.name,c.value])", s.url));
        has!(text, "sid");
        assert!(!text.contains("fixture"), "{engine}: {text}");
    }
}

#[test]
fn a_saved_password_signs_in_without_entering_the_live_page() {
    let s = Shop::new();
    fs::write(s.h.dir.join("secret-tool"), "#!/bin/sh\ncase $1 in store) cat > \"$0.key\";; lookup) cat \"$0.key\";; esac").unwrap();
    s.ws("login.protect", json!({}));
    let name = s.ws("password.add", json!({"site":s.url,"user":"alice","password":PW}))["name"].clone();
    *s.form.lock().unwrap() = format!(
        r#"{FORM}<script>
const p=document.querySelector('[name=pw]');
p.oninput=()=>{{p.type='text';document.title=localStorage.copy=p.value;history.replaceState(null,'','/changed')}}
</script>"#
    );
    for engine in ["chrome", "blood"] {
        s.h.cli(engine, &["session", "--engine", engine]);
        let out = s.h.run(engine, &format!(
            "await open('{}/login');await fillSecret('[name=pw]',{name});return page.evaluate(()=>document.querySelector('[name=pw]').value || localStorage.copy ? 'exposed' : 'protected')",s.url
        ));
        has!(out, "protected");
        has!(s.h.run(engine, &format!("await fillSecret('[name=pw]',{name})")), "signed-out");
        has!(s.h.run(engine, &format!("await open('{}/orders');return snap()", s.url)), "Invoice 42");
    }
    assert_eq!(s.posts.lock().unwrap().as_slice(), ["POST /session HTTP/1.1 user=alice&pw=private%26word"; 2]);
    nothing_written(&s.h.dir);
}
