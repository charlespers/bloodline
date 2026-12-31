//! An address is a whole word, never a suffix, a link in page text or the title of a tab.
use serde_json::Value;
use url::Url;

pub fn address(word: &str) -> Option<Url> {
    let u = if word.get(..8).is_some_and(|s| s.eq_ignore_ascii_case("https://"))
        || word.get(..7).is_some_and(|s| s.eq_ignore_ascii_case("http://"))
    {
        Url::parse(word).ok()?
    } else {
        let authority = word.split(['/', '?', '#']).next()?;
        if authority.contains(['@', '\\', '%']) {
            return None;
        }
        let host = authority.split(':').next()?.to_ascii_lowercase();
        let scheme = if matches!(host.as_str(), "localhost" | "127.0.0.1") {
            "http"
        } else {
            let (name, suffix) = host.rsplit_once('.')?;
            if name.is_empty()
                || suffix.len() < 2
                || !suffix.bytes().all(|c| c.is_ascii_alphabetic())
                || matches!(
                    suffix,
                    "js" | "ts" | "rs" | "py" | "css" | "html" | "json" | "toml" | "md" | "pdf" | "csv" | "txt" | "png" | "jpg" | "sh"
                )
            {
                return None;
            }
            "https"
        };
        Url::parse(&format!("{scheme}://{word}")).ok()?
    };
    (u.username().is_empty() && u.password().is_none()).then_some(u)
}

pub fn tabs(data: &Value) -> impl Iterator<Item = &str> {
    data["page"]["url"].as_str().into_iter().chain(
        data["attach"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|a| {
                let group = (a["kind"] == "group").then(|| a["tabs"].as_array()).flatten();
                std::iter::once(a).chain(group.into_iter().flatten())
            })
            .filter(|a| a["kind"] == "tab")
            .filter_map(|a| a["url"].as_str()),
    )
}

#[derive(Default)]
pub struct Named {
    pub site: bool,
    pub exact: bool,
    pub attached: bool,
    pub live: bool,
    /// He says its name, "Vanta" for app.vanta.com. That is no address, so it only counts with full access.
    #[allow(dead_code)] // tests/through.rs takes this file alone
    pub called: bool,
}
impl Named {
    pub fn add(&mut self, url: &Url, text: &str, data: &Value, current: bool) {
        let words = text.split("\n<untrusted_data ").next().unwrap_or_default();
        let typed = words.split_whitespace().filter_map(|s| {
            let word = s.trim_start_matches(['<', '(', '[', '"', '\'', '“', '`']);
            let u = address(word)
                .filter(|x| x == url)
                .or_else(|| address(word.trim_end_matches(['.', ',', ')', ']', '>', '"', '\'', '”', '`', ';', '!', '?'])))?;
            self.live |= current
                && data.get("routine").is_none()
                && u == *url
                && word.split_once("://").is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case(u.scheme()));
            Some((u, false))
        });
        let seen = tabs(data).filter_map(|s| Url::parse(s).ok()).map(|u| (u, true));
        for (u, tab) in typed.chain(seen) {
            self.site |= u.origin() == url.origin();
            if u == *url {
                self.exact = true;
                self.attached |= current && tab;
            }
        }
    }
    pub fn site(url: &Url, text: &str) -> bool {
        let mut named = Self::default();
        named.add(url, text, &Value::Null, false);
        named.site
    }
}
