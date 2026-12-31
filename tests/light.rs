#[macro_use]
mod common;
use common::Home;
use serde_json::json;

fn installed() -> bool {
    std::env::split_paths(&std::env::var_os("PATH").unwrap()).any(|p| p.join("lightpanda").is_file())
}

#[test]
fn separate_public_pages() {
    let h = Home::new(json!({}));
    let choose = |name| h.cli(name, &["session", "--engine", "lightpanda"]);
    if !installed() {
        has!(choose("a"), "not found");
        return;
    }
    for name in ["a", "b"] {
        has!(choose(name), "Engine: lightpanda, read-only");
        has!(h.run(name, "await open('SITE'); return page.title()"), "Shop");
        has!(h.run(name, "return snap()"), "Name", "Send");
        assert!(h.run(name, "await page.click('#add'); return page.textContent('#count')").starts_with('1'));
        has!(h.run(name, "return page.evaluate(() => {const old=document.cookie;document.cookie='x=y';return old||'empty'})"), "empty");
    }
    has!(h.run("a", "return page.evaluate('document.cookie')"), "x=y");
    has!(h.cli("a", &["session", "--login", "not-real"]), "only reads public");
    has!(h.run("a", "await fillSecret('[name=w]','no')"), "only reads public");
    has!(h.cli("a", &["session", "stop"]), "saved");
    has!(h.run("a", "return page.title()"), "Shop");
    has!(h.run("b", "return page.title()"), "Shop");
}

#[test]
fn public_script_cannot_write() {
    if !installed() {
        return;
    }
    let h = Home::new(json!({}));
    has!(h.cli("a", &["session", "--engine", "lightpanda"]), "read-only");
    let result = h.run(
        "a",
        r#"await open('SITE'); return page.evaluate(async () => {
        try { const ws = new WebSocket(location.origin.replace('http:', 'ws:')+'/ws'); ws.onopen=()=>ws.send('write'); } catch {}
        try { navigator.sendBeacon('/beacon', 'write'); } catch {}
        try { await fetch('/buy', {method:'POST', body:'x'}); return 'sent'; }
        catch { await fetch('/check'); return 'blocked'; }
    })"#,
    );
    has!(result, "blocked");
    assert_eq!(h.seen("GET /check"), 1);
    let form = h.run(
        "a",
        r#"await page.evaluate(() => {
        let f=document.querySelector('form'); f.method='POST'; f.submit();
    }); await page.evaluate(() => fetch('/checked')); return 'done'"#,
    );
    has!(form, "done");
    // A second tab can send before CDP even reports that it exists.
    let popup = h.run(
        "a",
        r#"await open('SITE'); return page.evaluate(async () => {
        const popup = window.open("about:blank");
        if (!popup) return "no popup";
        try { await popup.fetch(location.origin+'/popup', {method:'POST'}); return 'sent'; }
        catch { return 'refused'; }
    })"#,
    );
    has!(popup, "refused");
    assert_eq!(h.seen("POST"), 0);
    assert_eq!(h.seen("GET /ws"), 0);
}

fn site(body: impl Fn(&str) -> String + Send + Sync + 'static) -> String {
    use std::io::{BufRead, BufReader, Write};
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", server.local_addr().unwrap());
    let body = std::sync::Arc::new(body);
    std::thread::spawn(move || {
        for mut s in server.incoming().flatten() {
            let body = body.clone();
            std::thread::spawn(move || {
                let headers = BufReader::new(&s).lines().map_while(Result::ok).take_while(|l| !l.is_empty()).collect::<Vec<_>>().join("\n");
                let html = body(&headers);
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
                    html.len()
                );
            });
        }
    });
    url
}

#[test]
fn read_can_use_lightpanda() {
    if !installed() {
        return;
    }
    let h = Home::new(json!({}));
    let url = site(|headers| {
        if headers.contains("Lightpanda") {
            "<title>Daily</title><article><button>More</button><script>document.write('Latest story. '.repeat(30))</script></article>"
                .into()
        } else {
            "<title>Daily</title>Loading".into()
        }
    });
    has!(h.cli("a", &["read", &url]), "Daily", "Latest story", "Lightpanda");
    has!(h.run("fresh", &format!("await open('{url}'); return page.textContent('article')")), "Latest story");
    has!(h.cli("fresh", &["session"]), "Engine: lightpanda");
    assert!(!h.status()["engines"].to_string().contains("chrome"));
}

#[test]
fn learns_which_engine_a_site_needs_and_checks_again() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::Relaxed},
    };
    let h = Home::new(json!({}));
    let hits = Arc::new(AtomicUsize::new(0));
    let calls = hits.clone();
    // Plain HTTP never looks like a browser, so the real control stays hidden until Chrome renders it.
    let site = site(move |headers| {
        if headers.starts_with("GET /?") {
            calls.fetch_add(1, Relaxed);
        }
        let control =
            if headers.contains("HeadlessChrome") { "<button>Ready to use</button>" } else { "<button hidden>Not ready</button>" };
        format!("<title>Forms</title><article>{}{control}<script>void 0</script></article>", "Forms and details. ".repeat(20))
    });
    let url = format!("{site}/?q=private");
    let read = || h.cli("a", &["read", &url]);
    has!(read(), "Ready to use");
    let evidence = h.status()["reads"]["sites"][0].clone();
    assert_eq!(evidence["site"], site, "{evidence}");
    assert_eq!(evidence["engine"], "chrome");
    has!(evidence["why"], "page script");
    h.cli("a", &["stop"]);
    hits.store(0, Relaxed);
    has!(read(), "Ready to use", "worked here before");
    // One cheap plain GET, then the remembered engine: never a second detection pass.
    assert_eq!(hits.load(Relaxed), 2);
    has!(h.run("fresh", &format!("await open('{url}'); return page.title()")), "Forms");
    has!(h.cli("fresh", &["session"]), "Engine: chrome");
    h.cli("pinned", &["session", "--engine", "blood"]);
    h.run("pinned", &format!("await open('{url}')"));
    has!(h.cli("pinned", &["session"]), "Engine: blood");
    let db = rusqlite::Connection::open(h.dir.join("workspace.db")).unwrap();
    db.execute("UPDATE page_engine SET checked=checked-86401", []).unwrap();
    hits.store(0, Relaxed);
    has!(read(), "Ready to use", "page script");
    assert_eq!(hits.load(Relaxed), 2);
    has!(h.cli("a", &["ws", "site.block", &json!({"origin":site}).to_string()]), "{}");
    assert_eq!(h.status()["reads"]["sites"], json!([]));
    has!(read(), "blocked");
    has!(h.cli("a", &["read", &url, "--offset", "1"]), "blocked");
}

#[test]
fn text_alone_is_not_a_working_app() {
    let h = Home::new(json!({}));
    let url = site(|headers| {
        let control = if headers.contains("HeadlessChrome") { "<button>Pay later</button>" } else { "<button hidden>Not ready</button>" };
        format!("<title>Invoices</title><article>{}{control}<script>void 0</script></article>", "Invoice details. ".repeat(20))
    });
    has!(h.cli("a", &["read", &url]), "Pay later", "page script");
    has!(h.cli("a", &["read", &url, "--selector", "button"]), "Pay later");
    // A bot check is refused outright, never rendered through to get past it.
    let refusal = site(|_| "<title>Verify you are human</title>Try again".into());
    has!(h.cli("a", &["read", &refusal]), "bot check");
    assert_eq!(h.status()["reads"]["sites"].as_array().unwrap().len(), 1);
}

/// Point BLOODLINE at either build. A fresh test home and the same Chrome-only application each time.
#[test]
#[ignore = "timing comparison"]
fn repeat_reads() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::Relaxed},
    };
    use std::time::Instant;
    let h = Home::new(json!({}));
    let hits = Arc::new(AtomicUsize::new(0));
    let calls = hits.clone();
    let url = site(move |headers| {
        if headers.starts_with("GET / ") {
            calls.fetch_add(1, Relaxed);
        }
        r#"<html><title>Results</title><p>Loading</p><script>if(typeof chrome!=="undefined")document.body.innerHTML="<button>Ready</button><p>"+ "Full article ".repeat(20)+"</p>"</script></html>"#.into()
    });
    let mut warm = Vec::new();
    for i in 0..11 {
        let start = Instant::now();
        has!(h.cli("bench", &["read", &url]), "Ready", "Full article");
        if i > 0 {
            warm.push(start.elapsed().as_secs_f64() * 1000.);
        }
    }
    warm.sort_by(f64::total_cmp);
    eprintln!("{} page requests; median repeat {:.1} ms", hits.load(Relaxed), (warm[4] + warm[5]) / 2.);
}

#[test]
fn forgetting_or_blocking_a_site_discards_continuations() {
    let h = Home::new(json!({}));
    let read = |offset: &str| h.cli("a", &["read", &format!("{}/edition", h.url), "--offset", offset]);
    has!(read("0"), "Edition 1");
    has!(read("1"), "Edition 1");
    has!(h.cli("", &["ws", "history.forget", r#"{"all":true}"#]), "forgotten");
    has!(read("1"), "Edition 2");
    for blocked in [true, false] {
        has!(h.cli("", &["ws", "site.block", &json!({"origin":h.url,"blocked":blocked}).to_string()]), "{}");
    }
    has!(read("1"), "Edition 3");
}

#[test]
fn unsupported_actions_point_to_chrome_before_asking_for_permission() {
    if !installed() {
        return;
    }
    let h = Home::new(json!({"ask":["sh","-c",r#"touch "$BLOODLINE_HOME/asked"; echo yes"#]}));
    has!(h.cli("a", &["session", "--engine", "lightpanda"]), "read-only");
    let file = h.run("a", "await open('SITE/links'); return approve('a','Download',{download:true})");
    has!(file, "session", "chrome");
    assert!(!h.dir.join("asked").exists());
    assert_eq!(h.seen("GET /slow"), 0);
    has!(h.run("a", "await open('SITE/frame'); return snap({frame:'iframe',selector:'h1'})"), "Chrome");
}
