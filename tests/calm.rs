//! What an agent sees of a page with a banner over it, in both of its browsers. Addresses here are local, so each test asks for quiet.
#[macro_use]
mod common;
use common::Home;
use serde_json::json;
use std::time::{SystemTime, UNIX_EPOCH};

const BANNER: &str = r##"<body style="overflow:hidden"><div id="b" style="position:fixed;left:0;right:0;bottom:0;background:#fff">We use cookies.
<button onclick="fetch('/accept',{method:'POST'})">Accept all</button><button onclick="fetch('/reject',{method:'POST'})">Reject all</button></div>
<main><h1>Tickets</h1><button onclick="document.title='opened'">Open</button><a href="#" id="s">Cookie settings</a></main>"##;

fn say(h: &Home, site: &str, what: &str) -> String {
    let at = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64();
    let arg = json!({"sites":{site:{"what":what,"at":at}}});
    h.cli("", &["ws", "calm.sync", &arg.to_string()])
}
/// The page as the server gives it, with nothing written into it by the test after it has loaded.
fn serve() -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use std::io::{BufRead, BufReader, Write};
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let (url, log) = (format!("http://{}", server.local_addr().unwrap()), std::sync::Arc::<std::sync::Mutex<Vec<String>>>::default());
    let sent = log.clone();
    std::thread::spawn(move || {
        for mut to in server.incoming().flatten() {
            let mut lines = BufReader::new(to.try_clone().unwrap()).lines().map_while(Result::ok);
            sent.lock().unwrap().push(lines.next().unwrap_or_default());
            lines.take_while(|l| !l.is_empty()).for_each(drop);
            let _ = write!(
                to,
                "HTTP/1.1 200 X\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{BANNER}",
                BANNER.len()
            );
        }
    });
    (url, log)
}
fn agent(engine: &str) {
    let h = Home::new(json!({}));
    let (url, log) = serve();
    let look = |thread: &str| {
        h.cli(thread, &["session", "--engine", engine]);
        h.run(thread, &format!("await open('{url}'); await page.waitForTimeout(900); return await snap()"))
    };
    // What he builds is shown as it is.
    has!(look("a"), "cookies", "Accept all", "Tickets");
    has!(say(&h, "127.0.0.1", "no"), "127.0.0.1");
    let quiet = look("b");
    has!(quiet, "Tickets", "Open");
    assert!(!quiet.contains("Accept all") && !quiet.contains("Reject all"), "{quiet}");
    // Even where he has the panel say no, an agent only hides: a press sends something.
    assert!(!log.lock().unwrap().iter().any(|l| l.starts_with("POST")), "{:?}", log.lock().unwrap());
    has!(h.run("b", "await page.getByRole('button',{name:'Open'}).click(); return await page.title()"), "opened");
    // Asked for, it comes back.
    has!(h.run("b", "await page.locator('#s').click(); await page.waitForTimeout(200); return await snap({full:true})"), "Accept all");
    say(&h, "127.0.0.1", "off");
    has!(look("c"), "Accept all");
}
#[test]
fn blood_uses_one_isolated_world_for_the_banner_and_the_page_check() {
    let h = Home::new(json!({}));
    has!(
        h.run(
            "a",
            "await open('SITE'); return [await page._world('typeof globalThis.calm'), await page.evaluate('typeof globalThis.calm')]"
        ),
        r#"["function","undefined"]"#
    );
}
#[test]
fn an_agent_in_blood_sees_the_page_and_presses_nothing() {
    agent("blood")
}
#[test]
fn an_agent_in_chrome_sees_the_page_and_presses_nothing() {
    agent("chrome")
}
#[test]
fn only_what_makes_sense_is_kept_and_the_last_word_holds() {
    let h = Home::new(json!({}));
    has!(say(&h, "news.example", "accept"), "hide, no, ads, off");
    has!(say(&h, "https://news.example", "off"), "Give sites");
    has!(say(&h, "news.example", "off"), "\"off\"");
    has!(h.cli("", &["ws", "calm.sync", r#"{"sites":{"news.example":{"what":"hide","at":5}}}"#]), "\"off\"");
    has!(h.cli("", &["ws", "calm.sync", r#"{"sites":{"news.example":{"what":"hide","at":9e99}}}"#]), "\"hide\"");
    has!(say(&h, "news.example", "off"), "\"off\"");
}
