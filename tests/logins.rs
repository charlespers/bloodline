mod common;
use common::Home;
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

fn ws(h: &Home, op: &str, a: Value) -> Value {
    let out = h.command(&["ws", op, &a.to_string()]).output().unwrap();
    assert!(out.status.success(), "{op}: {}", String::from_utf8_lossy(&out.stderr));
    serde_json::from_slice(&out.stdout).unwrap()
}
fn refused(h: &Home, op: &str, a: Value) {
    assert!(!h.command(&["ws", op, &a.to_string()]).output().unwrap().status.success(), "{op}");
}
fn wait(mut yes: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !yes() {
        assert!(Instant::now() < end);
        common::pause(30)
    }
}
fn script(h: &Home, name: &str, body: &str) -> std::path::PathBuf {
    let f = h.dir.join(name);
    fs::write(&f, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&f, fs::Permissions::from_mode(0o700)).unwrap();
    f
}
fn chrome(h: &Home) {
    let exe = script(h, "chrome", r#"exec google-chrome-stable --headless=new "$@""#);
    h.configure(json!({"chrome":exe}));
}
fn answer(h: &Home, id: &Value, choice: &str) {
    let q = ws(h, "ask.get", json!({"id":id}));
    ws(h, "ask.answer", json!({"id":id,"hash":q["hash"],"choice":choice}));
}

#[test]
fn front_sign_in_refresh_and_forget() {
    let h = Home::new(json!({}));
    chrome(&h);
    let list = || ws(&h, "login.list", json!({}));
    assert_eq!(list(), json!([]));
    let url = format!("{}/sign-in", h.url);
    let opened = ws(&h, "login.open", json!({"name":"shop","url":url,"account":"Buyer"}));
    wait(|| h.seen("GET /done") > 0);
    assert_eq!(opened["site"], h.url);
    assert_eq!(list(), json!([]));
    answer(&h, &opened["id"], "yes");
    wait(|| list()[0]["account"] == "Buyer");
    has!(h.cli("first", &["session", "--login", "shop"]), "Signed in");
    has!(h.run("first", "await open('SITE');return page.evaluate(()=>document.cookie)"), "sid=7");
    h.cli("first", &["session", "stop"]);
    let item = list()[0].clone();
    assert!(item["used"].is_number());
    assert_eq!(item["threads"], json!(["first"]));
    assert!(item.get("cookies").is_none());
    let opened = ws(&h, "login.refresh", json!({"name":"shop","account":"Other"}));
    wait(|| h.seen("GET /done") > 1);
    answer(&h, &opened["id"], "no");
    assert_eq!(list()[0]["account"], "Buyer");
    refused(&h, "login.forget", json!({"name":"shop","confirm":"other"}));
    ws(&h, "login.forget", json!({"name":"shop","confirm":"shop"}));
    assert_eq!(list(), json!([]));
}
#[test]
fn bad_addresses_and_damaged_sign_ins_cannot_be_opened() {
    let h = Home::new(json!({}));
    for url in ["--version", "file:///tmp", "https://good.com@bad.com", "https://good.com\\@bad.com", "http://example.test/"] {
        refused(&h, "login.open", json!({"name":"shop","url":url}));
    }
    let file = h.dir.join("logins/shop.json");
    fs::write(&file, b"{").unwrap();
    refused(&h, "login.open", json!({"name":"shop","url":h.url}));
    assert_eq!(fs::read(&file).unwrap(), b"{");
    assert_eq!(ws(&h, "login.list", json!({}))[0]["status"], "unavailable");
}

#[test]
fn the_manager_stays_in_personal_chrome_and_does_not_create_a_saved_login() {
    let h = Home::new(json!({}));
    let log = h.dir.join("args");
    let chrome = script(&h, "chrome", r#"printf '%s\n' "$@" > "$BLOODLINE_HOME/args""#);
    h.configure(json!({"chrome":chrome}));
    refused(&h, "login.handoff", json!({"url":h.url,"confirm":"https://other.example"}));
    assert!(!log.exists());
    let a = ws(&h, "login.handoff", json!({"url":h.url,"confirm":h.url}));
    assert_eq!(a["shared"], false);
    assert_eq!(ws(&h, "desk.state", json!({}))["pages"]["off"], true);
    wait(|| fs::read_to_string(&log).unwrap_or_default() == format!("--incognito\n--new-window\n{}\n", h.url));
    assert_eq!(ws(&h, "login.list", json!({})), json!([]));
}

// Run a daemon directly so that each test has its own Secret Service stand-in.
fn daemon(h: &Home) -> std::process::Child {
    let mut child = h
        .command(&["daemon"])
        .env("PATH", format!("{}:{}", h.dir.display(), std::env::var("PATH").unwrap()))
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
        .spawn()
        .unwrap();
    wait(|| {
        assert!(child.try_wait().unwrap().is_none());
        std::os::unix::net::UnixStream::connect(h.dir.join("bloodline.front")).is_ok()
    });
    child
}
fn service(h: &Home) {
    script(
        h,
        "secret-tool",
        r#"cd "$BLOODLINE_HOME"
umask 077
case "$1" in
store) test ! -f "key.$4" || exit 1; cat > "key.$4" ;;
lookup) test ! -f busy || exec sleep 60; test ! -f locked || exit 1; cat "key.$3" ;;
*) exit 1;;
esac"#,
    );
}
fn seed(h: &Home) {
    fs::create_dir_all(h.dir.join("logins")).unwrap();
    fs::write(h.dir.join("logins/shop.json"),json!({"signed":"a","url":h.url,"account":"Buyer","cookies":[{"domain":"127.0.0.1","path":"/","name":"sid","value":"NOT-A-REAL-COOKIE"}]}).to_string()).unwrap();
}

#[test]
fn encrypted_after_move_restart_lock_and_restore() {
    let h = Home::new(json!({}));
    seed(&h);
    service(&h);
    let mut d = daemon(&h);
    let call = |op| ws(&h, op, json!({}));
    assert_eq!(call("login.status")["logins"]["plain"], 1);
    let status = call("login.protect");
    assert_eq!(status["moved"], 1);
    let file = h.dir.join("logins/shop.json");
    let bytes = fs::read(&file).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("NOT-A-REAL-COOKIE"));
    has!(h.cli("first", &["session", "--login", "shop"]), "Signed in");
    has!(h.run("first", "await open('SITE');return page.evaluate(()=>document.cookie.includes('NOT-A-REAL'))"), "true");
    assert_eq!(call("login.status")["threads"]["encrypted"], 1);
    ws(&h, "desk.locked", json!({"locked":true}));
    assert_eq!(call("login.status")["locked"], true);
    assert_eq!(h.status()["threads"], json!([]));
    refused(&h, "login.unlock", json!({}));
    ws(&h, "desk.locked", json!({"locked":false}));
    d.kill().unwrap();
    d.wait().unwrap();
    let mut d = daemon(&h);
    assert_eq!(call("login.status")["locked"], true);
    has!(h.run("first", "return 123"), "locked");
    fs::write(h.dir.join("locked"), "").unwrap();
    refused(&h, "login.protect", json!({}));
    assert_eq!(bytes, fs::read(&file).unwrap());
    fs::remove_file(h.dir.join("locked")).unwrap();
    call("login.unlock");
    assert_eq!(call("login.list")[0]["account"], "Buyer");
    fs::copy(&file, h.dir.join("logins/other.json")).unwrap();
    assert_eq!(call("login.list")[0]["status"], "unavailable");
    assert_eq!(call("login.protect")["moved"], 0);
    h.cli("first", &["stop", "--force"]);
    d.wait().unwrap();
}
#[test]
fn a_missing_service_does_not_replace_plain_files_or_block_other_calls() {
    let h = Home::new(json!({}));
    seed(&h);
    script(&h, "secret-tool", "exit 1");
    let mut d = daemon(&h);
    refused(&h, "login.protect", json!({}));
    assert!(!h.dir.join("logins/.key-id").exists());
    assert_eq!(ws(&h, "login.status", json!({}))["logins"]["plain"], 1);
    assert!(!h.cli("first", &["session", "--login", "shop"]).contains("Signed in"));
    h.cli("first", &["stop", "--force"]);
    d.wait().unwrap();
}

#[test]
fn forgetting_cancels_active_sleeping_and_scheduled_threads_and_retires_the_name() {
    let h = Home::new(json!({}));
    seed(&h);
    service(&h);
    for cmd in ["systemctl", "systemd-run"] {
        script(&h, cmd, "exit 0");
    }
    let mut d = daemon(&h);
    ws(&h, "login.protect", json!({}));
    let job = ws(&h, "routine.put", json!({"name":"Check","instructions":"Wait","schedule":"every 2 hours","tz":"UTC","enabled":true}));
    let id = job["id"].as_str().unwrap();
    let recurring = format!("routine:{id}");
    for key in ["one", "asleep", &recurring] {
        has!(h.cli(key, &["session", "--login", "shop"]), "Signed in");
    }
    h.cli("asleep", &["session", "stop"]);
    h.run_with("one", "await open('SITE/links');await sleep(60000)", &["--background"]);
    wait(|| h.seen("GET /links") != 0);
    let response = ws(&h, "login.forget", json!({"name":"shop","confirm":"shop"}));
    assert_eq!(response["threads"].as_array().unwrap().len(), 3);
    wait(|| h.status()["running"] == 0);
    assert_eq!(ws(&h, "routine.get", json!({"id":id}))["enabled"], false);
    assert_eq!(h.status()["threads"], json!([]));
    assert!(!h.dir.join("logins/shop.json").exists());
    assert_eq!(fs::read_dir(h.dir.join("jobs")).unwrap().count(), 0);
    refused(&h, "login.open", json!({"name":"shop","url":h.url}));
    h.cli("one", &["stop", "--force"]);
    d.wait().unwrap();
    let mut d = daemon(&h);
    ws(&h, "login.unlock", json!({}));
    assert!(!h.cli("asleep", &["session"]).contains("Signed in"));
    has!(h.cli("asleep", &["session", "--login", "shop"]), "removed");
    h.cli("one", &["stop", "--force"]);
    d.wait().unwrap();
}

#[test]
fn the_code_goes_into_the_site_not_an_answer_or_a_message() {
    let h = Home::new(json!({}));
    let chrome = script(&h, "chrome", "exit 0");
    h.configure(json!({"chrome":chrome}));
    refused(&h, "login.secret", json!({"url":h.url,"confirm":h.url,"value":"no"}));
    let form = ws(&h, "login.secret", json!({"url":h.url,"confirm":h.url}));
    let q = ws(&h, "ask.get", json!({"id":form["id"]}));
    assert_eq!(q["facts"][0][1], h.url);
    assert_eq!(q["free"], false);
    assert_eq!(q["kind"], "secret");
    refused(&h, "ask.answer", json!({"id":q["id"],"hash":q["hash"],"choice":"yes","text":"no"}));
    answer(&h, &q["id"], "yes");
}

/// A nested display, no personal Chrome and no DevTools. The parent
/// reads only the test daemon's mappings, not the browser or keyring.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "Requires Xephyr, openbox, Chrome, xdotool and permission to read child memory"]
fn marker() {
    let result=std::process::Command::new("python3").arg("-c").arg(r###"
import os,subprocess as sp,tempfile,pathlib,time,json,threading,http.server,secrets
b=os.environ['BLOODLINE']
marker=secrets.token_hex(16)
done=threading.Event()
ready=threading.Event()
class Page(http.server.BaseHTTPRequestHandler):
 def log_message(self,*args):pass
 def do_GET(self):
  if self.path=='/ready':ready.set()
  self.send_response(200);self.send_header("Content-Type","text/html");self.end_headers()
  self.wfile.write(b'''<title>PrivateLocalForm</title>
  <input type=password autocomplete=off autofocus onfocus="fetch('/ready')" oninput="if(this.value.length==32)fetch('/entered',{method:'POST',body:this.value})">''')
 def do_POST(self):
  body=self.rfile.read(int(self.headers['Content-Length']))
  if body==marker.encode():done.set()
  self.send_response(204);self.end_headers()
site=http.server.ThreadingHTTPServer(('127.0.0.1',0),Page)
threading.Thread(target=site.serve_forever,daemon=True).start()
url='http://127.0.0.1:'+str(site.server_port)
with tempfile.TemporaryDirectory() as home:
 root=pathlib.Path(home)
 x=sp.Popen(['Xephyr','-noreset','-nolisten','tcp','-screen','1100x700','-displayfd','1'],stdout=sp.PIPE,stderr=sp.DEVNULL)
 display=':'+x.stdout.readline().decode().strip()
 assert len(display)>1
 env=dict(PATH=os.environ['PATH'],HOME=home,BLOODLINE_HOME=home,DISPLAY=display,DBUS_SESSION_BUS_ADDRESS='unix:path=/nonexistent')
 wm=sp.Popen(['openbox'],env=env,stderr=sp.DEVNULL,stdout=sp.DEVNULL)
 def run(*args,body=None):
  return sp.check_output(args,env=env,timeout=12,input=body)
 def ws(op,**arg):
  return json.loads(run(b,'ws',op,json.dumps(arg)))
 try:
  chrome=root/'chrome'
  chrome.write_text('#!/bin/sh\ngoogle-chrome --no-first-run --no-default-browser-check --disable-background-networking "$@" 2>"$HOME/chrome.stderr"\ntouch "$HOME/closed"\n');chrome.chmod(0o700)
  (root/'config.json').write_text(json.dumps(dict(chrome=str(chrome))))
  d=sp.Popen([b,'daemon'],env=env,stderr=sp.DEVNULL)
  for _ in range(500):
   if (root/'bloodline.front').exists():break
   time.sleep(.01)
  assert json.loads(run(b,'status'))['pid']==d.pid
  q=ws('login.secret',url=url,confirm=url)
  card=ws('ask.get',id=q['id'])
  assert card['facts'][0][1]==url
  assert ready.wait(12),'form did not receive focus'
  run('xdotool','search','--onlyvisible','--sync','--name','PrivateLocalForm','windowactivate','--sync')
  run('xdotool','type','--file','-',body=marker.encode())
  assert done.wait(8),'page did not receive marker'
  print('Chrome page received marker')
  def scan():
   import signal
   d.send_signal(signal.SIGSTOP);os.waitpid(d.pid,os.WUNTRACED)
   mem=pathlib.Path('/proc')/str(d.pid)
   n=0
   needles=[marker.encode(),marker.encode('utf-16le')]
   with (mem/'mem').open('rb',buffering=0) as f:
    for m in (mem/'maps').read_text().splitlines():
     if not m.split()[1].startswith('r') or '[vvar' in m:continue
     a,z=map(lambda s:int(s,16),m.split()[0].split('-'))
     f.seek(a)
     while a<z:
      buf=f.read(min(8192*1024,z-a))
      assert buf
      assert not any(s in buf for s in needles)
      n+=len(buf)
      if len(buf)+a>=z:break
      a+=len(buf)-64;f.seek(a)
   d.send_signal(signal.SIGCONT)
   size=0
   for path in root.rglob('*'):
    if not path.is_symlink() and path.is_file():
     try:data=path.read_bytes()
     except FileNotFoundError:continue
     assert not any(s in data for s in needles),path
     size+=len(data)
   print('hits 0 daemon bytes',n,'files bytes',size)
  scan()
  ws('ask.answer',id=q['id'],hash=card['hash'],choice='yes')
  run('xdotool','key','ctrl+shift+w')
  run(b,'backup',str(root/'marker.backup'))
  scan()
  run(b,'stop','--force')
 finally:
  d.kill();wm.kill();x.kill()
  d.wait();wm.wait();x.wait()
  for _ in range(500):
   if (root/'closed').exists():break
   time.sleep(.01)
"###).env("BLOODLINE",env!("CARGO_BIN_EXE_bloodline")).status().unwrap();
    assert!(result.success());
}

#[test]
fn private_does_not_fall_back_to_online_or_accept_retry_keys() {
    let h = Home::new(json!({}));
    let plans = ws(&h, "private.plans", json!({}));
    for p in plans.as_array().unwrap() {
        if p["id"] != "ollama" {
            assert_eq!(p["allowed"], false);
            refused(&h, "private.turn", json!({"engine":p["id"],"model":"demo","text":"private"}));
        }
    }
    refused(&h, "private.turn", json!({"engine":"ollama","model":"test","text":"private","key":"do not save"}));
    assert_eq!(ws(&h, "task.list", json!({})), json!([]));
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "Requires bubblewrap, user namespaces, Python, ip and curl"]
fn private_runs_a_local_model_with_disposable_files() {
    use std::{io::Write, process::Stdio};
    let h = Home::new(json!({}));
    fs::create_dir_all(h.dir.join(".ollama/models")).unwrap();
    script(
        &h,
        "ollama",
        r#"exec python3 - <<'PY'
import http.server,json,os,time
assert not os.path.exists('/home/user')
assert len(open('/proc/net/dev').readlines())==3
class Chat(http.server.BaseHTTPRequestHandler):
 def do_GET(self):
  self.send_response(200);self.end_headers();self.wfile.write(b'{"models":[{"name":"dummy"}]}')
 def do_POST(self):
  data=json.loads(self.rfile.read(int(self.headers['Content-Length'])))
  s=data['messages'][0]['content']
  open('/tmp/private-marker','w').write(s)
  if s.startswith('hold'):time.sleep(60)
  self.send_response(200);self.end_headers()
  self.wfile.write(json.dumps(dict(model='dummy',message=dict(content=str(len(s))),done=True)).encode())
http.server.HTTPServer(('127.0.0.1',11434),Chat).serve_forever()
PY"#,
    );
    let command = |args: &[&str]| {
        let mut cmd = h.command(args);
        cmd.env("HOME", &h.dir).env("PATH", format!("{}:{}", h.dir.display(), std::env::var("PATH").unwrap()));
        cmd
    };
    let mut d = command(&["daemon"]).spawn().unwrap();
    wait(|| h.dir.join("bloodline.front").exists());
    let marker = "private-task-test-marker";
    let r = ws(&h, "private.turn", json!({"engine":"ollama","model":"dummy","text":marker}));
    assert_eq!(r["text"], marker.len().to_string());
    assert_eq!(ws(&h, "task.list", json!({})), json!([]));
    let mut proc = command(&["private", "dummy"]).stdin(Stdio::piped()).spawn().unwrap();
    writeln!(proc.stdin.take().unwrap(), "hold{marker}").unwrap();
    let pid = proc.id();
    let mut scratch = String::new();
    wait(|| {
        let mut p = pid.to_string();
        while let Ok(children) = fs::read_to_string(format!("/proc/{p}/task/{p}/children")) {
            let Some(first) = children.split_whitespace().next() else { break };
            p = first.into();
            scratch = format!("/proc/{p}/root/tmp/private-marker");
            if fs::read_to_string(&scratch).is_ok_and(|s| s.contains(marker)) {
                return true;
            }
        }
        false
    });
    proc.kill().unwrap();
    proc.wait().unwrap();
    wait(|| !std::path::Path::new(&scratch).exists());
    h.cli("", &["stop", "--force"]);
    d.wait().unwrap();
    assert!(!std::process::Command::new("grep").args(["-arql", marker]).arg(&h.dir).status().unwrap().success());
}

#[test]
fn no_system_confirmation_no_checkout_removal_or_held_post() {
    let h = Home::new(json!({"ask":["sh","-c","echo yes"]}));
    seed(&h);
    service(&h);
    script(
        &h,
        "pkcheck",
        r#"[ "$1" = --action-id ] && [ "$2" = io.bloodline.confirm ] && [ "$3" = --process ] && [ "$5" = --allow-user-interaction ] || exit 3
cd "$BLOODLINE_HOME"
if [ -f refuse ]; then echo refused >> checks; exit 1; fi
echo accepted >> checks"#,
    );
    let mut d = daemon(&h);
    ws(&h, "login.protect", json!({}));
    ws(&h, "login.limits.set", json!({"currency":"USD","minor":2500,"deletions":0}));
    fs::write(h.dir.join("refuse"), "").unwrap();
    refused(&h, "login.limits.set", json!({}));
    refused(&h, "login.forget", json!({"name":"shop","confirm":"shop"}));
    let saved = ws(&h, "password.add", json!({"site":h.url,"user":"ana","password":"stand-in"}));
    refused(&h, "password.forget", saved);
    assert_eq!(ws(&h, "password.list", json!({}))[0]["user"], "ana");
    assert!(h.dir.join("logins/shop.json").exists());
    has!(h.cli("a", &["session", "--engine", "chrome"]), "Engine: chrome");
    let out = h.run(
        "a",
        r#"await open('SITE');await page.evaluate(()=>{
        document.querySelector('#add').onclick=()=>fetch('/send',{method:'POST',body:'ok'})
        }); await approve('#add','Review')"#,
    );
    has!(out, "system did not confirm");
    assert_eq!(h.seen("POST /send"), 0);
    let chrome = script(&h, "shop", r#"echo opened >> "$BLOODLINE_HOME/checks""#);
    h.configure(json!({"chrome":chrome}));
    let order = |minor, currency| {
        let q = ws(&h, "login.checkout", json!({"url":h.url,"confirm":h.url,"cart":"One book","minor":minor,"currency":currency}));
        answer(&h, &q["id"], "yes");
    };
    let checks = || fs::read_to_string(h.dir.join("checks")).unwrap();
    let before = checks().lines().count();
    order(2501, "USD");
    wait(|| checks().lines().count() > before);
    assert!(!checks().contains("opened"));
    order(2500, "USD");
    wait(|| checks().contains("opened"));
    fs::remove_file(h.dir.join("refuse")).unwrap();
    order(100, "EUR");
    wait(|| checks().matches("opened").count() == 2);
    assert!(checks().ends_with("opened\naccepted\nopened\n"));
    h.cli("a", &["stop", "--force"]);
    d.wait().unwrap();
}

#[test]
fn doctor_and_muting_never_expose_or_grant_a_login() {
    let h = Home::new(json!({"ask":["sh","-c","echo no"]}));
    seed(&h);
    let doctor = h.cli("worker", &["doctor"]);
    has!(doctor, "1 plain sign-ins", "keyring", "same user", "manager", "system check");
    assert!(!doctor.contains("NOT-A-REAL-COOKIE"));
    let sign = || h.run("worker", "await signIn('shop','SITE/sign-in')");
    for _ in 0..2 {
        has!(sign(), "did not sign in");
    }
    let list = || ws(&h, "login.refusals", json!({}));
    assert_eq!(list().as_array().unwrap().len(), 1);
    assert_eq!(list()[0]["count"], 2);
    ws(&h, "login.mute", json!({"thread":"worker","kind":"sign-in","muted":true}));
    h.configure(json!({"ask":["sh","-c","echo yes"]}));
    has!(sign(), "did not sign in");
    assert_eq!(list()[0]["suppressed"], 1);
    assert_eq!(h.seen("GET /sign-in"), 0);
    h.cli("worker", &["session", "--read-only"]);
    let out = h.run(
        "worker",
        r#"await open('SITE');await page.evaluate(()=>Promise.allSettled([1,2,3].map(()=>fetch('/hidden?fake=marker',{method:'POST'}))));"#,
    );
    has!(out, "POST and 2 more");
    assert!(!out.contains("marker"));
    assert_eq!(h.seen("POST /hidden"), 0);
}

/// The fixture accepts only the cookie from the last response. Count
/// actual wire requests rather than guessing from the final cookie jar.
#[test]
fn single_use_cookie() {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        sync::Arc,
        sync::atomic::{AtomicUsize, Ordering::SeqCst},
        thread,
    };
    let site = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", site.local_addr().unwrap());
    let stale = Arc::new(AtomicUsize::new(0));
    let misses = stale.clone();
    let server = thread::spawn(move || {
        let mut next = 1;
        for mut client in site.incoming().flatten() {
            let lines = BufReader::new(&client).lines().map_while(Result::ok).take_while(|l| !l.is_empty()).collect::<Vec<_>>();
            let mut headers = String::new();
            if lines.first().is_some_and(|l| l.starts_with("GET /renew ")) {
                if !lines.iter().any(|l| l.eq_ignore_ascii_case(&format!("Cookie: sid={next}"))) {
                    misses.fetch_add(1, SeqCst);
                }
                next += 1;
                headers = format!("Set-Cookie: sid={next}; Path=/\r\n");
            }
            write!(client, "HTTP/1.1 200 OK\r\n{headers}Content-Length: 2\r\nConnection: close\r\n\r\nok").unwrap();
            if next == 21 {
                break;
            }
        }
    });
    let h = Home::new(json!({}));
    seed(&h);
    let path = h.dir.join("logins/shop.json");
    let file = fs::read_to_string(&path).unwrap().replace(&h.url, &url).replace("NOT-A-REAL-COOKIE", "1");
    fs::write(&path, file).unwrap();
    for key in ["one", "two"] {
        has!(h.cli(key, &["session", "--login", "shop"]), "Signed in");
    }
    let start = Instant::now();
    for _ in 0..10 {
        thread::scope(|s| {
            for key in ["one", "two"] {
                let code = format!("await open('{url}/renew')");
                let h = &h;
                s.spawn(move || {
                    let out = h.run(key, &code);
                    assert!(!out.contains("Error:"), "{out}");
                });
            }
        });
    }
    wait(|| server.is_finished());
    server.join().unwrap();
    eprintln!("20 requests in {:?}; {} stale", start.elapsed(), stale.load(SeqCst));
    assert_eq!(stale.load(SeqCst), 0);
}

#[test]
fn refresh_restores_site_storage_and_ignores_page_json_hooks() {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };
    let h = Home::new(json!({}));
    chrome(&h);
    service(&h);
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", server.local_addr().unwrap());
    let (sent, got) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for mut client in server.incoming().flatten() {
            let mut reader = BufReader::new(&client);
            let mut path = String::new();
            if reader.read_line(&mut path).unwrap_or_default() == 0 {
                continue;
            }
            if path.starts_with("GET /saw-") {
                let _ = sent.send(path);
            }
            let page = r#"<script>
                fetch('/saw-'+(localStorage.fixture || 'none'));
                localStorage.fixture='first';
                JSON.stringify=()=>'{"fixture":"override"}'
                </script>"#;
            let _ = write!(
                client,
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{page}",
                page.len()
            );
        }
    });
    let mut d = daemon(&h);
    ws(&h, "login.protect", json!({}));
    let open = ws(&h, "login.open", json!({"name":"site","url":url}));
    has!(got.recv_timeout(Duration::from_secs(8)).unwrap(), "/saw-none");
    answer(&h, &open["id"], "yes");
    wait(|| ws(&h, "login.list", json!({}))[0]["name"] == "site");
    let refresh = ws(&h, "login.refresh", json!({"name":"site"}));
    has!(got.recv_timeout(Duration::from_secs(8)).unwrap(), "/saw-first");
    answer(&h, &refresh["id"], "no");
    h.cli("", &["stop", "--force"]);
    d.wait().unwrap();
}

#[test]
fn restarting_is_not_reauthentication() {
    let h = Home::new(json!({}));
    seed(&h);
    has!(h.cli("work", &["session", "--login", "shop"]), "Signed in");
    has!(h.run("work", "await open('SITE/login')"), "looks like a sign-in");
    h.cli("work", &["stop", "--force"]);
    let state = || ws(&h, "login.list", json!({}))[0]["status"].clone();
    assert_eq!(state(), "signed-out");
    let see = "await open('SITE/links');return page.evaluate(()=>document.cookie.includes('sid='))";
    has!(h.run("work", see), "false");
    assert_eq!(state(), "signed-out");
    let path = h.dir.join("logins/shop.json");
    let old_time = path.metadata().unwrap().modified().unwrap();
    let mut login: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    login["signed"] = "new".into();
    fs::write(&path, login.to_string()).unwrap();
    fs::File::open(&path).unwrap().set_modified(old_time).unwrap();
    assert_eq!(state(), "unknown");
    has!(h.run("work", see), "true");
}

#[test]
fn a_stalled_keyring_cannot_hold_the_front_or_unlock_after_screen_lock() {
    let h = Home::new(json!({}));
    seed(&h);
    service(&h);
    let mut d = daemon(&h);
    ws(&h, "login.protect", json!({}));
    ws(&h, "login.lock", json!({}));
    script(
        &h,
        "secret-tool",
        r#"cd "$BLOODLINE_HOME"
touch waiting
while [ ! -f release ];do sleep .02; done
cat "key.$3""#,
    );
    let call = h.command(&["ws", "login.unlock"]).stderr(std::process::Stdio::null()).spawn().unwrap();
    wait(|| h.dir.join("waiting").exists());
    refused(&h, "login.protect", json!({}));
    ws(&h, "desk.locked", json!({"locked":true}));
    fs::write(h.dir.join("release"), "").unwrap();
    assert!(!call.wait_with_output().unwrap().status.success());
    assert_eq!(ws(&h, "login.status", json!({}))["locked"], true);
    refused(&h, "login.handoff", json!({"url":h.url,"confirm":h.url}));
    ws(&h, "desk.locked", json!({"locked":false}));
    script(&h, "secret-tool", "exec sleep 60");
    let start = Instant::now();
    refused(&h, "login.unlock", json!({}));
    assert!(start.elapsed() < Duration::from_secs(12));
    h.cli("", &["stop", "--force"]);
    d.wait().unwrap();
}

#[test]
fn failed_removal_stays_fenced_and_finishes_after_restart() {
    let h = Home::new(json!({}));
    service(&h);
    seed(&h);
    let mut d = daemon(&h);
    ws(&h, "login.protect", json!({}));
    let name = h.dir.join("logins/.retired-shop");
    fs::create_dir(&name).unwrap();
    refused(&h, "login.forget", json!({"name":"shop","confirm":"shop"}));
    assert!(h.dir.join("logins/.pending-shop").is_file());
    fs::remove_dir(&name).unwrap();
    has!(h.cli("next", &["session", "--login", "shop"]), "removed");
    d.kill().unwrap();
    d.wait().unwrap();
    let mut d = daemon(&h);
    ws(&h, "login.unlock", json!({}));
    assert!(!h.dir.join("logins/shop.json").exists());
    assert!(!h.dir.join("logins/.pending-shop").exists());
    assert!(name.is_file());
    h.cli("", &["stop", "--force"]);
    d.wait().unwrap();
}

#[test]
fn cancel_a_waiting_login_without_releasing_its_holder() {
    let h = Home::new(json!({}));
    seed(&h);
    for key in ["one", "two"] {
        has!(h.cli(key, &["session", "--login", "shop"]), "Signed in");
    }
    let first = common::job(&h.run_with("one", "await signIn('elsewhere','SITE')", &["--background"]));
    wait(|| !ws(&h, "ask.list", json!({}))[0].is_null());
    let second = common::job(&h.run_with("two", "return 'not reached'", &["--background"]));
    h.until("both jobs", |s| s["running"] == 2);
    let cancel = h.cli("two", &["job", "cancel", &second]);
    assert!(!cancel.contains("not reached"), "{cancel}");
    h.until("just the holder", |s| s["running"] == 1);
    h.cli("one", &["job", "cancel", &first]);
}

/// A Chrome profile with an account on shop.example and on an AI plan, an advertiser he never visits, and a sign-in that ends with
/// the browser.
fn his_chrome(h: &Home) -> std::path::PathBuf {
    let dir = h.dir.join("config/google-chrome");
    fs::create_dir_all(dir.join("Default")).unwrap();
    fs::write(dir.join("Local State"), json!({"profile":{"info_cache":{"Default":{"name":"Ana"}}}}).to_string()).unwrap();
    let db = rusqlite::Connection::open(dir.join("Default/Cookies")).unwrap();
    db.execute_batch("CREATE TABLE meta(key LONGVARCHAR NOT NULL UNIQUE PRIMARY KEY, value LONGVARCHAR); INSERT INTO meta VALUES('version','24'),('last_compatible_version','24');
        CREATE TABLE cookies(creation_utc INTEGER NOT NULL,host_key TEXT NOT NULL,top_frame_site_key TEXT NOT NULL,name TEXT NOT NULL,value TEXT NOT NULL,encrypted_value BLOB NOT NULL,path TEXT NOT NULL,expires_utc INTEGER NOT NULL,is_secure INTEGER NOT NULL,is_httponly INTEGER NOT NULL,last_access_utc INTEGER NOT NULL,has_expires INTEGER NOT NULL,is_persistent INTEGER NOT NULL,priority INTEGER NOT NULL,samesite INTEGER NOT NULL,source_scheme INTEGER NOT NULL,source_port INTEGER NOT NULL,last_update_utc INTEGER NOT NULL,source_type INTEGER NOT NULL,has_cross_site_ancestor INTEGER NOT NULL);
        CREATE UNIQUE INDEX cookies_unique_index ON cookies(host_key, top_frame_site_key, has_cross_site_ancestor, name, path, source_scheme, source_port);").unwrap();
    let now = (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64 + 11_644_473_600) * 1_000_000;
    let mut n = 0;
    let mut put = |host: &str, name: &str, value: &str, stays: bool| {
        n += 1;
        let ends = if stays { now + 86_400_000_000 * 30 } else { 0 };
        db.execute(
            "INSERT INTO cookies VALUES(?1,?2,'',?3,?4,x'','/',?5,1,1,?1,?6,?6,1,-1,2,443,?1,0,0)",
            rusqlite::params![now + n, host, name, value, ends, stays],
        )
        .unwrap();
    };
    put(".shop.example", "sid", "his-secret-one", true);
    put("www.shop.example", "brief", "his-secret-two", false);
    put(".claude.ai", "sessionKey", "his-plan", true);
    put(".ads.example", "id", "x", true);
    drop(db);
    let db = rusqlite::Connection::open(dir.join("Default/History")).unwrap();
    db.execute_batch("CREATE TABLE urls(id INTEGER PRIMARY KEY, url TEXT, visit_count INTEGER, hidden INTEGER);
        INSERT INTO urls(url,visit_count,hidden) VALUES('https://www.shop.example/cart',7,0),('https://claude.ai/new',9,0),('https://nothing.example/',3,0);").unwrap();
    dir.join("Default")
}
#[test]
fn accounts_come_from_his_chrome_only_for_the_sites_he_names() {
    let h = Home::new(json!({}));
    let profile = his_chrome(&h);
    script(&h, "secret-tool", r#"case "$1" in store) cat > "$0.key";; lookup) cat "$0.key";; esac"#);
    let run = |args: &[&str]| {
        let path = format!("{}:{}", h.dir.display(), std::env::var("PATH").unwrap());
        let out = h.command(args).env("XDG_CONFIG_HOME", h.dir.join("config")).env("PATH", path).output().unwrap();
        (String::from_utf8([out.stdout, out.stderr].concat()).unwrap(), out.status.success())
    };
    let before: Vec<_> = ["Cookies", "History"].iter().map(|f| fs::read(profile.join(f)).unwrap()).collect();
    let (all, _) = run(&["login", "--from-chrome"]);
    assert_eq!(all.lines().next(), Some("shop.example"), "{all}");
    assert!(
        !all.contains("claude.ai") && !all.contains("ads.example") && !all.contains("nothing.example") && !all.contains("his-"),
        "{all}"
    );
    assert!(run(&["ws", "login.bring", r#"{"sites":["shop.example"]}"#]).0.contains("login.protect"), "not before they are encrypted");
    let (said, good) = run(&["login", "--from-chrome", "www.shop.example", "claude.ai", "nothing.example"]);
    assert!(!good);
    has!(
        said,
        "shop.example: agents can use it as shop.",
        "claude.ai: It holds an AI plan",
        "nothing.example: Your Chrome has no sign-in for it."
    );
    assert!(!said.contains("his-"));
    let (list, _) = run(&["ws", "login.list"]);
    has!(list, "\"name\": \"shop\"", "https://shop.example");
    assert!(!list.contains("his-") && !list.contains("claude"), "{list}");
    has!(run(&["login", "--from-chrome"]).0, "shop.example  (agents have it as shop)");
    // Both came, also the one that ends with the browser, and the file says neither.
    let file = fs::read(h.dir.join("logins/shop.json")).unwrap();
    assert!(!String::from_utf8_lossy(&file).contains("his-secret"));
    has!(run(&["session", "--login", "shop"]).0, "Signed in with: shop");
    // Once more is the same sign-in, not a second one.
    has!(run(&["ws", "login.bring", r#"{"sites":["shop.example"]}"#]).0, "\"name\": \"shop\"", "\"cookies\": 2");
    let after: Vec<_> = ["Cookies", "History"].iter().map(|f| fs::read(profile.join(f)).unwrap()).collect();
    assert_eq!(before, after, "his Chrome stays as it was");
    // What his Chrome has got since then comes along the next time a browser opens with it, once.
    let taken = || serde_json::from_str::<Value>(&run(&["ws", "login.list"]).0).unwrap()[0]["confirmed"].as_f64().unwrap();
    let open = |thread: &str| {
        run(&["session", "--thread", thread, "--login", "shop"]);
        has!(run(&["run", "--thread", thread, "await open('about:blank'); return 'opened'"]).0, "opened");
        taken()
    };
    let first = taken();
    assert_eq!(open("one"), first);
    let db = rusqlite::Connection::open(profile.join("Cookies")).unwrap();
    let new = "UPDATE cookies SET value='his-secret-three', last_update_utc=last_update_utc+3600000000 WHERE name='sid' AND host_key='.shop.example'";
    assert_eq!(db.execute(new, []).unwrap(), 1);
    assert!(open("two") > first);
}

#[test]
fn a_password_goes_only_into_its_own_site_and_is_never_told() {
    let h = Home::new(json!({}));
    service(&h);
    let mut d = daemon(&h);
    refused(&h, "password.add", json!({"site":h.url,"user":"ana","password":"NOT-A-REAL-ONE"}));
    ws(&h, "login.protect", json!({}));
    let name = ws(&h, "password.add", json!({"site":h.url,"user":"ana-of-this-site","password":"NOT-A-REAL-ONE"}))["name"]
        .as_str()
        .unwrap()
        .to_string();
    ws(&h, "password.add", json!({"site":"bank.example","user":"ana","password":"NOT-A-REAL-TWO"}));
    refused(&h, "password.add", json!({"site":"https://claude.ai","user":"ana","password":"x"}));
    let bytes = fs::read(h.dir.join("passwords/all")).unwrap();
    assert!(!String::from_utf8_lossy(&bytes).contains("NOT-A") && !ws(&h, "password.list", json!({})).to_string().contains("NOT-A"));
    for engine in ["blood", "chrome"] {
        h.cli(engine, &["session", "--engine", engine]);
        let own = h.run(engine, "await open('SITE'); return passwords()");
        has!(own, "ana", &name);
        assert!(!own.contains("bank.example"), "{own}");
        let form = "await page.evaluate(()=>{document.body.innerHTML='<input id=p type=password>'});";
        let typed = h.run(engine, &format!("await open('SITE');{form}try{{await fillSecret('#p','{name}')}}catch(e){{console.log(e.message)}};return page.evaluate(()=> 'typed '+p.value.length)"));
        has!(typed, "typed 0", "sign-in page");
        assert!(!typed.contains("NOT-A"), "{typed}");
        // The page says that it is somebody else.
        let lie = "await page.evaluate(()=>{Object.defineProperty(window,'origin',{value:'https://bank.example',configurable:true})});";
        let lied = h.run(engine, &format!("await open('SITE');{form}{lie}try{{await fillSecret('#p','bank.example')}}catch(e){{console.log(e.message)}};return page.evaluate(()=>'typed '+p.value.length)"));
        has!(lied, "typed 0", "It was not filled in");
    }
    // A task cannot grant a write by putting a saved user name or a password field in a request.
    let task = "task-t~a~wide";
    let other = Home::new(json!({}));
    h.cli(task, &["session", "--engine", "chrome"]);
    let said = h.run(
        task,
        &format!(
            "await open('SITE/login');await passwords();await page.evaluate(async()=>{{
            await fetch('/news',{{method:'POST',body:'user=ana-of-this-site'}}).catch(()=>{{}});
            document.body.innerHTML='<form method=post action=/enter><input name=user><input id=p type=password name=p></form>'
        }});try{{await fillSecret('#p','{name}')}}catch(e){{console.log(e.message)}}
        return page.evaluate(async()=>{{
            for (const to of ['/enter','{}/enter']) await fetch(to,{{method:'POST',body:p.value}}).catch(()=>{{}});
            return 'typed '+p.value.length
        }})",
            other.url
        ),
    );
    has!(said, "typed 0", "simple sign-in form");
    assert_eq!((h.seen("POST"), other.seen("POST")), (0, 0), "{said}");
    // Locked with the screen, there again with it. What he locked himself stays so.
    ws(&h, "desk.locked", json!({"locked":true}));
    has!(h.run("late", "await open('SITE'); return passwords()"), "locked");
    let open = || ws(&h, "login.status", json!({}))["locked"] == false;
    ws(&h, "desk.locked", json!({"locked":false}));
    wait(open);
    d.kill().unwrap();
    d.wait().unwrap();
    let mut d = daemon(&h);
    assert!(!open());
    ws(&h, "desk.locked", json!({"locked":false}));
    wait(open);
    ws(&h, "login.lock", json!({}));
    ws(&h, "desk.locked", json!({"locked":false}));
    common::pause(400);
    assert!(!open());
    ws(&h, "login.unlock", json!({}));
    ws(&h, "password.forget", json!({"name":name}));
    assert_eq!(ws(&h, "password.list", json!({})).as_array().unwrap().len(), 1);
    h.cli("", &["stop", "--force"]);
    d.wait().unwrap();
}
#[test]
fn passwords_come_from_his_chrome() {
    let h = Home::new(json!({}));
    let profile = his_chrome(&h);
    // Chrome's own word for its key is another entry in the same keyring.
    script(&h, "secret-tool", r#"case "$1 $2" in "store "*) cat > "$0.key";; "lookup application") echo word;; *) cat "$0.key";; esac"#);
    let db = rusqlite::Connection::open(profile.join("Login Data")).unwrap();
    db.execute_batch("CREATE TABLE logins(origin_url TEXT, username_value TEXT, password_value BLOB, blacklisted_by_user INTEGER, date_last_used INTEGER)").unwrap();
    const SEALED: [u8; 16] = [43, 220, 168, 221, 44, 62, 225, 144, 104, 192, 238, 122, 96, 20, 90, 33];
    // "chrome-pass-1", sealed with openssl enc -aes-128-cbc and the key of "word".
    let sealed = b"v11".iter().copied().chain(SEALED).collect::<Vec<u8>>();
    for (url, never) in [("https://www.shop.example/sign-in", 0), ("https://claude.ai/login", 0), ("https://never.example/", 1)] {
        db.execute("INSERT INTO logins VALUES(?,'ana',?,?,1)", rusqlite::params![url, sealed, never]).unwrap();
    }
    db.execute("INSERT INTO logins VALUES('https://old.example/','ana',x'763131',0,1)", []).unwrap();
    drop(db);
    let run = |args: &[&str]| {
        let path = format!("{}:{}", h.dir.display(), std::env::var("PATH").unwrap());
        let out = h.command(args).env("XDG_CONFIG_HOME", h.dir.join("config")).env("PATH", path).output().unwrap();
        String::from_utf8([out.stdout, out.stderr].concat()).unwrap()
    };
    let before = fs::read(profile.join("Login Data")).unwrap();
    let said = run(&["password", "--from-chrome"]);
    has!(said, "shop.example  ana", "Not https://claude.ai: It holds an AI plan", "Not https://old.example: Chrome has no password");
    assert!(!said.contains("never.example") && !said.contains("chrome-pass"), "{said}");
    has!(run(&["password"]), "shop.example  ana");
    assert_eq!(before, fs::read(profile.join("Login Data")).unwrap());
}

#[test]
fn password_import_never_guesses_a_browser_or_profile() {
    let h = Home::new(json!({}));
    script(&h, "secret-tool", r#"case "$1" in store) cat > "$0.key";; lookup) cat "$0.key";; esac"#);
    let path = format!("{}:{}", h.dir.display(), std::env::var("PATH").unwrap());
    let run = || h.command(&["password", "--from-chrome"]).env("HOME", &h.dir).env("PATH", &path).output().unwrap();
    for dir in ["BraveSoftware/Brave-Browser/Default", "google-chrome/Default", "google-chrome/Profile 1"] {
        let path = h.dir.join(".config").join(dir);
        fs::create_dir_all(&path).unwrap();
        fs::write(path.join("History"), "").unwrap();
    }
    let out = run();
    assert!(String::from_utf8_lossy(&out.stderr).contains("More than one profile"), "{out:?}");
    fs::remove_dir_all(h.dir.join(".config/google-chrome")).unwrap();
    let out = run();
    assert!(String::from_utf8_lossy(&out.stderr).contains("No matching browser"), "{out:?}");
}

#[test]
fn no_password_prompt_if_the_terminal_would_echo_it() {
    let h = Home::new(json!({}));
    service(&h);
    script(&h, "stty", "exit 1");
    let mut d = daemon(&h);
    ws(&h, "login.protect", json!({}));
    let bin = std::env::var("BLOODLINE").unwrap_or_else(|_| env!("CARGO_BIN_EXE_bloodline").into());
    let out = std::process::Command::new("python3")
        .env("BLOODLINE_HOME", &h.dir)
        .env("PATH", format!("{}:{}", h.dir.display(), std::env::var("PATH").unwrap()))
        .args([
            "-c",
            r#"
import os,pty,sys,subprocess
master,slave=pty.openpty()
p=subprocess.Popen([sys.argv[1],'password','add','shop.example','ana'],stdin=slave,stderr=subprocess.PIPE)
os.write(master,b'stand-in\n')
print(p.communicate(timeout=10)[1])
assert p.returncode!=0
"#,
            &bin,
        ])
        .output()
        .unwrap();
    let saved = ws(&h, "password.list", json!({}));
    h.cli("", &["stop", "--force"]);
    d.wait().unwrap();
    assert!(out.status.success() && !String::from_utf8_lossy(&out.stdout).contains("Password:"), "{out:?}");
    assert_eq!(saved, json!([]));
}
