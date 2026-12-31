//! Turns the accessibility tree into a short outline: what a page says, and what can be used on it.
use serde::Deserialize;
use serde::de::{Deserializer, Visitor};
use sha2::{Digest, Sha256};
use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::{self, Write};

// The browser must still compute a fresh tree. DOM mutations alone miss
// changes to input values, CSS visibility and the state of controls.
pub type Snapshot = (String, Vec<String>, Option<Stamp>);
#[derive(PartialEq)]
pub struct Stamp(bool, [u8; 32]);
pub fn stamp(raw: &str, urls: bool) -> Stamp {
    Stamp(urls, Sha256::digest(raw.as_bytes()).into())
}

#[derive(Deserialize)]
pub struct Tree<'a> {
    #[serde(borrow)]
    nodes: Vec<Node<'a>>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Node<'a> {
    #[serde(borrow)]
    node_id: Cow<'a, str>,
    #[serde(default)]
    ignored: bool,
    #[serde(borrow, default)]
    role: Text<'a>,
    #[serde(borrow, default)]
    name: Text<'a>,
    #[serde(borrow, default)]
    value: Text<'a>,
    #[serde(borrow, default)]
    properties: Vec<Property<'a>>,
    #[serde(borrow, default)]
    child_ids: Vec<Child<'a>>,
    #[serde(rename = "backendDOMNodeId")]
    element: Option<i64>,
}
// serde only borrows a Cow on the field itself, not inside a Vec.
#[derive(Deserialize)]
struct Child<'a>(#[serde(borrow)] Cow<'a, str>);
#[derive(Deserialize, Default)]
struct Text<'a> {
    #[serde(borrow, default)]
    value: Scalar<'a>,
}
#[derive(Deserialize)]
struct Property<'a> {
    #[serde(borrow)]
    name: Cow<'a, str>,
    #[serde(borrow)]
    value: Text<'a>,
}
#[derive(Default)]
enum Scalar<'a> {
    Bool(bool),
    Number(f64),
    Str(Cow<'a, str>),
    #[default]
    None,
}
/// By hand, because serde copies every value of an untagged enum before it looks at it.
impl<'de: 'a, 'a> Deserialize<'de> for Scalar<'a> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Any;
        impl<'de> Visitor<'de> for Any {
            type Value = Scalar<'de>;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("text, a number or true or false")
            }
            fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E> {
                Ok(Scalar::Bool(v))
            }
            fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
                Ok(Scalar::Number(v as f64))
            }
            fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
                Ok(Scalar::Number(v as f64))
            }
            fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E> {
                Ok(Scalar::Number(v))
            }
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(Scalar::None)
            }
            fn visit_borrowed_str<E>(self, v: &'de str) -> Result<Self::Value, E> {
                Ok(Scalar::Str(v.into()))
            }
            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
                Ok(Scalar::Str(v.to_string().into()))
            }
        }
        from.deserialize_any(Any)
    }
}
impl Scalar<'_> {
    fn text(&self) -> Cow<'_, str> {
        match self {
            Scalar::Str(s) => Cow::Borrowed(s),
            Scalar::Number(n) => n.to_string().into(),
            Scalar::Bool(b) => if *b { "true" } else { "false" }.into(),
            Scalar::None => "".into(),
        }
    }
}

const USABLE: [&str; 18] = [
    "link",
    "button",
    "textbox",
    "searchbox",
    "combobox",
    "checkbox",
    "radio",
    "switch",
    "slider",
    "spinbutton",
    "option",
    "menuitem",
    "menuitemcheckbox",
    "menuitemradio",
    "tab",
    "treeitem",
    "listbox",
    "textarea",
];
/// Said by where their content stands, or not at all.
const LANDMARKS: [&str; 14] = [
    "heading",
    "image",
    "img",
    "dialog",
    "alertdialog",
    "alert",
    "status",
    "navigation",
    "main",
    "search",
    "region",
    "tablist",
    "menu",
    "Iframe",
];

struct Outline<'a> {
    nodes: &'a [Node<'a>],
    index: HashMap<&'a str, usize>,
    origin: &'a str,
    urls: bool,
}
impl Outline<'_> {
    fn children(&self, node: &Node, depth: usize, out: &mut Vec<String>, skip_text: bool) {
        let mut children = node.child_ids.iter().filter_map(|id| self.index.get(id.0.as_ref()).map(|&i| &self.nodes[i]));
        // A wrapping label often repeats the field name verbatim.
        if node.role.value.text() == "LabelText" && node.child_ids.len() == 2 {
            let mut pair = children.clone();
            if let (Some(label), Some(field)) = (pair.next(), pair.next())
                && label.role.value.text() == "StaticText"
                && !field.ignored
                && USABLE.contains(&field.role.value.text().as_ref())
                && label.name.value.text().trim() == field.name.value.text()
            {
                children.next();
            }
        }
        for child in children {
            self.node(child, depth, out, skip_text)
        }
    }
    fn node(&self, n: &Node, depth: usize, out: &mut Vec<String>, skip_text: bool) {
        let role = n.role.value.text();
        // Deeper than any real page, and still far from the end of the stack.
        if role == "InlineTextBox" || depth > 200 {
            return;
        }
        if n.ignored {
            return self.children(n, depth, out, skip_text);
        }
        const PAD: &str = "                                        ";
        let pad = &PAD[..depth.min(PAD.len())];
        if role == "StaticText" {
            if skip_text {
                return;
            }
            let raw = n.name.value.text();
            let name = clean(&raw);
            if !name.chars().any(char::is_alphanumeric) && name.chars().all(|c| c.is_whitespace() || "|()[].·•,:;/\\–—-".contains(c))
            {
                return;
            }
            return match out.last_mut().filter(|l| l.starts_with(pad) && l[pad.len()..].starts_with("\" ")) {
                Some(line) => {
                    line.push(' ');
                    line.push_str(&name)
                }
                None => out.push(format!("{pad}\" {name}")),
            };
        }
        let group = ["row", "listitem", "LayoutTableRow", "article"].contains(&role.as_ref());
        if group {
            // Start the record first: otherwise a leading text cell can be
            // appended to the last text cell of the previous row.
            let start = out.len();
            out.push(format!("{pad}{}", if role == "LayoutTableRow" { "row" } else { &role }));
            self.children(n, depth + 1, out, skip_text);
            match out.len() - start {
                1 => {
                    out.pop();
                }
                2 => {
                    out.remove(start);
                    if depth < PAD.len() {
                        out[start].remove(depth);
                    }
                }
                _ => {}
            }
            return;
        }
        // Chrome exposes the internals as spinbuttons, but fill needs the input.
        let picker = matches!(role.as_ref(), "Date" | "DateTime" | "InputTime" | "ColorWell");
        let usable = picker || role == "DisclosureTriangle" || USABLE.contains(&role.as_ref());
        if !usable && !LANDMARKS.contains(&role.as_ref()) || (role.starts_with("im") && n.name.value.text().trim().is_empty()) {
            return self.children(n, depth, out, skip_text);
        }

        let raw = n.name.value.text();
        let name = clean(&raw);
        let mut line = String::with_capacity(pad.len() + role.len() + name.len() + 16);
        line.push_str(pad);
        line.push_str(&role);
        if !name.is_empty() {
            write!(line, " \"{name}\"").unwrap()
        }
        let mut url = None;
        for p in &n.properties {
            let value = p.value.value.text();
            match (p.name.as_ref(), value.as_ref()) {
                ("checked" | "pressed", "true" | "mixed") | ("disabled" | "selected" | "expanded", "true") | ("invalid", "true") => {
                    line += &format!(" [{}]", p.name);
                    if value == "mixed" {
                        line += "[mixed]"
                    }
                }
                ("expanded", "false") => line += " [collapsed]",
                ("level", _) if role == "heading" => line += &format!(" [{value}]"),
                ("url", _) if role == "link" && self.urls => url = Some(value.into_owned()),
                _ => {}
            }
        }
        if let (true, Some(id)) = (usable, n.element) {
            write!(line, " [e{id}]").unwrap()
        }
        if let Some(url) = url {
            let short = url.strip_prefix(self.origin).filter(|s| s.starts_with('/')).unwrap_or(&url);
            line += &format!(" -> {}", cut(short, 90));
        }
        let value = n.value.value.text();
        if !value.is_empty() && value != name {
            line += &format!(": {}", cut(&value, 200))
        }
        let at = out.len();
        out.push(line);
        if picker {
            return;
        }
        // A name made of the content says it already.
        self.children(n, depth + 1, out, skip_text || !name.is_empty() && (usable || role == "heading"));
        if !usable && name.is_empty() && out.len() == at + 1 {
            out.pop();
        }
    }
}
fn clean(text: &str) -> Cow<'_, str> {
    let text = text.trim();
    if text.is_ascii() && !text.contains("  ") && !text.bytes().any(|b| b.is_ascii_whitespace() && b != b' ') {
        return text.into();
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ").into()
}
fn cut(text: &str, max: usize) -> Cow<'_, str> {
    match text.char_indices().nth(max) {
        Some((end, _)) => format!("{}…", &text[..end]).into(),
        None => text.into(),
    }
}

pub fn lines(tree: &Tree, origin: &str, urls: bool) -> Vec<String> {
    let mut out = Vec::new();
    let outline =
        Outline { nodes: &tree.nodes, index: tree.nodes.iter().enumerate().map(|(i, n)| (n.node_id.as_ref(), i)).collect(), origin, urls };
    match tree.nodes.first() {
        Some(page) if page.role.value.text() == "RootWebArea" => outline.children(page, 0, &mut out, false),
        Some(part) => outline.node(part, 0, &mut out, false),
        None => {}
    }
    out
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}
fn group(line: &str) -> bool {
    matches!(line.trim_start(), "row" | "listitem" | "article")
}

/// Lines with that text, each under its ancestors.
pub fn find(lines: &[String], text: &str) -> Vec<String> {
    let text = text.to_lowercase();
    let mut keep = vec![false; lines.len()];
    // Looking back to the start of a long list for each match is quadratic.
    let mut parents = Vec::new();
    let mut controls = 0;
    for (i, line) in lines.iter().enumerate() {
        let depth = indent(line);
        while parents.last().is_some_and(|&(_, d)| d >= depth) {
            parents.pop();
        }
        if line.to_lowercase().contains(&text) {
            controls += usize::from(line.contains(" [e"));
            keep[i] = true;
            for &(j, _) in parents.iter().rev() {
                if keep[j] {
                    break;
                }
                keep[j] = true;
            }
        }
        parents.push((i, depth));
    }
    if !keep.contains(&true)
        && let Some(role) = text.strip_suffix('s')
        && USABLE.contains(&role)
    {
        return find(lines, role);
    }
    // Looking up a flat row by key should give its controls too. In
    // the other direction, repeated control names need their keys.
    for (i, line) in lines.iter().enumerate() {
        if !keep[i] || !group(line) {
            continue;
        }
        let row = record(&lines[i..]);
        if row.len() > 1 && keep[i + 1] && columns(row).is_some() {
            keep[i..i + row.len()].fill(true);
        } else if controls > 1 {
            if let Some(key) = row.iter().position(|l| l.trim_start().starts_with("\" ")) {
                keep[i + key] = true;
            }
        } else {
            keep[i] = line.to_lowercase().contains(&text);
        }
    }
    let says = |l: &str| group(l) || l.trim().contains(' ') || l.to_lowercase().contains(&text);
    lines.iter().zip(keep).filter(|(l, k)| *k && says(l)).map(|(l, _)| l.clone()).collect()
}

// Keep the subject and the controls together. A price changing from 10 to
// 20 in one row and from 20 to 10 in another is not "nothing changed".
fn record(lines: &[String]) -> &[String] {
    let mut end = 1;
    if group(&lines[0]) {
        let depth = indent(&lines[0]);
        while end < lines.len() && indent(&lines[end]) > depth {
            end += 1;
        }
    }
    &lines[..end]
}

fn records(mut lines: &[String]) -> impl Iterator<Item = &[String]> {
    std::iter::from_fn(move || {
        if lines.is_empty() {
            return None;
        }
        let row = record(lines);
        lines = &lines[row.len()..];
        Some(row)
    })
}

/// Show the whole outline if even the surviving records changed order.
pub fn diff(before: &[String], after: &[String]) -> Option<Vec<String>> {
    if before == after {
        return Some(Vec::new());
    }
    fn only<'a>(lines: &'a [String], other: &[String], sign: char, out: &mut Vec<String>) -> Vec<&'a [String]> {
        let mut left = HashMap::new();
        for row in records(other) {
            *left.entry(row).or_insert(0) += 1;
        }
        let mut kept = Vec::new();
        for row in records(lines) {
            match left.get_mut(row) {
                Some(n) if *n > 0 => {
                    *n -= 1;
                    kept.push(row);
                }
                _ => out.extend(row.iter().map(|line| format!("{sign} {line}"))),
            }
        }
        kept
    }
    let mut out = Vec::new();
    let kept = only(before, after, '-', &mut out);
    let same_order = kept == only(after, before, '+', &mut out);
    (same_order && out.len() * 10 < after.len() * 6).then_some(out)
}

/// A flat list with a key and the same controls on every row. Do not
/// factor out anything that varies, including state, destinations or values.
fn columns(row: &[String]) -> Option<(String, String)> {
    let [kind, key, controls @ ..] = row else { return None };
    if controls.is_empty() || row.iter().any(|line| line.contains(['|', '\n'])) {
        return None;
    }
    let pad = &key[..indent(key)];
    let key = key.trim_start().strip_prefix("\" ")?;
    let mut header = kind.clone();
    let mut cells = format!("{pad}{key}");
    for line in controls {
        let (label, tail) = line.strip_prefix(pad)?.rsplit_once(" [e")?;
        if label.contains(" [e") || !USABLE.contains(&label.split_whitespace().next()?) || label.starts_with(' ') {
            return None;
        }
        let (id, rest) = tail.split_once(']')?;
        // Leave filled fields next to their actions, e.g. quantity and Add to cart.
        if !id.bytes().all(|b| b.is_ascii_digit()) || !(rest.is_empty() || rest.starts_with(" -> ")) {
            return None;
        }
        header.push_str(" | ");
        header.push_str(label);
        cells.push_str(" | [e");
        cells.push_str(tail);
    }
    Some((header, cells))
}

/// Fold only as far as the caller will see. Searches and comparisons
/// work on the original lines, so a change always carries its own labels.
pub fn limit(mut lines: &[String], max: usize, hint: &str) -> String {
    let mut out = String::new();
    let mut heading = None;
    while !lines.is_empty() {
        let row = record(lines);
        let mut take = 1;
        let mut line = Cow::Borrowed(lines[0].as_str());
        if let Some((header, cells)) = columns(row) {
            let rest = &lines[row.len()..];
            if heading.as_ref() == Some(&header) {
                line = Cow::Owned(cells);
                take = row.len();
            } else if !rest.is_empty() && columns(record(rest)).is_some_and(|(next, _)| next == header) {
                line = Cow::Owned(format!("{header}\n{cells}"));
                take = row.len();
                heading = Some(header);
            }
        }
        if take == 1 {
            heading = None;
        }
        if take > 1 && out.len() + line.len() + 1 > max {
            // A whole row may not fit. Fall back to the original lines.
            line = Cow::Borrowed(&lines[0]);
            take = 1;
            heading = None;
        }
        if out.len() + line.len() + 1 > max {
            if out.is_empty() {
                let first = &lines[0];
                out.push_str(&first[..first.floor_char_boundary(max)]);
                return format!("{out}… [cut short] {hint}");
            }
            return format!("{out}\n… {} more lines. {hint}", lines.len());
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&line);
        lines = &lines[take..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str, role: &str, name: &str, kids: &[&str], more: &str) -> String {
        format!(
            r#"{{"nodeId":"{id}","role":{{"value":"{role}"}},"name":{{"value":"{name}"}},"childIds":{kids:?},"backendDOMNodeId":{id}{more}}}"#
        )
    }
    fn page() -> String {
        let nodes = [
            node("1", "RootWebArea", "Shop", &["2", "3", "5", "6", "7", "13"], ""),
            node("2", "heading", "Shop", &["20"], r#","properties":[{"name":"level","value":{"value":1}}]"#),
            node("20", "StaticText", "Shop", &[], ""),
            node("3", "generic", "", &["4"], ""),
            node("4", "textbox", "Name", &[], r#","value":{"value":"Ada"}"#),
            node("5", "link", "Sale: 50% off", &[], r#","properties":[{"name":"url","value":{"value":"https://a.test/sale?id=1"}}]"#),
            node("6", "checkbox", "Agree", &[], r#","properties":[{"name":"checked","value":{"value":"true"}}]"#),
            node("7", "row", "1 Tea 2.50", &["8", "10"], ""),
            node("8", "cell", "Tea", &["9"], ""),
            node("9", "StaticText", "Tea", &[], ""),
            node("10", "cell", "Buy", &["11"], ""),
            node("11", "button", "Buy", &["12"], ""),
            node("12", "StaticText", "Buy", &[], ""),
            node("13", "StaticText", " | ", &[], ""),
        ];
        format!(r#"{{"nodes":[{}]}}"#, nodes.join(","))
    }
    #[test]
    fn says_what_is_there_and_what_can_be_used() {
        let text = page();
        let tree = serde_json::from_str(&text).unwrap();
        assert_eq!(
            lines(&tree, "https://a.test", true),
            [
                "heading \"Shop\" [1]",
                "textbox \"Name\" [e4]: Ada",
                "link \"Sale: 50% off\" [e5] -> /sale?id=1",
                "checkbox \"Agree\" [checked] [e6]",
                "row",
                " \" Tea",
                " button \"Buy\" [e11]"
            ]
        );
        assert_eq!(find(&lines(&tree, "", true), "buy"), [" button \"Buy\" [e11]"]);
    }
    #[test]
    fn shows_changes_only_when_they_are_shorter() {
        let list = |s: &str| s.chars().map(String::from).collect::<Vec<_>>();
        assert_eq!(diff(&list("abcdef"), &list("abcdeg")).unwrap(), ["- f", "+ g"]);
        assert_eq!(diff(&list("ab"), &list("ab")).unwrap(), [""; 0]);
        assert_eq!(diff(&list("abcdef"), &list("xy")), None);
        assert_eq!(diff(&list("abcdef"), &list("abcdfe")), None);
    }
    #[test]
    fn cuts_at_a_line() {
        assert_eq!(limit(&["aaa".into(), "bbb".into(), "ccc".into()], 8, "More?"), "aaa\nbbb\n… 1 more lines. More?");
    }
}
