//! Markdown from a public reply, a routine, or the DOM of a running page.
use crate::paths::{self, Result, TempDir};
use scraper::{ElementRef, Html, Selector};
use serde::Deserialize;
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use url::Url;

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub struct Page {
    pub url: String,
    pub status: u16,
    pub title: String,
    pub content: String,
    /// What reel.js says of its video.
    #[serde(rename = "data")]
    pub video: serde_json::Value,
    #[serde(skip)]
    pub unsettled: bool,
}

fn run(target: &str, selector: Option<&str>, main: bool, more: &[&str], over: impl Fn() -> bool + Sync) -> Result<Page> {
    let mut command = Command::new(paths::blood()?);
    command.args(["markdown", target]).args(more);
    render(command, Stdio::null(), selector, main, over)
}
fn render(mut command: Command, input: Stdio, selector: Option<&str>, main: bool, over: impl Fn() -> bool + Sync) -> Result<Page> {
    // Its own limit holds: it stops the page's scripts from another process.
    command.args(["--json", "--no-images", "--timeout", "12000"]);
    if let Some(s) = selector {
        command.args(["--selector", s]);
    }
    if main {
        command.arg("--main-only");
    }
    let out = paths::fed(&mut command, input, over).map_err(|e| e.to_string())?;
    let said = String::from_utf8_lossy(&out.stderr);
    if !out.status.success() {
        return Err(said.trim().lines().last().unwrap_or("blood-browser failed").chars().take(300).collect());
    }
    let mut page: Page = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    page.unsettled = said.contains("did not settle");
    page.content = page.content.trim().into();
    Ok(page)
}
/// The captions of its video, in a load of their own: any script at all makes Blood four times slower on a long page.
pub fn captions(url: &str, over: impl Fn() -> bool + Sync) -> Result<serde_json::Value> {
    let mut command = Command::new(paths::blood()?);
    command.args(["render", url, "--outputs", "data", "--script", &crate::workspace::parts::reel::in_blood()]);
    Ok(render(command, Stdio::null(), None, false, over)?.video["data"].take())
}
pub fn fetch(url: &str, selector: Option<&str>, main: bool) -> Result<Page> {
    let start = Instant::now();
    run(url, selector, main, &[], || start.elapsed() > Duration::from_secs(40))
}
/// The page as its server sends it, without running its scripts: a sixth of the time, and most of the text.
pub fn plain(url: &str, over: impl Fn() -> bool + Sync) -> Result<Page> {
    run(url, None, false, &["--no-js", "--block", "image", "--block", "font", "--block", "media"], over)
}
/// HTML a page already has. Its scripts don't run again.
pub fn convert(html: &str, url: &str, selector: Option<&str>, main: bool, over: impl Fn() -> bool + Sync) -> Result<String> {
    let dir = TempDir::new()?; // private: the page may be a signed-in one
    let file = dir.0.join("page.html");
    let parts = with_base(html, url);
    paths::write_private(&file, parts.as_bytes())?;
    let page = run(
        &format!("file://{}", file.display()),
        selector,
        main,
        &["--no-js", "--block", "image", "--block", "font", "--block", "media"],
        over,
    )?;
    Ok(page.content)
}

fn with_base(html: &str, url: &str) -> String {
    let base = format!("<base href=\"{}\">", url.replace('&', "&amp;").replace('"', "&quot;"));
    let lower = html.to_ascii_lowercase();
    let at = lower.find("<head").and_then(|i| lower[i..].find('>').map(|j| i + j + 1)).unwrap_or(0);
    if lower.contains("<base ") { html.to_string() } else { [&html[..at], &base, &html[at..]].concat() }
}

// For self-contained scripts, use Blood's virtual clock on the answer we
// already have. No second GET, network, home directory or page text on disk.
// If isolation isn't available, fall through to the read-only Chrome context.
fn offline(html: &str, url: &str, selector: Option<&str>, main: bool) -> Result<Page> {
    let mut c = Command::new("/usr/bin/setpriv");
    c.env_clear()
        .current_dir("/")
        .args([
            "--inh-caps=-all",
            "--ambient-caps=-all",
            "/usr/bin/bwrap",
            "--unshare-all",
            "--die-with-parent",
            "--ro-bind",
            "/usr/lib",
            "/usr/lib",
            "--symlink",
            "usr/lib",
            "/lib",
            "--ro-bind",
            "/usr/lib64",
            "/usr/lib64",
            "--symlink",
            "usr/lib64",
            "/lib64",
            "--dev",
            "/dev",
            "--tmpfs",
            "/tmp",
            "--ro-bind",
        ])
        .arg(paths::blood()?)
        .args(["/read", "--ro-bind-data", "0", "/page.html", "/read", "markdown", "file:///page.html"]);
    let (input, mut writer) = std::io::pipe().map_err(|e| e.to_string())?;
    let start = Instant::now();
    std::thread::scope(|scope| {
        scope.spawn(move || writer.write_all(with_base(html, url).as_bytes()));
        render(c, input.into(), selector, main, || start.elapsed() > Duration::from_secs(5))
    })
}

#[derive(PartialEq)]
pub enum Draw {
    Static,
    Offline,
    Chrome,
}

/// Does the answer already have the requested text, or only a shell?
pub fn extract(page: &mut Page, url: &Url, selector: Option<&str>, main: bool, local: bool) -> Result<Draw> {
    let html = std::mem::take(&mut page.content);
    if html.matches('<').count() > 200_000 {
        return Err("Too many elements to read.".into());
    }
    let doc = Html::parse_document(&html);
    let first = |css: &str| doc.select(&Selector::parse(css).unwrap()).next();
    let base = first("base[href]").and_then(|e| url.join(e.attr("href")?).ok());
    if let Some(title) = first("title") {
        let text: String = title.text().flat_map(str::chars).take(512).collect();
        page.title = text.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    let primary = first("main,[role=main]");
    let root = if let Some(css) = selector {
        doc.select(&Selector::parse(css).map_err(|_| "Check the CSS selector.")?).next()
    } else if main {
        let articles = Selector::parse("article").unwrap();
        let mut found = doc.select(&articles);
        primary.or_else(|| found.next().filter(|_| found.next().is_none())).or_else(|| first("body"))
    } else {
        first("body")
    };
    let mut out = Markdown { base: base.as_ref().unwrap_or(url), text: String::new(), gap: "", main: main && selector.is_none() };
    if let Some(root) = root {
        out.visit(root, 0, false)?;
    }
    page.content = out.text;
    if root.is_some() && first("script").is_none() {
        return Ok(Draw::Static);
    }
    let scripts = Selector::parse("script:not([type]),script[type=module],script[type*='javascript']").unwrap();
    let mut script = false;
    let mut inline = local && html.len() < 128 * 1024 && first("link[rel=stylesheet],iframe,base").is_none();
    let mut writes = false;
    for el in doc.select(&scripts) {
        script = true;
        inline &= el.attr("src").is_none();
        for s in el.text() {
            inline &= !["fetch", "XMLHttp", "location", "import", ".src", "WebSocket", "cookie"].iter().any(|p| s.contains(p));
            writes |= [".innerHTML", ".textContent", "document.write", ".replaceChildren("].iter().any(|p| s.contains(p));
        }
    }
    if root.is_none() && !script {
        return Err("Nothing matched the selector.".into());
    }
    let short = |el: ElementRef| el.text().map(str::trim).map(str::len).sum::<usize>() < 150;
    let shell = page.content.len() < 150 || primary.is_some_and(short) || first("#app,#root,#__next,[aria-busy=true]").is_some_and(short);
    // Real text with a script and not one working control: whatever it needs is behind that script.
    let hidden =
        |e: ElementRef| std::iter::once(e).chain(e.ancestors().filter_map(ElementRef::wrap)).any(|a| a.value().attr("hidden").is_some());
    let controls = Selector::parse("a[href],button,input:not([type=hidden]),textarea,select,[role=button],[role=link]").unwrap();
    let no_controls = script && !doc.select(&controls).any(|e| !hidden(e));
    if !script || !(shell || writes || no_controls) {
        return Ok(Draw::Static);
    }
    if inline
        && let Ok(result) = offline(&html, url.as_str(), selector, main)
        && !result.unsettled
        && result.content.len() > page.content.len()
        && !result.content.contains("file:///")
    {
        page.content = result.content;
        page.title = result.title.chars().take(512).collect();
        return Ok(Draw::Offline);
    }
    Ok(Draw::Chrome)
}

struct Markdown<'a> {
    base: &'a Url,
    text: String,
    gap: &'static str,
    main: bool,
}

impl Markdown<'_> {
    // Defer spaces and line breaks so adjoining inline elements and nested blocks
    // don't insert extra ones. Leave preformatted text alone.
    fn space(&mut self, gap: &'static str) {
        if self.gap.len() < gap.len() {
            self.gap = gap
        }
    }
    fn push(&mut self, s: &str) {
        if !self.text.is_empty() {
            self.text.push_str(self.gap)
        }
        self.gap = "";
        self.text.push_str(s);
    }
    fn visit(&mut self, e: ElementRef, depth: usize, pre: bool) -> Result<()> {
        if depth > 96 || self.text.len() > 16 << 20 {
            return Err("Page too complex to read.".into());
        }
        let tag = e.value().name();
        if matches!(tag, "head" | "script" | "style" | "noscript" | "template" | "svg" | "iframe" | "textarea" | "select")
            || self.main && matches!(tag, "nav" | "footer" | "aside")
            || e.attr("hidden").is_some()
            || e.attr("aria-hidden") == Some("true")
            || e.attr("style").is_some_and(|s| {
                let s = s.to_ascii_lowercase().replace(char::is_whitespace, "");
                s.contains("display:none") || s.contains("visibility:hidden")
            })
        {
            return Ok(());
        }
        let link = if tag == "a" {
            e.attr("href").and_then(|v| self.base.join(v).ok()).filter(|u| matches!(u.scheme(), "https" | "http" | "mailto"))
        } else {
            None
        };
        let gap = match tag {
            "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "pre" | "section" | "article" | "blockquote" | "main" | "table" | "ul"
            | "ol" | "header" | "footer" | "nav" => "\n\n",
            "div" | "br" | "li" | "tr" | "dt" | "dd" | "hr" | "summary" => "\n",
            _ => "",
        };
        self.space(gap);
        if tag == "table"
            && let Some(row) = e.descendent_elements().find(|e| e.value().name() == "tr")
            && row.child_elements().all(|e| e.value().name() != "th")
        {
            let n = row.child_elements().count();
            self.push(&format!("|{}\n|{}", " |".repeat(n), " --- |".repeat(n)));
        }
        let (start, end) = match tag {
            "h1" => ("# ", ""),
            "h2" => ("## ", ""),
            "h3" => ("### ", ""),
            "h4" => ("#### ", ""),
            "h5" => ("##### ", ""),
            "h6" => ("###### ", ""),
            "li" if e.parent().and_then(ElementRef::wrap).is_some_and(|p| p.value().name() == "ol") => ("1. ", ""),
            "li" => ("- ", ""),
            "blockquote" => ("> ", ""),
            "hr" => ("---", ""),
            "b" | "strong" if !pre => ("**", "**"),
            "em" | "i" if !pre => ("*", "*"),
            "pre" => ("```\n", "\n```"),
            "code" if !pre => ("`", "`"),
            "td" | "th" => ("| ", " "),
            "tr" => ("", "|"),
            "a" if link.is_some() => ("[", ""),
            _ => ("", ""),
        };
        let before = self.text.len();
        if !start.is_empty() {
            self.push(start)
        }
        let inner = self.text.len();
        let pre = pre || tag == "pre";
        for child in e.children() {
            if let Some(el) = ElementRef::wrap(child) {
                self.visit(el, depth + 1, pre)?
            } else if let Some(text) = child.value().as_text() {
                if pre {
                    self.push(text)
                } else {
                    for part in text.split_inclusive(char::is_whitespace) {
                        let word = part.trim_end();
                        if !word.is_empty() {
                            self.push(word)
                        }
                        if word.len() != part.len() {
                            self.space(" ")
                        }
                    }
                }
            }
        }
        if let Some(link) = link {
            if inner == self.text.len() {
                self.text.truncate(before)
            } else {
                self.text.push_str("](");
                self.text.push_str(link.as_str());
                self.text.push(')')
            }
        }
        self.text.push_str(end);
        if tag == "tr" && e.child_elements().any(|el| el.value().name() == "th") {
            self.text.push_str("\n|");
            for _ in e.child_elements() {
                self.text.push_str(" --- |")
            }
        }
        self.space(gap);
        Ok(())
    }
}
