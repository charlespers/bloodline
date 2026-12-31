//! Public reads. One MCP result in request order, with individual pages as they finish.
use super::*;
use crate::markdown::{self, Page};
use crate::workspace::parts::engines::pick;
use crate::workspace::parts::reel;
use std::io::Write;
use std::sync::LazyLock;
use url::Url;
#[path = "read/http.rs"]
mod http;

static RENDER: LazyLock<String> = LazyLock::new(|| include_str!("read/render.js").replace("CAPTIONS", &reel::in_chrome()));

#[derive(Default)]
pub struct Pages {
    sites: Mutex<HashMap<String, Arc<http::Site>>>,
    cache: Mutex<HashMap<String, (http::Fresh, Arc<Read>)>>,
}
impl Pages {
    pub fn expire(&self) {
        self.cache.lock().unwrap().retain(|_, (f, _)| f.until > Instant::now());
        self.sites.lock().unwrap().retain(|_, s| Arc::strong_count(s) > 1 || !s.ready());
    }
    /// A block or a Forget must not leave a continuation of what it erased.
    pub fn clear(&self) {
        self.cache.lock().unwrap().clear();
    }

    fn keep(&self, key: String, read: Arc<Read>, fresh: Option<http::Fresh>) {
        let mut pages = self.cache.lock().unwrap();
        pages.remove(&key);
        let Some(fresh) = fresh.filter(|f| f.until > Instant::now()) else { return };
        let size = |key: &String, r: &Read| key.capacity() + r.page.content.capacity() + r.page.title.capacity() + r.page.url.capacity();
        let mut bytes = pages.iter().map(|(k, (_, r))| size(k, r)).sum::<usize>() + size(&key, &read);
        if size(&key, &read) > 16 << 20 {
            return;
        }
        while pages.len() >= 256 || bytes > 16 << 20 {
            let Some(oldest) = pages.iter().min_by_key(|(_, (f, _))| f.until).map(|(k, _)| k.clone()) else { return };
            bytes -= size(&oldest, &pages.remove(&oldest).unwrap().1);
        }
        pages.insert(key, (fresh, read));
    }
}

fn address(s: &str) -> Result<Url> {
    if s.len() > 8192 {
        return Err("This address is too long.".into());
    }
    let local = ["localhost", "127.", "[::1]"].iter().any(|l| s.starts_with(l));
    let raw = if s.contains("://") || s.split_once(':').is_some_and(|(_, rest)| !local && !rest.starts_with(|c: char| c.is_ascii_digit())) {
        s.to_string()
    } else {
        format!("{}{s}", if local { "http://" } else { "https://" })
    };
    let url = Url::parse(&raw).map_err(|_| "Check the web address.")?;
    http::check(&url)?;
    Ok(url)
}

struct Read {
    page: Page,
    /// Fully formatted, like pick::Read's: blank, or " (read with Chrome: why)".
    note: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ReadArgs {
    urls: Vec<String>,
    selector: Option<String>,
    #[serde(default)]
    main: bool,
    #[serde(default)]
    offset: usize,
    max: Option<usize>,
}

pub struct Progress<'a> {
    pub out: &'a Out,
    pub meta: &'a Value,
}
impl Progress<'_> {
    fn page(&self, count: usize, total: usize, text: &str) -> bool {
        let params = json!({"progressToken":self.meta["progressToken"], "progress":count, "total":total, "message":text});
        let notice = json!({"jsonrpc":"2.0","method":"notifications/progress","params":params});
        writeln!(self.out.lock().unwrap(), "{notice}").is_ok()
    }
}

impl Daemon {
    pub(super) fn read(&self, thread: &str, mut args: ReadArgs, progress: Option<Progress>) -> Result<Answer> {
        let total = args.urls.len();
        if !(1..=200).contains(&total) {
            return Err("Give 1 to 200 addresses.".into());
        }
        if args.max == Some(0) {
            return Err("Give a positive character limit.".into());
        }
        let stream = progress.as_ref().is_some_and(|p| p.meta["bloodline/stream"] == true);
        // Bound the combined reply. Each cut gives the next offset.
        if !stream {
            args.max = Some(args.max.unwrap_or(8000).min((4 << 20) / total));
        }
        let limit = paths::config()?.max_reads;
        let fox = self.thread(thread).session.lock().unwrap().engine() == "firefox";
        let workers = limit.clamp(1, 16).min(total);
        // Interleave sites. A long list from a busy host must not hide the next host.
        let mut ranks = HashMap::new();
        let mut work: Vec<_> = args
            .urls
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let url = address(s);
                let n = ranks.entry(url.as_ref().map(|u| u.origin()).ok()).or_insert(0);
                *n += 1;
                (*n, i, url)
            })
            .collect();
        work.sort_by_key(|(rank, _, _)| *rank);
        let queue = Mutex::new(work.into_iter());
        let mut pages = if stream { Vec::new() } else { vec![String::new(); total] };
        let mut failed = true;
        thread::scope(|scope| {
            let (send, recv) = mpsc::sync_channel(workers);
            for _ in 0..workers {
                let (queue, args, send) = (&queue, &args, send.clone());
                scope.spawn(move || {
                    loop {
                        let Some((_, i, url)) = queue.lock().unwrap().next() else { break };
                        let page = match url {
                            Ok(url) => self.read_one(thread, url, args, limit, fox).map_err(|e| format!("# {}\nError: {e}", args.urls[i])),
                            Err(e) => Err(format!("# Address {}\nError: {e}", i + 1)),
                        };
                        if send.send((i, page)).is_err() {
                            break;
                        }
                    }
                });
            }
            drop(send);
            for (n, (i, page)) in recv.into_iter().enumerate() {
                failed &= page.is_err();
                let text = page.unwrap_or_else(|e| e);
                if progress.as_ref().is_some_and(|p| !p.page(n + 1, total, &text)) {
                    break;
                }
                if !stream {
                    pages[i] = text
                }
            }
        });
        Ok(Answer { failed, text: pages.join("\n\n---\n\n"), images: Vec::new() })
    }
    fn read_one(&self, thread: &str, mut url: Url, args: &ReadArgs, limit: usize, fox: bool) -> Result<String> {
        let key = json!([thread, fox, url.as_str(), args.selector, args.main]).to_string();
        let kept = self
            .pages
            .cache
            .lock()
            .unwrap()
            .get(&key)
            .filter(|(fresh, _)| (!fresh.offset_only || args.offset > 0) && fresh.until > Instant::now())
            .map(|(_, r)| r.clone());
        if let Some(r) = kept {
            http::check(&url)?;
            return Ok(Self::show(&r, args));
        }
        let mut end = None;
        for hop in 0..=5 {
            let site = self.pages.sites.lock().unwrap().entry(url.origin().ascii_serialization()).or_default().clone();
            let fetch = || -> Result<http::Response> {
                let end = *end.get_or_insert_with(|| Instant::now() + Duration::from_secs(12));
                if Instant::now() >= end {
                    return Err("Timed out waiting to read.".into());
                }
                let response = site.get(&url, args, end)?;
                let http::Response::Render(why) = response else { return Ok(response) };
                http::check(&url)?;
                let site = url.origin().ascii_serialization();
                let remembered = (!fox).then(|| pick::choice(&self.workspace, &site)).flatten();
                let engine = if fox { "firefox" } else { remembered.unwrap_or("chrome") };
                let page = self.render(&url, args, engine)?;
                if !fox {
                    pick::remember_choice(&self.workspace, &url, engine, why);
                }
                let reason = if remembered.is_some() { "worked here before".into() } else { why.to_string() };
                Ok(http::Response::Page(Read { page, note: format!(" (read with {}: {reason})", name_of(engine)) }, None))
            };
            let load = || self.reading.with(limit, || false, fetch);
            let loaded = site.slots.with(2, || false, load).flatten().unwrap()?;
            match loaded {
                http::Response::Redirect(next) => {
                    http::check(&next)?;
                    url = next
                }
                http::Response::Page(read, fresh) => {
                    http::check(&url)?;
                    let read = Arc::new(read);
                    let shown = Self::show(&read, args);
                    let keep = fresh.filter(|_| hop == 0);
                    self.pages.keep(key, read, keep);
                    return Ok(shown);
                }
                http::Response::Render(_) => unreachable!(),
            }
        }
        Err("Too many redirects.".into())
    }

    fn show(read: &Read, args: &ReadArgs) -> String {
        let page = &read.page;
        let max = args.max.unwrap_or(8000);
        let rest = page.content.char_indices().nth(args.offset).map_or("", |(i, _)| &page.content[i..]);
        let mut end = rest.char_indices().nth(max).map_or(rest.len(), |(i, _)| i);
        if end < rest.len()
            && let Some(line) = rest[..end].rfind('\n')
            && line > end / 2
        {
            end = line
        }
        let mut out = format!("# {}\n{}", if page.title.is_empty() { &page.url } else { &page.title }, page.url);
        if page.status >= 400 {
            out += &format!(" (status {})", page.status)
        }
        out += &read.note;
        out.push_str("\n\n");
        out.push_str(&rest[..end]);
        if end < rest.len() {
            out += &format!(
                "\n\n… {} more characters: read this address again with offset {}",
                rest[end..].chars().count(),
                args.offset + rest[..end].chars().count()
            )
        }
        out
    }

    fn render(&self, url: &Url, args: &ReadArgs, engine: &str) -> Result<Page> {
        let mut session = Session::load(&format!("read-{}", paths::random()));
        session.saved.engine = engine.into();
        session.saved.read_only = true;
        let session = Mutex::new(session);
        let code = format!("const url={}, selector={};\n{}", json!(url.as_str()), json!(args.selector), RENDER.as_str());
        let script = Script {
            code,
            tab: None,
            cancelled: Arc::default(),
            end: Arc::new(Mutex::new(Instant::now() + Duration::from_secs(40))),
            job: String::new(),
            thread: String::new(),
            asking: Arc::default(),
            asks: self.asks.clone(),
            log: Arc::default(),
        };
        let out = script::run(&script, &session, &self.engines, mpsc::channel());
        session.into_inner().unwrap().close();
        if let Some(e) = out.error {
            return Err(e.lines().next().unwrap_or_default().into());
        }
        let mut page: Page = serde_json::from_str(&out.text).map_err(|e| e.to_string())?;
        let at = address(&page.url)?;
        markdown::extract(&mut page, &at, args.selector.as_deref(), args.main, false)?;
        reel::join(&mut page);
        Ok(page)
    }
}

fn name_of(engine: &str) -> &'static str {
    match engine {
        "chrome" => "Chrome",
        "firefox" => "Firefox",
        crate::browser::light::NAME => "Lightpanda",
        _ => "Blood",
    }
}
