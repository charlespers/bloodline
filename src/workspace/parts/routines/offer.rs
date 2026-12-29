//! One reading per check. The number he sees on the card is the number we compare.
use super::*;
use regex::Regex;
use scraper::{Html, Selector};
use std::sync::LazyLock;

pub(super) fn product(t: &Value) -> bool {
    t["notify_only"] == true && matches!(t["focus"].as_str(), Some("price" | "stock"))
}

fn price(value: &str, currency: &str) -> Option<String> {
    static PRICE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^(?:[€$£¥]|EUR|USD|GBP|CHF)?\s*\d[\d.,]*\s*(?:[€$£¥]|EUR|USD|GBP|CHF)?$").unwrap());
    let value = value.trim();
    if !PRICE.is_match(value) {
        return None;
    }
    let code = if currency.len() == 3 && currency.bytes().all(|b| b.is_ascii_uppercase()) && value.ends_with(|c: char| c.is_ascii_digit()) {
        currency
    } else {
        ""
    };
    Some(format!("Price: {value} {code}").trim_end().into())
}

fn availability(raw: &str) -> Option<String> {
    match raw.rsplit('/').next()? {
        "InStock" => Some("In stock".into()),
        "OutOfStock" | "SoldOut" | "Discontinued" | "BackOrder" => Some("Out of stock".into()),
        _ => None,
    }
}

fn schema(v: &Value, stock: bool) -> Option<String> {
    if let Some(list) = v.as_array() {
        return list.iter().find_map(|v| schema(v, stock));
    }
    if v.get("offers").is_some() {
        return schema(&v["offers"], stock);
    }
    if v.get("@graph").is_some() {
        return schema(&v["@graph"], stock);
    }
    if stock {
        return availability(v["availability"].as_str()?);
    }
    let p = v.get("price")?;
    price(p.as_str().unwrap_or(&p.to_string()), v["priceCurrency"].as_str().unwrap_or(""))
}

pub(super) fn marked(doc: &Html, stock: bool) -> Option<String> {
    let pick = |css: &str| {
        doc.select(&Selector::parse(css).unwrap())
            .find(|e| {
                !matches!(e.value().name(), "s" | "del" | "strike")
                    && !e
                        .ancestors()
                        .filter_map(scraper::ElementRef::wrap)
                        .any(|p| matches!(p.value().name(), "s" | "del" | "strike" | "template"))
            })
            .map(|e| e.attr("content").or_else(|| e.attr("href")).map(str::to_owned).unwrap_or_else(|| e.text().collect()))
            .unwrap_or_default()
    };
    let code = pick("[itemprop=priceCurrency], meta[property$='price:currency']");
    let item = if stock { availability(&pick("[itemprop=availability]")) } else { price(&pick("[itemprop=price]"), &code) };
    if let Some(p) = item {
        return Some(p);
    }
    for script in doc.select(&Selector::parse("script[type='application/ld+json']").unwrap()) {
        if let Ok(v) = serde_json::from_str(&script.text().collect::<String>())
            && let Some(p) = schema(&v, stock)
        {
            return Some(p);
        }
    }
    if stock {
        return None;
    }
    price(&pick("meta[property='og:price'], meta[name='og:price'], meta[property$=':price:amount']"), &code)
}

pub(super) fn reading(text: &str, focus: &str) -> Option<String> {
    if focus == "stock" {
        static STOCK: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)\b(out of stock|sold out|unavailable|not (?:in stock|available)|(?:in stock|available))\b").unwrap()
        });
        let m = STOCK.captures(text)?;
        return Some(
            if m[1].eq_ignore_ascii_case("available") || m[1].eq_ignore_ascii_case("in stock") { "In stock" } else { "Out of stock" }
                .into(),
        );
    }
    static MONEY: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)(?:[€$£¥]|\b(?:EUR|USD|GBP|CHF)\b)\s*\d[\d.,]*|\d[\d.,]*\s*(?:[€$£¥]|(?:EUR|USD|GBP|CHF)\b)|\d[\d.,]*").unwrap()
    });
    static LABEL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(was|list price|original price|old price|rrp|save|delivery|shipping|now|price|today)\b").unwrap()
    });
    let mut fallback = None;
    for line in text.lines() {
        let mut start = 0;
        for m in MONEY.find_iter(line) {
            let prefix = &line[start..m.start()];
            start = m.end();
            let label = LABEL.find_iter(prefix).last().map(|m| m.as_str().to_lowercase());
            let value = m.as_str().trim_end_matches(['.', ',']);
            match label.as_deref() {
                Some("now" | "price" | "today") => return price(value, ""),
                None if fallback.is_none() && value.contains(|c: char| !c.is_ascii_digit() && !".,".contains(c)) => {
                    fallback = price(value, "")
                }
                _ => (),
            }
        }
    }
    fallback
}

/// Markdown loses strike-through and metadata. Use a fresh Chrome context, with the
/// same read-only, one-origin fence as branch comparisons, and read the resulting DOM.
pub(super) fn render(url: &str, read: impl Fn(&str) -> Result<Option<String>, Fault>) -> Result<String, Fault> {
    use crate::{browser::Browser, session};
    use std::time::Duration;
    let profile = session::profile()?;
    let b = Browser::chrome(&profile.0, None, "")?;
    let result = (|| {
        let wait = Duration::from_secs(8);
        let id = b.call(None, "Target.createBrowserContext", json!({}), wait)?["browserContextId"].clone();
        b.call(None, "Browser.setDownloadBehavior", json!({"behavior":"deny","browserContextId":id}), wait)?;
        let target = b.call(None, "Target.createTarget", json!({"url":"about:blank","browserContextId":id,"newWindow":true}), wait)?;
        let tab = session::attach(&b, required(&target, "targetId")?)?;
        let address = url::Url::parse(url).map_err(|_| bad("Check the web address."))?;
        let url = address.as_str();
        b.page_access(&tab.target, url.split('#').next().unwrap(), true, true)?;
        let call = |method, params| b.call(Some(&tab.session), method, params, wait);
        let nav = call("Page.navigate", json!({"url":url}))?;
        if nav["errorText"].is_string() {
            return Err("Could not open this page.".into());
        }
        let world = call("Page.createIsolatedWorld", json!({"frameId":nav["frameId"]}))?;
        let start = std::time::Instant::now();
        loop {
            let state = call(
                "Runtime.evaluate",
                json!({"contextId":world["executionContextId"],"expression":include_str!("offer.js"),
                "awaitPromise":true,"returnByValue":true}),
            )?;
            let doc = &state["result"]["value"];
            if doc["status"] != 200 {
                return Err("Could not read the offer in Chrome.".into());
            }
            watch::redirect(url, required(doc, "url")?)?;
            let html = required(doc, "html")?;
            if let Some(text) = read(html)? {
                return Ok(text);
            }
            if doc["last"] == true || start.elapsed() > wait {
                return Err("The page did not show the watched value in Chrome.".into());
            }
        }
    })();
    b.stop();
    result
}
