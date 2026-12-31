//! Look at an agent's own loopback servers at the first work event and on stop.
//! No timer, agent request, saved browser profile or interaction with the user's tabs.
use super::{asks, blobs, tasks};
use crate::browser::Browser;
use crate::workspace::{Caller, Fault, Hold, Module, Workspace, hub::Line};
use crate::{jobs, paths, session::Engines};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, LazyLock};
use std::thread;
use std::time::Duration;

pub const MODULE: Module = Module { name: "proof", migrations: &[], ops: &[], start };

struct Shot {
    url: String,
    image: Vec<u8>,
    errors: Vec<String>,
    at: f64,
}
type Pages = Vec<Shot>;

fn start(ws: &Arc<Workspace>) {
    let Ok((to, from)) = UnixStream::pair() else { return };
    let line = Line::new(to);
    ws.hub.watch(&line, vec!["tasks".into(), "threads".into()]);
    let ws = ws.clone();
    thread::spawn(move || {
        // Never block the event reader on a page. An unfinished baseline is not a "before".
        let mut active = HashMap::new();
        for change in BufReader::new(from).lines().map_while(Result::ok) {
            let Ok(event) = serde_json::from_str::<Value>(&change) else { continue };
            let t = &event["now"];
            let Some(id) = event["id"].as_str() else { continue };
            if !matches!(event["kind"].as_str(), Some("task" | "thread")) {
                continue;
            }
            let outside = event["kind"] == "thread";
            let key = (outside, id.to_string());
            if t.is_null() {
                active.remove(&key);
                continue;
            }
            match t["state"].as_str().unwrap_or("") {
                "working" if !active.contains_key(&key) && (outside || t["engine"].is_string()) => {
                    if active.len() >= 64 {
                        continue;
                    }
                    let ws = ws.clone();
                    let actor = key.clone();
                    active.insert(key, thread::spawn(move || capture(&ws, &actor, &mut None)));
                }
                "done" | "failed" | "stopped" | "idle" | "stuck" => {
                    let Some(before) = active.remove(&key) else { continue };
                    let ws = ws.clone();
                    thread::spawn(move || {
                        let mut hold = None;
                        let after = capture(&ws, &key, &mut hold);
                        let before = before.join().unwrap_or_default();
                        let _ = report(&ws, &key, &event["now"], before, after);
                    });
                }
                _ => {}
            }
        }
        ws.hub.forget(&line);
    });
}

// Never infer ownership merely because two agents share a directory.
type Actor = (bool, String);
fn capture(ws: &Arc<Workspace>, (outside, id): &Actor, hold: &mut Option<Hold>) -> Pages {
    if asks::paused() {
        return vec![];
    }
    let mut owners = if *outside { vec![id.clone()] } else { vec![format!("thread:task-{id}")] };
    if !outside
        && let Ok(owner) = ws.store.read().query_row("SELECT engine||':'||session FROM conversation WHERE task=?", [id], |r| r.get(0))
    {
        owners.push(owner)
    }
    let Ok(Value::Array(ports)) = ws.call(Caller::Front, "port.list", json!({})) else { return vec![] };
    // Simultaneous turns share Chrome but not a browser context. Stop it
    // when the last page closes rather than keeping it around for an agent.
    static ENGINES: LazyLock<Engines> = LazyLock::new(Engines::default);
    let mut pages = vec![];
    for p in ports.into_iter().filter(|p| owners.iter().any(|a| p["agent"] == *a)).take(4) {
        if asks::paused() {
            break;
        }
        let host = match p["address"].as_str() {
            Some("127.0.0.1" | "0.0.0.0" | "*") => "127.0.0.1",
            Some("[::1]" | "[::]") => "[::1]",
            _ => continue,
        };
        let url = format!("http://{host}:{}/", p["port"]);
        if asks::blocked(&url) {
            continue;
        }
        // An empty port check must not keep an idle daemon from stopping.
        if hold.is_none() {
            *hold = Some(ws.hold("page pictures"));
            if ws.call(Caller::Front, "agents.state", json!({})).is_err() {
                break;
            }
        }
        let Ok(browser) = ENGINES.get("chrome") else { break };
        if let Ok(shot) = look(&browser, &url) {
            pages.push(shot)
        }
    }
    ENGINES.stop_unused();
    pages
}

const SOON: Duration = Duration::from_secs(4);
fn look(browser: &Browser, url: &str) -> paths::Result<Shot> {
    // No implicit loopback bypass. Only this origin gets a direct route.
    let opts = json!({"proxyServer":"http://127.0.0.1:0","proxyBypassList":format!("<-loopback>;{}",url.trim_end_matches('/'))});
    let context = browser.call(None, "Target.createBrowserContext", opts, SOON)?["browserContextId"].take();
    let shot = page(browser, &context, url);
    let _ = browser.call(None, "Target.disposeBrowserContext", json!({"browserContextId":context}), SOON);
    shot
}
fn page(browser: &Browser, context: &Value, url: &str) -> paths::Result<Shot> {
    browser.call(None, "Browser.setDownloadBehavior", json!({"browserContextId":context,"behavior":"deny"}), SOON)?;
    let target =
        browser.call(None, "Target.createTarget", json!({"url":"about:blank","browserContextId":context,"newWindow":true}), SOON)?;
    let attach = browser.call(None, "Target.attachToTarget", json!({"targetId":target["targetId"],"flatten":true}), SOON)?;
    let session = attach["sessionId"].as_str().ok_or("No page.")?;
    let call = |method, params| browser.call(Some(session), method, params, SOON);
    browser.sources.lock().unwrap().insert(session.into(), url.into());
    browser.strict(target["targetId"].as_str().unwrap_or_default());
    call("Fetch.enable", json!({}))?;
    call("Page.enable", json!({}))?;
    call("Network.setBypassServiceWorker", json!({"bypass":true}))?;
    call("Emulation.setDeviceMetricsOverride", json!({"width":1080,"height":700,"deviceScaleFactor":1,"mobile":false}))?;
    call("Page.addScriptToEvaluateOnNewDocument", json!({"source":ERRORS}))?;
    let nav = call("Page.navigate", json!({"url":url}))?;
    if !nav["errorText"].is_null() {
        return Err("Not a page.".into());
    }
    // navigate can reply while Runtime.evaluate would still hit about:blank.
    let start = std::time::Instant::now();
    while call("Page.getFrameTree", json!({}))?["frameTree"]["frame"]["loaderId"] != nav["loaderId"] {
        if start.elapsed() >= SOON {
            return Err("The page did not load.".into());
        }
        thread::sleep(Duration::from_millis(10));
    }
    let report = call("Runtime.evaluate", json!({"expression":READY,"returnByValue":true,"awaitPromise":true,"timeout":3500}))?;
    let body = &report["result"]["value"];
    if body["url"] != url || body["html"] != true || body["password"] == true {
        return Err("Not a public page.".into());
    }
    let errors = body["errors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|s| !crate::hooks::sensitive(s))
        .take(8)
        .map(|s| s.chars().filter(|c| !c.is_control()).take(240).collect())
        .collect();
    let shot = call("Page.captureScreenshot", json!({"format":"jpeg","quality":80}))?;
    let image = crate::script::decode(shot["data"].as_str().ok_or("No picture.")?)?;
    Ok(Shot { url: url.into(), image, errors, at: jobs::now() })
}
const ERRORS: &str = r#"{
  const log = window.__bloodlineErrors = []
  function add(text) { if (typeof text === 'string' && log.length < 20) log.push(text.slice(0, 400)) }
  // A fetch can reject after load. A quiet frame before that rejection
  // would turn an unchanged error into an apparently new one.
  const fetch = window.fetch.bind(window)
  let pending = 0
  window.__bloodlinePending = () => pending
  window.fetch = (...args) => {
    pending++
    return fetch(...args).finally(() => pending--)
  }
  const real = console.error.bind(console)
  console.error = (...args) => { add(args.filter(x => typeof x === 'string').join(' ')); real(...args) }
  addEventListener('error', e => add(e.message))
  addEventListener('unhandledrejection', e => add(e.reason?.message ?? e.reason))
}"#;
const READY: &str = r#"(async () => {
  if (document.readyState !== 'complete') await new Promise(resolve => addEventListener('load',resolve,{once:true}))
  await document.fonts.ready
  const deadline = performance.now() + 1000
  let frames = 0
  do {
    await new Promise(requestAnimationFrame)
    frames = window.__bloodlinePending() ? 0 : frames + 1
  } while (frames < 2 && performance.now() < deadline)
  return {url:location.href, html:document.contentType==='text/html', password:!!document.querySelector('input[type=password]'),
    errors:window.__bloodlineErrors?.slice(0,20)}
})()"#;

fn report(ws: &Arc<Workspace>, (outside, id): &Actor, t: &Value, before: Pages, after: Pages) -> Result<(), Fault> {
    let mut task = (!outside).then(|| id.clone());
    for last in after {
        if asks::paused() || asks::blocked(&last.url) {
            continue;
        }
        let first = before.iter().find(|p| p.url == last.url && p.at < t["changed"].as_f64().unwrap_or_default());
        let errors: Vec<_> = last.errors.iter().filter(|s| first.is_none_or(|p| !p.errors.contains(s))).collect();
        // Terminal threads have no conversation of their own in the store.
        if task.is_none() {
            let title = format!("Page changes: {}", t["title"].as_str().unwrap_or(id));
            let args = json!({"title":title,"source":format!("agent:{id}")});
            task = tasks::make(ws, serde_json::from_value(args)?)?["id"].as_str().map(String::from);
        }
        let task = task.as_deref().ok_or("No task.")?;
        if first.is_some_and(|p| p.image == last.image) && errors.is_empty() {
            let text = format!("{} No visible change or new console errors.", last.url);
            ws.change(|tx, c| tasks::say(tx, c, task, "note", "done", &text, &json!({})))?;
            continue;
        }
        let mut pictures = vec![];
        let mut keep = |shot: &Shot, label: &str| -> Result<(), Fault> {
            let blob = blobs::keep(ws, "image/jpeg", label, &shot.image, true)?;
            pictures.push(json!({"label":label,"blob":blob}));
            Ok(())
        };
        let mut text = last.url.clone();
        if let Some(first) = first {
            keep(first, "Before")?;
        } else {
            text.push_str("\nNo picture from the start of this turn.");
        }
        keep(&last, "After")?;
        if !errors.is_empty() {
            text.push_str(if first.is_some() { "\nNew console errors from this page:" } else { "\nConsole errors from this page:" });
            for error in errors {
                text.push_str(&format!("\n› {error}"))
            }
        }
        ws.change(|tx, c| tasks::say(tx, c, task, "note", "done", &text, &json!({"pictures":pictures})))?;
    }
    Ok(())
}
