//! Turns the accessibility tree into a short outline: what a page says, and what can be used on it.
use serde::Deserialize;
use serde::de::{Deserializer, Visitor};
use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;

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
    child_ids: Vec<Cow<'a, str>>,
    #[serde(rename = "backendDOMNodeId")]
    element: Option<i64>,
}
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
            Scalar::Bool(b) => b.to_string().into(),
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
    fn children(&self, node: &Node, depth: usize, out: &mut Vec<String>) {
        for id in &node.child_ids {
            if let Some(&i) = self.index.get(id.as_ref()) {
                self.node(&self.nodes[i], depth, out)
            }
        }
    }
    fn node(&self, n: &Node, depth: usize, out: &mut Vec<String>) {
        let role = n.role.value.text();
        // Deeper than any real page, and still far from the end of the stack.
        if role == "InlineTextBox" || depth > 200 {
            return;
        }
        let name = n.name.value.text();
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if n.ignored {
            return self.children(n, depth, out);
        }
        let pad = " ".repeat(depth.min(40));
        if role == "StaticText" {
            if !name.chars().any(char::is_alphanumeric) && name.chars().all(|c| c.is_whitespace() || "|()[].·•,:;/\\–—-".contains(c))
            {
                return;
            }
            return match out.last_mut().filter(|l| l.starts_with(&pad) && l[pad.len()..].starts_with("\" ")) {
                Some(line) => {
                    line.push(' ');
                    line.push_str(&name)
                }
                None => out.push(format!("{pad}\" {name}")),
            };
        }
        let group = ["row", "listitem", "LayoutTableRow", "article"].contains(&role.as_ref());
        if group {
            let start = out.len();
            self.children(n, depth + 1, out);
            match out.len() - start {
                0 => {}
                1 => {
                    out[start].remove(depth.min(40));
                }
                _ => out.insert(start, format!("{pad}{}", if role == "LayoutTableRow" { "row" } else { &role })),
            }
            return;
        }
        // Chrome exposes the internals as spinbuttons, but fill needs the input.
        let picker = matches!(role.as_ref(), "Date" | "DateTime" | "InputTime" | "ColorWell");
        let usable = picker || USABLE.contains(&role.as_ref());
        if !usable && !LANDMARKS.contains(&role.as_ref()) || (role.starts_with("im") && name.is_empty()) {
            return self.children(n, depth, out);
        }

        let mut line = format!("{pad}{role}");
        if !name.is_empty() {
            line += &format!(" \"{name}\"")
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
            line += &format!(" [e{id}]")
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
        self.children(n, depth + 1, out);
        // A name made of the content says it already.
        if !name.is_empty() && (usable || role == "heading") {
            let mut i = at + 1;
            while i < out.len() {
                if out[i].trim_start().starts_with("\" ") {
                    out.remove(i);
                } else {
                    i += 1
                }
            }
        }
        if !usable && name.is_empty() && out.len() == at + 1 {
            out.pop();
        }
    }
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
        Some(page) if page.role.value.text() == "RootWebArea" => outline.children(page, 0, &mut out),
        Some(part) => outline.node(part, 0, &mut out),
        None => {}
    }
    out
}

/// Lines with that text, each under its ancestors.
pub fn find(lines: &[String], text: &str) -> Vec<String> {
    let indent = |l: &str| l.len() - l.trim_start().len();
    let text = text.to_lowercase();
    let mut keep = vec![false; lines.len()];
    let several = lines.iter().filter(|l| l.contains(" [e") && l.to_lowercase().contains(&text)).take(2).count() > 1;
    for (i, line) in lines.iter().enumerate() {
        if !line.to_lowercase().contains(&text) {
            continue;
        }
        keep[i] = true;
        let mut depth = indent(line);
        for j in (0..i).rev() {
            if depth == 0 {
                break;
            }
            if indent(&lines[j]) < depth {
                if several && line.contains(" [e") && matches!(lines[j].trim(), "row" | "listitem" | "article") {
                    for k in j + 1..lines.len() {
                        if indent(&lines[k]) <= indent(&lines[j]) {
                            break;
                        }
                        if lines[k].trim_start().starts_with("\" ") {
                            keep[k] = true;
                            break;
                        }
                    }
                }
                if keep[j] {
                    break;
                }
                keep[j] = true;
                depth = indent(&lines[j])
            }
        }
    }
    if !keep.contains(&true)
        && let Some(role) = text.strip_suffix('s')
        && USABLE.contains(&role)
    {
        return find(lines, role);
    }
    // An ancestor that says only "row" is no help.
    let says = |l: &str| l.trim().contains(' ') || l.to_lowercase().contains(&text);
    lines.iter().zip(keep).filter(|(l, k)| *k && says(l)).map(|(l, _)| l.clone()).collect()
}

/// What changed, or None when that wouldn't be shorter or lines only moved.
pub fn diff(before: &[String], after: &[String]) -> Option<Vec<String>> {
    fn only(lines: &[String], other: &[String], sign: char, out: &mut Vec<String>) {
        let mut left: HashMap<&str, usize> = HashMap::new();
        for l in other {
            *left.entry(l.trim()).or_default() += 1
        }
        for l in lines {
            match left.get_mut(l.trim()) {
                Some(n) if *n > 0 => *n -= 1,
                _ => out.push(format!("{sign} {}", l.trim())),
            }
        }
    }
    let mut out = Vec::new();
    only(before, after, '-', &mut out);
    only(after, before, '+', &mut out);
    let moved = out.is_empty() && before != after;
    (!moved && out.len() * 10 < after.len() * 6).then_some(out)
}

/// Cuts at a line and says how to see the rest.
pub fn limit(lines: &[String], max: usize, hint: &str) -> String {
    let mut size = 0;
    match lines.iter().position(|l| {
        size += l.len() + 1;
        size > max
    }) {
        None => lines.join("\n"),
        Some(end) => format!("{}\n… {} more lines. {hint}", lines[..end].join("\n"), lines.len() - end),
    }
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
