mod common;
use common::Home;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

fn site(app: impl Fn(&str) -> String + Send + Sync + 'static) -> (String, Arc<Mutex<Vec<String>>>) {
    let site = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", site.local_addr().unwrap());
    let log = Arc::<Mutex<Vec<String>>>::default();
    let app = Arc::new(app);
    thread::spawn({
        let log = log.clone();
        move || {
            for mut to in site.incoming().flatten() {
                let (log, app) = (log.clone(), app.clone());
                thread::spawn(move || {
                    let mut lines = BufReader::new(&to).lines().map_while(|r| r.ok());
                    let Some(first) = lines.next() else { return };
                    let path = first.split_whitespace().nth(1).unwrap();
                    lines.take_while(|s| !s.is_empty()).for_each(drop);
                    log.lock().unwrap().push(first.clone());
                    let (code, body) = if path.starts_with("/broken") { (503, "Down".into()) } else { (200, app(path)) };
                    let _ = write!(
                        to,
                        "HTTP/1.1 {code} Test\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                });
            }
        }
    });
    (url, log)
}
fn report(h: &Home, url: &str) -> Value {
    let got = h.command(&["ws", "qa.check", &json!({"url":url}).to_string()]).output().unwrap();
    assert!(got.status.success(), "{}", String::from_utf8_lossy(&got.stderr));
    serde_json::from_slice(&got.stdout).unwrap()
}
fn findings(r: &Value) -> Vec<&Value> {
    r["paths"].as_array().unwrap().iter().flat_map(|p| p["findings"].as_array().unwrap()).collect()
}
#[test]
fn try_it() {
    let h = Home::new(json!({}));
    let (url, log) = site(|_| {
        r#"<h1>Drafts</h1>
        <input aria-label="Title" id="title" onblur="this.value=''">
        <select id="sort"><option>Name</option></select>
        <button id="empty">View</button>
        <button tabindex="-1" id="search" onclick="fetch('/broken')">Search</button>
        <div id="wide" style="width:590px">Table</div>
        <script>console.error('not ready');throw Error('missing list')</script>"#
            .into()
    });
    let r = report(&h, &url);
    assert!(log.lock().unwrap().iter().all(|l| l.starts_with("GET ")));
    let spec = r["spec"].as_str().unwrap();
    has!(spec, "routeWebSocket", "maxRedirects:0", "toHaveAccessibleName", "#title", "River", "#empty");
    assert!(!spec.contains("missing list"));
    let problems = findings(&r);
    let mut kinds: Vec<_> = problems.iter().map(|p| p["kind"].as_str().unwrap()).collect();
    kinds.sort();
    assert_eq!(kinds, ["button", "console", "exception", "input", "keyboard", "layout", "name", "request"]);
    for p in problems {
        let file = h.dir.join("blobs").join(p["picture"].as_str().unwrap());
        assert!(std::fs::read(file).unwrap().starts_with(&[255, 216]));
    }
}

#[test]
fn no_posts_sockets_or_other_addresses() {
    let h = Home::new(json!({}));
    let other = h.url.clone();
    let (url, log) = site(move |_| {
        format!(
            r#"<h1>Preview</h1>
        <button onclick="fetch('/save',{{method:'POST'}}).catch(() => console.error('Cannot save'))">Refresh</button>
        <iframe src="{other}/frame"></iframe>
        <img src="{other}/image">
        <script>
        fetch('{other}/cross')
        new WebSocket(location.origin.replace('http:', 'ws:')+'/ws')
        navigator.sendBeacon('/beacon','x')
        setTimeout(() => fetch('/later',{{method:'PUT'}}),30)
        window.open('{other}/popup')
        </script>"#
        )
    });
    let r = report(&h, &url);
    assert!(findings(&r).is_empty(), "{r}");
    assert!(r["paths"][0]["blocked"].as_u64().unwrap() >= 3, "{r}");
    assert!(log.lock().unwrap().iter().all(|l| l == "GET / HTTP/1.1"), "{log:?}");
    assert_eq!(h.seen(""), 0);
    for value in [json!({"url":"file:///etc/hosts"}), json!({"url":url,"pages":9}), json!({"url":format!("{url}/?a=b")})] {
        assert!(!h.command(&["ws", "qa.check", &value.to_string()]).output().unwrap().status.success());
    }
}

/// A GET can order, cancel or tell somebody. So on an address that isn't his own machine nothing is pressed or typed without his yes.
#[test]
fn on_a_site_that_is_not_on_his_machine_it_only_looks() {
    let h = Home::new(json!({}));
    let (url, log) = site(|_| {
        r#"<h1>Shop</h1><button onclick="fetch('/order')">View</button><button onfocus="fetch('/focus')">Next</button>
        <input aria-label="Name" oninput="fetch('/typed')" onblur="fetch('/left')"><div style="width:700px">Wide</div>
        <script>onkeydown=()=>fetch('/key');onclick=()=>fetch('/click')</script>"#
            .into()
    });
    let far = url.replace("127.0.0.1", "shop.localhost");
    let ask = |arg: Value| h.command(&["ws", "qa.check", &arg.to_string()]).output().unwrap();
    let only_looked = || log.lock().unwrap().iter().all(|l| l == "GET / HTTP/1.1");
    let r = report(&h, &far);
    assert!(only_looked(), "{log:?}");
    assert_eq!(r["looked"], true);
    assert!(findings(&r).iter().any(|p| p["kind"] == "layout"), "what can be seen is still found: {r}");
    // His own machine at the start of a name, or before an @, doesn't make it that. A yes for another site isn't one for this.
    for url in [far.replace("shop.", "127.0.0.1."), far.replace("http://", "http://localhost@")] {
        ask(json!({"url":url}));
    }
    for press in [&url, "https://shop.localhost", ""] {
        assert!(!ask(json!({"url":far,"press":press})).status.success(), "{press}");
    }
    h.cli("", &["check", &far]);
    assert!(only_looked(), "{log:?}");
    // A tunnel: the address is his, the server isn't.
    let ssh = h.dir.join("ssh");
    std::os::unix::fs::symlink("/usr/bin/python3", &ssh).unwrap();
    std::fs::write(h.dir.join("index.html"), "<button onclick=\"fetch('/order')\">View</button>").unwrap();
    let mut tunnel = std::process::Command::new(&ssh);
    let tunnel = tunnel.args(["-u", "-m", "http.server", "0", "--bind", "127.0.0.1", "-d"]).arg(&h.dir);
    let mut tunnel = tunnel.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
    let said = BufReader::new(tunnel.stdout.take().unwrap()).lines().next().unwrap().unwrap();
    let port = said.split_once(" port ").unwrap().1.split_whitespace().next().unwrap().to_string();
    let r = report(&h, &format!("http://127.0.0.1:{port}"));
    let _ = (tunnel.kill(), tunnel.wait());
    assert_eq!((&r["looked"], &r["paths"][1]["steps"]), (&json!(true), &json!([])), "{r}");
    assert!(ask(json!({"url":far,"press":far})).status.success());
    assert!(log.lock().unwrap().iter().any(|l| l.contains("/order")), "with his yes it tries them");
}

#[test]
fn cli_with_a_port() {
    let h = Home::new(json!({}));
    let (url, _) = site(|_| "<button id='try'>Try</button>".into());
    let run = h.command(&["check", &url.replace("http://127.0.0.1", "localhost")]).output().unwrap();
    assert!(!run.status.success());
    has!(String::from_utf8_lossy(&run.stdout), "Nothing happens", "#try", "blobs/");
    let file = h.command(&["check", &url, "--playwright"]).output().unwrap();
    assert!(file.status.success());
    has!(String::from_utf8_lossy(&file.stdout), "@playwright/test", "[\"click\",\"#try\"", "r.method() !== 'GET'");
}

#[test]
fn clean_start_and_a_transient_error() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let h = Home::new(json!({}));
    let visits = AtomicUsize::new(0);
    let (url, log) = site(move |_| {
        let first = visits.fetch_add(1, Ordering::Relaxed) == 0;
        format!(
            r#"<button onclick="this.textContent='Added'">Add</button>
            <script>
            if(!localStorage.visited) console.error('fresh')
            localStorage.visited='yes'
            if({first}) console.error('only once')
            </script>"#
        )
    });
    let r = report(&h, &url);
    assert_eq!(log.lock().unwrap().len(), 4);
    let repeated = findings(&r);
    assert_eq!(repeated.len(), 1, "{r}");
    assert_eq!(repeated[0]["what"], "Console error: fresh");
}

// First scored blind, now a regression test. Score each planted fault at most once;
// extra reports (including duplicates) count against the result.
#[test]
fn ten_apps() {
    let apps = [
        (
            "notes",
            r#"<label>Topic<textarea id="topic" onchange="this.value=''"></textarea></label>
        <button id="shelf">Archive</button><input id="tag" type="checkbox">
        <script>fetch('/broken/tags')</script>"#,
            ["input:#topic", "button:#shelf", "name:#tag", "request:/broken/tags"],
        ),
        (
            "agenda",
            r#"<table id="week" style="min-width:52rem"><tr><td>Wed</td></tr></table>
        <div id="agenda" role="button" onclick="this.textContent='Month'">Day</div>
        <button onclick="throw new Error('Bad timezone')">Tomorrow</button>
        <button id="back" onclick="return">Previous</button>"#,
            ["layout:#week", "keyboard:#agenda", "exception:Bad timezone", "button:#back"],
        ),
        (
            "library",
            r#"<input id="book" type="search" aria-label="Book" oninput="this.value=''">
        <button id="author" onclick="console.error('No author')">Author</button>
        <a id="catalog" href="/catalog" tabindex="-1">Full catalog</a>
        <div id="heading" style="white-space:nowrap;font-size:26px">Browse the collection by publication date and edition</div>"#,
            ["input:#book", "console:No author", "keyboard:#catalog", "layout:#heading"],
        ),
        (
            "weather",
            r#"<button onclick="fetch('/broken/wind')">Wind</button>
        <button id="storm"><span>Storm alerts</span></button>
        <button id="temp"><svg width="30" height="20"></svg></button>
        <script>Promise.reject(new Error('Forecast missing'))</script>"#,
            ["request:/broken/wind", "button:#storm", "name:#temp", "exception:Forecast missing"],
        ),
        (
            "chat",
            r#"<button onclick="document.querySelector('section').hidden=false">New room</button>
        <section hidden><button id="invite">Invite</button>
        <label>Room<input id="room" onblur="this.value=''"></label></section>
        <script>console.error('History is unavailable')</script><button id="emoji" disabled>Faces</button>
        <span role="button" id="attach" onclick="this.hidden=true">Attach</span>"#,
            ["button:#invite", "input:#room", "console:History is unavailable", "keyboard:#attach"],
        ),
        (
            "gallery",
            r#"<img alt="Landscape" src="/broken/art"><aside style="width:630px" id="slides">Slides</aside>
        <a id="zoom" href="/zoom"><img alt=""></a>
        <button type="button" id="shuffle">Shuffle</button>
        <button onclick="this.classList.toggle('dark')">Contrast</button>"#,
            ["request:/broken/art", "layout:#slides", "name:#zoom", "button:#shuffle"],
        ),
        (
            "profile",
            r#"<form><fieldset><legend>Details</legend><label>Email<input id="mail" type="email" onblur="this.form.reset()"></label>
        <select id="lang"><option>EN</option></select>
        <label>City<input tabindex="-1" id="city"></label><button>Apply</button></fieldset></form>
        <script>console.error('Could not restore theme')</script>"#,
            ["input:#mail", "name:#lang", "keyboard:#city", "console:Could not restore theme"],
        ),
        (
            "timer",
            r#"<button onclick="startClock()">Start</button>
        <input type="button" value="Pause" id="pause">
        <label>Alarm<input type="checkbox" id="alarm" tabindex="-1"></label>
        <style>@media(max-width:450px){#time {width:105vw}}</style><output id="time" style="display:block">00:00</output>"#,
            ["exception:startClock", "button:#pause", "keyboard:#alarm", "layout:#time"],
        ),
        (
            "board",
            r#"<button onclick="document.body.dataset.changed='yes'">Filter</button>
        <button id="old" onclick="this.focus()">Expand board</button>
        <button onclick="fetch('/broken/board')">Refresh</button>
        <textarea id="draft"></textarea><div id="card" style="width:620px">Projects</div>"#,
            ["button:#old", "request:/broken/board", "name:#draft", "layout:#card"],
        ),
        (
            "budget",
            r#"<label>Memo<input id="memo" onblur="this.value=''"></label>
        <button onclick="console.error('Invalid currency')">Convert</button>
        <button id="total" onclick="throw new TypeError('no rows')">Total</button>
        <label>Limit<input id="limit" type="number" onblur="this.value=''"></label>"#,
            ["input:#memo", "console:Invalid currency", "exception:no rows", "input:#limit"],
        ),
    ];
    let h = Home::new(json!({}));
    let (url, _) =
        site(move |path| format!("<!doctype html><h1>{}</h1>{}", &path[1..], apps.iter().find(|a| a.0 == &path[1..]).unwrap().1));
    let (mut missed, mut wrong) = (0, 0);
    for (name, _, expected) in apps {
        let r = report(&h, &format!("{url}/{name}"));
        let mut want = expected.to_vec();
        for p in findings(&r) {
            let hit = want.iter().position(|v| {
                let (kind, marker) = v.split_once(':').unwrap();
                p["kind"] == kind && (p["where"] == marker || p["what"].as_str().unwrap().contains(marker))
            });
            if let Some(i) = hit {
                want.remove(i);
            } else {
                eprintln!("{name}: extra {p}");
                wrong += 1;
            }
        }
        missed += want.len();
        if !want.is_empty() {
            eprintln!("{name}: missed {want:?}")
        }
    }
    println!("40 planted: {} found, {missed} missed, {wrong} wrong", 40 - missed);
    assert_eq!(wrong, 0);
    assert!(missed <= 5);
}
