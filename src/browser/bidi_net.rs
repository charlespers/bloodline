use super::*;
pub(super) fn event(b: &Browser, method: &str, p: &Value) {
    let s = p["context"].as_str().unwrap_or("");
    let context = p["userContext"].as_str().unwrap_or("");
    if matches!(method, "browsingContext.downloadWillBegin" | "browsingContext.downloadEnd" | "browsingContext.domContentLoaded")
        && let Some(stream) = b.gates.lock().unwrap().downloads.get(context)
    {
        let _ = stream.send(p.clone());
    }
    match method {
        "browsingContext.contextCreated" => {
            let mut g = b.gates.lock().unwrap();
            let parent = p["parent"].as_str().or(p["originalOpener"].as_str()).and_then(|v| g.targets.get(v));
            let family = parent.map_or(s, |v| &v.family).into();
            let tab = if p["parent"].is_string() { parent.map_or(s, |v| &v.tab) } else { s }.into();
            // Even a signed-out page cannot send a write without approval.
            g.drafts.insert(context.into());
            g.targets.insert(s.into(), Place { target: s.into(), context: context.into(), tab, family, worker: false });
        }
        "browsingContext.contextDestroyed" => {
            b.sources.lock().unwrap().remove(s);
            b.arrived(s);
            b.refused.lock().unwrap().remove(s);
            b.lost(s, None)
        }
        "browsingContext.navigationStarted" => {
            b.moving.lock().unwrap().entry(s.into()).or_default();
        }
        "browsingContext.load"
        | "browsingContext.navigationFailed"
        | "browsingContext.navigationAborted"
        | "browsingContext.downloadWillBegin" => {
            b.arrived(s);
        }
        "browsingContext.navigationCommitted" => {
            let mut g = b.gates.lock().unwrap();
            if g.stopped.get(s) == Some(&true) {
                g.stopped.remove(s);
            }
        }
        "network.beforeRequestSent" if p["isBlocked"] == true => pause(b, s, p),
        "network.fetchError" => b.lost(s, p["request"]["request"].as_str()),
        "network.responseStarted" => {
            let r = &p["response"];
            let id = &p["request"]["request"];
            if !b.gates.lock().unwrap().receipts.is_empty() {
                let event = json!({"requestId":id,"type":kind(p),"response":{"status":r["status"],"headers":headers(r)}});
                let raw = serde_json::value::to_raw_value(&event).unwrap();
                b.take(Message {
                    id: None,
                    method: Some("Network.responseReceived".into()),
                    session: Some(s.into()),
                    params: Some(&raw),
                    result: None,
                    error: None,
                });
            }
        }
        _ => {}
    }
}

fn kind(p: &Value) -> &'static str {
    match p["request"]["destination"].as_str() {
        Some("document" | "iframe") => "Document",
        Some("image") => "Image",
        Some("script" | "worker" | "sharedworker") => "Script",
        Some("style") => "Stylesheet",
        Some("font") => "Font",
        _ => "Fetch",
    }
}

fn headers(r: &Value) -> Value {
    let mut h = json!({});
    for pair in r["headers"].as_array().into_iter().flatten() {
        if let Some(name) = pair["name"].as_str()
            && !matches!(name.to_ascii_lowercase().as_str(), "cookie" | "set-cookie" | "authorization" | "proxy-authorization")
        {
            h[name] = pair["value"]["value"].clone();
        }
    }
    h
}

fn pause(b: &Browser, s: &str, p: &Value) {
    let r = &p["request"];
    let id = &r["request"];
    let fail = || b.tell(Some(s), "Fetch.failRequest", json!({"requestId":id}));
    let h = headers(r);
    // Firefox reports WebSocket upgrades as HTTP GET, not ws://.
    if h.as_object()
        .unwrap()
        .iter()
        .any(|(k, v)| k.eq_ignore_ascii_case("sec-websocket-key") || k.eq_ignore_ascii_case("sec-fetch-mode") && v == "websocket")
    {
        return fail();
    }
    if b.blank.lock().unwrap().contains(s) {
        b.send_bidi(
            "network.provideResponse",
            json!({"request":id,"statusCode":200,"body":{"type":"string","value":"<html></html>"}}),
            |_, _| {},
        );
        return;
    }
    if kind(p) == "Document" && b.sources.lock().unwrap().get(s).is_some_and(|url| r["url"] != *url) {
        return fail();
    }
    let mut place = s.to_string();
    let unsolicited = {
        let g = b.gates.lock().unwrap();
        if !g.targets.contains_key(s) {
            // A worker may have a container but no browsing context.
            let Some(parent) = g.targets.values().find(|t| t.context == p["userContext"] && t.target == t.tab) else { return fail() };
            place = parent.target.clone()
        }
        !matches!(r["method"].as_str(), Some("GET" | "HEAD" | "OPTIONS"))
            && !g.targets.get(&place).is_some_and(|t| g.active.contains_key(&t.context))
    };
    if unsolicited {
        let mut all = b.refused.lock().unwrap();
        let method = r["method"].as_str().unwrap_or("request");
        all.entry(place.clone()).or_insert_with(|| super::Refused { method: method.into(), count: 0, lists: vec![] }).count += 1;
        drop(all);
        // Don't let a later press adopt an earlier background write.
        if r["bodySize"] != 0 {
            let collector = b.bidi.as_ref().unwrap().collector.get();
            b.send_bidi("network.disownData", json!({"request":id,"dataType":"request","collector":collector}), |_, _| {});
        }
        return fail();
    }
    let size = r["bodySize"].as_u64();
    let mut paused = json!({"requestId":id,"networkId":id,"frameId":s,"resourceType":kind(p),
        "request":{"method":r["method"],"url":r["url"],"headers":h,"hasPostData":size!=Some(0)}});
    if size == Some(0) {
        if !b.intercept(&place, &paused) {
            fail()
        }
        return;
    }
    let collector = b.bidi.as_ref().unwrap().collector.get();
    let args = json!({"request":id,"dataType":"request","collector":collector,"disown":true});
    b.send_bidi("network.getData", args, move |b, v| {
        let body = v.ok().and_then(|v| {
            let text = v["bytes"]["value"].as_str()?;
            match v["bytes"]["type"].as_str()? {
                "string" => Some(text.to_string()),
                "base64" => String::from_utf8(crate::script::decode(text).ok()?).ok(),
                _ => None,
            }
        });
        if let Some(text) = body.filter(|s| Some(s.len() as u64) == size) {
            paused["request"]["postData"] = text.into();
        }
        if !b.intercept(&place, &paused) {
            b.tell(None, "Fetch.failRequest", json!({"requestId":paused["requestId"]}))
        }
    })
}

// Firefox picks the temporary name. Only release the exact download it
// reports complete, from this navigation into our fresh private directory.
impl Browser {
    pub(in crate::browser) fn fox_file(
        &self,
        temp: &std::path::Path,
        nav: &Value,
        url: &str,
        rx: &mpsc::Receiver<Value>,
        over: impl Fn() -> bool,
    ) -> Result<Value> {
        let mut began = None;
        let end = Instant::now() + Duration::from_secs(60);
        while self.alive() && !over() && Instant::now() < end {
            let Ok(p) = rx.recv_timeout(Duration::from_millis(100)) else {
                continue;
            };
            if !p["navigation"].is_string() || p["navigation"] != nav["navigation"] {
                continue;
            }
            if p["url"] != url || !p["download"].is_string() {
                return Err("No file at that address.".into());
            }
            if p["suggestedFilename"].is_string() {
                began = Some(p);
                continue;
            }
            if let Some(first) = &began
                && first["download"] == p["download"]
            {
                if p["status"] != "complete" {
                    break;
                }
                let file = std::path::Path::new(p["filepath"].as_str().unwrap_or(""));
                if file.parent() != Some(temp) {
                    break;
                }
                let meta = file.symlink_metadata().map_err(|e| e.to_string())?;
                if !meta.is_file() {
                    break;
                }
                let path = temp.with_file_name(paths::random());
                std::fs::rename(file, &path).map_err(|e| e.to_string())?;
                return Ok(json!({"source":url,"name":first["suggestedFilename"],"bytes":meta.len(),"path":path}));
            }
        }
        Err("Download interrupted or incomplete. No file released.".into())
    }
}
