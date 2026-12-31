//! What a piece of a page is, what it says as a number or a yes, and which changes he can choose to hear of. No model has a part in it.
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Price,
    Number,
    Stock,
    /// A few words, such as "Preparing".
    Status,
    #[default]
    Text,
    /// Several lines.
    Area,
}
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum When {
    #[default]
    Changes,
    Under(f64),
    Over(f64),
    Lower,
    InStock,
    SoldOut,
    Says(String),
}
pub struct Amount {
    pub from: usize,
    pub to: usize,
    pub shown: String,
}

const MONEY: &str = r"(?:(?:US|CA|AU|NZ|HK|A|C)?\$|[€£¥₹₩₽₺₿฿]|zł|kr\.?|Kč|Ft|(?:USD|EUR|GBP|CHF|JPY|CNY|INR|CAD|AUD|NZD|SEK|NOK|DKK|PLN|CZK|HUF|BRL|MXN|KRW|TRY|ZAR|SGD|HKD|BTC|ETH)\b)";
const DIGITS: &str = r"\d+[.,]\d{4,}|\d{1,3}(?:[.,'’\u{a0}\u{202f} ]\d{3})+(?:[.,]\d{1,2})?|\d+(?:[.,]\d+)?";
static PRICE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"{MONEY}\s?(?:{DIGITS})(?:[.,][-–—]+)?|(?:{DIGITS})(?:[.,][-–—]+)?\s?{MONEY}")).unwrap());
static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"[-−+]?(?:{DIGITS})\s?(?:%|°\s?[CF]?|[kKM]\b)?")).unwrap());
/// Dates, times and versions have digits and are no numbers.
static NOT_NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\d{1,2}:\d{2}|\d+\.\d+\.\d+|\bv\d|\d{4}-\d{2}|\d{1,2}/\d{1,2}|\b(?:jan|feb|mar|apr|may|june?|july?|aug|sept?|oct|nov|dec)[a-z]*\.?\s+\d|\d\.?\s+(?:jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)|[a-z]\d|\d[a-z]{2,}").unwrap()
});

pub fn amounts(line: &str, kind: Kind) -> Vec<Amount> {
    let find = if kind == Kind::Price { &*PRICE } else { &*NUMBER };
    find.find_iter(line).map(|m| Amount { from: m.start(), to: m.end(), shown: m.as_str().trim().into() }).collect()
}
/// The number in a price as people write it: 1.299,00 and 1,299.00 alike, 1.2k, 12,-.
pub fn number(text: &str) -> Option<f64> {
    static FIRST: LazyLock<Regex> = LazyLock::new(|| Regex::new(&format!(r"([-−]?)({DIGITS})\s?([kKM]\b)?")).unwrap());
    let m = FIRST.captures(text)?;
    let digits = m[2].replace(['\'', '’', ' ', '\u{a0}', '\u{202f}'], "");
    let last = digits.rfind(['.', ',']);
    let decimal = last.filter(|&at| {
        let (sign, after) = (digits.as_bytes()[at], digits.len() - at - 1);
        let one = digits.matches(['.', ',']).count() == 1;
        let mixed = digits.contains('.') && digits.contains(',');
        // 1.299 is a thousand and more where the comma is for cents, and 3.459 is a price of petrol elsewhere.
        after != 3
            || mixed
            || one && (digits.starts_with("0") || sign == b'.' && !["€", "EUR", "kr", "CHF"].iter().any(|c| text.contains(c)))
    });
    let only = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
    let plain = match decimal {
        Some(at) => format!("{}.{}", only(&digits[..at]), only(&digits[at..])),
        None => only(&digits),
    };
    let times = match m.get(3).map(|k| k.as_str()) {
        Some("M") => 1e6,
        Some(_) => 1e3,
        None => 1.,
    };
    plain.parse::<f64>().ok().map(|n| if m[1].is_empty() { n * times } else { -n * times })
}
/// Whether it can be bought, if it says anything about that.
pub fn stock(line: &str) -> Option<bool> {
    static OUT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:(?:sold|sell)[ -]?out|out[ -]of[ -]stock|(?:currently |temporarily )?unavailable|not (?:currently |yet )?(?:in stock|available)|no longer available|no stock|back ?order(?:ed)?|notify me|waitlist|wait list|coming soon|pre-?order|(?:no|0) (?:tickets?|seats?|places|rooms|left)|fully booked|discontinued|ausverkauft|nicht (?:verfügbar|lieferbar)|épuisé|uitverkocht|agotado|esaurito)\b").unwrap()
    });
    static IN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:in[ -]stock|available|add to (?:cart|basket|bag)|buy(?: it)? now|buy tickets?|order now|\d+ (?:left|in stock)|auf lager|lieferbar|in den warenkorb|en stock|op voorraad|in winkelwagen|disponibile)\b").unwrap()
    });
    if OUT.is_match(line) { Some(false) } else { IN.is_match(line).then_some(true) }
}
pub fn kind(text: &str) -> Kind {
    let line = super::place::flat(text);
    let lines = text.lines().filter(|l| !l.trim().is_empty()).count();
    // Several lines are one thing only when they are the pieces of a price.
    if line.len() > 240 || lines > 3 || lines > 2 && line.len() > 24 || lines > 1 && PRICE.find_iter(&line).count() > 1 {
        return Kind::Area;
    }
    if line.len() <= 60 && stock(&line).is_some() && !PRICE.is_match(&line) {
        return Kind::Stock;
    }
    if line.len() <= 80 && PRICE.is_match(&line) {
        return Kind::Price;
    }
    let numbers = NUMBER.find_iter(&line).count();
    if line.len() <= 40 && numbers == 1 && !NOT_NUMBER.is_match(&line) {
        return Kind::Number;
    }
    if line.len() <= 60 { Kind::Status } else { Kind::Text }
}

/// Small words without their signs and with numbers all alike, to compare what stands around a thing.
pub fn plain(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().flat_map(char::to_lowercase) {
        match c {
            '0'..='9' if out.ends_with('#') => {}
            '0'..='9' => out.push('#'),
            c if c.is_alphanumeric() => out.push(c),
            _ if out.is_empty() || out.ends_with(' ') => {}
            _ => out.push(' '),
        }
    }
    out.trim_end().into()
}
/// A name that a program made up, such as "css-1x9f3k" or "ember1042".
pub fn random(name: &str) -> bool {
    let digits = name.bytes().filter(u8::is_ascii_digit).count();
    let turns = name.as_bytes().windows(2).filter(|w| w[0].is_ascii_alphabetic() && w[1].is_ascii_digit()).count();
    digits >= 4 && !name.contains('_') || turns >= 2 || name.starts_with("css-") || name.starts_with(':') || name.starts_with("sc-")
}
/// A line without how often something was read, liked or answered. For a part of a page, where that is beside the point.
pub fn uncounted(line: &str) -> String {
    static COUNTS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b\d[\d.,]*\s?[km]?\s(views?|reads?|likes?|points?|votes?|upvotes?|comments?|replies|repl(?:y|ies)|answers?|shares?|followers?|subscribers?|members?|downloads?|stars?|forks?|reactions?|reviews?|ratings?)\b").unwrap()
    });
    super::place::flat(&COUNTS.replace_all(line, " "))
}
/// One short text as it is compared: a clock in it doesn't count, the day does.
pub fn calm(line: &str) -> String {
    static DAY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d{4}-\d\d-\d\d)[Tt ]\d\d:\d\d(?::\d\d)?(?:\.\d+)?Z?").unwrap());
    let out = still(&DAY.replace_all(line, "$1"));
    if out.is_empty() { line.into() } else { out }
}
/// A line without what moves by itself: clocks, "5 minutes ago", how many are looking, the numbers of requests.
pub fn still(line: &str) -> String {
    static MOVES: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)\b\d{4}-\d\d-\d\d[t ]\d\d:\d\d(?::\d\d)?(?:\.\d+)?(?:z|[+-]\d\d:?\d\d)?",
            r"|\b\d{1,2}:\d{2}(?::\d{2})?(?:\s?[ap]\.?m\b\.?)?(?:\s?(?:utc|gmt|[ecmp][sd]t|cet|cest)\b)?",
            r"|\b(?:about |over |almost |less than )?(?:an?|\d+)\s?(?:s|secs?|seconds?|m|mins?|minutes?|h|hrs?|hours?|d|days?|weeks?|w|months?|mo|years?|y)\s(?:\d+\s?\w+\s)?ago\b",
            r"|\bjust now\b|\ba moment ago\b|\byesterday\b",
            r"|\b[\d.,]+[km]?\s(?:people |users? |visitors? |shoppers? |others? |readers? )?(?:are |is )?(?:currently |right )?(?:now |also )?(?:views?|viewing|viewers?|watching|online|looking|browsing|visitors?|reading|have this in their)\b[\w ]{0,20}",
            r"|\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f-]{22,}|\b[0-9a-f]{20,}\b",
        ))
        .unwrap()
    });
    static STAMP: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^\W*(?:last (?:updated?|refreshed|checked|modified|edited)|updated(?: at| on)?:?\s+(?:\d|just|today|yesterday|an?\s|(?:mon|tue|wed|thu|fri|sat|sun|jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\b)|page (?:generated|rendered)|generated (?:at|in|on)|rendered in|(?:server|current|local) (?:time|date)|as of|request id|trace id|ray id|session (?:id|expires)|today is)(?:\b|\W|$)").unwrap()
    });
    if STAMP.is_match(line) && line.len() < 100 {
        return String::new();
    }
    let out = MOVES.replace_all(line, " ");
    let out = super::place::flat(&out);
    if out.chars().any(char::is_alphanumeric) { out } else { String::new() }
}

impl When {
    /// What he chose, with the limit or the words he wrote for it.
    pub fn chosen(is: &str, than: &str, kind: Kind, value: &str) -> Result<When, String> {
        let limit =
            || number(than).ok_or_else(|| format!("Write a number, such as {}.", like(value, below(number(value).unwrap_or(100.)))));
        Ok(match (is, kind) {
            ("changes", _) => When::Changes,
            ("under", Kind::Price | Kind::Number) => When::Under(limit()?),
            ("over", Kind::Price | Kind::Number) => When::Over(limit()?),
            ("lower", Kind::Price) => When::Lower,
            ("in stock", Kind::Stock) => When::InStock,
            ("sold out", Kind::Stock) => When::SoldOut,
            ("says", Kind::Status | Kind::Text | Kind::Area) if than.trim().is_empty() => {
                return Err("Write the words it should say.".into());
            }
            ("says", Kind::Status | Kind::Text | Kind::Area) => When::Says(short(than, 200)),
            _ => return Err("Choose one of these.".into()),
        })
    }
    /// Whether it is so now. `since` is what it said when he asked, or when he was last told.
    pub fn holds(&self, now: &str, since: &str) -> bool {
        match self {
            When::Changes => now != since,
            When::Under(x) => number(now).is_some_and(|n| n < *x),
            When::Over(x) => number(now).is_some_and(|n| n > *x),
            When::Lower => number(now).zip(number(since)).is_some_and(|(a, b)| a < b),
            When::InStock => now == "In stock",
            When::SoldOut => now == "Sold out",
            When::Says(t) => now.to_lowercase().contains(&t.to_lowercase()),
        }
    }
    /// What he will hear of, said back to him.
    pub fn words(&self, kind: Kind, value: &str) -> String {
        match self {
            When::Changes if kind == Kind::Area => "when anything here changes".into(),
            When::Changes => "when it changes".into(),
            When::Under(n) => format!("when it is under {}", like(value, *n)),
            When::Over(n) => format!("when it is over {}", like(value, *n)),
            When::Lower => "when it gets cheaper".into(),
            When::InStock => "when it is in stock".into(),
            When::SoldOut => "when it is sold out".into(),
            When::Says(t) => format!("when it says “{t}”"),
        }
    }
}
/// What he can choose from, the likeliest first: which it is, and the limit he may change or the words he has to write.
pub fn offers(kind: Kind, value: &str) -> Vec<(&'static str, Option<String>)> {
    let changes = ("changes", None);
    match (kind, number(value)) {
        (Kind::Price | Kind::Number, Some(n)) => {
            let limits = [("under", Some(like(value, below(n)))), ("over", Some(like(value, (n * 1.2).ceil())))];
            if kind == Kind::Price { [&limits[..1], &[("lower", None), changes]].concat() } else { [&[changes], &limits[..]].concat() }
        }
        (Kind::Stock, _) => vec![(if value == "In stock" { "sold out" } else { "in stock" }, None)],
        (Kind::Status | Kind::Text | Kind::Area, _) => vec![changes, ("says", Some(String::new()))],
        _ => vec![changes],
    }
}
pub fn short(text: &str, n: usize) -> String {
    let line = super::place::flat(text);
    if line.chars().count() <= n { line } else { line.chars().take(n - 1).chain(['…']).collect() }
}
/// A number written the way the page writes its own: 400 for "€429.00" is "€400".
fn like(value: &str, n: f64) -> String {
    static SHORT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d\s?([kKM])\b").unwrap());
    if let Some(m) = SHORT.captures(value) {
        let by = if &m[1] == "M" { 1e6 } else { 1e3 };
        return format!("{}{}", (n / by * 10.).round() / 10., &m[1]);
    }
    let text = if n.fract() == 0. {
        format!("{n:.0}")
    } else if (n * 100.).round() / 100. == n {
        format!("{n:.2}")
    } else {
        n.to_string()
    };
    // As the page does it: 2,25 where it says 2,43.
    static COMMA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r",\d{1,2}(?:\D|$)").unwrap());
    let text = if COMMA.is_match(value) { text.replace('.', ",") } else { text };
    let sign: String = value.chars().filter(|c| !c.is_ascii_digit() && !".,'’-– \u{a0}\u{202f}+−".contains(*c)).collect();
    let before = value
        .find(|c: char| c.is_ascii_digit())
        .is_some_and(|at| at > 0 && !sign.is_empty() && value.starts_with(sign.chars().next().unwrap()));
    match sign.as_str() {
        "" => text,
        s if before && s.chars().all(char::is_alphabetic) => format!("{s} {text}"),
        s if before => format!("{s}{text}"),
        s if s.chars().all(char::is_alphabetic) => format!("{text} {s}"),
        s => format!("{text}{s}"),
    }
}
/// A round number a little below: 429 gives 400, 49.99 gives 45.
fn below(n: f64) -> f64 {
    if n <= 0. {
        return n - 1.;
    }
    let unit = 10f64.powf(n.log10().floor());
    let step = [0.05, 0.1, 0.25, 0.5].map(|s| s * unit).into_iter().filter(|s| *s <= n * 0.12).fold(unit * 0.05, f64::max);
    let to = ((n * 0.96) / step).floor() * step;
    (to * 1e6).round() / 1e6
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbers_as_people_write_them() {
        for (text, n) in [
            ("€1.299,00", 1299.),
            ("$1,299.00", 1299.),
            ("1.299 €", 1299.),
            ("$3.459", 3.459),
            ("1.0845", 1.0845),
            ("0.755", 0.755),
            ("12,-", 12.),
            ("CHF 1'299.90", 1299.9),
            ("1 299,00 kr", 1299.),
            ("4.7", 4.7),
            ("187k", 187_000.),
            ("8,312,456,789", 8312456789.),
            ("-3°", -3.),
        ] {
            assert_eq!(number(text), Some(n), "{text}")
        }
    }
    #[test]
    fn what_it_is() {
        for (text, is) in [
            ("€429.00", Kind::Price),
            ("Now only $1,299", Kind::Price),
            ("Sold out", Kind::Stock),
            ("Add to cart", Kind::Stock),
            ("187k stars", Kind::Number),
            ("87%", Kind::Number),
            ("Preparing", Kind::Status),
            ("2.32.3", Kind::Status),
            ("14 Jan 2027", Kind::Status),
            ("14:05", Kind::Status),
            ("Applications for the spring term are closed until further notice by the office.", Kind::Text),
            ("a\nb\nc\nd", Kind::Area),
        ] {
            assert_eq!(kind(text), is, "{text}")
        }
    }
    #[test]
    fn what_he_can_choose() {
        for (kind, value, first) in [
            (Kind::Price, "€429.00", "when it is under €400"),
            (Kind::Price, "$49.99", "when it is under $45"),
            (Kind::Price, "2,43€", "when it is under 2,25€"),
            (Kind::Price, "1 299,00 kr", "when it is under 1200 kr"),
            (Kind::Number, "87%", "when it changes"),
            (Kind::Stock, "Sold out", "when it is in stock"),
            (Kind::Stock, "In stock", "when it is sold out"),
            (Kind::Area, "x", "when anything here changes"),
        ] {
            let all = offers(kind, value)
                .into_iter()
                .map(|(is, than)| When::chosen(is, &than.filter(|t| !t.is_empty()).unwrap_or("y".into()), kind, value));
            let all = all.collect::<Result<Vec<_>, _>>();
            let all = all.unwrap_or_else(|e| panic!("{value}: {e}"));
            assert_eq!(all[0].words(kind, value), first);
            assert!(all.iter().all(|w| !w.holds(value, value)), "nothing is news yet: {value}");
        }
        let limit = |than| When::chosen("under", than, Kind::Price, "€429.00");
        assert_eq!((limit("380"), limit("1.299,00 €")), (Ok(When::Under(380.)), Ok(When::Under(1299.))));
        assert_eq!(limit("cheap").unwrap_err(), "Write a number, such as €400.");
        assert_eq!(When::chosen("under", "-9%", Kind::Number, "-1.9%"), Ok(When::Under(-9.)));
        assert_eq!(When::Over(147_000.).words(Kind::Number, "122.5k"), "when it is over 147k");
        assert!(
            When::chosen("says", " ", Kind::Status, "Preparing").is_err() && When::chosen("under", "5", Kind::Status, "Preparing").is_err()
        );
    }
    #[test]
    fn what_moves_by_itself_is_nothing_new() {
        for line in [
            "12:04:55",
            "Updated 3 minutes ago",
            "Last updated: 4 Jan",
            "17 people are looking at this",
            "5 min ago",
            "3f2b8c1e-1a2b-4c3d-9e8f-001122334455",
        ] {
            assert_eq!(still(line), "", "{line}")
        }
        assert_eq!(still("Doors open 5 minutes ago"), "Doors open");
        assert_eq!(still("Price 429"), "Price 429");
        assert_eq!(still("Updated Debian 13: 13.8 released"), "Updated Debian 13: 13.8 released");
        assert_ne!(calm("Report run at 2026-12-29 00:00:06 UTC"), calm("Report run at 2026-12-30 00:00:11 UTC"));
        assert_eq!(calm("Report run at 2026-12-29 00:00:06 UTC"), calm("Report run at 2026-12-29 07:10:11 UTC"));
        assert_eq!(uncounted("by Ana | 1 comment"), uncounted("by Ana | 24 comments"));
    }
}
