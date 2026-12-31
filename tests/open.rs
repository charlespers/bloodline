#[macro_use]
mod common;
use common::Home;
use serde_json::json;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::thread;

fn site() -> String {
    let site = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", site.local_addr().unwrap());
    thread::spawn(move || {
        for mut socket in site.incoming().flatten() {
            thread::spawn(move || {
                let Some(Ok(line)) = BufReader::new(&socket).lines().next() else { return };
                let (mime, body) = match line.split_whitespace().nth(1).unwrap_or("") {
                    "/photo" => ("text/html", "<button>Details</button><img src=/art>"),
                    "/inline" => ("text/html", "<h1>Old</h1><img src=/art onload=\"document.querySelector('h1').textContent='New'\">"),
                    "/handler" => {
                        ("text/html", "<p>Old</p><img src=/art><script>onload=()=>document.body.innerHTML='<button>New</button>'</script>")
                    }
                    "/removed" => (
                        "text/html",
                        "<img src=/art><p>Old</p><script>window.addEventListener('load',()=>document.body.innerText='New');document.currentScript.remove()</script>",
                    ),
                    "/data" => {
                        ("text/html", "<p>Results</p><script>fetch('/stock').then(r=>r.text()).then(s=>document.body.innerHTML=s)</script>")
                    }
                    "/xhr" => (
                        "text/html",
                        "<p>Results</p><script>let x=new XMLHttpRequest;x.open('GET','/stock');x.onload=()=>document.body.innerHTML=x.responseText;x.send()</script>",
                    ),
                    "/stock" => {
                        common::pause(250);
                        ("text/html", "<button>Available</button>")
                    }
                    "/busy" => (
                        "text/html",
                        "<main aria-busy=true>Results</main><script>setTimeout(()=>document.body.innerHTML='<button>Available</button>', 220)</script>",
                    ),
                    "/art" => {
                        common::pause(300);
                        ("image/svg+xml", "<svg xmlns='http://www.w3.org/2000/svg' width='123' height='80'/>")
                    }
                    _ => ("text/plain", ""),
                };
                let _ = write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            });
        }
    });
    url
}

#[test]
fn pictures_can_supply_the_answer_or_be_needed_by_a_later_run() {
    let h = Home::new(json!({}));
    let url = site();
    for engine in ["chrome", "blood"] {
        h.cli(engine, &["session", "--engine", engine]);
        for path in ["inline", "handler", "removed"] {
            has!(h.run(engine, &format!("await open('{url}/{path}'); return snap({{full:true}})")), "New");
        }
        has!(h.run(engine, &format!("await open('{url}/photo'); return snap()")), "Details");
        has!(h.run(engine, "await page.screenshot(); return page.evaluate('document.images[0].naturalWidth')"), "123");
        has!(
            h.run(
                engine,
                &format!("await open('{url}/photo',{{waitUntil:'load'}}); return page.evaluate('document.images[0].naturalWidth')")
            ),
            "123"
        );
    }
}

#[test]
fn first_outline_includes_late_results() {
    let h = Home::new(json!({}));
    let url = site();
    for engine in ["chrome", "blood"] {
        h.cli(engine, &["session", "--engine", engine]);
        for path in ["busy", "data", "xhr"] {
            let got = h.run(engine, &format!("await open('{url}/{path}'); return snap({{full:true}})"));
            assert!(got.contains("Available"), "{engine} {path}: {got}");
        }
        has!(h.run(engine, "await open('SITE/late'); return snap()"), "Go");
    }
}
