//! Firefox has no DevTools pipe. One loopback connection, one user context
//! per thread. Keep page.js, the job queues and approval gates unchanged.
use super::*;
use std::net::TcpStream;
use tungstenite::{WebSocket, protocol::Role};
#[path = "bidi_net.rs"]
mod net;
#[path = "bidi_page.rs"]
mod page;

type Handler = Box<dyn FnOnce(&Browser, Result<Value>) + Send>;
#[derive(Default)]
pub(super) struct Bridge {
    collector: std::sync::OnceLock<Value>,
    pending: Mutex<HashMap<u64, Handler>>,
}

impl Browser {
    pub fn firefox(profile: &std::path::Path) -> Result<Arc<Self>> {
        if asks::paused() {
            return Err("Agents are paused.".into());
        }
        let program = paths::which("firefox").ok_or("Install Firefox first.")?;
        let prefs = r#"user_pref("media.peerconnection.enabled",false);
user_pref("network.webtransport.enabled",false);
user_pref("dom.serviceWorkers.enabled",false);
user_pref("network.http.speculative-parallel-limit",0);
user_pref("network.prefetch-next",false);
user_pref("network.dns.disablePrefetch",true);
user_pref("browser.shell.checkDefaultBrowser",false);
user_pref("browser.startup.page",0);
user_pref("media.volume_scale","0.0");
user_pref("datareporting.policy.dataSubmissionEnabled",false);
"#;
        paths::write_private(&profile.join("user.js"), prefs.as_bytes())?;
        let mut cmd = Command::new(program);
        cmd.args(["--headless", "--no-remote", "--profile"])
            .arg(profile)
            .args(["--remote-debugging-port", "0", "about:blank"])
            .env("HOME", profile)
            .env("MOZ_CRASHREPORTER_DISABLE", "1")
            .env("MOZ_HEADLESS_WIDTH", "1280")
            .env("MOZ_HEADLESS_HEIGHT", "900")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .process_group(0);
        #[cfg(target_os = "linux")]
        unsafe {
            let parent = libc::getpid();
            cmd.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0 || libc::getppid() != parent {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let (out, queue) = mpsc::channel::<String>();
        let (started, start) = mpsc::channel();
        let (port, ready) = mpsc::channel();
        let (socket, connected) = mpsc::channel::<TcpStream>();
        // Linux delivers the death signal when this particular thread ends.
        thread::spawn(move || {
            let child = cmd.spawn().map(|mut child| {
                let err = child.stderr.take().unwrap();
                thread::spawn(move || {
                    for line in BufReader::new(err).lines().map_while(|l| l.ok()) {
                        if let Some(number) =
                            line.strip_prefix("WebDriver BiDi listening on ws://127.0.0.1:").and_then(|n| n.parse::<u16>().ok())
                        {
                            let _ = port.send(number);
                        }
                    }
                });
                child
            });
            let _ = started.send(child);
            let Ok(stream) = connected.recv() else { return };
            let mut writer = WebSocket::from_raw_socket(stream, Role::Client, None);
            for text in queue {
                if writer.send(text.into()).is_err() {
                    break;
                }
            }
        });
        let child = start.recv().map_err(|_| "Firefox did not start.")?.map_err(|e| e.to_string())?;
        let b = Self::connected(child, out, true, Some(Bridge::default()));
        let start = || -> Result<()> {
            let timeout = Duration::from_secs(30);
            let port = ready.recv_timeout(timeout).map_err(|_| "Firefox did not open WebDriver BiDi.")?;
            let stream = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
            stream.set_nodelay(true).map_err(|e| e.to_string())?;
            stream.set_read_timeout(Some(timeout)).map_err(|e| e.to_string())?;
            let (mut reader, _) = tungstenite::client(format!("ws://127.0.0.1:{port}/session"), stream).map_err(|e| e.to_string())?;
            reader.get_ref().set_read_timeout(None).map_err(|e| e.to_string())?;
            socket.send(reader.get_ref().try_clone().map_err(|e| e.to_string())?).map_err(|_| "Firefox stopped.")?;
            let on = b.clone();
            thread::spawn(move || {
                while let Ok(msg) = reader.read() {
                    if !msg.is_text() {
                        continue;
                    }
                    let Ok(mut v) = serde_json::from_slice::<Value>(&msg.into_data()) else { break };
                    if let Some(id) = v["id"].as_u64() {
                        let callback = on.bidi.as_ref().unwrap().pending.lock().unwrap().remove(&id);
                        if let Some(done) = callback {
                            done(
                                &on,
                                if v["type"] == "success" {
                                    Ok(v["result"].take())
                                } else {
                                    Err(format!("Firefox: {}", v["message"].as_str().unwrap_or("command failed")))
                                },
                            );
                        }
                    } else {
                        net::event(&on, v["method"].as_str().unwrap_or(""), &v["params"]);
                    }
                }
                on.disconnected()
            });
            b.call(None, "session.new", json!({"capabilities":{"alwaysMatch":{"unhandledPromptBehavior":"dismiss"}}}), timeout)?;
            b.call(
                None,
                "session.subscribe",
                json!({"events":["browsingContext","network.beforeRequestSent","network.responseStarted","network.fetchError"]}),
                timeout,
            )?;
            // SharedWorker requests can bypass beforeRequestSent entirely.
            // Prevent creation in every document, including blank frames.
            b.call(None,"script.addPreloadScript",json!({"functionDeclaration":"()=>Object.defineProperty(globalThis,'SharedWorker',{value:undefined,configurable:false,writable:false})"}),timeout)?;
            let data = b.call(None, "network.addDataCollector", json!({"dataTypes":["request"],"maxEncodedDataSize":65536}), timeout)?;
            let _ = b.bidi.as_ref().unwrap().collector.set(data["collector"].clone());
            b.call(None, "network.addIntercept", json!({"phases":["beforeRequestSent"]}), timeout)?;
            b.call(None, "browser.setDownloadBehavior", json!({"downloadBehavior":{"type":"denied"}}), timeout)?;
            Ok(())
        };
        start().inspect_err(|_| b.stop())?;
        Ok(b)
    }
    fn send_bidi(&self, method: &str, params: Value, done: impl FnOnce(&Browser, Result<Value>) + Send + 'static) {
        let id = self.next.fetch_add(1, Relaxed);
        self.bidi.as_ref().unwrap().pending.lock().unwrap().insert(id, Box::new(done));
        let _ = self.out.send(json!({"id":id,"method":method,"params":params}).to_string());
    }
    fn reply(&self, id: u64, v: Result<Value>) {
        if let Some(w) = self.waiting.lock().unwrap().remove(&id) {
            let body = v.and_then(|v| serde_json::value::to_raw_value(&v).map_err(|e| e.to_string()));
            let _ = w.to.send(Event::Reply { token: w.token, body });
        }
    }
}

impl Bridge {
    pub fn post(&self, b: &Browser, id: u64, s: &str, method: &str, params: &str) {
        let Ok(p) = serde_json::from_str::<Value>(params) else { return b.reply(id, Err("Invalid Firefox command.".into())) };
        let partition = json!({"type":"storageKey","userContext":p["browserContextId"]});
        let (wire, arg) = match method {
            "session.new"
            | "script.addPreloadScript"
            | "session.subscribe"
            | "network.addDataCollector"
            | "network.addIntercept"
            | "browser.setDownloadBehavior" => (method, p),
            "Target.createBrowserContext" => ("browser.createUserContext", p),
            "Target.disposeBrowserContext" => ("browser.removeUserContext", json!({"userContext":p["browserContextId"]})),
            "Target.createTarget" => ("browsingContext.create", json!({"type":"tab","userContext":p["browserContextId"]})),
            "Target.closeTarget" => ("browsingContext.close", json!({"context":p["targetId"]})),
            "Target.attachToTarget" => return b.reply(id, Ok(json!({"sessionId":p["targetId"]}))),
            "Target.getTargets" => ("browsingContext.getTree", json!({"maxDepth":0})),
            "Target.getTargetInfo" => ("browsingContext.getTree", json!({"root":p["targetId"],"maxDepth":0})),
            "Storage.getCookies" => ("storage.getCookies", json!({"partition":partition})),
            "Network.getCookies" => ("storage.getCookies", json!({"partition":{"type":"context","context":s}})),
            "Storage.clearCookies" => ("storage.deleteCookies", json!({"partition":partition})),
            "Storage.setCookies" => return set_cookies(b, id, partition, p["cookies"].as_array().cloned().unwrap_or_default()),
            "Browser.setDownloadBehavior" => {
                let how = if p["behavior"] == "deny" {
                    json!({"type":"denied"})
                } else {
                    json!({"type":"allowed","destinationFolder":p["downloadPath"]})
                };
                ("browser.setDownloadBehavior", json!({"userContexts":[p["browserContextId"]],"downloadBehavior":how}))
            }
            "Page.enable"
            | "Fetch.enable"
            | "Fetch.disable"
            | "Network.setBypassServiceWorker"
            | "Network.emulateNetworkConditionsByRule" => return b.reply(id, Ok(json!({}))),
            "Page.createIsolatedWorld" => return b.reply(id, Ok(json!({"executionContextId":s}))),
            "Page.getFrameTree" => ("browsingContext.getTree", json!({"root":s,"maxDepth":0})),
            "Page.navigate"
                if !p["url"].as_str().is_some_and(|url| {
                    url == "about:blank" || url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https" | "data" | "blob"))
                }) =>
            {
                return b.reply(id, Err("Open a web page, not a Firefox setting.".into()));
            }
            "Page.navigate" => ("browsingContext.navigate", json!({"context":s,"url":p["url"],"wait":"interactive"})),
            "Page.reload" => ("browsingContext.reload", json!({"context":s,"wait":"interactive"})),
            "Fetch.continueRequest" if p.get("headers").is_some() || p.get("postData").is_some() => {
                b.send_bidi("network.failRequest", json!({"request":p["requestId"]}), |_, _| {});
                return b.reply(id, Err("Firefox cannot release an edited request.".into()));
            }
            "Fetch.continueRequest" => ("network.continueRequest", json!({"request":p["requestId"]})),
            "Fetch.failRequest" => ("network.failRequest", json!({"request":p["requestId"]})),
            _ => return page::post(b, id, s, method, p),
        };
        let kind = method.to_string();
        b.send_bidi(wire, arg, move |b, r| b.reply(id, r.map(|v| translate(&kind, v))));
    }
}

fn translate(method: &str, mut v: Value) -> Value {
    let info = |t: &Value| json!({"type":"page","targetId":t["context"],"browserContextId":t["userContext"],"url":t["url"],"openerId":t["originalOpener"]});
    match method {
        "Target.createBrowserContext" => json!({"browserContextId":v["userContext"]}),
        "Target.createTarget" => json!({"targetId":v["context"]}),
        "Target.getTargets" => json!({"targetInfos":v["contexts"].as_array().into_iter().flatten().map(info).collect::<Vec<_>>()}),
        "Target.getTargetInfo" => json!({"targetInfo":info(&v["contexts"][0])}),
        "Page.getFrameTree" => json!({"frameTree":{"frame":{"id":v["contexts"][0]["context"],"url":v["contexts"][0]["url"]}}}),
        "Storage.getCookies" | "Network.getCookies" => {
            for c in v["cookies"].as_array_mut().into_iter().flatten() {
                c["value"] = c["value"]["value"].take();
                c["session"] = c["expiry"].is_null().into();
                c["expires"] = c["expiry"].take();
                c["sameSite"] = match c["sameSite"].as_str() {
                    Some("strict") => "Strict",
                    Some("lax") => "Lax",
                    Some("none") => "None",
                    _ => {
                        c["sameSite"] = Value::Null;
                        continue;
                    }
                }
                .into();
            }
            v
        }
        _ => v,
    }
}
fn set_cookies(b: &Browser, id: u64, partition: Value, mut cookies: Vec<Value>) {
    let Some(mut c) = cookies.pop() else { return b.reply(id, Ok(json!({}))) };
    c["value"] = json!({"type":"string","value":c["value"]});
    if let Some(site) = c["sameSite"].as_str() {
        c["sameSite"] = site.to_lowercase().into()
    }
    if let Some(expires) = c["expires"].as_f64().filter(|e| *e >= 0.) {
        c["expiry"] = (expires as u64).into()
    }
    b.send_bidi("storage.setCookie", json!({"cookie":c,"partition":partition}), move |b, r| match r {
        Ok(_) => set_cookies(b, id, partition, cookies),
        Err(_) => b.reply(id, Err("Firefox could not restore a cookie.".into())),
    })
}
