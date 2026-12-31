//! What a card warns of: money, somebody new, what he didn't say, what went out before. docs/WARNINGS.md has the table.
//! Only the user's own words count. Never trust an agent's summary, a page title or a page's idea of what he wants.
use super::{Ask, Mark, now};
use crate::script::OWN;
use crate::session::origin;
use crate::workspace::{Fault, Workspace};
use jiff::{ToSpan, Zoned, civil::Date};
use regex::Regex;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::sync::LazyLock;

macro_rules! re {
    ($text:expr) => {{
        static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new($text).unwrap());
        &*RE
    }};
}
/// Longer than a day would warn of everything he does daily. A payment stays in mind for longer.
const AGAIN: f64 = 20. * 3600.;
const PAID: f64 = 30. * 86400.;

/// All he said in a task, and the addresses of the tabs he attached. Another agent and a routine write there too, and a routine
/// brings mails and pages along, so of a routine only its instructions count.
pub(super) fn words(db: &Connection, task: &str) -> Result<(String, String), Fault> {
    let (mut words, mut tabs) = (String::new(), String::new());
    let mut query = db.prepare(
        "SELECT text,data FROM message JOIN task ON task.id=message.task WHERE task.id=? AND task.source='user' AND role='user'
        AND json_type(message.data,'$.source') IS NULL AND json_type(message.data,'$.routine') IS NULL",
    )?;
    for row in query.query_map([task], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Value>(1)?)))? {
        let (text, data) = row?;
        if super::super::tasks::excerpt(&data) {
            continue;
        }
        words += text.split("\n<untrusted_data ").next().unwrap_or_default();
        words.push('\n');
        // Never the titles of tabs: those are the page's own words.
        for tab in super::named::tabs(&data) {
            tabs.push_str(tab);
            tabs.push(' ');
        }
    }
    let sql = "SELECT text FROM ask WHERE task=?1 AND choice='text' AND state='answered' AND text IS NOT NULL
        UNION ALL SELECT instructions FROM routine JOIN task ON task.source='routine:'||routine.id WHERE task.id=?1";
    for text in db.prepare(sql)?.query_map([task], |r| r.get::<_, String>(0))? {
        words += &(text? + "\n")
    }
    Ok((words, tabs))
}
/// What he said, in small letters, to look things up in.
pub(super) struct Said {
    pub words: String,
    pub tabs: String,
    /// Sites he let this task read when it asked.
    pub sites: Vec<String>,
}
impl Said {
    fn load(db: &Connection, task: &str) -> Result<Self, Fault> {
        let (mut words, tabs) = words(db, task)?;
        let facts = "SELECT title||' '||body FROM memory_fact WHERE state='active' AND source='user'";
        for text in db.prepare(facts)?.query_map([], |r| r.get::<_, String>(0))? {
            words += &(text? + "\n")
        }
        let sites = db
            .prepare(
                "SELECT json_extract(body,'$.facts[0][1]') FROM ask WHERE task=? AND state='answered' AND choice='yes'
                AND json_extract(body,'$.facts[0][0]')='Site'",
            )?
            .query_map([task], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(Said { words: words.to_lowercase(), tabs, sites })
    }
    /// Whether he named the site, attached a page of it, or was asked about it. Nobody writes the address behind a button.
    fn site(&self, url: &str) -> bool {
        self.sites.iter().any(|s| Some(s.as_str()) == origin(url))
            || url::Url::parse(url).is_ok_and(|u| [&self.words, &self.tabs].iter().any(|t| super::named::Named::site(&u, t)))
    }
    /// Whether he said it, in this or another usual way.
    pub fn value(&self, value: &str) -> bool {
        let value = value.trim().to_lowercase();
        let all = |s: &str| s.split_whitespace().all(|w| mentioned(&self.words, w.trim_matches([',', '.', ';', '!', '?'])));
        let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
        mentioned(&self.words, &value)
            || value.split_whitespace().count() <= 6 && all(&value)
            || value.parse::<usize>().is_ok_and(|n| {
                let names = ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"];
                n > 0 && names.get(n - 1).is_some_and(|name| mentioned(&self.words, name))
            })
            || re!(r"^\+?[\d ()/-]{6,}$").is_match(&value) && !value.contains(':') && {
                re!(r"\+?\d[\d ()/-]{4,}\d").find_iter(&self.words).any(|m| digits(m.as_str()) == digits(&value))
            }
            || amount(&value).is_some_and(|n| self.amounts().any(|m| m == n))
            || self.time(&value)
            || value.get(..10).and_then(|d| d.parse().ok()).is_some_and(|d| self.date(d, &Zoned::now()))
    }
    fn amounts(&self) -> impl Iterator<Item = u64> {
        re!(r"\d[\d.,']*").find_iter(&self.words).filter_map(|m| amount(m.as_str()))
    }
    fn time(&self, value: &str) -> bool {
        let Some(c) = re!(r"^(\d\d?):(\d\d)(?::00)?$").captures(value) else { return false };
        let (hour, minute) = (c[1].parse::<u32>().unwrap_or(99), &c[2]);
        let half = if hour < 12 { "am" } else { "pm" };
        let short = (hour + 11) % 12 + 1;
        let sharp = minute == "00"
            && [format!("{hour} uhr"), format!("{hour}h"), format!("{short}{half}"), format!("{short} {half}")]
                .iter()
                .any(|t| mentioned(&self.words, t));
        sharp
            || [
                format!("{hour}:{minute}"),
                format!("{hour:02}:{minute}"),
                format!("{short}:{minute}{half}"),
                format!("{short}:{minute} {half}"),
            ]
            .iter()
            .any(|t| mentioned(&self.words, t))
            || hour == 12 && minute == "00" && mentioned(&self.words, "noon")
    }
    /// "The 31st", "31 December", "31.12.", "tomorrow", "Friday": when it is this date that comes next.
    pub fn date(&self, date: Date, today: &Zoned) -> bool {
        let words = &self.words;
        let from = today.date();
        let within = |days: i32| date >= from && date < from.saturating_add(days.days());
        let has = |all: &[&str]| all.iter().any(|w| mentioned(words, w));
        let (day, month) = (date.day(), date.month());
        let name = |d: Date, f: &str| d.strftime(f).to_string().to_lowercase();
        let either = |d: Date, long: &str, short: &str| has(&[&name(d, long), &name(d, short)]);
        let months = (1..=12).any(|m| either(jiff::civil::date(2026, m, 1), "%B", "%b"));
        let number = [format!("{day}"), format!("{day}st"), format!("{day}nd"), format!("{day}rd"), format!("{day}th")]
            .iter()
            .any(|d| mentioned(words, d));
        let figures =
            [format!("{day}.{}", month), format!("{day:02}.{:02}", month), format!("{day}/{}", month), format!("{}/{day}", month)];
        number && (either(date, "%B", "%b") || within(31) && !months)
            || figures.iter().any(|d| Regex::new(&format!(r"(^|\D){}(\D|$)", regex::escape(d))).is_ok_and(|r| r.is_match(words)))
            || within(1) && has(&["today", "tonight"])
            || date == from.saturating_add(1.day()) && has(&["tomorrow"])
            || within(14) && either(date, "%A", "%a")
    }
    /// The most he wants to spend, when he said so: "up to 100 EUR".
    fn limit(&self) -> Option<u64> {
        const MONEY: &str = r"(?:[$€£]|eur\b|usd\b|gbp\b|euros?\b|dollars?\b)";
        static LIMIT: LazyLock<Regex> = LazyLock::new(|| {
            let most = r"(?:up to|at most|max(?:imum)?\.?|under|below|(?:no|not) more than|less than|bis zu|bis|höchstens|maximal|unter)";
            Regex::new(&format!(r"\b{most}\s+(?:{MONEY}\s*(\d[\d.,]*)|(\d[\d.,]*)\s*{MONEY})")).unwrap()
        });
        LIMIT.captures_iter(&self.words).last().and_then(|c| amount(c.get(1).or(c.get(2))?.as_str()))
    }
}

/// "1.234,50", "1,234.50" and "1234.5" in hundredths. The last mark is the decimal one when one or two digits follow it.
fn amount(text: &str) -> Option<u64> {
    let text = re!(r"\d[\d.,']*").find(text)?.as_str().trim_end_matches(['.', ',', '\'']);
    let (whole, part) = match text.rfind(['.', ',']) {
        Some(at) if text.len() - at <= 3 => (&text[..at], &text[at + 1..]),
        _ => (text, ""),
    };
    let whole: u64 = whole.replace(['.', ',', '\''], "").parse().ok()?;
    whole.checked_mul(100)?.checked_add(format!("{part:0<2}").parse().ok()?)
}
/// As a word of its own: "49" isn't in "149", nor "eve@example.com" in "steve@example.com".
fn mentioned(words: &str, value: &str) -> bool {
    !value.is_empty() && super::mentioned(words, value)
}
/// Whether somebody would read it as words, an address or money. Every form has numbers and codes that nobody has to look at.
fn plain(value: &str) -> bool {
    value.contains('@')
        || re!(r"\p{L}{2,}\s+\p{L}{2,}|^\p{L}{4,}$|^(on|yes)$").is_match(value) && !matches!(value, "true" | "false" | "null" | "undefined")
        || re!(r"[$€£]\s?\d|\d\s?[$€£]").is_match(value)
}

#[derive(PartialEq, Clone, Copy)]
enum Is {
    /// Who gets it.
    Whom,
    Money,
    /// What the agent writes for him. He reads it on the card.
    Text,
    /// A name the site gave to something. It says nothing to him.
    Code,
    Other,
}
fn last(name: &str) -> String {
    let name = name.rsplit('.').next().unwrap_or_default();
    name.split('[').next().unwrap_or(name).to_lowercase()
}
fn kind(name: &str) -> Is {
    let key = if name == "Request" { "text".into() } else { last(name) };
    match key.as_str() {
        "to" | "cc" | "bcc" | "recipient" | "recipients" | "payee" | "iban" | "attendees" | "invitee" => Is::Whom,
        "amount" | "total" | "price" | "sum" | "usd" | "eur" | "gbp" => Is::Money,
        "text" | "message" | "body" | "content" | "comment" | "reply" | "note" | "subject" | "title" | "description" => Is::Text,
        "id" | "action" | "method" | "lang" | "locale" | "utf8" | "commit" | "submit" | "redirect" | "next" => Is::Code,
        k if k.ends_with("amount") || k.ends_with("_total") || k.ends_with("_price") => Is::Money,
        k if k.ends_with("recipient") || k.starts_with("to_") => Is::Whom,
        k if k.ends_with("_id") || k.ends_with("uuid") || re!(r"[a-z]Id$").is_match(name) => Is::Code,
        _ => Is::Other,
    }
}

/// What went out before to the address of this request: when, from which task, and with what.
struct Before {
    at: f64,
    task: Option<String>,
    facts: Vec<(String, String)>,
}
fn before(db: &Connection, address: &str) -> Result<Vec<Before>, Fault> {
    // A yes has no receipt in its first moment, and that is just when the second card is open.
    let mut query = db.prepare(
        "SELECT made,task,request FROM receipt WHERE state IN ('sent','pending') AND made>?1 AND json_extract(request,'$[1][1]')=?2
        UNION ALL SELECT closed,task,coalesce(edited,json_extract(body,'$.facts')) FROM ask WHERE state='answered' AND choice='yes'
            AND closed>?3 AND json_extract(body,'$.facts[1][1]')=?2 AND NOT EXISTS(SELECT 1 FROM receipt WHERE answer=ask.id)
        ORDER BY 1 DESC LIMIT 50",
    )?;
    let rows = query.query_map(params![now() - PAID, address, now() - 60.], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, Value>(2)?)))?;
    rows.map(|r| {
        let (at, task, facts) = r?;
        Ok(Before { at, task, facts: serde_json::from_value(facts).unwrap_or_default() })
    })
    .collect()
}
/// The part of the facts that goes out.
fn request(facts: &[(String, String)]) -> &[(String, String)] {
    let held = facts.first().is_some_and(|(k, _)| k == "Method");
    let end = facts.iter().position(|(k, _)| k == "Button").filter(|_| held).unwrap_or(facts.len());
    &facts[..end]
}
fn text(facts: &[(String, String)]) -> Option<&str> {
    request(facts).iter().find(|(k, _)| kind(k) == Is::Text && !matches!(last(k).as_str(), "subject" | "title")).map(|(_, v)| v.trim())
}
/// The sentence for a request that goes where something went already.
pub(super) fn again(db: &Connection, q: &Ask) -> Result<Option<Mark>, Fault> {
    let sent = request(&q.facts);
    let [(method, _), (_, address), ..] = sent else { return Ok(None) };
    if method != "Method" {
        return Ok(None);
    }
    // What makes it the same: everything but the text and what changes with each page.
    let same = |facts: &[(String, String)]| -> Vec<(String, String)> {
        let mut all: Vec<_> = request(facts)
            .iter()
            .skip(2)
            .filter(|(k, v)| (k.starts_with("Request.") || k.starts_with("Query.")) && v != "(hidden)" && v != OWN && kind(k) != Is::Text)
            .cloned()
            .collect();
        all.sort();
        all
    };
    let mine = same(&q.facts);
    let paid = pays(&q.facts).is_some() || mine.iter().any(|(k, _)| kind(k) == Is::Money);
    for b in before(db, address)? {
        // GET /order can show the form that POST /order submits.
        if b.facts.first().is_some_and(|(_, v)| v == "GET") && sent[0].1 == "POST" && mine.is_empty() {
            continue;
        }
        let repeated = text(&b.facts) == text(&q.facts);
        if same(&b.facts) != mine || b.at < now() - AGAIN && !paid || !repeated && b.task == q.task {
            continue;
        }
        let at = jiff::Timestamp::from_second(b.at as i64).unwrap_or_default().to_zoned(jiff::tz::TimeZone::system());
        let when = at.strftime(if at.date() == Zoned::now().date() { "at %H:%M" } else { "on %-d %b, %H:%M" });
        let what = match text(&b.facts).filter(|t| !t.is_empty()) {
            _ if repeated => "Sent already, ".to_string() + &when.to_string(),
            Some(t) => {
                let line = t.split_whitespace().collect::<Vec<_>>().join(" ");
                let short: String = line.chars().take(80).collect();
                format!("Sent here {when}: “{short}{}”", if short.len() < line.len() { "…" } else { "" })
            }
            None => format!("Sent here {when}."),
        };
        return Ok(Some(Mark { fact: 1, why: if what.ends_with(['”', '.']) { what } else { what + "." } }));
    }
    Ok(None)
}
/// The amount a button spends, and the fact it stands in. A price beside a button that doesn't pay is only a price.
fn pays(facts: &[(String, String)]) -> Option<(usize, Option<u64>)> {
    let at = facts.iter().position(|(k, _)| k == "Button")?;
    let button = facts[at].1.to_lowercase();
    let sure = re!(
        r"^(pay|buy|purchase|place (your |the )?order|order( now)?$|transfer|donate|bezahlen|kaufen|jetzt kaufen|(kosten|zahlungs)pflichtig|bestellen|überweisen|spenden|payer|acheter|pagar|comprar)\b"
    );
    let maybe = re!(r"^(book|reserve|subscribe|upgrade|renew|confirm|complete|refund|buchen|reservieren|abonnieren|jetzt buchen)\b");
    if re!(r"\d\s?(€|eur|usd|gbp|\$|£)|(€|eur|usd|gbp|\$|£)\s?\d").is_match(&button) && (sure.is_match(&button) || maybe.is_match(&button))
    {
        return Some((at, amount(&button)));
    }
    // A cart shows the price of each thing too. The whole is the highest.
    let shown = facts.iter().rposition(|(k, _)| k == "Amounts shown");
    let most = shown.and_then(|i| re!(r"\d[\d.,]*").find_iter(&facts[i].1).filter_map(|m| amount(m.as_str())).max());
    if most.is_some() && (sure.is_match(&button) || maybe.is_match(&button)) {
        Some((shown?, most))
    } else {
        sure.is_match(&button).then_some((at, None))
    }
}

/// Puts the warnings of a card in place. `typed` is what the agent entered on the page, when that is known.
pub(super) fn mark(ws: &Workspace, q: &mut Ask) -> Result<(), Fault> {
    let db = ws.store.read();
    let said = match &q.task {
        Some(task) => Some(Said::load(&db, task)?),
        None => None, // an agent elsewhere: we don't know what he told it
    };
    let facts = &q.facts;
    let sent = request(facts).len();
    let held = sent < facts.len();
    let mut marks: Vec<(usize, String)> = Vec::new();
    let unseen: Vec<&str> = facts[sent..].iter().filter(|(k, _)| k == "Hidden field").map(|(_, v)| v.as_str()).collect();
    let asked = |s: &Said| {
        re!(r"\b(repl(y|ies)|answers?|write|sen[dt]|messages?|comments?|post|tell|say|note|respond|e?mail|draft|review|ask|text|invite|request|confirm|thank|report|antworte?|schreibe?|sag|schick\w*|frag\w*)\b").is_match(&s.words)
    };
    let spent = |n: Option<u64>| match (n, &said) {
        (Some(0), _) => None,
        (None, _) => Some("This costs money, and the page shows no amount.".to_string()),
        (_, None) => Some("This is money. Check the amount.".into()),
        (Some(n), Some(s)) => match s.limit() {
            Some(limit) if n > limit => Some(format!(
                "More than the {} you allowed.",
                if limit % 100 == 0 { format!("{}", limit / 100) } else { format!("{}.{:02}", limit / 100, limit % 100) }
            )),
            Some(_) => None,
            None => (!s.amounts().any(|m| m == n)).then(|| "You didn’t name this amount.".into()),
        },
    };
    for (i, (name, value)) in facts.iter().enumerate() {
        if held && i < sent && q.task.is_some() && name.starts_with("Query.") && value == "(hidden)" {
            marks.push((i, "The page sends a code here that can’t be shown.".into()))
        }
        // The page's own fields only stand here to compare. What goes out is marked where it goes out.
        if held && i >= sent || value.is_empty() || value == "(hidden)" || value == OWN {
            continue;
        }
        let field = !held || name == "Request" || name.starts_with("Request.") || name.starts_with("Query.");
        let typed = q.typed.as_ref().is_none_or(|all| all.iter().any(|t| t.trim() == value.trim()));
        let why = if name.starts_with("Header.") {
            // Those of every page say nothing to him, and nor does the cookie of the site he is on.
            let usual = re!(
                r"^header\.(cookie|accept.*|content-type|cache-control|pragma|priority|dnt|x-requested-with|if-.*|.*(csrf|xsrf|version|request-?id|trace.*))$"
            );
            (!usual.is_match(&name.to_lowercase()) && plain(value)).then(|| "The page adds this and doesn’t show it.".to_string())
        } else if name == "Method" {
            value.starts_with("DELETE").then(|| "This deletes something.".into())
        } else if !field {
            None
        } else {
            match kind(name) {
                Is::Whom => new(&db, said.as_ref(), value)?,
                Is::Money => spent(amount(value)),
                Is::Text => said.as_ref().filter(|s| held && !asked(s) && !s.value(value)).map(|_| "You didn’t ask for a text.".into()),
                _ if unseen.contains(&last_part(name)) && plain(value) => Some("The page adds this and doesn’t show it.".into()),
                Is::Code => None,
                Is::Other => {
                    let one = value == "1" && re!(r"^(n|qty|quantity|count|menge|anzahl)$").is_match(&last(name));
                    said.as_ref()
                        .filter(|s| held && typed && !one && !unseen.contains(&last_part(name)) && !s.value(value))
                        .map(|_| "You didn’t say this.".into())
                }
            }
        };
        marks.extend(why.map(|why| (i, why)));
    }
    let page = facts.iter().find(|(k, _)| k == "Page").and_then(|(_, url)| origin(url));
    if let Some(at) = facts.iter().position(|(k, v)| matches!(k.as_str(), "Address" | "Destination") && origin(v).is_some())
        && page.is_some()
    {
        let to = facts[at].1.as_str();
        if origin(to) != page {
            marks.push((at, "This goes to another site than the page.".into()))
        } else if held && said.as_ref().is_some_and(|s| !s.site(to)) {
            marks.push((at, "You didn’t name this site.".into()))
        }
    }
    if held {
        let button = facts[sent].1.to_lowercase();
        let ends = re!(r"^(delete|remove|erase|löschen|entfernen|supprimer|eliminar)\b");
        if ends.is_match(&button)
            && !facts[0].1.starts_with("DELETE")
            && said.as_ref().is_none_or(|s| !re!(r"\b(delete|remove|erase|get rid|lösch\w*|entfern\w*)\b").is_match(&s.words))
        {
            marks.push((sent, "This deletes something.".into()))
        }
        // One line about money is enough: an amount in the request says more than one on the page.
        if !facts[..sent].iter().any(|(k, v)| kind(k) == Is::Money && amount(v).is_some())
            && let Some((at, n)) = pays(facts)
        {
            marks.extend(spent(n).map(|why| (at, why)))
        }
        if let Some(at) = facts.iter().position(|(k, _)| k == "Same button name") {
            marks.push((at, format!("{} buttons have this name. Look at the picture.", facts[at].1)))
        }
    }
    marks.retain(|(i, _)| !q.marks.iter().any(|m| m.fact == *i));
    q.marks.extend(marks.into_iter().map(|(fact, why)| Mark { fact, why }));
    let before = again(&db, q)?;
    q.marks.extend(before);
    Ok(())
}
fn last_part(name: &str) -> &str {
    name.strip_prefix("Request.").or(name.strip_prefix("Query.")).unwrap_or(name)
}
/// Whether something went to them before, in his name. A name he knows at an address he doesn't is the oldest trick there is.
fn new(db: &Connection, said: Option<&Said>, value: &str) -> Result<Option<String>, Fault> {
    let whom = value.trim().to_lowercase();
    if said.is_some_and(|s| mentioned(&s.words, &whom)) {
        return Ok(None);
    }
    let sent = |part: String| -> Result<Option<String>, Fault> {
        let sql = "SELECT request FROM receipt WHERE state='sent' AND instr(lower(request),?)>0 ORDER BY made DESC LIMIT 1";
        Ok(db.query_row(sql, [part], |r| r.get(0)).optional()?)
    };
    if sent(json!(whom).to_string())?.is_some() {
        return Ok(None);
    }
    if let Some((name, _)) = whom.split_once('@').filter(|(n, _)| !n.is_empty())
        && let Some(request) = sent(format!("\"{name}@"))?
        && let Some(known) = Regex::new(&format!(r#""({}@[^"\s]+)""#, regex::escape(name)))
            .ok()
            .and_then(|r| Some(r.captures(&request.to_lowercase())?[1].to_string()))
    {
        return Ok(Some(format!("New. Before, it was {known}.")));
    }
    Ok(Some(if whom.contains('@') { "You haven’t written to this address before." } else { "Nothing went there before." }.into()))
}
