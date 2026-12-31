//! One flattened browser session inside Chrome's private pipe. Chrome
//! routes replies by sessionId (including concurrent, out-of-order calls).
//! The guard and its children remain outside this tree.
#[path = "approval.rs"]
mod approval;
use super::{Browser, Message};
use crate::{
    paths::{self, Result},
    session::SOON,
};
use crate::{session::Session, workspace::Workspace};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::net::{Shutdown, TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering::Relaxed},
    mpsc,
};
use std::{thread, time::Duration};
use tungstenite::{
    Message as Frame, WebSocket,
    handshake::server::{Request, Response},
    protocol::Role,
};

pub struct Endpoint {
    host: String,
    path: String,
    rx: mpsc::Receiver<String>,
}
pub struct Bridge {
    guard: approval::Guard,
    root: String,
    context: String,
    children: Mutex<HashMap<String, String>>,
    listener: TcpListener,
    socket: Mutex<Option<TcpStream>>,
    connected: AtomicBool,
    client: mpsc::SyncSender<String>,
}

impl Bridge {
    pub fn listen(b: &Arc<Browser>, context: &str, session: &Session, ws: &Arc<Workspace>) -> Result<(String, Endpoint)> {
        let target = b.call(None, "Target.attachToBrowserTarget", json!({}), SOON)?;
        let root = target["sessionId"].as_str().ok_or("Could not attach to Chrome.")?.to_owned();
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| e.to_string())?;
        let host = listener.local_addr().map_err(|e| e.to_string())?.to_string();
        let path = format!("/{}{}", paths::random(), paths::random());
        let url = format!("ws://{host}{path}");
        let (client, rx) = mpsc::sync_channel(1024);
        let guard = approval::Guard::new(b, session, ws.clone());
        let link = Bridge {
            guard,
            root,
            context: context.into(),
            children: Mutex::default(),
            listener,
            socket: Mutex::default(),
            connected: AtomicBool::new(false),
            client,
        };
        b.cdp.set(link).map_err(|_| "This browser already has a client.")?;
        Ok((url, Endpoint { host, path, rx }))
    }
    pub fn serve(b: &Browser, endpoint: Endpoint, touch: impl Fn()) {
        let this = b.cdp.get().unwrap();
        let Endpoint { host, path, rx } = endpoint;
        for socket in this.listener.incoming() {
            let Ok(socket) = socket else { break };
            let Ok(cancel) = socket.try_clone() else { break };
            *this.socket.lock().unwrap() = Some(cancel);
            if !b.alive() {
                break;
            }
            let limit = Some(Duration::from_secs(3));
            let _ = socket.set_nodelay(true);
            let _ = socket.set_read_timeout(limit);
            let _ = socket.set_write_timeout(limit);
            let check = |req: &Request, res: Response| {
                let h = req.headers();
                if req.uri() == path.as_str() && !h.contains_key("origin") && h.get_all("host").iter().count() == 1 && h["host"] == host {
                    Ok(res)
                } else {
                    Err(tungstenite::http::Response::builder().status(403).body(None).unwrap())
                }
            };
            let Ok(mut ws) = tungstenite::accept_hdr(socket, check) else {
                this.socket.lock().unwrap().take();
                continue;
            };
            let stream = ws.get_ref();
            let _ = stream.set_read_timeout(None);
            let Ok(writer) = stream.try_clone() else { break };
            // No second client should sit in the accept queue.
            this.stop_listening();
            this.connected.store(true, Relaxed);
            thread::spawn(move || {
                let mut out = WebSocket::from_raw_socket(writer, Role::Server, None);
                for message in rx {
                    if out.send(Frame::text(message)).is_err() {
                        break;
                    }
                }
                let _ = out.get_ref().shutdown(Shutdown::Both);
            });
            touch();
            while let Ok(frame) = ws.read() {
                match frame {
                    Frame::Text(msg) => {
                        let Ok(v) = serde_json::from_str::<Value>(&msg) else { break };
                        touch();
                        if !this.command(b, v) {
                            break;
                        }
                    }
                    Frame::Ping(_) | Frame::Pong(_) => (),
                    _ => break,
                }
            }
            break;
        }
        this.end()
    }
    fn stop_listening(&self) {
        unsafe {
            libc::shutdown(self.listener.as_raw_fd(), libc::SHUT_RDWR);
        }
    }
    pub(super) fn end(&self) {
        self.connected.store(false, Relaxed);
        self.stop_listening();
        if let Some(s) = self.socket.lock().unwrap().take() {
            crate::workspace::parts::asks::moved();
            let _ = s.shutdown(Shutdown::Both);
        }
    }
    fn send(&self, msg: String) {
        if self.client.try_send(msg).is_err() {
            self.end()
        }
    }

    // Even a clean profile may have Chrome UI and built-in extension targets.
    fn web_target(info: &Value) -> bool {
        matches!(info["type"].as_str(), Some("page" | "tab" | "iframe" | "worker" | "shared_worker" | "service_worker"))
            && info["url"].as_str().is_some_and(|url| !url.starts_with("chrome") && !url.starts_with("devtools:"))
    }

    pub(super) fn route(&self, m: &Message, raw: &[u8]) -> bool {
        let Some(s) = m.session.as_deref() else { return false };
        if s != self.root {
            let children = self.children.lock().unwrap();
            let Some(target) = children.get(s) else { return false };
            if target.is_empty() {
                return true;
            }
            drop(children);
            // Page screenshots and JS results already have the exact envelope the
            // client needs. Don't build and serialize a second copy of the page.
            if self.guard.secrets.lock().unwrap().is_empty()
                && m.result.is_some_and(|r| r.get().starts_with(r#"{"data":"#) || r.get().starts_with(r#"{"result":"#))
            {
                if let Ok(msg) = std::str::from_utf8(raw) {
                    self.send(msg.into())
                }
                return true;
            }
        }
        let Ok(mut v) = serde_json::from_slice::<Value>(raw) else { return true };
        if s == self.root {
            v.as_object_mut().unwrap().remove("sessionId");
        }
        if let Some(ids) = v.pointer_mut("/result/browserContextIds").and_then(Value::as_array_mut) {
            ids.retain(|id| id != &self.context)
        }
        if let Some(targets) = v.pointer_mut("/result/targetInfos").and_then(Value::as_array_mut) {
            targets.retain(Self::web_target);
        }
        let info = &v["params"]["targetInfo"];
        if m.method.as_deref() == Some("Target.attachedToTarget")
            && let Some(id) = v["params"]["sessionId"].as_str()
        {
            let target = info["targetId"].as_str().filter(|_| Self::web_target(info)).unwrap_or_default();
            self.children.lock().unwrap().insert(id.into(), target.into());
        }
        if !info.is_null() && !Self::web_target(info) {
            return true;
        }
        if m.method.as_deref() == Some("Target.detachedFromTarget")
            && let Some(id) = v["params"]["sessionId"].as_str()
        {
            self.children.lock().unwrap().remove(id);
        }
        self.guard.clean(&mut v);
        self.send(v.to_string());
        true
    }

    fn command(&self, b: &Browser, mut v: Value) -> bool {
        let (Some(id), Some(method)) = (v["id"].as_u64().filter(|n| *n <= i32::MAX as u64), v["method"].as_str()) else { return false };
        let method = method.to_string();
        if !method.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'.') {
            return false;
        }
        let sid = v.get("sessionId").cloned();
        let mut reply = json!({"id":id});
        let session = if let Some(Value::String(s)) = &sid {
            reply["sessionId"] = json!(s);
            if self.children.lock().unwrap().get(s).is_none_or(String::is_empty) {
                reply["error"] = json!({"code":-32001,"message":"No such session."});
                self.send(reply.to_string());
                return true;
            }
            s
        } else if sid.is_none() {
            &self.root
        } else {
            return false;
        };
        let mut p = v["params"].take();
        if p.is_null() {
            p = json!({})
        }
        if !p.is_object() {
            return false;
        }
        match method.as_str() {
            "Browser.close" => return false,
            "Target.attachToTarget" | "Target.getTargetInfo"
                if p["targetId"].is_string()
                    && !b
                        .call(None, "Target.getTargetInfo", json!({"targetId":p["targetId"]}), SOON)
                        .is_ok_and(|v| Self::web_target(&v["targetInfo"])) =>
            {
                reply["error"] = json!({"code":-32000,"message":"No such web page."});
            }
            "Storage.getCookies" | "Network.getCookies" | "Network.getAllCookies" => reply["result"] = json!({"cookies":[]}),
            "Storage.setCookies" | "Storage.clearCookies" => reply["error"] = json!({"code":-32000,"message":"Cookies are private."}),
            "Audits.enable" | "Browser.setDownloadBehavior" | "Page.setDownloadBehavior" => reply["result"] = json!({}),
            _ if self.allow(b, &method, &mut p) => {
                if matches!(method.as_str(), "Page.navigate" | "Page.reload")
                    && let Some(target) = self.children.lock().unwrap().get(session)
                {
                    b.leave(target);
                }
                if method == "Page.close" {
                    let target = self.children.lock().unwrap().get(session).cloned();
                    b.hush(&json!({"targetId":target}));
                } else if matches!(method.as_str(), "Target.closeTarget" | "Target.disposeBrowserContext") {
                    b.hush(&p);
                }
                b.post(id, Some(session), &method, &p.to_string());
                return true;
            }
            _ => reply["error"] = json!({"code":-32601,"message":"Not available over this connection."}),
        }
        self.send(reply.to_string());
        true
    }

    fn allow(&self, b: &Browser, m: &str, p: &mut Value) -> bool {
        let web =
            || p["url"].as_str().is_some_and(|s| s == "about:blank" || ["http://", "https://", "data:"].iter().any(|a| s.starts_with(a)));
        match m {
            "Target.createTarget" if web() => {
                // A background tab can wait forever for its next screenshot.
                let context = p["browserContextId"].as_str().unwrap_or(&self.context);
                if context != self.context && b.deny_downloads(context).is_err() {
                    return false;
                }
                *p = json!({"url":p["url"],"browserContextId":context,"newWindow":true});
                true
            }
            "Target.createBrowserContext" => {
                *p = json!({});
                true
            }
            "Target.disposeBrowserContext" => p["browserContextId"].is_string() && p["browserContextId"] != self.context,
            "Target.attachToTarget" | "Target.setAutoAttach" => p["flatten"] == true,
            "Target.detachFromTarget" => {
                p["targetId"].is_null() && p["sessionId"].as_str().is_some_and(|id| self.children.lock().unwrap().contains_key(id))
            }
            "Target.getBrowserContexts"
            | "Target.getTargets"
            | "Target.getTargetInfo"
            | "Target.setDiscoverTargets"
            | "Target.closeTarget"
            | "Target.activateTarget" => true,
            "Page.navigate" => web(),
            "Browser.getVersion"
            | "Browser.getWindowForTarget"
            | "Browser.getWindowBounds"
            | "Browser.setWindowBounds"
            | "Network.enable"
            | "Network.disable"
            | "Network.setCacheDisabled"
            | "Network.getResponseBody"
            | "Network.getRequestPostData"
            | "Network.setBypassServiceWorker"
            | "Page.enable"
            | "Page.getFrameTree"
            | "Page.setFontFamilies"
            | "Page.createIsolatedWorld"
            | "Page.addScriptToEvaluateOnNewDocument"
            | "Page.removeScriptToEvaluateOnNewDocument"
            | "Page.setLifecycleEventsEnabled"
            | "Page.bringToFront"
            | "Page.captureScreenshot"
            | "Page.getLayoutMetrics"
            | "Page.reload"
            | "Page.handleJavaScriptDialog"
            | "Page.close"
            | "Input.dispatchKeyEvent"
            | "Input.dispatchMouseEvent"
            | "Input.dispatchTouchEvent"
            | "Input.insertText"
            | "Emulation.setDeviceMetricsOverride"
            | "Emulation.clearDeviceMetricsOverride"
            | "Emulation.setTouchEmulationEnabled"
            | "Emulation.setEmulatedMedia"
            | "Emulation.setFocusEmulationEnabled"
            | "Log.enable"
            | "Security.enable"
            | "WebMCP.enable"
            | "Inspector.enable"
            | "Performance.enable"
            | "Performance.getMetrics"
            | "DOMSnapshot.captureSnapshot" => true,
            _ => m.starts_with("Runtime.") || m.starts_with("Accessibility.") || m.starts_with("DOM.") && !m.contains("File"),
        }
    }
}
