mod common;
use common::Home;
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

#[test]
fn progress_does_not_wait_for_the_first_url() {
    let h = Home::new(json!({}));
    let mut m = h.mcp();
    let slow = TcpListener::bind("127.0.0.1:0").unwrap();
    let first = format!("http://{}/first", slow.local_addr().unwrap());
    let (go, wait) = mpsc::channel();
    let server = thread::spawn(move || {
        let (mut s, _) = slow.accept().unwrap();
        BufReader::new(&s).lines().map_while(Result::ok).take_while(|s| !s.is_empty()).for_each(drop);
        wait.recv_timeout(Duration::from_secs(10)).unwrap();
        let text = "<p>First address</p>".repeat(20);
        write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\r\n{text}", text.len()).unwrap();
    });
    let id = m.send(
        "tools/call",
        json!({"name":"read","arguments":{"urls":[first,format!("{}/long", h.url)]},"_meta":{"progressToken":"pages"}}),
    );
    let next = m.next();
    assert_eq!(next["method"], "notifications/progress");
    assert_eq!(next["params"]["progressToken"], "pages");
    assert_eq!(next["params"]["progress"], 1);
    assert!(next["params"]["message"].as_str().unwrap().contains("Paragraph 5"));
    go.send(()).unwrap();
    assert_eq!(m.next()["params"]["progress"], 2);
    let reply = m.next();
    assert_eq!(reply["id"], id);
    let text = reply["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.find("First address").unwrap() < text.find("Paragraph 5").unwrap());
    server.join().unwrap();
}

#[test]
fn two_hundred_pages_once_each_and_no_partial_work_above_the_limit() {
    let h = Home::new(json!({}));
    let mut cmd = h.command(&["read", "--max", "30"]);
    for _ in 0..200 {
        cmd.arg(format!("{}/long", h.url));
    }
    let out = cmd.output().unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8(out.stdout).unwrap().matches("Paragraph 0").count(), 200);
    let hits = h.seen("GET /long");
    assert!(!cmd.arg(format!("{}/long", h.url)).output().unwrap().status.success());
    assert_eq!(h.seen("GET /long"), hits);
}

// One connection per request, so a cache hit cannot be confused with connection reuse.
fn site(reply: impl Fn(&str, usize) -> (u16, String, String) + Send + 'static) -> String {
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", socket.local_addr().unwrap());
    thread::spawn(move || {
        for (n, mut s) in socket.incoming().flatten().enumerate() {
            let req = BufReader::new(&s).lines().map_while(Result::ok).take_while(|s| !s.is_empty()).collect::<Vec<_>>().join("\n");
            let (code, extra, body) = reply(&req, n + 1);
            let _ = write!(
                s,
                "HTTP/1.1 {code} X\r\nContent-Type: text/html\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    address
}

#[test]
fn only_the_same_thread_can_reuse_a_fresh_page() {
    let h = Home::new(json!({}));
    let addr = site(|req, n| {
        let header = match req.split_whitespace().nth(1).unwrap() {
            "/age" => "Cache-Control: max-age=30\r\nAge: 31",
            "/date" => "Cache-Control: max-age=30\r\nDate: Sun, 06 Nov 1994 08:49:37 GMT",
            "/expired" => "Expires: Sun, 06 Nov 1994 08:49:37 GMT",
            "/cookie" => "Cache-Control: max-age=300\r\nSet-Cookie: v=example",
            "/vary" => "Cache-Control: max-age=300\r\nVary: *",
            "/bad" => "Cache-Control: max-age=300, max-age=0",
            "/private" => "Cache-Control: private, max-age=300",
            "/recheck" => "Cache-Control: max-age=300, no-cache",
            "/forget" => "Cache-Control: max-age=300\r\nCache-Control: No-Store",
            _ => "Cache-Control: public, MAX-AGE=30",
        };
        (200, format!("{header}\r\n"), format!("<h1>Edition {n} 🐢</h1><p>More 🐢 details {n}</p>"))
    });
    let url = format!("{addr}/yes");
    let one = h.cli("a", &["read", &url]);
    assert!(one.contains("Edition 1"));
    assert_eq!(h.cli("a", &["read", &url]), one);
    assert!(h.cli("b", &["read", &url]).contains("Edition 2"));
    assert!(h.cli("a", &["read", &url, "--selector", "p"]).contains("details 3"));
    assert!(h.cli("a", &["read", &url, "--offset", "13"]).contains("More 🐢 details 1"));
    for path in ["age", "date", "expired", "cookie", "vary", "bad", "private", "recheck", "forget"] {
        let url = format!("{addr}/{path}");
        let first = h.cli("a", &["read", &url]);
        assert_ne!(first, h.cli("a", &["read", &url]), "{path}");
        let next = h.cli("a", &["read", &url, "--offset", "1"]);
        assert!(!first.contains(next.split("\n\n").last().unwrap()), "{path}");
    }
}

#[test]
fn html_is_read_locally_and_links_use_the_final_base() {
    let h = Home::new(json!({"blood":"/missing","chrome":"/missing"}));
    let addr = site(|req, _| {
        if req.starts_with("GET / ") {
            (302, "Location: /books/index\r\n".into(), "".into())
        } else {
            (
                200,
                String::new(),
                r#"<title>Tom &amp; Li</title><base href="more/"><nav>Other</nav>
        <main><h1>News</h1><p>See <a href="list">these</a> now.</p><div hidden>trap</div><span style="display: none">trap</span>
        <template>trap</template><script type="application/ld+json">{"note":"trap"}</script>
        <pre>  two
  lines</pre></main><footer>After</footer>"#
                    .into(),
            )
        }
    });
    let got = h.cli("a", &["read", &addr, "--main"]);
    for want in ["# Tom & Li", "# News", "  two\n  lines", &format!("See [these]({addr}/books/more/list) now.")] {
        assert!(got.contains(want), "{got}");
    }
    for skip in ["Other", "After", "trap"] {
        assert!(!got.contains(skip), "{got}")
    }
    assert!(h.cli("a", &["read", &addr, "--selector", "p"]).contains("See [these]"));
}

#[test]
fn checks_each_hop_and_honours_retry_after() {
    let h = Home::new(json!({}));
    let blocked = h.url.clone();
    let addr = site(move |req, _| match req.split_whitespace().nth(1).unwrap() {
        "/blocked" => (302, format!("Location: {blocked}/edition\r\n"), "".into()),
        "/file" => (302, "Location: file:///not-a-web-page\r\n".into(), "".into()),
        "/captcha" => (
            200,
            "".into(),
            "<title>Just a moment</title><p>Verify you are human</p><script>document.body.innerHTML='not allowed'</script>".into(),
        ),
        _ => (429, "Retry-After: 60\r\n".into(), "Slow down.".into()),
    });
    h.cli("a", &["ws", "site.block", &json!({"origin":h.url}).to_string()]);
    let get = |route: &str| h.cli("a", &["read", &format!("{addr}/{route}")]);
    assert!(get("blocked").contains("blocked"));
    assert_eq!(h.seen("GET /edition"), 0);
    assert!(get("file").contains("http and https"));
    assert!(!get("captcha").contains("not allowed"));
    assert!(get("busy").contains("status 429"));
    assert!(get("later").contains("asked us to wait"));
    assert_eq!(h.status()["engines"], json!([]));
}

#[test]
fn a_script_shell_waits_for_text_and_cannot_post() {
    let h = Home::new(json!({}));
    let dest = h.url.clone();
    let addr = site(move |_, _| {
        (
            200,
            String::new(),
            format!(
                r#"<nav>{}</nav><main id="root">Loading…</main>
        <script>fetch('{dest}/write',{{method:'POST',body:'x'}}).catch(()=>{{}}).finally(()=>
            setTimeout(()=>document.querySelector('main').textContent='Now ready',650))</script>"#,
                "More links ".repeat(40)
            ),
        )
    });
    let got = h.cli("a", &["read", &addr, "--selector", "main"]);
    assert!(got.contains("Now ready") && got.contains("read with Chrome"), "{got}");
    assert_eq!(h.seen("POST"), 0);
}

#[test]
fn an_inline_timer_can_finish_without_network_access() {
    let h = Home::new(json!({}));
    let dest = h.url.clone();
    let addr = site(move |_, _| {
        (
            200,
            String::new(),
            format!(
                r#"<title>Update</title><body><script>
        try {{navigator.sendBeacon('{dest}/sent','data')}} catch {{}}
        setTimeout(()=>document.body.innerHTML='<h1>Latest news</h1><a href="/page">Full report</a>',150)
        </script>"#
            ),
        )
    });
    let got = h.cli("a", &["read", &format!("{addr}/news")]);
    assert!(got.contains("Latest news") && got.contains(&format!("[Full report]({addr}/page)")), "{got}");
    assert_eq!(h.seen("POST"), 0);
}

#[test]
fn live_status_can_take_more_than_one_update() {
    let h = Home::new(json!({}));
    let addr = site(|req, _| {
        let body = if req.starts_with("GET /change.js ") {
            "setTimeout(()=>{document.querySelector('main').innerText='Processing';setTimeout(()=>document.querySelector('main').innerText='Result is 17',520)},80)"
        } else {
            "<main aria-live='polite'>Queued</main><script src='/change.js'></script>"
        };
        (200, String::new(), body.into())
    });
    let got = h.cli("a", &["read", &addr]);
    assert!(got.contains("Result is 17"), "{got}");
}

#[test]
fn a_placeholder_in_the_middle_of_other_text_is_not_a_result() {
    let h = Home::new(json!({}));
    let addr = site(|req, _| {
        let body = if req.starts_with("GET /total ") {
            "264"
        } else {
            r#"<main><h1>Reservoir</h1>Remaining: <span>Loading…</span> litres today</main>
               <script>setTimeout(async () => {
                   const result=await fetch('/total');
                   document.querySelector('span').textContent=await result.text()
               },700)</script>"#
        };
        (200, String::new(), body.into())
    });
    let got = h.cli("a", &["read", &addr]);
    assert!(got.contains("Remaining: 264 litres today"), "{got}");
}

#[test]
fn untitled_reads_give_the_address_once() {
    let h = Home::new(json!({}));
    let url = format!("{}/long", h.url);
    let text = h.cli("a", &["read", &url, "--max", "100"]);
    assert_eq!(text.matches(&url).count(), 1, "{text}");
    assert!(text.contains("Paragraph 1"));
}

#[test]
fn a_dead_site_suggests_checking_the_address() {
    let h = Home::new(json!({}));
    let closed = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", closed.local_addr().unwrap());
    drop(closed);
    let text = h.cli("a", &["read", &url]);
    assert!(text.contains("connect") && text.contains("address"), "{text}");
}

#[test]
fn a_binary_read_explains_how_to_get_the_file() {
    let h = Home::new(json!({}));
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/bill.pdf", server.local_addr().unwrap());
    thread::spawn(move || {
        let (mut s, _) = server.accept().unwrap();
        BufReader::new(&s).lines().map_while(Result::ok).take_while(|s| !s.is_empty()).for_each(drop);
        write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/pdf\r\nContent-Length: 5\r\n\r\n%PDF-").unwrap();
    });
    let text = h.cli("a", &["read", &url]);
    assert!(text.contains("application/pdf") && text.contains("download:true"), "{text}");
}

#[test]
fn retry_after_also_stops_a_second_get_in_a_browser() {
    let h = Home::new(json!({}));
    let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let calls = hits.clone();
    let addr = site(move |_, _| {
        calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        (200, "Retry-After: 120\r\n".into(), "<p>Loading</p>".into())
    });
    let text = h.cli("a", &["read", &addr]);
    assert_eq!(hits.load(std::sync::atomic::Ordering::Relaxed), 1);
    assert!(text.contains("asked us to wait"), "{text}");
}
