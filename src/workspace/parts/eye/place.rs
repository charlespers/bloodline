//! Which piece of a page he meant, and where that is today. Sites rebuild their pages all the time, so no single path to it is
//! trusted: it is known by its marks, the words around it, the heading above it and the row it stands in, taken together.
use super::words::{self, Kind};
use regex::Regex;
use scraper::{ElementRef, Html, Node};
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

/// The attribute that `ext/eye-read.js` puts on what he pointed at.
const PICKED: &str = "data-eye";
/// What a site gives its elements for programs. It changes less than how they look.
const HOOKS: &str = "itemprop data-testid data-test data-test-id data-qa data-cy data-hook data-field data-key data-symbol data-component data-sku data-component-uptime name headers";

#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Place {
    tag: String,
    id: String,
    hooks: Vec<String>,
    classes: Vec<String>,
    path: Vec<String>,
    before: String,
    after: String,
    head: String,
    /// What else stands in its row, when it is one of several alike.
    pub row: String,
    /// The first line of that. Two things for sale can differ in one word.
    first: String,
    /// Where the first link in it leads. Nothing else tells one thing for sale so well from the next.
    link: String,
    /// Those that looked like it and were something else, each by its first line. None of them is ever taken for it.
    others: Vec<String>,
    /// The words he marked, when they are less than the whole element.
    pub part: String,
    /// Which of the numbers in it, and the word before that one.
    pub nth: usize,
    pub near: String,
    /// How much text it had. What holds the whole page says a price too.
    size: usize,
    /// Another one said the same when he pointed at it.
    twin: bool,
    /// It is in what looks like an ad, so those are not left out.
    pub ads: bool,
}
struct Piece {
    parent: usize,
    place: Place,
    from: usize,
    to: usize,
    /// How many beside it look the same.
    alike: usize,
    link: String,
    picked: bool,
}
pub struct Sheet {
    text: String,
    pieces: Vec<Piece>,
    heads: Vec<(usize, usize)>,
    pub title: String,
    pub password: bool,
}

fn ad(e: &scraper::node::Element) -> bool {
    static AD: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:[\w-]*[_-])?(?:ads?|adbox|adslot|adsbygoogle|advert\w*|sponsored|dfp|taboola|outbrain)(?:[_-][\w-]*)?$")
            .unwrap()
    });
    e.name() == "ins"
        || [e.attr("id"), e.attr("class"), e.attr("aria-label")]
            .into_iter()
            .flatten()
            .any(|s| s.split_whitespace().take(20).any(|w| AD.is_match(w)))
}
const SKIP: &str = " script style template noscript svg iframe s del strike video audio canvas object ";
const BLOCK: &str = " address article aside blockquote body br button dd details dialog div dl dt fieldset figcaption figure footer form \
    h1 h2 h3 h4 h5 h6 header hr li main nav ol p pre section summary table tbody td tfoot th thead tr ul ";

impl Sheet {
    pub fn read(html: &str, ads: bool) -> Sheet {
        // The parser takes minutes over a page that opens thousands of elements inside each other, which none does in earnest.
        let endless = ["div", "span", "b", "i", "a", "font", "table"]
            .iter()
            .any(|t| html.matches(&format!("<{t}>")).count() > 3000 + html.matches(&format!("</{t}")).count());
        let doc = Html::parse_document(if endless { "" } else { html });
        let mut s = Sheet { text: String::new(), pieces: vec![], heads: vec![], title: String::new(), password: false };
        s.walk(doc.root_element(), usize::MAX, ads);
        // How many brothers have the same tag and classes.
        let mut alike = std::collections::HashMap::new();
        let sign = |p: &Piece| (p.parent, p.place.tag.clone(), p.place.classes.first().cloned());
        for p in &s.pieces {
            *alike.entry(sign(p)).or_insert(0) += usize::from(p.to > p.from)
        }
        for p in &mut s.pieces {
            p.alike = alike[&sign(p)]
        }
        s
    }
    fn walk(&mut self, node: ElementRef, parent: usize, ads: bool) {
        let e = node.value();
        let tag = e.name();
        self.password |= tag == "input" && e.attr("type").is_some_and(|t| t.eq_ignore_ascii_case("password"));
        if tag == "head" {
            let title = node.child_elements().find(|n| n.value().name() == "title");
            self.title = title.map(|t| flat(&t.text().collect::<String>())).unwrap_or_default();
            return;
        }
        let style = e.attr("style").unwrap_or_default().replace(' ', "").to_ascii_lowercase();
        // A page can nest as deep as it likes, and this goes down with it.
        let depth = self.pieces.get(parent).map_or(0, |p| p.place.path.len());
        if depth > 250
            || SKIP.contains(&format!(" {tag} "))
            || tag == "option" && e.attr("selected").is_none()
            || e.attr("hidden").is_some()
            || ["display:none", "visibility:hidden", "line-through"].iter().any(|h| style.contains(h))
            || !ads && depth > 1 && ad(e)
        {
            return;
        }
        let block = BLOCK.contains(&format!(" {tag} ")) || e.attr("data-b").is_some();
        self.gap(block);
        let class = e.attr("class").unwrap_or_default();
        // 429<sup>99</sup> is not 42999.
        if (tag == "sup" || ["cent", "fraction", "decimal"].iter().any(|w| class.contains(w)))
            && self.text.ends_with(|c: char| c.is_ascii_digit())
        {
            let inside = flat(&node.text().collect::<String>());
            if inside.len() == 2 && inside.bytes().all(|b| b.is_ascii_digit()) {
                self.text.push('.')
            }
        }
        let nth = node.prev_siblings().filter(|n| n.value().as_element().is_some_and(|o| o.name() == tag)).count();
        let mut path = self.pieces.get(parent).map(|p| p.place.path.clone()).unwrap_or_default();
        path.push(format!("{tag}:{nth}"));
        let me = self.pieces.len();
        self.pieces.push(Piece {
            parent,
            place: Place {
                tag: tag.into(),
                // One made anew for each visit says nothing.
                id: e.attr("id").filter(|i| i.len() < 60 && !words::random(i)).unwrap_or_default().into(),
                hooks: HOOKS.split(' ').filter_map(|k| e.attr(k).filter(|v| v.len() < 80).map(|v| format!("{k}={v}"))).collect(),
                classes: class.split_whitespace().filter(|c| !words::random(c)).take(8).map(String::from).collect(),
                path,
                ads,
                ..Default::default()
            },
            from: self.text.len(),
            to: 0,
            alike: 0,
            link: e
                .attr("href")
                .filter(|h| tag == "a" && h.len() < 200 && !h.starts_with(['#', 'j']))
                .map(steady)
                .unwrap_or_default()
                .into(),
            picked: e.attr(PICKED).is_some(),
        });
        for child in node.children() {
            match child.value() {
                Node::Text(t) => self.write(t),
                _ => _ = ElementRef::wrap(child).map(|e| self.walk(e, me, ads)),
            }
        }
        self.pieces[me].to = self.text.len();
        if matches!(tag, "h1" | "h2" | "h3" | "h4" | "caption" | "legend") {
            self.heads.push((self.pieces[me].from, self.text.len()))
        }
        self.gap(block);
    }
    fn gap(&mut self, block: bool) {
        if block && !self.text.is_empty() && !self.text.ends_with('\n') {
            self.text.push('\n')
        }
    }
    fn write(&mut self, text: &str) {
        let hidden =
            |c: &char| matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
        for c in text.chars().filter(|c| !hidden(c)) {
            if !c.is_whitespace() {
                self.text.push(c)
            } else if !self.text.is_empty() && !self.text.ends_with(char::is_whitespace) {
                self.text.push(' ')
            }
        }
    }
    fn of(&self, i: usize) -> &str {
        self.text[self.pieces[i].from..self.pieces[i].to].trim()
    }
    fn cut(&self, from: usize, to: usize) -> &str {
        &self.text[self.text.ceil_char_boundary(from)..self.text.floor_char_boundary(to).max(self.text.ceil_char_boundary(from))]
    }
    /// With the words around it, which are only needed for those that could be it.
    fn place(&self, i: usize) -> Place {
        let p = &self.pieces[i];
        let mut place = p.place.clone();
        place.before = tail(self.cut(p.from.saturating_sub(90), p.from), 6);
        place.after = lead(self.cut(p.to, p.to + 60), 4);
        let head = self.heads.iter().rev().find(|(_, to)| *to <= p.from);
        place.head = head.map(|&(from, to)| lead(self.cut(from, to), 10)).unwrap_or_default();
        if let Some((at, row)) = self.row(i) {
            place.link = self.link(at).into();
            place.first = row.lines().map(named).find(|l| !l.is_empty()).unwrap_or_default();
            place.row = named(&row)
        }
        place
    }
    /// What else stands in its row, when it is in one of several alike.
    fn row(&self, i: usize) -> Option<(usize, String)> {
        let p = &self.pieces[i];
        let mut up = p.parent;
        while let Some(r) = self.pieces.get(up) {
            if r.alike >= if matches!(r.place.tag.as_str(), "tr" | "li") { 2 } else { 3 } {
                let around = [self.cut(r.from, p.from), " ", self.cut(p.to, r.to)].concat();
                if around.chars().any(char::is_alphabetic) {
                    return (around.len() < 4000).then_some((up, around));
                }
            }
            up = r.parent
        }
        None
    }
    fn link(&self, i: usize) -> &str {
        let inside = self.pieces[i..].iter().take_while(|p| p.from < self.pieces[i].to);
        inside.map(|p| p.link.as_str()).find(|l| !l.is_empty()).unwrap_or_default()
    }
    /// What one of several goes by: the first line of its row, and what it says itself where one row holds them all.
    fn called(&self, i: usize) -> [String; 2] {
        let first = |t: &str| words::short(&t.lines().map(flat).find(|l| l.chars().any(char::is_alphanumeric)).unwrap_or_default(), 60);
        let (at, row) = self.row(i).unwrap_or_default();
        [format!("{at} {}", first(&row)), format!("= {}", first(self.of(i)))]
    }
    /// What he pointed at: the element, or the one around it when a price is made of pieces.
    pub fn picked(&self, part: &str) -> Option<(Place, Kind, String, String)> {
        let mut i = self.pieces.iter().position(|p| p.picked)?;
        let part = part.split_whitespace().collect::<Vec<_>>().join(" ");
        while self.of(i).is_empty() || !part.is_empty() && !flat(self.of(i)).contains(&part) {
            i = Some(self.pieces[i].parent).filter(|p| *p != usize::MAX)?
        }
        if part.is_empty() && words::kind(self.of(i)) != Kind::Price && self.of(i).len() < 12 {
            let mut up = i;
            for _ in 0..3 {
                up = self.pieces[up].parent;
                let Some(text) = self.pieces.get(up).map(|_| self.of(up)).filter(|t| t.len() < 40) else { break };
                if self.of(i).chars().all(|c| c.is_ascii_digit() || "$€£¥., ".contains(c)) && words::kind(text) == Kind::Price {
                    i = up;
                    break;
                }
            }
        }
        let (mut place, text) = (self.place(i), self.of(i));
        place.size = text.len();
        // Who marks most of it means all of it.
        let whole = part.is_empty() || 2 * part.len() > flat(text).len() && words::kind(&part) == Kind::Area || part == flat(text);
        let kind = match words::kind(if whole { text } else { &part }) {
            Kind::Area if !whole => Kind::Text,
            kind => kind,
        };
        if !whole {
            place.part = part.clone()
        }
        if matches!(kind, Kind::Price | Kind::Number) {
            let line = flat(text);
            let all = words::amounts(&line, kind);
            let at = if whole { 0 } else { line.find(&part).unwrap_or(0) };
            place.nth = all.iter().position(|a| a.to > at).unwrap_or(0);
            place.near = all.get(place.nth).map(|a| word_before(&line, a.from)).unwrap_or_default();
        }
        if kind != Kind::Area && words::still(text).is_empty() && text.chars().any(char::is_alphanumeric) {
            return None;
        }
        let me = self.called(i);
        let like: Vec<usize> = (0..self.pieces.len()).filter(|&j| place.marks(&self.pieces[j].place) > 0.75).take(200).collect();
        for j in like {
            let [row, own] = self.called(j);
            let other = if row == me[0] { (own != me[1]).then_some(own) } else { row.split_once(' ').map(|r| r.1.into()) };
            place.others.extend(other.filter(|o| o.len() > 2 && !me[0].ends_with(o.as_str())))
        }
        place.twin =
            (0..self.pieces.len()).any(|j| j != i && self.pieces[j].place.tag == place.tag && self.of(j) == text && self.row(j).is_none());
        place.others.sort();
        place.others.dedup();
        let value = value(&place, kind, text)?;
        let (at, row) = self.row(i).unwrap_or_default();
        // Only what sets it apart: "Buy" stands in every row.
        if !place.row.is_empty() {
            let beside: Vec<usize> = (0..self.pieces.len())
                .filter(|j| {
                    *j != at && self.pieces[*j].parent == self.pieces[at].parent && self.pieces[*j].place.tag == self.pieces[at].place.tag
                })
                .take(60)
                .collect();
            let brothers: Vec<String> = beside.iter().map(|&j| format!(" {} ", named(self.of(j)))).collect();
            // A link that others have too says nothing about this one.
            if beside.iter().any(|&j| self.link(j) == place.link) {
                place.link.clear()
            }
            let common = |w: &str| 2 * brothers.iter().filter(|b| b.contains(&format!(" {w} "))).count() >= brothers.len().max(1);
            place.row = place.row.split(' ').filter(|w| !common(w)).take(8).collect::<Vec<_>>().join(" ")
        }
        let one = !matches!(kind, Kind::Text | Kind::Area);
        let names = |l: &String| {
            l.starts_with(char::is_alphanumeric)
                && l.chars().filter(|c| c.is_alphabetic()).count() > 1
                && words::stock(l).is_none()
                && !l.starts_with("by ")
                && !l.ends_with(':')
        };
        let name = row.lines().filter(|_| one).map(|l| words::still(&flat(l))).find(names);
        // Without one, a price is that of the heading above it.
        let head = self
            .heads
            .iter()
            .rev()
            .find(|(_, to)| one && kind != Kind::Status && *to <= self.pieces[i].from)
            .map(|&(from, to)| flat(self.cut(from, to)));
        let name = name.or(head.filter(|h| h.len() < 80)).unwrap_or_default();
        Some((place, kind, value, words::short(&name, 70)))
    }
    /// Where "Sold out" was may be a button now. If all that is said about it under the same heading agrees, that is the answer.
    pub fn stock(&self, was: &Place) -> Option<String> {
        let mut found = None;
        for i in 0..self.pieces.len() {
            let text = self.of(i);
            if text.is_empty() || text.len() > 40 {
                continue;
            }
            let Some(yes) = words::stock(&flat(text)) else { continue };
            let here = self.place(i);
            if alike(&was.head, &here.head) < 0.6 || !was.row.is_empty() && within(&was.row, &here.row) < 0.7 {
                continue;
            }
            if found.replace(yes).is_some_and(|f| f != yes) {
                return None;
            }
        }
        found.map(|yes| if yes { "In stock" } else { "Sold out" }.into())
    }
    /// The same thing on this page, and what it says. None when it isn't there, or when two could be it.
    pub fn find(&self, was: &Place, kind: Kind, old: &str) -> Option<String> {
        let mut best: Vec<(f64, usize, String)> = vec![];
        for (i, p) in self.pieces.iter().enumerate() {
            // Cheap first: a page has thousands of elements.
            let text = self.of(i);
            let most = if matches!(kind, Kind::Text | Kind::Area) { 600 + 4 * was.size } else { 30 + 2 * was.size };
            if text.is_empty() || kind != Kind::Area && was.size > 0 && text.len() > most {
                continue;
            }
            let few = matches!(kind, Kind::Price | Kind::Number | Kind::Stock);
            if if few { value(was, kind, text).is_none() } else { was.marks(&p.place) < 0.2 } {
                continue;
            }
            let here = self.place(i);
            if !was.others.is_empty() {
                let [row, own] = self.called(i);
                if [row.split_once(' ').map_or("", |r| r.1), &own].iter().any(|c| was.others.iter().any(|o| o == c)) {
                    continue;
                }
            }
            let mut score = was.like(&here);
            let said = value(was, kind, text);
            // What still stands there as it was is the same one, whatever was put beside it.
            if matches!(kind, Kind::Status | Kind::Text)
                && (score > 0. || old.len() > 24)
                && !was.twin
                && was.tag == here.tag
                && said.as_deref() == Some(old)
            {
                score = score.max(0.9)
            }
            // Most of a longer text stays when some of it changes. Of a price or a status nothing does.
            if let (Kind::Text | Kind::Area, Some(now)) = (kind, &said)
                && score > 0.
            {
                score = 0.6 * score
                    + 0.4 * if kind == Kind::Area { shared(old.lines(), now.lines()) } else { shared(old.split(' '), now.split(' ')) }
            }
            if score < 0.5 || best.first().is_some_and(|b| score < b.0 - 0.05) {
                continue;
            }
            if let Some(value) = said {
                best.push((score, i, value));
                best.sort_by(|a, b| b.0.total_cmp(&a.0));
            }
        }
        let (score, i, value) = best.first()?.clone();
        // The element around it says the same thing. Another one that is as likely and says something else means nobody knows.
        let inside = |a: usize, b: usize| self.pieces[a].from <= self.pieces[b].from && self.pieces[b].to <= self.pieces[a].to;
        let other = best.iter().skip(1).any(|(s, j, v)| *s > score - 0.01 && *v != value && !inside(i, *j) && !inside(*j, i));
        (!other).then_some(value)
    }
    /// Whether these words are anywhere on it.
    pub fn has(&self, text: &str) -> bool {
        flat(&self.text).contains(&flat(text))
    }
    /// The first lines, which say what is wrong with a page.
    pub fn lead(&self) -> impl Iterator<Item = &str> {
        let heads = self.heads.iter().map(|&(from, to)| self.cut(from, to));
        let short = self.text.len() < 1500;
        [self.title.as_str()].into_iter().chain(heads.take(2)).chain(self.text.lines().take(if short { 2 } else { 0 }))
    }
    pub fn len(&self) -> usize {
        self.text.len()
    }
}
/// An address without a long tail, which is often made for one visit.
fn steady(link: &str) -> &str {
    link.split_once('?').filter(|(_, tail)| tail.len() > 24).map_or(link, |(head, _)| head)
}
pub fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
fn word_before(line: &str, at: usize) -> String {
    words::plain(&line[..at]).split(' ').next_back().unwrap_or_default().into()
}
fn tail(text: &str, n: usize) -> String {
    let text = words::plain(text);
    let all: Vec<_> = text.split(' ').collect();
    all[all.len().saturating_sub(n)..].join(" ")
}
fn lead(text: &str, n: usize) -> String {
    words::plain(text).split(' ').take(n).collect::<Vec<_>>().join(" ")
}
/// What it says, for the kind of thing it is.
fn value(place: &Place, kind: Kind, text: &str) -> Option<String> {
    let line = flat(text);
    match kind {
        Kind::Price | Kind::Number => {
            let all = words::amounts(&line, kind);
            let near = |a: &&words::Amount| word_before(&line, a.from) == place.near;
            let same = all.get(place.nth).filter(near);
            same.or_else(|| all.iter().find(near).filter(|_| !place.near.is_empty()))
                .or(all.get(place.nth))
                .or(all.first())
                .map(|a| a.shown.clone())
        }
        Kind::Stock => words::stock(&line).map(|yes| if yes { "In stock" } else { "Sold out" }.into()),
        Kind::Status | Kind::Text if !place.part.is_empty() => {
            // The sentence of now that is most like the one he marked.
            let ends = |c: char| matches!(c, '\n' | '.' | '!' | '?' | ';');
            let whole = line.contains(&place.part).then(|| place.part.clone());
            let like = |s: &str| similar::TextDiff::from_words(place.part.as_str(), s).ratio();
            whole.or_else(|| {
                let best = text.split_inclusive(ends).map(flat).max_by(|a, b| like(a).total_cmp(&like(b)))?;
                (like(&best) > 0.4).then_some(best)
            })
        }
        Kind::Status | Kind::Text => Some(line),
        Kind::Area => {
            // Who points at a whole page watches the first few hundred lines of it.
            let text = &text[..text.floor_char_boundary(24_000)];
            let lines: Vec<_> = text.lines().map(|l| words::uncounted(&words::still(&flat(l)))).filter(|l| !l.is_empty()).collect();
            (!lines.is_empty()).then(|| lines.join("\n"))
        }
    }
}
/// The words of a row, without its numbers.
fn named(text: &str) -> String {
    words::plain(text).split(' ').filter(|w| !w.contains('#')).take(40).collect::<Vec<_>>().join(" ")
}
/// How much of `a` is in `b`, by words.
fn within(a: &str, b: &str) -> f64 {
    let b: Vec<_> = b.split(' ').collect();
    let all = a.split(' ').count();
    a.split(' ').filter(|w| b.contains(w)).count() as f64 / all as f64
}
/// How much two texts have in common, by words.
fn alike(a: &str, b: &str) -> f64 {
    shared(a.split(' '), b.split(' '))
}
/// How many lines two texts have in common, from 0 to 1.
pub fn common(a: &str, b: &str) -> f64 {
    shared(a.lines(), b.lines())
}
fn shared<'a>(a: impl Iterator<Item = &'a str>, b: impl Iterator<Item = &'a str>) -> f64 {
    let mut left = std::collections::HashMap::<&str, usize>::new();
    let (mut all, mut both) = (0, 0);
    for w in b {
        *left.entry(w).or_default() += 1;
        all += 1
    }
    for w in a {
        all += 1;
        if let Some(n) = left.get_mut(w).filter(|n| **n > 0) {
            *n -= 1;
            both += 1
        }
    }
    2. * both as f64 / all.max(1) as f64
}
impl Place {
    fn share(was: &[String], now: &[String]) -> f64 {
        2. * was.iter().filter(|w| now.contains(w)).count() as f64 / (was.len() + now.len()).max(1) as f64
    }
    /// How far the element itself is the same, whatever stands around it.
    fn marks(&self, now: &Place) -> f64 {
        let mut all = Sum::default();
        all.add(4., &self.id, || f64::from(self.id == now.id));
        all.add(4., &self.hooks.concat(), || Self::share(&self.hooks, &now.hooks));
        all.add(2., &self.classes.concat(), || Self::share(&self.classes, &now.classes));
        all.add(1., &self.tag, || f64::from(self.tag == now.tag));
        // From the element outwards: something new at the top of the page moves only the outer steps.
        all.add(2., "path", || {
            let steps = self.path.len().max(now.path.len()) as f64;
            self.path.iter().rev().zip(now.path.iter().rev()).map(|(a, b)| f64::from(a == b)).sum::<f64>() / steps
        });
        all.done()
    }
    /// How far the row it stands in is the same one.
    fn beside(&self, now: &Place) -> f64 {
        let words = within(&self.row, &now.row) * if self.first == now.first { 1. } else { 0.85 };
        match (self.link.as_str(), now.link.as_str()) {
            ("", _) => words,
            (was, is) if was == is => 1.,
            // A site can give all its pages new addresses. Then every word has to be the same, and some that only this one has.
            _ if words == 1. && !self.row.is_empty() => 0.75,
            _ => 0.,
        }
    }
    fn like(&self, now: &Place) -> f64 {
        let known = !self.id.is_empty() && self.id == now.id || !self.hooks.is_empty() && self.hooks == now.hooks;
        // In one of several alike, that one has to be his: by its link, or by its words. Something else in its place is not.
        if !(self.row.is_empty() && self.link.is_empty()) && (self.id.is_empty() || self.id != now.id) && self.beside(now) < 0.7 {
            return 0.;
        }
        let mut all = Sum::default();
        // A plain element is known by what stands around it.
        let marked = !(self.id.is_empty() && self.hooks.is_empty() && self.classes.is_empty());
        all.add(if marked { 6. } else { 3. }, "marks", || self.marks(now));
        all.add(4., &self.row, || self.beside(now));
        all.add(3., &self.before, || alike(&self.before, &now.before));
        all.add(1., &self.after, || alike(&self.after, &now.after));
        all.add(2., &self.head, || alike(&self.head, &now.head));
        // It stood alone, and this is one of several.
        all.done() * if self.row.is_empty() && !now.row.is_empty() && !known { 0.7 } else { 1. }
    }
}
/// An average over what is known.
#[derive(Default)]
struct Sum(f64, f64);
impl Sum {
    fn add(&mut self, weight: f64, known: &str, like: impl FnOnce() -> f64) {
        if !known.is_empty() {
            self.0 += weight * like();
            self.1 += weight
        }
    }
    fn done(&self) -> f64 {
        self.0 / self.1.max(1.)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sheet(body: &str) -> Sheet {
        Sheet::read(&format!("<title>T</title><body>{body}"), false)
    }
    /// What was marked on the first page, as it is read on the second.
    fn then(was: &str, now: &str) -> Option<String> {
        let (place, kind, value, _) = sheet(was).picked("").unwrap();
        assert_eq!(sheet(was).find(&place, kind, &value).as_ref(), Some(&value), "it finds it where it was");
        sheet(now).find(&place, kind, &value)
    }
    #[test]
    fn it_is_found_again_after_the_page_was_changed_around_it() {
        let was = "<div class=top>Sale</div><h1>Lamp</h1><p>Free over $50</p><div class='buy a1b2c3d4'>Price <b data-eye>$42.00</b></div><ul><li>Bulb <b>$9.00</b><li>Shade <b>$19.00</b></ul>";
        for (now, says) in [
            // New things above it, other made-up names, another tag.
            (
                "<nav>x</nav><div class=top>Winter</div><div class=top>Now</div><main><h1>Lamp</h1><p>Free over $60</p><div class='buy z9y8x7'>Price <b>$39.00</b></div></main><ul><li>Bulb <b>$9.00</b><li>Shade <b>$19.00</b></ul>",
                Some("$39.00"),
            ),
            (
                "<h1>Lamp</h1><section class=buy><span>Price</span> <strong>$38.00</strong></section><ul><li>Bulb <b>$9.00</b></ul>",
                Some("$38.00"),
            ),
            // Cheaper, with the old price struck through beside it.
            ("<h1>Lamp</h1><div class=buy>Price <s>$42.00</s> <b>$36.00</b></div>", Some("$36.00")),
            // Gone. The price of something else is not its price.
            ("<h1>Lamp</h1><p>Not made any more.</p><ul><li>Bulb <b>$9.00</b><li>Shade <b>$19.00</b></ul>", None),
        ] {
            assert_eq!(then(was, now).as_deref(), says, "{now}")
        }
    }
    #[test]
    fn a_row_is_known_by_what_stands_in_it() {
        let row = |name: &str, price: &str, picked: &str| format!("<tr><td>{name}<td {picked}>{price}<td>Buy");
        let was =
            format!("<table>{}{}{}</table>", row("Bitcoin", "$90,100", ""), row("Ether", "$3,100", "data-eye"), row("Solana", "$140", ""));
        let moved = format!("<table>{}{}{}</table>", row("Ether", "$3,050", ""), row("Solana", "$141", ""), row("Bitcoin", "$90,000", ""));
        assert_eq!(then(&was, &moved).as_deref(), Some("$3,050"));
        let gone = format!("<table>{}{}{}</table>", row("Bitcoin", "$90,100", ""), row("Dogecoin", "$1", ""), row("Solana", "$140", ""));
        assert_eq!(then(&was, &gone), None, "what stands in its place is something else");
        // Two that differ in one word, and his is gone.
        let card = |to: &str, name: &str, price: &str, picked: &str| {
            format!("<div class=card><a href='/p/{to}'>Lenovo ThinkPad</a><p>{name}</p><b {picked}>{price}</b></div>")
        };
        let was_two = [
            card("1", "14 inch, i5, 8 GB", "$900", ""),
            card("2", "14 inch, i7, 8 GB", "$1,300", "data-eye"),
            card("3", "15 inch, i7, 8 GB", "$1,500", ""),
        ]
        .concat();
        let now_two = [
            card("1", "14 inch, i5, 8 GB", "$900", ""),
            card("9", "14 inch, i7, 9 GB", "$450", ""),
            card("3", "15 inch, i7, 8 GB", "$1,500", ""),
        ]
        .concat();
        assert_eq!(then(&was_two, &now_two), None);
        assert_eq!(sheet(&was).picked("").unwrap().3, "Ether");
        let list = sheet("<h1>Lamp</h1><ul><li>Bulb <b>$9.00</b><li>Shade <b data-eye>$19.00</b><li>Cable <b>$5</b></ul>");
        assert_eq!(list.picked("").unwrap().3, "Shade");
    }
    #[test]
    fn a_status_whose_colour_changes_with_it_and_a_price_in_pieces() {
        let was = "<h1>Order 7</h1><p>Status: <span class='badge badge-warn' data-eye>Preparing</span></p><p>Paid: <span class='badge badge-ok'>Yes</span></p>";
        let now = "<h1>Order 7</h1><p>Status: <span class='badge badge-ok'>Shipped</span></p><p>Paid: <span class='badge badge-ok'>Yes</span></p>";
        assert_eq!(then(was, now).as_deref(), Some("Shipped"));
        let (_, kind, value, _) =
            sheet("<div>Now <span><span>$</span><span data-eye>42</span><sup>99</sup></span></div>").picked("").unwrap();
        assert_eq!((kind, value.as_str()), (Kind::Price, "$42.99"));
        let two = sheet("<p data-eye>Was €49.00 now €39.00 with shipping €5.00</p>").picked("€39.00").unwrap();
        assert_eq!(sheet("<p>Was €49.00 now €35.00 with shipping €5.00</p>").find(&two.0, two.1, &two.2).as_deref(), Some("€35.00"));
    }
    #[test]
    fn a_page_that_nests_without_end_ends() {
        let deep = "<div>".repeat(50_000) + "x";
        assert!(sheet(&deep).len() < 10);
    }
}
