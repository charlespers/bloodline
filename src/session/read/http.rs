//! Only unsigned GETs. No jar, referer, automatic redirects or retry under a different identity.
use super::*;
use crate::markdown;
use crate::workspace::parts::asks;
use crate::workspace::parts::reel;
use reqwest::{blocking::Client, header::*};
use std::io::Read as _;

static CLIENT: LazyLock<Result<Client>> = LazyLock::new(|| {
    Client::builder()
        .user_agent(concat!("Bloodline/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .pool_max_idle_per_host(2)
        .pool_idle_timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())
});

const LIMIT: usize = 8 << 20;

pub(super) fn check(url: &Url) -> Result<()> {
    if url.as_str().len() > 8192 {
        return Err("This address is too long.".into());
    }
    if !matches!(url.scheme(), "http" | "https") || !url.username().is_empty() || url.password().is_some() {
        return Err("read takes http and https addresses without a sign-in.".into());
    }
    if asks::paused() || asks::blocked(url.as_str()) {
        return Err("This read is blocked.".into());
    }
    Ok(())
}

pub(super) struct Site {
    pub slots: Slots,
    after: Mutex<Instant>,
}

impl Default for Site {
    fn default() -> Self {
        Self { slots: Slots::default(), after: Mutex::new(Instant::now()) }
    }
}

impl Site {
    pub fn ready(&self) -> Result<()> {
        if Instant::now() >= *self.after.lock().unwrap() { Ok(()) } else { Err("This site asked us to wait. Try again later.".into()) }
    }

    pub fn get(&self, url: &Url, args: &ReadArgs, end: Instant, fox: bool) -> Result<Response> {
        check(url)?;
        self.ready()?;
        let sent = Instant::now();
        let mut r =
            CLIENT.as_ref().map_err(Clone::clone)?.get(url.clone()).timeout(end.saturating_duration_since(sent)).send().map_err(|e| {
                if e.is_connect() { "Cannot connect. Check the address and server.".into() } else { e.without_url().to_string() }
            })?;
        let status = r.status().as_u16();
        let h = r.headers();
        if matches!(status, 429 | 503) || h.contains_key(RETRY_AFTER) {
            let delay = h
                .get(RETRY_AFTER)
                .and_then(|h| h.to_str().ok())
                .and_then(|v| {
                    v.parse::<u64>().ok().or_else(|| {
                        httpdate::parse_http_date(v).ok().map(|t| t.duration_since(SystemTime::now()).unwrap_or_default().as_secs())
                    })
                })
                .unwrap_or(30);
            let mut until = self.after.lock().unwrap();
            *until = (*until).max(Instant::now() + Duration::from_secs(delay.min(86400)));
        }
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let next = h.get(LOCATION).and_then(|v| v.to_str().ok()).and_then(|v| url.join(v).ok()).ok_or("No usable redirect address.")?;
            return Ok(Response::Redirect(next));
        }
        let local = status == 200 && !h.contains_key(CONTENT_SECURITY_POLICY);
        let mut cache = if status == 200 { freshness(h, sent) } else { None };
        let mime =
            h.get(CONTENT_TYPE).and_then(|h| h.to_str().ok()).unwrap_or("text/html").split(';').next().unwrap().trim().to_ascii_lowercase();
        let html = matches!(mime.as_str(), "text/html" | "application/xhtml+xml");
        if !html && !mime.starts_with("text/") && mime != "application/json" && !mime.ends_with("+json") {
            let hint = if status == 200 { " For a file link use approve(locator,reason,{download:true})." } else { "" };
            return Err(format!("Cannot read {mime} as text (status {status}).{hint}"));
        }
        let mut body = Vec::with_capacity(r.content_length().unwrap_or(8192).min(LIMIT as u64) as usize);
        r.by_ref().take(LIMIT as u64 + 1).read_to_end(&mut body).map_err(|e| e.to_string())?;
        if body.len() > LIMIT {
            return Err("This page is over 8 MiB.".into());
        }
        check(url)?;
        let Ok(body) = String::from_utf8(body) else {
            if status != 200 {
                return Err(format!("Page returned status {status}."));
            }
            return Ok(Response::Render("text encoding"));
        };
        if html {
            let lead = body[..body.floor_char_boundary(4096.min(body.len()))].to_ascii_lowercase();
            if [
                "verify you are human",
                "checking your browser",
                "just a moment",
                "are you a robot",
                "captcha",
                "cdn-cgi/challenge",
                "robots denied",
            ]
            .iter()
            .any(|p| lead.contains(p))
            {
                return Err("The site asked for a bot check. Nothing else was requested.".into());
            }
        }
        // Some local development servers accept only a browser. Never retry a public refusal.
        if status == 403 && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")) {
            return Ok(Response::Render("status 403"));
        }
        if fox && html && status == 200 {
            return Ok(Response::Render("selected browser"));
        }
        // A part he names is that part and nothing else.
        let video = html && status == 200 && args.selector.is_none() && reel::shows(&body);
        let mut page = Page { url: url.to_string(), status, content: body, ..Default::default() };
        if html {
            match markdown::extract(&mut page, url, args.selector.as_deref(), args.main, local)? {
                markdown::Draw::Chrome if status == 200 => return Ok(Response::Render("page script")),
                _ if status == 200 && page.content.trim_end_matches(['.', '…']).eq_ignore_ascii_case("loading") => {
                    return Ok(Response::Render("loading screen"));
                }
                markdown::Draw::Offline => cache = None,
                _ => {}
            }
        }
        if video {
            page.video = markdown::captions(url.as_str(), || Instant::now() > end).unwrap_or_default();
            if reel::lacks(&page.video) {
                return Ok(Response::Render("its video"));
            }
            reel::join(&mut page);
        }
        Ok(Response::Page(page, cache, String::new()))
    }
}

pub(super) enum Response {
    Redirect(Url),
    Page(Page, Option<Fresh>, String),
    Render(&'static str),
}

pub(super) struct Fresh {
    pub until: Instant,
    pub offset_only: bool,
}

// Cache only explicit freshness. A page without cache instructions can still be
// continued by its own thread, as before. A prohibition applies to both.
fn freshness(h: &HeaderMap, sent: Instant) -> Option<Fresh> {
    if [VARY, PRAGMA, SET_COOKIE].iter().any(|key| h.contains_key(key)) {
        return None;
    }
    let mut lifetime = None;
    for value in h.get_all(CACHE_CONTROL) {
        for field in value.to_str().ok()?.split(',') {
            let field = field.trim().to_ascii_lowercase();
            if let Some(s) = field.strip_prefix("max-age=")
                && lifetime.is_none()
            {
                lifetime = Some(s.trim_matches('"').parse::<u64>().ok()?);
            } else if !matches!(field.as_str(), "public" | "must-revalidate" | "immutable") {
                return None;
            }
        }
    }
    let now = SystemTime::now();
    let date = |k| httpdate::parse_http_date(h.get(k)?.to_str().ok()?).ok();
    let when = if h.contains_key(DATE) { date(DATE)? } else { now };
    if lifetime.is_none() && h.contains_key(EXPIRES) {
        lifetime = Some(date(EXPIRES)?.duration_since(when).ok()?.as_secs());
    }
    if let Some(secs) = lifetime {
        let age = h.get(AGE).map_or(Some(0), |s| s.to_str().ok()?.parse::<u64>().ok())?;
        let elapsed = now.duration_since(when).unwrap_or_default().as_secs();
        let left = secs.checked_sub(age.max(elapsed))?.min(30);
        return Some(Fresh { until: sent + Duration::from_secs(left), offset_only: false });
    }
    Some(Fresh { until: sent + Duration::from_secs(300), offset_only: true })
}
