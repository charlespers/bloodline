//! Two short journeys in fresh browser contexts. No task, sign-in or model.
use super::{asks, blobs, desk::pages};
use crate::browser::Browser;
use crate::paths::Result;
use crate::workspace::{Caller, Fault, Module, Op, Reply, Workspace, args, bridge};
use crate::{script, session};
use serde::Deserialize;
use serde_json::{Value, json, value::RawValue};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const MODULE: Module = Module { name: "qa", migrations: &[], ops: &[("qa.check", Op::Slow(check))], start: |_| {} };

pub fn command(words: Vec<String>) -> Result<bool> {
    let (url, export) = match &words[..] {
        [url] => (url, false),
        [url, flag] if flag == "--playwright" => (url, true),
        _ => return Err("Usage: bloodline check URL|localhost:PORT [--playwright]".into()),
    };
    let report = bridge::once("qa.check", json!({"url":url}))?;
    if export {
        println!("{}", text(&report["spec"]));
        return Ok(true);
    }
    let mut clean = true;
    for path in report["paths"].as_array().unwrap() {
        let steps = path["steps"].as_array().unwrap();
        println!("{} px · {} actions · {} requests stopped", path["width"], steps.len(), path["blocked"]);
        println!("  Open {}", report["url"]);
        for (i, step) in steps.iter().enumerate() {
            println!("  {}. {}", i + 1, step["say"]);
        }
        for problem in path["findings"].as_array().unwrap() {
            clean = false;
            let at = if problem["after"] == 0 { "On load".into() } else { format!("After step {}", problem["after"]) };
            println!("  {at}: {} · {}", problem["what"], problem["where"]);
            if problem["source"].is_string() {
                println!("    {}", problem["source"])
            }
            println!("    {}", blobs::path(problem["picture"].as_str().unwrap())?.display());
        }
    }
    if clean {
        println!("Nothing wrong found on the paths it tried.")
    }
    if report["looked"] == true {
        println!(
            "This isn’t on your computer, so it was only looked at. Nothing was pressed or typed. The panel can do that after your yes."
        )
    }
    println!("To keep the paths: bloodline check URL --playwright > check.spec.mjs");
    Ok(clean)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    url: String,
    pages: Option<Value>,
    /// His yes to press and type on a site that isn't on his own machine: its exact origin.
    press: Option<String>,
}
/// Whether what answers there is his own. A tunnel puts somebody else's server on this computer.
fn own(ws: &Arc<Workspace>, u: &url::Url) -> bool {
    let tunnel = || {
        let ports = ws.call(Caller::Front, "port.list", json!({"port":u.port_or_known_default()})).unwrap_or_default();
        let program = |p: &Value| std::fs::read_to_string(format!("/proc/{}/comm", p["pid"])).unwrap_or_default();
        ports.as_array().is_some_and(|all| all.iter().any(|p| program(p).contains("ssh")))
    };
    matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")) && !tunnel()
}

fn check(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    let a: Check = args(arg)?;
    let address = if a.url.starts_with("localhost:") { format!("http://{}", a.url) } else { a.url.clone() };
    let bad = "Give an HTTP or HTTPS address without a sign-in, query or fragment.";
    let u = url::Url::parse(&address).map_err(|_| bad)?;
    if a.url.starts_with("localhost:") && u.host_str() != Some("localhost") {
        return Err(bad.into());
    }
    if !matches!(u.scheme(), "http" | "https")
        || !u.username().is_empty()
        || u.password().is_some()
        || u.query().is_some()
        || u.fragment().is_some()
        || address.len() > 2048
        || address.chars().any(char::is_control)
    {
        return Err(bad.into());
    }
    let url = u.as_str();
    if caller != Caller::Front || asks::blocked(url) || asks::paused() {
        return Err(Fault::new("forbidden", "Checks are off for this page."));
    }
    if let Some(n) = &a.pages {
        pages::check(ws, n)?
    }
    // A GET can order something or tell somebody, and nobody can see which one does.
    let looked = a.press.is_none() && !own(ws, &u);
    if a.press.as_ref().is_some_and(|p| *p != u.origin().ascii_serialization()) {
        return Err(Fault::new("arguments", "That yes is for another site."));
    }
    let _hold = ws.hold("checking an app");
    let profile = session::profile()?;
    let b = Browser::chrome(&profile.0, None, "")?;
    b.qa.get_or_init(Log::default);
    let start = Instant::now();
    let over = || {
        asks::paused()
            || asks::blocked(url)
            || start.elapsed() > Duration::from_secs(40)
            || a.pages.as_ref().is_some_and(|n| pages::check(ws, n).is_err())
    };
    let run = |width| -> Result<Value> {
        let visit = |first: Option<&Value>| {
            let id = b.call(None, "Target.createBrowserContext", json!({}), WAIT)?["browserContextId"].clone();
            let result = walk(&b, &id, url, width, &over, first, looked, ws);
            let _ = b.call(None, "Target.disposeBrowserContext", json!({"browserContextId":id}), WAIT);
            result
        };
        let path = visit(None)?;
        if path["findings"].as_array().unwrap().is_empty() { Ok(path) } else { visit(Some(&path)) }
    };
    let paths = std::thread::scope(|s| {
        let mobile = s.spawn(|| run(400));
        [run(1200), mobile.join().unwrap()]
    });
    b.stop();
    if over() {
        return Err("Check stopped. Try again when the app is ready.".into());
    }
    let mut paths = paths.into_iter().collect::<Result<Vec<_>>>()?;
    let mut seen = Vec::new();
    for path in &mut paths {
        path["findings"].as_array_mut().unwrap().retain(|p| {
            let key = (p["what"].clone(), p["where"].clone());
            let unique = !seen.contains(&key);
            seen.push(key);
            unique
        });
    }
    let spec = spec(url, &paths)?;
    Ok(json!({"url":url,"looked":looked,"paths":paths,"spec":spec}))
}

const WAIT: Duration = Duration::from_secs(6);
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn issue(kind: &str, what: &str, site: &str) -> Value {
    let short = |s: &str| {
        if crate::hooks::sensitive(s) || s.contains('?') || (s.contains("://") && s.contains('@')) {
            "Private details hidden".to_owned()
        } else {
            s.chars().take(240).collect::<String>()
        }
    };
    json!({"kind":kind,"what":short(what),"where":short(site)})
}

// Listen only on the sessions we attached ourselves, not on the guard's second
// connection to the same target. Keep neither headers nor query strings.
#[derive(Default)]
pub struct Log(Mutex<HashMap<String, Step>>);
#[derive(Default)]
struct Step {
    problems: Vec<Value>,
    blocked: usize,
    active: bool,
    requests: HashMap<String, (String, String)>,
}
fn source(frame: &Value) -> String {
    let path = text(&frame["url"]).split(['?', '#']).next().unwrap_or_default();
    format!("{path}:{}", frame["lineNumber"].as_u64().unwrap_or_default().saturating_add(1))
}
impl Log {
    pub fn event(&self, s: &str, method: &str, raw: &RawValue) {
        let mut log = self.0.lock().unwrap();
        let Some(step) = log.get_mut(s) else { return };
        match method {
            "Network.requestWillBeSent" | "Page.javascriptDialogOpening" => step.active = true,
            "Network.responseReceived" | "Runtime.exceptionThrown" | "Runtime.consoleAPICalled" | "Network.loadingFailed" => (),
            _ => return,
        }
        if raw.get().len() > 256 * 1024 || step.problems.len() >= 24 {
            return;
        }
        let Ok(p) = serde_json::from_str::<Value>(raw.get()) else { return };
        let id = text(&p["requestId"]);
        let problem = match method {
            "Network.requestWillBeSent" => {
                let req = &p["request"];
                let path = text(&req["url"]).split(['?', '#']).next().unwrap_or_default();
                if p["type"] != "Other" && path.len() <= 2048 && step.requests.len() < 128 {
                    let frame = &p["initiator"]["stack"]["callFrames"][0];
                    let at = if frame["url"].is_string() { source(frame) } else { path.to_owned() };
                    step.requests.insert(id.into(), (path.into(), at));
                }
                return;
            }
            "Network.loadingFailed" | "Network.responseReceived" => {
                let Some((path, at)) = step.requests.remove(id) else { return };
                let status = &p["response"]["status"];
                if status.as_f64() >= Some(400.) {
                    issue("request", &format!("HTTP {status} for {path}"), &at)
                } else if method == "Network.loadingFailed" {
                    let error = text(&p["errorText"]);
                    if error.starts_with("net::ERR_CONNECTION_") || error == "net::ERR_EMPTY_RESPONSE" {
                        issue("request", &format!("{error} for {path}"), &at)
                    } else {
                        step.blocked += 1;
                        return;
                    }
                } else {
                    return;
                }
            }
            "Runtime.exceptionThrown" => {
                let d = &p["exceptionDetails"];
                let msg = text(&d["exception"]["description"]).lines().next().unwrap_or_else(|| text(&d["text"]));
                issue("exception", msg, &source(d))
            }
            "Runtime.consoleAPICalled" if p["type"] == "error" => {
                let msg = p["args"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|arg| arg["value"].as_str().unwrap_or_else(|| text(&arg["description"])))
                    .collect::<Vec<_>>()
                    .join(" ");
                issue("console", &format!("Console error: {msg}"), &source(&p["stackTrace"]["callFrames"][0]))
            }
            _ => return,
        };
        step.problems.push(problem);
    }
}

#[allow(clippy::too_many_arguments)]
fn walk(
    b: &Browser,
    id: &Value,
    url: &str,
    width: u32,
    over: &impl Fn() -> bool,
    first: Option<&Value>,
    looked: bool,
    ws: &Workspace,
) -> Result<Value> {
    b.call(None, "Browser.setDownloadBehavior", json!({"behavior":"deny","browserContextId":id}), WAIT)?;
    let t = b.call(None, "Target.createTarget", json!({"url":"about:blank","browserContextId":id,"newWindow":true}), WAIT)?;
    let tab = session::attach(b, text(&t["targetId"]))?;
    b.page_access(&tab.target, url, true, true)?;
    let log = &b.qa.get().unwrap().0;
    log.lock().unwrap().insert(tab.session.clone(), Step::default());
    let call = |method, params| -> Result<Value> {
        let raw = b.call_until(Some(&tab.session), method, params, WAIT, over)?;
        serde_json::from_str(raw.get()).map_err(|e| e.to_string())
    };
    call("Runtime.enable", json!({}))?;
    call("Network.enable", json!({"maxResourceBufferSize":1000000,"maxTotalBufferSize":2000000}))?;
    call("Emulation.setDeviceMetricsOverride", json!({"width":width,"height":800,"deviceScaleFactor":1,"mobile":false}))?;
    let nav = call("Page.navigate", json!({"url":url}))?;
    if nav["errorText"].is_string() {
        return Err("Could not load the app. Check the address and server.".into());
    }
    let world = call("Page.createIsolatedWorld", json!({"frameId":nav["frameId"]}))?["executionContextId"].clone();
    let eval = |expr: &str| -> Result<Value> {
        let r = call("Runtime.evaluate", json!({"expression":expr,"contextId":world,"awaitPromise":true,"returnByValue":true}))?;
        r["result"].get("value").cloned().ok_or("The page changed during the check. Try again.".into())
    };
    if eval(PROBE)? != true {
        return Err("The app did not finish loading.".into());
    }
    let page = call("Network.getResponseBody", json!({"requestId":nav["loaderId"]})).unwrap_or_default();
    let mut findings = Vec::new();
    let mut steps: Vec<Value> = Vec::new();
    let mut blocked = 0;
    for after in 0..=10 {
        let settle = Instant::now();
        let mut state = loop {
            let state = eval("qa.inspect()")?;
            if log.lock().unwrap()[&tab.session].requests.is_empty() || settle.elapsed() > Duration::from_secs(2) {
                break state;
            }
        };
        let mut step = {
            let mut log = log.lock().unwrap();
            let slot = log.get_mut(&tab.session).unwrap();
            let mut step = std::mem::take(slot);
            std::mem::swap(&mut slot.requests, &mut step.requests);
            step
        };
        blocked += step.blocked;
        if step.blocked > 0 {
            // The app can call console.error itself when our gate refuses a request.
            step.problems.retain(|p| p["kind"] == "request");
        }
        if !step.active && step.problems.is_empty() && state["dead"] == true {
            let at = &steps[after - 1]["selector"];
            let expr = format!("({LISTENS})({at})");
            let r = call("Runtime.evaluate", json!({"expression":expr,"includeCommandLineAPI":true,"returnByValue":true}))?;
            if r["result"]["value"] == false {
                step.problems.push(issue("button", "Nothing happens when this button is pressed", text(at)));
            }
        }
        step.problems.append(state["issues"].as_array_mut().unwrap());
        if after == 0 {
            let ax = call("Accessibility.getFullAXTree", json!({}))?;
            for n in ax["nodes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|n| {
                    n["ignored"] == false
                        && text(&n["name"]["value"]).trim().is_empty()
                        && matches!(
                            text(&n["role"]["value"]),
                            "button" | "textbox" | "searchbox" | "checkbox" | "combobox" | "link" | "radio" | "switch"
                        )
                })
                .take(12)
            {
                let obj = call("DOM.resolveNode", json!({"backendNodeId":n["backendDOMNodeId"],"executionContextId":world}))?;
                let r = call(
                    "Runtime.callFunctionOn",
                    json!({"objectId":obj["object"]["objectId"],"functionDeclaration":"function(){return qa.selector(this)}","returnByValue":true}),
                )?;
                if let Some(at) = r["result"]["value"].as_str() {
                    step.problems.push(issue("name", &format!("No screen reader name for this {}", text(&n["role"]["value"])), at));
                }
            }
        }
        let mut shot = None;
        for mut p in step.problems {
            if findings.len() >= 24 || findings.iter().any(|q: &Value| q["what"] == p["what"] && q["where"] == p["where"]) {
                continue;
            }
            p["after"] = json!(after);
            if let Some(id) =
                text(&p["where"]).strip_prefix('#').filter(|id| id.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_')))
            {
                let needle = format!("id=\"{id}\"");
                if let Some((line, _)) = text(&page["body"]).lines().enumerate().find(|(_, s)| s.contains(&needle)) {
                    p["source"] = json!(format!("{url}:{}", line + 1));
                }
            }
            if let Some(first) = first {
                if !first["steps"].as_array().unwrap().starts_with(&steps) || !first["findings"].as_array().unwrap().contains(&p) {
                    continue;
                }
                if shot.is_none() {
                    let image = call("Page.captureScreenshot", json!({"format":"jpeg","quality":80}))?;
                    shot = Some(
                        blobs::keep(ws, "image/jpeg", "check.jpg", &script::decode(text(&image["data"]))?, false).map_err(|e| e.message)?,
                    );
                }
                p["picture"] = json!(shot);
            }
            findings.push(p);
        }
        if let Some(first) = first
            && first["findings"].as_array().unwrap().iter().all(|p| p["after"].as_u64() <= Some(after as u64))
        {
            break;
        }
        if after == 10 || looked {
            break;
        }
        let action = eval("qa.next()")?;
        if action.is_null() {
            break;
        }
        match text(&action["do"]) {
            "click" => {
                for kind in ["mousePressed", "mouseReleased"] {
                    call("Input.dispatchMouseEvent", json!({"type":kind,"x":action["x"],"y":action["y"],"button":"left","clickCount":1}))?;
                }
            }
            _ => {
                if let Some(value) = action["value"].as_str() {
                    call("Input.insertText", json!({"text":value}))?;
                }
                for kind in ["rawKeyDown", "keyUp"] {
                    call("Input.dispatchKeyEvent", json!({"type":kind,"key":"Tab","code":"Tab","windowsVirtualKeyCode":9}))?;
                }
            }
        }
        steps.push(json!({"do":action["do"],"selector":action["selector"],"value":action["value"],"say":action["say"]}));
    }
    let mut path = first.cloned().unwrap_or_else(|| json!({"width":width,"steps":steps,"blocked":blocked}));
    path["findings"] = json!(findings);
    Ok(path)
}

const LISTENS: &str = r#"(selector => {
    let e = document.querySelector(selector)
    if (!e) return true
    for (; e; e = e.parentNode)
        if (Object.keys(getEventListeners(e)).some(k => /click|mouse|pointer|touch/.test(k))) return true
    return !!getEventListeners(window).click
})"#;

// In an isolated world. The page sees ordinary keystrokes and clicks, not a
// script that hands it its own idea of a successful test.
const PROBE: &str = r##"(async () => {
    if (document.readyState !== 'complete') await Promise.race([
        new Promise(ok => addEventListener('load',ok,{once:true})),
        new Promise(ok => setTimeout(ok,4200))
    ])
    if (!document.body || document.readyState !== 'complete') return false
    const used = new Set(), phone = innerWidth === 400
    let changed = false, last, timer, quiet
    new MutationObserver(() => { changed = true; quiet?.() })
        .observe(document,{subtree:true,attributes:true,childList:true,characterData:true})
    function settle() {
        return new Promise(ok => {
            const end = performance.now() + 700
            quiet = () => {
                clearTimeout(timer)
                timer = setTimeout(() => { quiet = null; ok() },Math.min(120,end-performance.now()))
            }
            quiet()
        })
    }
    function selector(e) {
        const path = []
        while (e?.localName && path.length < 20) {
            if (e.id && e.id.length < 80 && document.querySelectorAll('#'+CSS.escape(e.id)).length === 1) {
                path.unshift('#'+CSS.escape(e.id))
                break
            }
            path.unshift(CSS.escape(e.localName)+':nth-child('+([...e.parentNode.children].indexOf(e)+1)+')')
            e = e.parentElement
        }
        const s = path.join(' > ')
        return s && s.length <= 240 ? s : null
    }
    const visible = e => !e.closest('[inert],[aria-disabled=true]') && !e.matches(':disabled')
        && e.checkVisibility({visibilityProperty:true,opacityProperty:true}) && e.offsetWidth && e.offsetHeight
    const controls = 'button,input,textarea,select,a[href],[role=button],[role=link]'
    const desktop = 'textarea,input:not([type]),input:is([type=text],[type=email],[type=search],[type=number])'
    const press = 'button,[role=button],input[type=button]'
    const all = s => [...document.querySelectorAll(s)].slice(0,200).filter(visible)
    globalThis.qa = { selector,
        async inspect() {
            await settle()
            const issues = []
            const add = (kind,what,at) => at && issues.length < 20 && issues.push({kind,what,where:at})
            if (last?.value && document.querySelector(last.selector)?.value === '')
                add('input','The field emptied after typing and pressing Tab',last.selector)
            if (phone && document.documentElement.scrollWidth > document.documentElement.clientWidth + 2
                && !['hidden','clip'].includes(getComputedStyle(document.documentElement).overflowX)) {
                const wide = [...document.body.querySelectorAll('*')].slice(0,2000)
                    .find(e => {
                        const rect = e.getBoundingClientRect()
                        const leaks = getComputedStyle(e).overflowX === 'visible' && e.scrollWidth > e.clientWidth
                        return Math.max(rect.right, leaks ? rect.x+e.scrollWidth : 0) > document.documentElement.clientWidth + 2
                    })
                add('layout','Page scrolls sideways at 400 px',selector(wide || document.body))
            }
            if (!phone && last?.do === 'tab') for (const e of all(controls)) {
                if (e.tabIndex < 0 && !e.matches(':focus') &&
                    !e.closest('[role=grid],[role=toolbar],[role=menu],[role=listbox],[role=tablist],[role=radiogroup]'))
                    add('keyboard','Not in the Tab order',selector(e))
            }
            return {issues,dead:last?.do === 'click' && !changed}
        },
        next() {
            if (!phone && !last) return last = {do:'tab',say:'Press Tab'}
            for (const e of all(phone ? press : desktop+','+press)) {
                const at = selector(e)
                if (!at || used.has(at) || document.querySelector(at) !== e) continue
                used.add(at)
                if (e.matches(desktop)) {
                    const value = e.type === 'email' ? 'test@example.invalid' : e.type === 'number' ? '3' : 'River'
                    if (e.type === 'number' && (e.min || e.max || e.step)) continue
                    if (e.value || e.readOnly || e.pattern || e.maxLength >= 0 && e.maxLength < value.length) continue
                    e.focus()
                    if (!e.matches(':focus') || e.value) continue
                    return last = {do:'fill',value,selector:at,say:'Type '+value+' in '+at+' and press Tab'}
                }
                const label = (e.getAttribute('aria-label') || e.innerText || e.value || '').trim().slice(0,60)
                if (!label || e.closest('a,form') && e.type !== 'button' || e.form && e.type !== 'button'
                    || e.matches('[popovertarget],[commandfor]') || /delete|buy|pay|submit|send|publish|remove|sign out|log out/i.test(label)) continue
                e.scrollIntoView({block:'center',behavior:'instant'})
                const r = e.getBoundingClientRect(), x = r.x+r.width/2, y = r.y+r.height/2
                if (!e.contains(document.elementFromPoint(x,y))) continue
                changed = false
                return last = {do:'click',selector:at,say:'Click '+label+' ('+at+')',x,y}
            }
            return null
        }
    }
    return true
})()"##;

// Page strings occur only as JSON values. Keep labels, diagnostics and
// temporary picture ids out of files that might go into source control.
fn spec(url: &str, paths: &[Value]) -> serde_json::Result<String> {
    let journeys: Vec<_> = paths
        .iter()
        .map(|p| {
            let steps: Vec<_> = p["steps"].as_array().unwrap().iter().map(|s| json!([s["do"], s["selector"], s["value"]])).collect();
            let checks: Vec<_> = p["findings"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|f| matches!(text(&f["kind"]), "keyboard" | "name" | "button"))
                .map(|f| json!([f["after"], f["kind"], f["where"]]))
                .collect();
            json!({"width":p["width"],"steps":steps,"checks":checks})
        })
        .collect();
    let data = serde_json::to_string(&journeys)?;
    Ok(format!(
        "import {{ test, expect }} from '@playwright/test'\nconst url = {}\nconst journeys = {data}\nconst listens = {LISTENS}\n{SPEC}",
        json!(url)
    ))
}

const SPEC: &str = r#"
// For a test site only. GET can still change server state.
for (const {width, steps, checks} of journeys) test('App at ' + width + ' px', async ({ browser }) => {
  const context = await browser.newContext({ viewport: {width, height:800}, serviceWorkers:'block', acceptDownloads:false })
  try {
    await context.routeWebSocket(/.*/, ws => ws.close())
    await context.addInitScript(() => {
      for (const k of ['WebTransport','RTCPeerConnection','webkitRTCPeerConnection'])
        Object.defineProperty(globalThis, k, {value:undefined, configurable:false, writable:false})
    })
    await context.route('**/*', async route => {
      const r = route.request(), u = new URL(r.url())
      if (!['http:', 'https:'].includes(u.protocol) || u.origin !== new URL(url).origin || u.username || u.password || r.method() !== 'GET' ||
          Object.keys(r.headers()).some(h => /method/i.test(h)) ||
          (r.isNavigationRequest() && r.url() !== url)) return route.abort()
      // route.continue would allow a server to redirect outside the named site.
      const response = await route.fetch({maxRedirects:0})
      if (response.status() >= 300 && response.status() < 400) return route.abort()
      await route.fulfill({response})
    })
    const page = await context.newPage()
    const cdp = await context.newCDPSession(page)
    const errors = []
    page.on('pageerror', e => errors.push(e.message))
    page.on('console', m => {
      if (m.type() === 'error' && !m.text().startsWith('Failed to load resource:')) errors.push(m.text())
    })
    page.on('response', r => { if (r.status() >= 400) errors.push(r.status() + ' ' + new URL(r.url()).pathname) })
    await page.goto(url)
    for (let i = 0; i <= steps.length; i++) {
      const [action, selector, value] = steps[i-1] || []
      const el = selector && page.locator('css=' + selector)
      if (action === 'click') await el.click()
      if (action === 'fill') {
        await expect(el).toHaveValue('')
        await el.focus()
        await page.keyboard.insertText(value)
      }
      if (action === 'tab' || action === 'fill') await page.keyboard.press('Tab')
      await page.evaluate(() => new Promise(ok => requestAnimationFrame(() => requestAnimationFrame(() => ok()))))
      if (action === 'fill') await expect(el).not.toHaveValue('')
      if (width === 400) expect(await page.evaluate(() => {
        const root = document.documentElement
        return ['hidden','clip'].includes(getComputedStyle(root).overflowX) || root.scrollWidth <= root.clientWidth + 2
      })).toBe(true)
      for (const [after, kind, at] of checks) {
        if (after !== i) continue
        const target = page.locator('css=' + at)
        if (kind === 'name') await expect(target).toHaveAccessibleName(/\S/)
        if (kind === 'keyboard') expect(await target.evaluate(node => node.tabIndex)).toBeGreaterThanOrEqual(0)
        if (kind === 'button') {
          const {result} = await cdp.send('Runtime.evaluate', {
            expression:'(' + listens + ')(' + JSON.stringify(at) + ')', includeCommandLineAPI:true
          })
          expect(result.value, 'Click handler for ' + at).toBe(true)
        }
      }
    }
    await page.waitForLoadState('networkidle')
    expect(errors).toEqual([])
  } finally { await context.close() }
})
"#;
