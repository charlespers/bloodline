//! Getting a page without him, for the routines and for what he watches: plainly when that is enough, and in a Chrome without a window
//! when it isn't. Neither sends anything but the reading of it.
use super::asks;
use crate::browser::Browser;
use crate::login::{self, Taken};
use crate::paths::{self, TempDir};
use crate::session;
use crate::workspace::Fault;
use serde_json::{Value, json};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

const WAIT: Duration = Duration::from_secs(10);
pub const LOGIN: &str = "The page wants a sign-in.";
const CONSENT: &str = "The site shows a question about cookies in its place.";
const CAPTCHA: &str = "The site checks for programs before it shows this page.";
const MAINTENANCE: &str = "The site is down for maintenance.";
const ERROR_PAGE: &str = "The site shows an error in its place.";
/// What of a page is wanted: all of it, or as short HTML what can be seen.
pub const ALL: &str = "document.documentElement.outerHTML";
pub const SEEN: &str = concat!("(", include_str!("../../../ext/eye-read.js"), ")()");
/// Waits until the page has been quiet for a moment, and gives what it is then.
fn settled(what: &str) -> String {
    format!(
        "(async () => {{
  const s = globalThis.__blRead ??= {{ last: performance.now(), end: performance.now() + 9000 }}
  s.watch ??= new MutationObserver(() => (s.last = performance.now())).observe(document, {{ subtree: true, childList: true, characterData: true }}) || true
  while (document.readyState === 'loading' || performance.now() - s.last < 400) {{ if (performance.now() > s.end) break; await new Promise(r => setTimeout(r, 60)) }}
  await new Promise(r => setTimeout(r, 60))
  const html = document.body ? {what} : ''
  return {{ url: location.href, status: performance.getEntriesByType('navigation')[0]?.responseStatus, html: html.length < {MOST} ? html : '', last: performance.now() >= s.end }}
}})()"
    )
}
const MOST: usize = 4 << 20;

pub struct Plain {
    pub status: u64,
    /// Empty when the site says that it is as it was.
    pub body: String,
    pub kind: String,
    pub etag: String,
    pub modified: String,
}
/// What the site says about the page instead of giving it.
pub fn refused(status: u64) -> Result<(), Fault> {
    let (code, why) = match status {
        200..=299 | 304 | 0 => return Ok(()),
        401 => ("sign-in", LOGIN),
        403 | 406 => ("refused", "The site doesn’t let a program look at this page."),
        404 | 410 => ("gone", "The page is gone."),
        429 => ("busy", "The site asked to be looked at less often."),
        _ => return Err(Fault::new("down", format!("The site has an error of its own ({status})."))),
    };
    Err(Fault::new(code, why))
}
/// One GET, without cookies. The two marks are those of the last one.
pub fn plain(url: &str, etag: &str, modified: &str) -> Result<Plain, Fault> {
    let mut cmd = Command::new("curl");
    // -q must come first: never his own curlrc, with its passwords and paths.
    cmd.args(["-q", "-gsSL", "--compressed", "--proto", "=http,https", "--max-redirs", "5", "--max-time", "20"]);
    cmd.args(["--max-filesize", &MOST.to_string()]);
    cmd.args(["-w", "\n%{http_code}\n%{url_effective}\n%{content_type}\n%header{etag}\n%header{last-modified}"]);
    for (name, value) in [("If-None-Match", etag), ("If-Modified-Since", modified)] {
        if !value.is_empty() && !value.chars().any(char::is_control) {
            cmd.arg("-H").arg(format!("{name}: {value}"));
        }
    }
    let out = cmd.arg("--").arg(url).output().map_err(|e| e.to_string())?;
    match out.status.code() {
        Some(0) => (),
        Some(5..=7) => return Err(Fault::new("offline", "No connection to the site.")),
        Some(28) => return Err(Fault::new("offline", "The site didn’t answer in time.")),
        Some(63) => return Err(Fault::new("down", "The page is too large to look at.")),
        _ => return Err(Fault::new("down", format!("The page could not be loaded. {}", String::from_utf8_lossy(&out.stderr).trim()))),
    }
    let all = String::from_utf8_lossy(&out.stdout);
    let [modified, etag, kind, at, status, body] =
        all.rsplitn(6, '\n').collect::<Vec<_>>().try_into().map_err(|_| Fault::new("down", "The answer was cut off."))?;
    redirect(url, at)?;
    let status = status.parse().unwrap_or(0);
    Ok(Plain { status, body: body.into(), kind: kind.into(), etag: etag.into(), modified: modified.into() })
}
/// Whether it led to a sign-in, a bot check or the like instead.
pub fn redirect(original: &str, dest: &str) -> Result<(), Fault> {
    let Ok(url) = url::Url::parse(dest) else { return Ok(()) };
    let path = url.path().to_ascii_lowercase();
    let has = |parts: &str| path.split('/').any(|part| parts.split('|').any(|s| part == s));
    if has("login|sign-in|signin|sign_in|log-in") {
        return Err(Fault::new("sign-in", LOGIN));
    }
    if url::Url::parse(original).is_ok_and(|old| old.host() == url.host() && old.path() == url.path()) {
        return Ok(());
    }
    let host = url.host_str().unwrap_or_default();
    if has("auth|oauth|oauth2|sso|saml|authorize|authenticate") || host.starts_with("accounts.") || host.starts_with("login.") {
        return Err(Fault::new("sign-in", LOGIN));
    }
    if host.starts_with("consent.") || has("consent|cookie-consent") {
        return Err(Fault::new("refused", CONSENT));
    }
    if has("captcha|challenge") || path.contains("cdn-cgi/challenge") {
        return Err(Fault::new("refused", CAPTCHA));
    }
    if has("maintenance|unavailable") {
        return Err(Fault::new("down", MAINTENANCE));
    }
    Ok(())
}

// Look at the page's message, not every mention of an outage or sign-in.
// This also works on the first line of rendered Markdown and plain text.
pub fn gate(lead: &str) -> Result<(), Fault> {
    let lead = lead.trim_start_matches(['#', ' ']).to_lowercase();
    let says = |phrases: &str| phrases.split('|').any(|p| lead.contains(p));
    if says("just a moment|verify you are human|checking your browser|security check|are you a robot|human verification|unusual traffic") {
        return Err(Fault::new("refused", CAPTCHA));
    }
    if says(
        "session expired|session has expired|authentication required|sign in to|log in to|please sign in|please log in|must be signed in",
    ) || matches!(lead.as_str(), "log in" | "sign in" | "login" | "authenticate")
    {
        return Err(Fault::new("sign-in", LOGIN));
    }
    if says("before you continue|cookie consent|we value your privacy|accept cookies to continue|manage your privacy") {
        return Err(Fault::new("refused", CONSENT));
    }
    if lead == "maintenance" || says("under maintenance|down for maintenance|maintenance in progress|be right back|temporarily unavailable")
    {
        return Err(Fault::new("down", MAINTENANCE));
    }
    if says(
        "page not found|internal server error|bad gateway|service unavailable|gateway timeout|too many requests|rate limit exceeded|access denied|403 forbidden|something went wrong",
    ) {
        return Err(Fault::new("down", ERROR_PAGE));
    }
    Ok(())
}

/// One Chrome for all that is looked at together, started only when a page needs it.
#[derive(Default)]
pub struct Chrome(Option<(Arc<Browser>, TempDir)>);
impl Chrome {
    fn get(&mut self) -> paths::Result<Arc<Browser>> {
        if self.0.as_ref().is_none_or(|(b, _)| !b.alive()) {
            let profile = session::profile()?;
            self.0 = Some((Browser::chrome(&profile.0, None, "")?, profile))
        }
        Ok(self.0.as_ref().unwrap().0.clone())
    }
    /// The page as Chrome draws it, once `found` says that what is wanted is there, or when it has stopped loading.
    pub fn drawn(&mut self, url: &str, login: Option<&str>, what: &str, found: impl Fn(&str) -> bool) -> Result<String, Fault> {
        let b = self.get()?;
        let mut at = url.to_string();
        for _ in 0..4 {
            if asks::blocked(&at) {
                return Err(Fault::new("blocked", "You blocked this site."));
            }
            match visit(&b, &at, login, what, &found)? {
                Shown::Page(html, to) => {
                    redirect(url, &to)?;
                    return Ok(html);
                }
                // The fence around a page lets it go to no other site by itself, so that one gets a page of its own.
                Shown::Next(to) => {
                    redirect(url, &to)?;
                    at = to
                }
            }
        }
        Err(Fault::new("down", "The page leads in a circle."))
    }
}
impl Drop for Chrome {
    fn drop(&mut self) {
        if let Some((b, _)) = &self.0 {
            let _ = b.call(None, "Browser.close", json!({}), Duration::from_secs(2));
            b.stop()
        }
    }
}
enum Shown {
    Page(String, String),
    Next(String),
}
fn visit(b: &Arc<Browser>, url: &str, login: Option<&str>, what: &str, found: impl Fn(&str) -> bool) -> Result<Shown, Fault> {
    let address = url::Url::parse(url).map_err(|_| Fault::new("gone", "Check the address."))?;
    let id = b.call(None, "Target.createBrowserContext", json!({}), WAIT)?["browserContextId"].clone();
    let result = (|| {
        b.call(None, "Browser.setDownloadBehavior", json!({"behavior":"deny","browserContextId":id}), WAIT)?;
        let tab = || -> paths::Result<session::Tab> {
            let made = b.call(None, "Target.createTarget", json!({"url":"about:blank","browserContextId":id,"newWindow":true}), WAIT)?;
            session::attach(b, made["targetId"].as_str().ok_or("Chrome opened no page.")?)
        };
        let mut lent = None;
        if let Some(name) = login {
            let locked = |e: String| Fault::new("locked", e);
            if !login::load(name).map_err(locked)?.serves(&address.origin().ascii_serialization()) {
                return Err(Fault::new("sign-in", "The page leads to a site your sign-in isn’t for."));
            }
            let mut taken = Taken::new(name);
            let news = {
                let _lock = login::lock()?;
                taken.share(&[], &Default::default(), false)?
            };
            b.call(None, "Storage.setCookies", json!({"browserContextId":id,"cookies":news.cookies}), WAIT)?;
            if !news.storage.is_empty() {
                let tab = tab()?;
                session::restore(b, &tab, &news.storage, true)?;
                b.call(None, "Target.closeTarget", json!({"targetId":tab.target}), WAIT)?;
            }
            lent = Some((taken, news.storage))
        }
        let tab = tab()?;
        // From here on this page reads and nothing else: see browser.rs.
        b.page_access(&tab.target, address.as_str().split('#').next().unwrap_or_default(), false, false)?;
        let call = |method, params| b.call(Some(&tab.session), method, params, Duration::from_secs(20));
        call("Network.setBypassServiceWorker", json!({"bypass":true}))?;
        let nav = call("Page.navigate", json!({"url":address.as_str()}))?;
        let next = b.page_access(&tab.target, "check", false, false)?;
        if !next.is_empty() {
            return Ok(Shown::Next(next));
        }
        if nav["errorText"].is_string() {
            let offline =
                ["NAME_NOT_RESOLVED", "DISCONNECTED", "CONNECTION_REFUSED"].iter().any(|e| nav["errorText"].as_str().unwrap().contains(e));
            return Err(if offline {
                Fault::new("offline", "No connection to the site.")
            } else {
                Fault::new("down", "The page could not be loaded.")
            });
        }
        let start = Instant::now();
        let (html, to) = loop {
            // Anew each time: a page that goes on by itself has another world.
            let world = call("Page.createIsolatedWorld", json!({"frameId":nav["frameId"]}))?;
            let state = call(
                "Runtime.evaluate",
                json!({"contextId":world["executionContextId"],"expression":settled(what),"awaitPromise":true,"returnByValue":true}),
            );
            let over = start.elapsed() > WAIT;
            let doc = state.map(|mut s| s["result"]["value"].take()).unwrap_or(Value::Null);
            let next = b.page_access(&tab.target, "check", false, false)?;
            if !next.is_empty() {
                return Ok(Shown::Next(next));
            }
            refused(doc["status"].as_u64().unwrap_or(0))?;
            let html = doc["html"].as_str().unwrap_or_default();
            if doc["last"] == true || over || !html.is_empty() && found(html) {
                break (html.to_string(), doc["url"].as_str().unwrap_or(url).to_string());
            }
            std::thread::sleep(Duration::from_millis(250));
        };
        if html.is_empty() {
            return Err(Fault::new("down", "The page didn’t finish loading."));
        }
        // Sites renew a sign-in as it is used. What this visit was given goes back, unless it was signed out.
        if let Some((mut taken, storage)) = lent
            && redirect(url, &to).is_ok()
            && !html.contains(r#"type="password""#)
        {
            let got = b.call(None, "Storage.getCookies", json!({"browserContextId":id}), WAIT)?;
            let cookies: Vec<Value> = got["cookies"].as_array().into_iter().flatten().map(session::cookie).collect();
            let _lock = login::lock()?;
            taken.share(&cookies, &storage, true)?;
        }
        Ok(Shown::Page(html, to))
    })();
    let _ = b.call(None, "Target.disposeBrowserContext", json!({"browserContextId":id}), WAIT);
    result
}
