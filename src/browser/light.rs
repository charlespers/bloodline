//! Lightpanda has one context per connection. Never lend it to another thread.
use super::{Browser, Message};
use crate::paths::{self, Result, TempDir};
use crate::workspace::parts::asks;
use serde_json::{Value, json};
use std::io;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::thread;
use std::time::{Duration, Instant};
use tungstenite::{WebSocket, protocol::Role};

pub const NAME: &str = "lightpanda";
pub const PUBLIC: &str = "Lightpanda only reads public pages. Use a Chrome session for sign-ins or actions.";

#[derive(Default)]
pub struct Light(Mutex<Vec<Weak<Browser>>>);
impl Light {
    pub fn open(&self) -> Result<Arc<Browser>> {
        if asks::paused() {
            return Err("Agents are paused.".into());
        }
        let mut cmd = Command::new(paths::which(NAME).ok_or("Lightpanda was not found on PATH.")?);
        let dir = TempDir::new()?;
        let socket = dir.0.join("cdp");
        cmd.env("LIGHTPANDA_DISABLE_TELEMETRY", "true")
            .args(["serve", "--unix-socket"])
            .arg(&socket)
            .args(["--block-cidrs", "0.0.0.0/0", "--block-cidrs", "::/0"])
            .args(["--ws-max-concurrent", "0", "--block-urls", "ws://*", "--block-urls", "wss://*", "--block-urls", "file:*"])
            .args(["--watchdog-ms", "12000", "--cdp-max-message-size", "16777216", "--http-max-response-size", "16777216"]);
        let (out, queue) = mpsc::channel::<String>();
        let (started, start) = mpsc::channel();
        thread::spawn(move || {
            let mut start_child = || -> Result<_> {
                let mut child = Browser::spawn(&mut cmd)?;
                match connect(&mut child, &socket) {
                    Ok((read, write)) => Ok((child, read, write)),
                    Err(e) => {
                        let _ = child.kill();
                        let _ = child.wait();
                        Err(format!("Lightpanda needs CDP over a private Unix socket: {e}"))
                    }
                }
            };
            let (child, read, mut write) = match start_child() {
                Ok(v) => v,
                Err(e) => return drop(started.send(Err(e))),
            };
            drop(dir); // no more connections
            let _ = started.send(Ok((child, read)));
            for mut message in queue {
                message.pop(); // pipe terminator
                if write.send(message.into()).is_err() {
                    let _ = write.get_mut().shutdown(std::net::Shutdown::Both);
                    break;
                }
            }
        });
        let (child, mut read) = start.recv().map_err(|_| "Lightpanda did not start.")??;
        let browser = Browser::connected(child, out, false, None);
        let reader = browser.clone();
        thread::spawn(move || {
            let slots = Arc::new(());
            while let Ok(message) = read.read() {
                if let Ok(text) = message.to_text()
                    && let Ok(cdp) = serde_json::from_str::<Message>(text)
                {
                    if cdp.method.as_deref() == Some("Fetch.requestPaused") {
                        request(&reader, &slots, cdp);
                    } else {
                        reader.take(cdp)
                    }
                }
            }
            reader.disconnected();
        });
        browser.call(None, "Browser.getVersion", json!({}), Duration::from_secs(15)).inspect_err(|_| browser.stop())?;
        let mut list = self.0.lock().unwrap();
        if asks::paused() {
            browser.stop();
            return Err("Agents are paused.".into());
        }
        list.retain(|b| b.strong_count() > 0);
        list.push(Arc::downgrade(&browser));
        Ok(browser)
    }
    pub fn running(&self) -> bool {
        self.0.lock().unwrap().iter().filter_map(Weak::upgrade).any(|b| b.alive())
    }
    pub fn stop(&self, unused: bool) {
        for b in self.0.lock().unwrap().iter().filter_map(Weak::upgrade) {
            if !unused || Arc::strong_count(&b) <= 2 {
                b.stop();
            }
        }
    }
}

type Socket = WebSocket<UnixStream>;
fn connect(child: &mut Child, path: &std::path::Path) -> io::Result<(Socket, Socket)> {
    let end = Instant::now() + Duration::from_secs(3);
    let stream = loop {
        match UnixStream::connect(path) {
            Ok(stream) => break stream,
            Err(e) if Instant::now() >= end || child.try_wait()?.is_some() => return Err(e),
            Err(_) => thread::sleep(Duration::from_millis(5)),
        }
    };
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;
    let (read, _) = tungstenite::client("ws://localhost/", stream).map_err(|e| io::Error::other(e.to_string()))?;
    read.get_ref().set_read_timeout(None)?;
    let write = WebSocket::from_raw_socket(read.get_ref().try_clone()?, Role::Client, None);
    Ok((read, write))
}

// Lightpanda 1.0.11 announces a popup only AFTER it can send. Deny the browser
// every address. Supply only intercepted GETs, without cookies, request headers
// or automatic redirects. Unseen requests (including popups) cannot get out.
fn request(b: &Arc<Browser>, slots: &Arc<()>, cdp: Message<'_>) {
    let Some(s) = cdp.session.as_deref() else { return };
    let p: Value = serde_json::from_str(cdp.params.map_or("{}", |p| p.get())).unwrap_or_default();
    let method = p["request"]["method"].as_str().unwrap_or_default();
    let id = p["requestId"].clone();
    let url = p["request"]["url"].as_str().and_then(|u| url::Url::parse(u).ok());
    if method == "GET"
        && Arc::strong_count(slots) <= 8
        && let Some(url) = url
        && matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none()
        && !asks::paused()
        && !asks::blocked(url.as_str())
        && (p["resourceType"] != "Document" || b.sources.lock().unwrap().get(s).is_none_or(|u| u == url.as_str()))
    {
        let (s, b, slot) = (s.to_owned(), Arc::downgrade(b), slots.clone());
        thread::spawn(move || {
            let response = get(url.as_str(), || b.upgrade().is_none_or(|b| !b.alive()));
            if let Some(b) = b.upgrade() {
                if let Some(mut response) = response {
                    response["requestId"] = id;
                    b.tell(Some(&s), "Fetch.fulfillRequest", response);
                } else {
                    b.tell(Some(&s), "Fetch.failRequest", json!({"requestId":id,"errorReason":"Failed"}));
                }
            }
            drop(slot);
        });
    } else {
        let mut refused = b.refused.lock().unwrap();
        refused.entry(s.to_owned()).or_insert_with(|| super::Refused { method: method.into(), count: 0, lists: vec![] }).count += 1;
        b.tell(Some(s), "Fetch.failRequest", json!({"requestId":id,"errorReason":"BlockedByClient"}));
    }
}

fn get(url: &str, over: impl Fn() -> bool + Sync) -> Option<Value> {
    let out = paths::output(
        Command::new("curl").args(["-q", "-gsi", "--proto", "=http,https", "--http1.1", "--suppress-connect-headers"]).args([
            "--max-time",
            "10",
            "--max-filesize",
            "8388608",
            "-A",
            "Lightpanda (bloodline)",
            "--",
            url,
        ]),
        over,
    )
    .ok()?;
    if !out.status.success() {
        return None;
    }
    let mut headers = [httparse::EMPTY_HEADER; 128];
    let mut r = httparse::Response::new(&mut headers);
    let httparse::Status::Complete(at) = r.parse(&out.stdout).ok()? else { return None };
    let headers: Vec<_> = r
        .headers
        .iter()
        .filter(|h| !matches!(h.name.to_ascii_lowercase().as_str(), "transfer-encoding" | "connection" | "content-length"))
        .map(|h| json!({"name":h.name,"value":String::from_utf8_lossy(h.value)}))
        .collect();
    Some(json!({"responseCode":r.code?,"responseHeaders":headers,"body":crate::workspace::parts::blobs::encode(&out.stdout[at..])}))
}
