use super::*;
use crate::workspace::hub::Line;
use std::io::{self, Read, Write};
use std::os::{
    fd::AsRawFd,
    unix::net::{UnixListener, UnixStream},
};
use std::sync::{
    Condvar, Mutex,
    atomic::{AtomicUsize, Ordering::Relaxed},
    mpsc::sync_channel,
};
use std::time::{Duration, Instant};
use std::{fs, thread};

static RUN: Mutex<Option<Arc<Line>>> = Mutex::new(None);
static SEQ: Mutex<String> = Mutex::new(String::new());
static WAKE: Condvar = Condvar::new();
fn changed() {
    *SEQ.lock().unwrap() = paths::random();
    WAKE.notify_all();
}
pub(super) fn wait(after: Option<&str>, until: i64) -> String {
    let timeout = Duration::from_secs((until - now() as i64).clamp(0, 55) as u64);
    WAKE.wait_timeout_while(SEQ.lock().unwrap(), timeout, |s| Some(s.as_str()) == after).unwrap().0.clone()
}

fn deadline(ws: &Workspace) -> Result<Option<i64>, Fault> {
    let db = ws.store.read();
    // Forget it, or a clock that is set back would let it in again. Nothing is good for longer than a day.
    db.execute("DELETE FROM secret_phone WHERE until NOT BETWEEN unixepoch()+1 AND unixepoch()+86400", [])?;
    Ok(db.query_row(
        "SELECT coalesce((SELECT until FROM secret_phone WHERE until>unixepoch()),
        CASE WHEN EXISTS(SELECT 1 FROM secret_hook) THEN 0 END)",
        [],
        |r| r.get(0),
    )?)
}
/// No socket, hold or watcher while off. An expiry and a revoke both go through here.
pub(super) fn sync(ws: &Arc<Workspace>) -> Result<(), Fault> {
    let mut run = RUN.lock().unwrap();
    let file = socket()?;
    let on = deadline(ws)?.is_some();
    if on && run.is_some() {
        return Ok(());
    }
    let _ = fs::remove_file(&file);
    if let Some(line) = run.take() {
        ws.hub.forget(&line);
        line.cut();
        changed();
    }
    if !on {
        return Ok(());
    }
    let err = |e: io::Error| Fault::new("failed", e.to_string());
    let (to, from) = UnixStream::pair().map_err(err)?;
    let listener = UnixListener::bind(file).map_err(err)?;
    let line = Line::new(to);
    ws.hub.watch(&line, vec!["asks".into(), "desk".into(), "reach".into(), "routines".into(), "tasks".into()]);
    *run = Some(line.clone());
    let hold = ws.hold("phone");
    let ws = ws.clone();
    changed();
    thread::spawn(move || {
        let _hold = hold;
        serve(&ws, listener, from);
        let mut run = RUN.lock().unwrap();
        if run.as_ref().is_some_and(|l| Arc::ptr_eq(l, &line)) {
            // A full Hub queue is a disconnect too. Watch again before reading the store.
            ws.hub.forget(&line);
            *run = None;
            drop(run);
            let _ = sync(&ws);
        }
    });
    Ok(())
}

static CLIENTS: AtomicUsize = AtomicUsize::new(0);
fn serve(ws: &Arc<Workspace>, listener: UnixListener, mut events: UnixStream) {
    let (wake, changes) = sync_channel(1);
    let watch = ws.clone();
    thread::spawn(move || push::watch(watch, changes));
    let input = |fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    let mut poll = [input(listener.as_raw_fd()), input(events.as_raw_fd())];
    while let Ok(Some(end)) = deadline(ws) {
        let ms = if end == 0 { -1 } else { ((end as f64 - now()) * 1000.).ceil().clamp(1., i32::MAX as f64) as i32 };
        // Both descriptors live throughout the call. Nothing wakes while idle, until the key expires.
        if unsafe { libc::poll(poll.as_mut_ptr(), 2, ms) } < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            break;
        }
        if poll[1].revents != 0 {
            if !matches!(events.read(&mut [0; 65536]), Ok(1..)) {
                break;
            }
            changed();
            let _ = wake.try_send(());
        }
        if poll[0].revents != 0
            && let Ok((mut link, _)) = listener.accept()
            && CLIENTS.load(Relaxed) < 24
        {
            let ws = ws.clone();
            CLIENTS.fetch_add(1, Relaxed);
            thread::spawn(move || {
                let _ = link.set_write_timeout(Some(Duration::from_secs(8)));
                if handle(&ws, &mut link).is_none() {
                    reply(&mut link, 403, "text/plain", "Not available.");
                }
                CLIENTS.fetch_sub(1, Relaxed);
            });
        }
    }
}

const PAGE: &str = include_str!("../../../../reach/index.html");
fn reply(link: &mut UnixStream, status: u16, kind: &str, body: &str) {
    static SCRIPT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let hash = SCRIPT.get_or_init(|| {
        let (_, script) = PAGE.split_once("<script>").unwrap();
        super::super::blobs::encode(&Sha256::digest(script.split_once("</script>").unwrap().0))
    });
    let _ = write!(
        link,
        "HTTP/1.1 {status} Reply\r\nConnection: close\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Length: {}\r\n\
        Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\n\
        Content-Security-Policy: default-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'; worker-src 'self'; script-src 'sha256-{hash}'; style-src 'unsafe-inline'; img-src blob:\r\n\r\n{body}",
        body.len()
    );
}
/// Exactly one request, with a known length. Bound time as well as space, including for a trickle of bytes.
fn handle(ws: &Arc<Workspace>, link: &mut UnixStream) -> Option<()> {
    let start = Instant::now();
    let timeout = |s: &UnixStream| s.set_read_timeout(Some(Duration::from_secs(8).checked_sub(start.elapsed())?)).ok();
    let mut data = [0; 16384];
    let mut have = 0;
    loop {
        timeout(link)?;
        let n = link.read(&mut data[have..]).ok()?;
        if n == 0 {
            return None;
        }
        have += n;
        if data[..have].windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    let mut fields = [httparse::EMPTY_HEADER; 48];
    let mut request = httparse::Request::new(&mut fields);
    let end = match request.parse(&data[..have]).ok()? {
        httparse::Status::Complete(n) => n,
        _ => return None,
    };
    let header = |name: &str| {
        let mut matches = request.headers.iter().filter(|h| h.name.eq_ignore_ascii_case(name));
        let v = std::str::from_utf8(matches.next()?.value).ok()?;
        matches.next().is_none().then_some(v)
    };
    let path = request.path?;
    if header("Host")? != "localhost" || request.headers.iter().any(|h| h.name.eq_ignore_ascii_case("transfer-encoding")) {
        return None;
    }
    let hook = path.starts_with("/hook/");
    let has = |name: &str| request.headers.iter().any(|h| h.name.eq_ignore_ascii_case(name));
    if has("Tailscale-Funnel-Request") {
        return None;
    }
    let local = hook && !has("X-Forwarded-Host") && !has("X-Forwarded-For") && !has("X-Forwarded-Proto");
    let (host, peer) = if local {
        ("", "")
    } else {
        let host = header("X-Forwarded-Host")?;
        let peer = header("X-Forwarded-For")?;
        if host.is_empty()
            || header("X-Forwarded-Proto")? != "https"
            || header("Tailscale-User-Login")?.is_empty()
            || peer.parse::<std::net::IpAddr>().is_err()
            || !hook
                && !ws.store.read().prepare("SELECT 1 FROM secret_phone WHERE host=? AND until>unixepoch()").ok()?.exists([host]).ok()?
        {
            return None;
        }
        (host, peer)
    };
    match request.method? {
        "GET" => match path {
            "/" => reply(link, 200, "text/html", PAGE),
            "/manifest" => reply(link, 200, "application/manifest+json", r#"{"name":"bloodline","start_url":"/","display":"standalone"}"#),
            "/worker.js" => reply(
                link,
                200,
                "text/javascript",
                PAGE.split_once("<script id=\"worker\" type=\"text/plain\">")?.1.split_once("</script>")?.0,
            ),
            _ => return None,
        },
        "POST" => {
            let max = if hook {
                if has("Origin") || has("Sec-Fetch-Site") || header("Content-Type")? != "text/plain" {
                    return None;
                }
                256 * 1024
            } else {
                if header("Origin")? != format!("https://{host}") || header("Content-Type")? != "application/json" {
                    return None;
                }
                65536
            };
            let size = header("Content-Length")?.parse::<usize>().ok()?;
            if size > max {
                reply(link, 413, "text/plain", "Too large.");
                return Some(());
            }
            if have - end > size {
                return None;
            }
            let mut body = vec![0; size];
            body[..have - end].copy_from_slice(&data[end..have]);
            let mut at = have - end;
            while at < size {
                timeout(link)?;
                let n = link.read(&mut body[at..]).ok()?;
                if n == 0 {
                    return None;
                }
                at += n
            }
            let (status, v) = if hook {
                hook::receive(
                    ws,
                    host,
                    path,
                    header("X-Bloodline-Time")?,
                    header("X-Bloodline-Nonce")?,
                    header("X-Bloodline-Signature")?,
                    &body,
                )?
            } else {
                match phone(ws, path, host, peer, header("X-Phone")?, serde_json::from_slice(&body).ok()?) {
                    Ok(v) => (200, v),
                    Err(e) => (if e.code == "unpaired" { 403 } else { 409 }, json!({"error":e.code,"message":e.message})),
                }
            };
            reply(link, status, "application/json", &v.to_string());
        }
        _ => return None,
    }
    Some(())
}
