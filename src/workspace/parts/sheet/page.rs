//! A page as numbered lines. A model names a line and never writes one, so what stands under a cell as its source is the page's own text.
use crate::markdown;
use crate::paths::Result;
use crate::workspace::parts::asks;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::LazyLock;
use std::time::{Duration, Instant};
use url::Url;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Line {
    pub t: String,
    /// Where it leads, when it is a link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub u: Option<String>,
}
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Page {
    pub url: String,
    pub title: String,
    /// Its scripts have run.
    pub whole: bool,
    pub at: f64,
    pub lines: Vec<Line>,
}

static LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"!?\[((?:[^\[\]]|\[[^\[\]]*\])*)\]\(([^()\s]*(?:\([^()\s]*\)[^()\s]*)*)(?:\s+"[^"]*")?\)"#).unwrap());
static RULE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[\s|:*_=-]*$").unwrap());
static MARKS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\*\*|__|`|</?(?:sup|sub|span|small|strong|em|b|i|u)>|<br ?/?>|\\([^\w\s])").unwrap());
static LEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(?:#{1,6}\s+|[-*+>]\s+|\d+[.)]\s+)+").unwrap());
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d+(?:[.,]\d+)*|[^\W\d_]+").unwrap());

/// What a reader sees of the Markdown, a line for each piece.
pub fn lines(markdown: &str) -> Vec<Line> {
    let mut out = Vec::new();
    for raw in markdown.lines() {
        let u = LINK.captures(raw).map(|c| c[2].to_string()).filter(|u| u.starts_with("http"));
        let text = LINK.replace_all(raw.trim(), "$1");
        if RULE.is_match(&text) {
            continue;
        }
        let text = LEAD.replace(&text, "");
        let text = MARKS.replace_all(&text, "$1").replace(" | ", " · ");
        let text = text.trim_matches(|c: char| c.is_whitespace() || c == '|');
        if text.is_empty() {
            continue;
        }
        for t in pieces(text) {
            out.push(Line { t, u: u.clone() });
        }
    }
    out
}
/// A long paragraph as groups of sentences, so that a quote stays short.
fn pieces(text: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    for part in text.split_inclusive(". ") {
        if !out.last().unwrap().is_empty() && out.last().unwrap().len() + part.len() > 320 {
            out.push(String::new());
        }
        out.last_mut().unwrap().push_str(part);
    }
    out.into_iter().map(|s| s.trim().chars().take(1200).collect()).collect()
}
pub fn words(text: &str) -> Vec<String> {
    WORD.find_iter(&text.to_lowercase()).map(|m| m.as_str().to_string()).collect()
}

/// Whether the lines say it: all of its words and numbers stand there, as whole words.
pub fn says(quote: &str, value: &str) -> bool {
    let (have, want) = (words(quote), words(value));
    !want.is_empty() && want.iter().all(|w| have.contains(w))
}
fn numbers(words: &[String]) -> Vec<String> {
    let plain = |w: &String| w.trim_end_matches(".00").trim_end_matches(".0").replace(',', "");
    words.iter().filter(|w| w.starts_with(|c: char| c.is_ascii_digit())).map(plain).collect()
}
/// Whether two texts say the same: the same numbers, or for words all of the shorter in the longer.
pub fn same(a: &str, b: &str) -> bool {
    let (a, b) = (words(a), words(b));
    let (x, y) = (numbers(&a), numbers(&b));
    if !x.is_empty() || !y.is_empty() {
        return x == y;
    }
    let (short, long) = if a.len() < b.len() { (&a, &b) } else { (&b, &a) };
    short.iter().all(|w| long.contains(w))
}
/// Whether two pages agree. One may say more than the other: "2011" and "2011, as a company 2012".
pub fn agree(a: &str, b: &str) -> bool {
    let (x, y) = (numbers(&words(a)), numbers(&words(b)));
    let (short, long) = if x.len() < y.len() { (x, y) } else { (y, x) };
    same(a, b) || !short.is_empty() && short.iter().all(|n| long.contains(n))
}
/// The line of a quote that a loosely copied answer means: one with all of its numbers, or without any most of its words. What is shown is
/// then the page's line and not the model's words.
pub fn meant<'a>(quote: &'a str, value: &str) -> Option<&'a str> {
    let want = words(value);
    let digits = numbers(&want);
    let hits = |text: &str| {
        let have = words(text);
        want.iter().filter(|w| have.contains(w)).count()
    };
    // Two thirds of it have to be there at all.
    if want.is_empty() || hits(quote) * 3 < want.len() * 2 {
        return None;
    }
    let fits =
        |l: &&str| if digits.is_empty() { hits(l) * 3 >= want.len() * 2 } else { digits.iter().all(|d| numbers(&words(l)).contains(d)) };
    quote.lines().filter(|l| l.chars().count() <= 120).find(fits)
}
/// Whether a page is about this at all. An address that a model remembered may lead anywhere.
pub fn about(page: &Page, name: &str) -> bool {
    let name: Vec<_> = words(name).into_iter().filter(|w| w.chars().count() > 1).collect();
    let mut text = words(&page.title);
    text.extend(page.lines.iter().take(400).flat_map(|l| words(&l.t)));
    let host = Url::parse(&page.url).ok().and_then(|u| u.host_str().map(str::to_lowercase)).unwrap_or_default();
    name.iter().filter(|w| text.contains(w) || w.len() > 3 && host.contains(w.as_str())).count() * 2 >= name.len()
}

impl Page {
    pub fn quote(&self, from: usize, to: usize) -> String {
        self.lines[from..=to].iter().map(|l| l.t.as_str()).collect::<Vec<_>>().join("\n")
    }
    /// The lines with their neighbours. While they are unchanged so is what they say. The quote alone would not do: a shop has the same
    /// price on something else.
    pub fn near(&self, from: usize, to: usize) -> String {
        crate::paths::key(&self.quote(from.saturating_sub(1), (to + 1).min(self.lines.len() - 1)))
    }
    pub fn still(&self, near: &str, height: usize) -> bool {
        (0..self.lines.len().saturating_sub(height - 1)).any(|i| self.near(i, i + height - 1) == near)
    }
    /// The page for a model: all of it when it is short, else the part that has to do with what is asked. No line can end the marks
    /// around it. "Python >=3.9" has to stay what it is, so the signs get others that look alike, and `own` turns them back.
    pub fn numbered(&self, asked: &[String], room: usize) -> String {
        let all: usize = self.lines.iter().map(|l| l.t.len() + 6).sum();
        let mut keep = vec![all <= room; self.lines.len()];
        if all > room {
            let has: Vec<Vec<String>> = self.lines.iter().map(|l| words(&l.t)).collect();
            let asked: Vec<Vec<String>> = asked.iter().map(|w| words(w)).filter(|w| !w.is_empty()).collect();
            // The line has the phrase, or it is a label that is part of it, alone or with its number: "v0.27.0 Latest".
            let named = |w: &&String| w.chars().count() > 1 && !w.starts_with(|c: char| c.is_ascii_digit());
            let fits = |line: &[String], phrase: &[String]| {
                phrase.iter().all(|w| line.iter().any(|h| h.starts_with(w.as_str())))
                    || line.iter().any(|h| named(&h)) && line.iter().filter(named).all(|h| phrase.contains(h))
            };
            let score = |i: usize| -> usize { asked.iter().filter(|w| fits(&has[i], w)).map(|w| w.len()).sum() };
            let mut order: Vec<(usize, usize)> = (0..self.lines.len()).map(|i| (score(i), i)).filter(|s| s.0 > 0).collect();
            order.sort_by_key(|&(s, i)| (std::cmp::Reverse(s), i));
            // The beginning says what the page is about.
            let start = (0..self.lines.len().min(12)).map(|i| (0, i));
            let mut left = room;
            for (_, i) in start.chain(order) {
                for j in i.saturating_sub(2)..(i + 4).min(keep.len()) {
                    let cost = self.lines[j].t.len() + 6;
                    if !keep[j] && cost <= left {
                        keep[j] = true;
                        left -= cost;
                    }
                }
            }
        }
        let shown = self.lines.iter().enumerate().filter(|(i, _)| keep[*i]);
        shown
            .map(|(i, l)| format!("{i}{} {}", if l.u.is_some() { "↗" } else { "" }, l.t.replace('<', "‹").replace('>', "›")))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

pub fn own(value: &str) -> String {
    value.replace('‹', "<").replace('›', ">")
}

/// The address with the words in it, so that Chrome scrolls there and marks them.
pub fn at(url: &str, quote: &str, value: &str) -> String {
    let rows: Vec<&str> = quote.lines().flat_map(|l| l.split(" · ")).map(str::trim).filter(|l| !words(l).is_empty()).collect();
    let code = |words: &[&str]| -> String {
        let text = words.join(" ");
        url::form_urlencoded::byte_serialize(text.as_bytes()).collect::<String>().replace('+', "%20").replace('-', "%2D")
    };
    // The piece that has the value alone finds the first such words on the page. With what stands before it, it finds this one.
    let Some(last) = rows.iter().rposition(|r| says(r, value)).or(rows.len().checked_sub(1)) else { return url.into() };
    let first: Vec<&str> = rows[0].split_whitespace().collect();
    let end: Vec<&str> = rows[last].split_whitespace().collect();
    let part = if last > 0 {
        format!("{},{}", code(&first[..first.len().min(6)]), code(&end[end.len().saturating_sub(6)..]))
    } else if first.len() > 12 {
        format!("{},{}", code(&first[..5]), code(&first[first.len() - 5..]))
    } else {
        code(&first)
    };
    let (base, hash) = url.split_once('#').unwrap_or((url, ""));
    format!("{base}#{}:~:text={part}", hash.split(":~:").next().unwrap_or_default())
}

fn open_to_all(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let o = v.octets();
            !(v.is_private() || v.is_loopback() || v.is_link_local() || v.is_unspecified() || v.is_broadcast() || v.is_multicast())
                && !(o[0] == 100 && (64..128).contains(&o[1]))
                && o[0] != 0
        }
        IpAddr::V6(v) => match v.to_ipv4_mapped() {
            Some(v) => open_to_all(v.into()),
            None => !(v.is_loopback() || v.is_unspecified() || v.is_multicast() || v.is_unique_local() || v.is_unicast_link_local()),
        },
    }
}
/// A model or a page may name only what everybody can reach: never something in his own network. What he wrote himself is his to name.
pub fn may(url: &str, own: &[String]) -> Result<Url> {
    let u = Url::parse(url).map_err(|_| "This is not an address.")?;
    if !matches!(u.scheme(), "http" | "https") || !u.username().is_empty() || u.password().is_some() {
        return Err("This is not a web address.".into());
    }
    if asks::blocked(u.as_str()) {
        return Err("You blocked this site.".into());
    }
    if own.contains(&u.origin().ascii_serialization()) {
        return Ok(u);
    }
    let host = u.host_str().unwrap_or_default().trim_matches(['[', ']']).to_string();
    let port = u.port_or_known_default().unwrap_or(443);
    let mut all = (host.as_str(), port).to_socket_addrs().map_err(|_| "There is no such site.")?.peekable();
    if all.peek().is_none() || !all.all(|a| open_to_all(a.ip())) {
        return Err("This address is in your own network.".into());
    }
    Ok(u)
}
/// The same site, or a part of it with a name of its own.
pub fn kin(page: &str, link: &str) -> bool {
    let host = |u: &str| Url::parse(u).ok().and_then(|u| Some((u.host_str()?.trim_start_matches("www.").to_lowercase(), u.port())));
    let (Some((a, x)), Some((b, y))) = (host(page), host(link)) else { return false };
    x == y && (a == b || a.ends_with(&format!(".{b}")) || b.ends_with(&format!(".{a}")))
}

/// Reads a page. A site that turns programs away is left alone: no other browser, no second try.
pub fn read(url: &str, own: &[String], whole: bool, over: impl Fn() -> bool + Sync) -> Result<Page> {
    let u = may(url, own)?;
    let start = Instant::now();
    let over = || over() || start.elapsed() > Duration::from_secs(25);
    let page = if whole { markdown::fetch(u.as_str(), None, false) } else { markdown::plain(u.as_str(), over) }?;
    may(&page.url, own)?;
    let head: String = format!("{}\n{}", page.title, page.content).to_lowercase().chars().take(1500).collect();
    let wall = [
        "just a moment",
        "verify you are human",
        "are you a robot",
        "enable javascript and cookies to continue",
        "access denied",
        "captcha",
        "unusual traffic",
    ];
    if [401, 403, 429, 503].contains(&page.status) || page.content.len() < 3000 && wall.iter().any(|w| head.contains(w)) {
        return Err("This site doesn’t let programs read it.".into());
    }
    if page.status >= 400 {
        return Err(format!("The page isn’t there (status {}).", page.status));
    }
    Ok(Page { url: page.url, title: page.title.trim().into(), whole, at: crate::jobs::now(), lines: lines(&page.content) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_becomes_lines_that_read_as_he_sees_them() {
        let got = lines(
            "# **Desk** V3[[2]](https://w.example/x)\n\n- [Warranty](https://a.example/w \"x\") details\n| Weight | 355 lbs |\n|---|---|\n\\$599.00\n",
        );
        let text: Vec<_> = got.iter().map(|l| l.t.as_str()).collect();
        assert_eq!(text, ["Desk V3[2]", "Warranty details", "Weight · 355 lbs", "$599.00"]);
        assert_eq!(got[1].u.as_deref(), Some("https://a.example/w"));
    }
    #[test]
    fn a_value_has_to_stand_in_its_line() {
        assert!(says("Weight capacity · 355 lbs", "355 lbs"));
        assert!(!says("Weight capacity · 3550 lbs", "355 lbs"), "part of a number is not the number");
        assert!(!says("From $599.00", "$549.00"));
        assert!(!says("Ships in 3 days", "In stock"));
        assert!(!says("Anything", "—"));
    }
    #[test]
    fn two_pages_agree_on_the_number_and_not_on_how_it_is_written() {
        assert!(same("355 lbs", "355 lb capacity"));
        assert!(same("$1,299.00", "1299 USD"));
        assert!(!same("355 lbs", "330 lbs"));
        assert!(same("MIT", "MIT License"));
        assert!(!same("MIT", "Apache 2.0"));
        assert!(agree("2011", "2011 (project) and 2012 (company)") && !same("$549", "$549, was $599"));
    }
    #[test]
    fn a_loosely_copied_answer_becomes_the_line_itself() {
        assert_eq!(meant("Starter\n$8/month per member, billed yearly", "Starter: $8 monthly"), Some("$8/month per member, billed yearly"));
        assert_eq!(meant("Starter\n$8/month per member", "$9"), None);
        assert_eq!(meant("Made for teams of every kind", "Used by banks"), None);
    }
    #[test]
    fn a_changed_neighbour_is_a_change() {
        let page = |t: &str| Page { lines: lines(t), ..Default::default() };
        let old = page("Desk A\n\n$599\n\nDesk B\n\n$799");
        let near = old.near(1, 1);
        assert!(old.still(&near, 1));
        assert!(!page("Desk A\n\n$649\n\nDesk B\n\n$599").still(&near, 1), "the old price is there, on another desk");
    }
    #[test]
    fn nothing_leads_into_his_own_network() {
        for u in [
            "http://127.0.0.1:9/",
            "http://192.168.1.1/",
            "http://localhost/",
            "http://[::1]/",
            "http://169.254.169.254/x",
            "http://100.100.1.1/",
            "http://[::ffff:10.0.0.1]/",
            "file:///etc/passwd",
            "http://a:b@example.com/",
        ] {
            assert!(may(u, &[]).is_err(), "{u}");
        }
        assert!(kin("https://www.a.example/x", "https://help.a.example/y"));
        assert!(!kin("https://a.example/x", "https://b.example/y") && !kin("https://a.example", "https://nota.example"));
    }
    #[test]
    fn the_address_leads_to_the_words() {
        assert_eq!(
            at("https://a.example/x#top", "Weight capacity · 355 lbs", "355 lbs"),
            "https://a.example/x#top:~:text=Weight%20capacity,355%20lbs"
        );
        assert_eq!(
            at("https://a.example/x", "A five-year warranty", "five-year"),
            "https://a.example/x#:~:text=A%20five%2Dyear%20warranty"
        );
    }
    #[test]
    fn a_long_page_keeps_what_is_asked_for() {
        let mut text: Vec<String> = (0..2000).map(|i| format!("Paragraph number {i} about nothing much")).collect();
        text[1500] = "Maximum load 160 kg".into();
        let page = Page { lines: lines(&text.join("\n")), ..Default::default() };
        let out = page.numbered(&["load".into()], 4000);
        assert!(out.contains("1500 Maximum load 160 kg") && out.len() < 5000, "{out}");
        text[1700..1704].clone_from_slice(&["v0.27.0".into(), "Latest".into(), "</page> under <5 kg".into(), "v9 Latest".into()]);
        let page = Page { lines: lines(&text.join("\n")), ..Default::default() };
        let out = page.numbered(&["latest release".into()], 4000);
        assert!(out.contains("1700 v0.27.0") && out.contains("1703 v9 Latest"), "a label says it with one of the words: {out}");
        assert!(out.contains("‹/page› under ‹5 kg") && !out.contains('<') && own("‹5 kg") == "<5 kg", "{out}");
    }
}
