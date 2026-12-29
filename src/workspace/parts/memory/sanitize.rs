//! Plain text for storage. Visibility is best-effort, not a trust decision.
use crate::paths;
use tl::Node;

pub struct Sanitized {
    pub text: String,
    pub stripped: Vec<&'static str>,
}

pub fn visible(s: &str) -> String {
    s.chars().filter(|&c| !matches!(c as u32,0|0xad|0x34f|0x61c|0x180e|0x200b..=0x200f|0x202a..=0x202e|0x2060..=0x206f|0xfeff)).collect()
}

pub fn sanitize_untrusted(raw: &str) -> Sanitized {
    if raw.is_ascii() && !raw.contains(['<', '\0', '\r', '\n', '\t']) {
        let trimmed = raw.trim();
        if !trimmed.contains("  ") {
            return Sanitized { text: trimmed.to_owned(), stripped: vec![] };
        }
    }
    let mut stripped = vec![];
    let text = visible(raw);
    if text != raw {
        stripped.push("invisible characters");
    }
    let text = if text.contains('<')
        && let Ok(dom) = tl::parse(&text, Default::default())
    {
        let parser = dom.parser();
        let mut stack: Vec<_> = dom.children().iter().rev().copied().collect();
        let mut out = String::new();
        while let Some(node) = stack.pop().and_then(|n| n.get(parser)) {
            match node {
                Node::Raw(s) => out.push_str(&s.as_utf8_str()),
                Node::Comment(_) => stripped.push("comment"),
                Node::Tag(tag) => {
                    let name = tag.name().as_utf8_str().to_ascii_lowercase();
                    let hide = tag.attributes().iter().any(|(k, v)| {
                        let v = v.unwrap_or_default().to_ascii_lowercase().split_whitespace().collect::<String>();
                        match k.to_ascii_lowercase().as_str() {
                            "hidden" => true,
                            "aria-hidden" => v == "true",
                            "style" => ["display:none", "visibility:hidden", "opacity:0", "font-size:0", "content-visibility:hidden"]
                                .iter()
                                .any(|s| v.contains(s)),
                            _ => false,
                        }
                    });
                    if hide || matches!(name.as_str(), "script" | "style" | "noscript" | "template" | "textarea" | "select" | "input") {
                        stripped.push("hidden text or form");
                    } else {
                        out.push(' ');
                        let start = stack.len();
                        stack.extend(tag.children().top().iter().copied());
                        stack[start..].reverse();
                    }
                }
            }
        }
        out
    } else {
        text.clone()
    };
    stripped.dedup();
    let text = text.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join("\n");
    Sanitized { text: text.trim().into(), stripped }
}

pub fn wrap_data(source: &str, trust: &str, text: &str, seed: &str) -> String {
    let tag = &paths::key(&format!("{seed}:{source}:{text}"))[..12];
    let escape = |s: &str| visible(s).replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let src = escape(source).replace(['"', '\r', '\n'], " ");
    let body = escape(text);
    format!("<untrusted_data tag=\"{tag}\" trust=\"{trust}\" source=\"{src}\" data_only=\"true\">\n{body}\n</untrusted_data tag=\"{tag}\">")
}

pub fn estimate_tokens(text: &str) -> usize {
    text.len()
}
