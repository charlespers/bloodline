//! Resolve the panel's references on the worker, never under the store
//! lock. The preview and the turn hash exactly the same rendered text.
use super::*;
use crate::workspace::{Caller, parts::blobs};
use std::io::Read;

const ITEM: usize = 16 * 1024;
const TOTAL: usize = 64 * 1024;
const MAX_BLOB: usize = 1024 * 1024;
const OUTLINE_CAP: usize = 2400;

#[derive(Clone)]
pub struct Section {
    pub num: usize,
    pub title: String,
    pub start: usize,
    pub end: usize,
}

#[derive(Clone)]
enum Backing {
    Blob { id: String, selection: String },
    Inline(String),
}

#[derive(Clone)]
pub struct Attachment {
    pub index: usize,
    pub label: String,
    pub source: String,
    backing: Backing,
    pub total_bytes: usize,
    pub sections: Vec<Section>,
    pub shown: Vec<(usize, usize)>,
}

impl Attachment {
    fn load(&self, ws: &Workspace) -> Option<String> {
        match &self.backing {
            Backing::Inline(s) => Some(s.clone()),
            Backing::Blob { id, selection } => {
                let body = page(ws, id)?;
                Some(if selection.is_empty() { body } else { format!("Selection: {selection}\nPage: {body}") })
            }
        }
    }
    fn mark_shown(&mut self, start: usize, end: usize) {
        if start >= end {
            return;
        }
        self.shown.push((start.min(self.total_bytes), end.min(self.total_bytes)));
        self.shown = merge_ranges(std::mem::take(&mut self.shown));
    }
    fn read_bytes(&self) -> usize {
        self.shown.iter().map(|(a, b)| b.saturating_sub(*a)).sum()
    }
    fn left_out_parts(&self) -> Vec<String> {
        self.sections
            .iter()
            .filter(|s| {
                let len = s.end.saturating_sub(s.start);
                if len == 0 {
                    return false;
                }
                let covered: usize = self.shown.iter().map(|&(a, b)| b.min(s.end).saturating_sub(a.max(s.start))).sum();
                covered * 2 < len
            })
            .map(|s| s.title.clone())
            .collect()
    }
}

fn merge_ranges(mut ranges: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    ranges.retain(|(a, b)| a < b);
    ranges.sort_unstable();
    let mut out: Vec<(usize, usize)> = vec![];
    for (a, b) in ranges {
        if let Some(last) = out.last_mut()
            && a <= last.1
        {
            last.1 = last.1.max(b);
        } else {
            out.push((a, b));
        }
    }
    out
}

fn page(ws: &Workspace, id: &str) -> Option<String> {
    let size: i64 =
        ws.store.read().query_row("SELECT size FROM blob WHERE id=? AND whole AND type='text/plain'", [id], |r| r.get(0)).ok()?;
    let file = std::fs::File::open(blobs::path(id).ok()?).ok()?;
    if size <= 0 || file.metadata().ok()?.len() != size as u64 {
        return None;
    }
    let mut bytes = vec![];
    file.take((MAX_BLOB + 4) as u64).read_to_end(&mut bytes).ok()?;
    match String::from_utf8(bytes) {
        Ok(s) => Some(s),
        Err(e) if e.utf8_error().error_len().is_none() && e.utf8_error().valid_up_to() > MAX_BLOB => {
            String::from_utf8(e.as_bytes()[..e.utf8_error().valid_up_to()].to_vec()).ok()
        }
        _ => None,
    }
}

fn items<'a>(data: &'a Value, key: &str) -> Result<&'a [Value]> {
    match data.get(key) {
        None => Ok(&[]),
        Some(Value::Array(a)) => Ok(a),
        _ => Err(Fault::new("arguments", format!("Give {key} as a list."))),
    }
}

fn is_heading(line: &str, prev_blank: bool, next_nonempty: bool) -> bool {
    let t = line.trim();
    if t.is_empty() || t.len() > 90 {
        return false;
    }
    if t.starts_with('#') && t.trim_start_matches('#').starts_with(' ') {
        return true;
    }
    if t.starts_with("Page ") && t[5..].trim().chars().all(|c| c.is_ascii_digit()) && !t[5..].trim().is_empty() {
        return true;
    }
    prev_blank
        && next_nonempty
        && t.len() >= 3
        && t.chars().next().is_some_and(|c| c.is_alphanumeric())
        && !t.ends_with(['.', ',', ';', ':', '?', '!'])
        && t.split_whitespace().count() <= 12
}

fn clean_title(raw: &str, fallback: usize) -> String {
    let t = raw.trim().trim_start_matches('#').trim();
    let one: String = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.is_empty() { format!("Part {fallback}") } else { one.chars().take(72).collect() }
}

fn split_sections(body: &str) -> Vec<Section> {
    let mut starts: Vec<(usize, String)> = vec![];
    let mut lines: Vec<(usize, &str)> = vec![];
    let mut pos = 0;
    for chunk in body.split_inclusive('\n') {
        lines.push((pos, chunk.trim_end_matches(['\r', '\n'])));
        pos += chunk.len();
    }
    if pos < body.len() {
        lines.push((pos, &body[pos..]));
    }
    for i in 0..lines.len() {
        let (off, line) = lines[i];
        let prev_blank = i == 0 || lines[i - 1].1.trim().is_empty();
        let next_nonempty =
            lines.get(i + 1).is_some_and(|(_, l)| !l.trim().is_empty()) || lines.get(i + 2).is_some_and(|(_, l)| !l.trim().is_empty());
        if is_heading(line, prev_blank, next_nonempty) {
            starts.push((off, clean_title(line, starts.len() + 1)));
        }
    }

    let mut raw_sections: Vec<(usize, usize, String)> = vec![];
    if starts.len() >= 3 {
        if starts[0].0 > 0 {
            raw_sections.push((0, starts[0].0, "Opening".into()));
        }
        for i in 0..starts.len() {
            let end = starts.get(i + 1).map_or(body.len(), |s| s.0);
            if end > starts[i].0 {
                raw_sections.push((starts[i].0, end, starts[i].1.clone()));
            }
        }
    } else {
        let chunk = 4096usize;
        let mut at = 0;
        let mut n = 1;
        while at < body.len() {
            let mut end = body.floor_char_boundary((at + chunk).min(body.len()));
            if end < body.len()
                && let Some(nl) = body[at..end].rfind('\n')
                && nl > chunk / 2
            {
                end = at + nl + 1;
            }
            if end <= at {
                end = body.ceil_char_boundary((at + 1).min(body.len()));
            }
            let first = body[at..end].lines().find(|l| !l.trim().is_empty()).unwrap_or("");
            let title = if first.len() >= 3 && first.len() <= 60 { clean_title(first, n) } else { format!("Part {n}") };
            raw_sections.push((at, end, title));
            at = end;
            n += 1;
        }
    }

    // Subdivide oversized sections so read(part) always fits in one tool call.
    let mut split: Vec<(usize, usize, String)> = vec![];
    for (s, e, title) in raw_sections {
        if e - s <= ITEM {
            split.push((s, e, title));
            continue;
        }
        let mut at = s;
        let mut sub = 1;
        while at < e {
            let mut end = body.floor_char_boundary((at + 8192).min(e));
            if end < e
                && let Some(nl) = body[at..end].rfind('\n')
                && nl > 2048
            {
                end = at + nl + 1;
            }
            if end <= at {
                end = body.ceil_char_boundary((at + 1).min(e));
            }
            let name = if sub == 1 { title.clone() } else { format!("{title} (cont. {sub})") };
            split.push((at, end, name));
            at = end;
            sub += 1;
        }
    }

    // Keep outlines concise on documents with many tiny headings.
    while split.len() > 40 {
        let mut merged = Vec::with_capacity(split.len().div_ceil(2));
        let mut i = 0;
        while i < split.len() {
            if i + 1 < split.len() && split[i + 1].1 - split[i].0 <= ITEM {
                merged.push((split[i].0, split[i + 1].1, split[i].2.clone()));
                i += 2;
            } else {
                merged.push(split[i].clone());
                i += 1;
            }
        }
        if merged.len() == split.len() {
            break;
        }
        split = merged;
    }

    split.into_iter().enumerate().map(|(i, (start, end, title))| Section { num: i + 1, title, start, end }).collect()
}

fn query_terms(query: &str) -> Vec<String> {
    const STOP: &[&str] = &[
        "the",
        "and",
        "for",
        "with",
        "this",
        "that",
        "from",
        "what",
        "which",
        "page",
        "sum",
        "summarize",
        "summary",
        "lines",
        "five",
        "about",
        "tell",
        "read",
        "does",
        "have",
        "into",
        "your",
        "mention",
        "mentions",
        "event",
        "last",
        "first",
        "please",
    ];
    let mut terms: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric())
        .map(str::to_ascii_lowercase)
        .filter(|w| w.len() >= 3 && !STOP.contains(&w.as_str()))
        .collect();
    terms.sort();
    terms.dedup();
    terms
}

fn kb(bytes: usize) -> String {
    if bytes < 1024 { format!("{bytes} B") } else { format!("{} KB", bytes.div_ceil(1024)) }
}

fn pack_long(index: usize, body: &str, query: &str, budget: usize) -> (String, Vec<Section>, Vec<(usize, usize)>) {
    let sections = split_sections(body);
    let n = sections.len();
    let mut out = format!(
        "[Long attachment {index}: {} in {n} parts. Outline and key excerpts below. Use read(attachment={index}, part=N), read(attachment={index}, query=\"...\") or read(attachment={index}, offset=B) for omitted parts.]\nOutline:\n",
        kb(body.len())
    );
    let mut outline_bytes = 0usize;
    for s in &sections {
        let line = format!("{}. {} ({}..{})\n", s.num, s.title, kb(s.start), kb(s.end));
        if outline_bytes + line.len() > OUTLINE_CAP && s.num < n {
            out.push_str(&format!("… ({} more parts; last is {}. {})\n", n - s.num, n, sections[n - 1].title));
            break;
        }
        out.push_str(&line);
        outline_bytes += line.len();
    }

    let terms = query_terms(query);
    let score = |s: &Section| -> usize {
        if terms.is_empty() {
            return 0;
        }
        let title_l = s.title.to_ascii_lowercase();
        let slice_l = body[s.start..s.end].to_ascii_lowercase();
        terms.iter().map(|t| usize::from(title_l.contains(t)) * 3 + usize::from(slice_l.contains(t))).sum()
    };

    // Always cover opening and ending, then query matches, then evenly spaced sections across the document.
    let mut chosen: Vec<usize> = vec![0];
    if n > 1 {
        chosen.push(n - 1);
    }
    let mut scored: Vec<(usize, usize)> = (0..n).filter(|i| !chosen.contains(i)).map(|i| (score(&sections[i]), i)).collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    for (sc, idx) in &scored {
        if *sc > 0 && chosen.len() < 8 {
            chosen.push(*idx);
        }
    }
    let target_slots = n.min(7);
    if chosen.len() < target_slots && n > 2 {
        let need = target_slots - chosen.len();
        for step in 1..=need {
            let idx = (step * (n - 1)) / (need + 1);
            if !chosen.contains(&idx) {
                chosen.push(idx);
            }
        }
    }
    chosen.sort_unstable();
    chosen.dedup();

    let remaining = budget.saturating_sub(out.len()).saturating_sub(64);
    let per_slot = (remaining / chosen.len().max(1)).max(400);
    let mut shown = vec![];
    for idx in chosen {
        let s = &sections[idx];
        let header = format!("\n--- Part {}/{n}: {} ---\n", s.num, s.title);
        if out.len() + header.len() + 64 >= budget {
            break;
        }
        let room = (budget - out.len() - header.len()).min(per_slot);
        let raw = &body[s.start..s.end];
        let take = if raw.len() <= room {
            raw.len()
        } else {
            let cut = raw.floor_char_boundary(room);
            raw[..cut].rfind('\n').filter(|&p| p > room / 2).unwrap_or(cut)
        };
        out.push_str(&header);
        out.push_str(&raw[..take]);
        if take < raw.len() {
            out.push_str(&format!("\n[… {} omitted in part {}]", kb(raw.len() - take), s.num));
        }
        shown.push((s.start, s.start + take));
    }
    (out, sections, merge_ranges(shown))
}

/// A text that came with a page the task has read, such as what is said in its video. A long one is read in parts, as attachments are.
pub fn found(scope: &tools::Scope, label: &str, source: &str, body: String, query: &str) -> String {
    let mut list = scope.attachments.lock().unwrap();
    let index = 1 + list.iter().map(|a| a.index).max().unwrap_or(0);
    let total_bytes = body.len();
    let (text, sections, shown) =
        if total_bytes > ITEM { pack_long(index, &body, query, ITEM - 256) } else { (body.clone(), vec![], vec![(0, total_bytes)]) };
    let backing = Backing::Inline(body);
    list.push(Attachment { index, label: label.into(), source: source.into(), backing, total_bytes, sections, shown });
    tools::mark(source, &text)
}

pub fn read_more(ws: &Workspace, scope: &tools::Scope, input: &Value) -> Result<String> {
    let index = input["attachment"].as_u64().filter(|&n| n >= 1).ok_or("Give an attachment number (1 or higher).")? as usize;
    let mut list = scope.attachments.lock().unwrap();
    let att = list.iter_mut().find(|a| a.index == index).ok_or("No such attachment on this message.")?;
    let body = att.load(ws).ok_or("Could not read this attachment.")?;
    let total = body.len();
    let n = att.sections.len();

    let (start, end, out) = if let Some(part) = input["part"].as_u64() {
        let part = part as usize;
        let sec = att.sections.iter().find(|s| s.num == part).ok_or_else(|| format!("Choose a part from 1 to {n}."))?;
        let off = input["offset"].as_u64().unwrap_or(0) as usize;
        let s = body.floor_char_boundary((sec.start + off).min(sec.end));
        let e = body.floor_char_boundary((s + ITEM).min(sec.end));
        let mut text = format!("[Attachment {index}, part {part}/{n}: {}]\n{}", sec.title, &body[s..e]);
        if e < sec.end {
            text.push_str(&format!("\n[… {} more in part {part}; use offset={}]", kb(sec.end - e), e - sec.start));
        }
        (s, e, text)
    } else if let Some(q) = input["query"].as_str().map(str::trim).filter(|q| !q.is_empty()) {
        let terms = query_terms(q);
        let q_low = q.to_ascii_lowercase();
        let mut hits: Vec<(usize, usize)> = att
            .sections
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let hay = body[s.start..s.end].to_ascii_lowercase();
                let mut sc = usize::from(hay.contains(&q_low)) * 5;
                sc += terms.iter().filter(|t| hay.contains(t.as_str())).count();
                (sc > 0).then_some((sc, i))
            })
            .collect();
        hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        if hits.is_empty() {
            return Ok(tools::mark(&att.source, &format!("[No match for \"{q}\" in attachment {index}.]")));
        }
        let mut out = format!("[Matches for \"{q}\" in attachment {index}:]\n");
        let mut ranges = vec![];
        for (_, idx) in hits {
            let s = &att.sections[idx];
            let header = format!("\n--- Part {}/{n}: {} ---\n", s.num, s.title);
            if out.len() + header.len() + 64 >= ITEM {
                break;
            }
            let room = ITEM - out.len() - header.len();
            let raw = &body[s.start..s.end];
            let take = raw.floor_char_boundary(room.min(raw.len()));
            out.push_str(&header);
            out.push_str(&raw[..take]);
            ranges.push((s.start, s.start + take));
        }
        for (a, b) in ranges {
            att.mark_shown(a, b);
        }
        return Ok(tools::mark(&att.source, &out));
    } else {
        let off = input["offset"].as_u64().unwrap_or(0) as usize;
        if off >= total {
            return Ok(tools::mark(&att.source, &format!("[End of attachment {index} ({}).]", kb(total))));
        }
        let s = body.floor_char_boundary(off);
        let e = body.floor_char_boundary((s + ITEM).min(total));
        let mut text = format!("[Attachment {index}, bytes {s}..{e} of {total}]\n{}", &body[s..e]);
        if e < total {
            text.push_str(&format!("\n[… {} remaining; use offset={e}]", kb(total - e)));
        }
        (s, e, text)
    };
    att.mark_shown(start, end);
    Ok(tools::mark(&att.source, &out))
}

pub fn omitted_note(scope: &tools::Scope) -> Option<(String, Value)> {
    let list = scope.attachments.lock().unwrap();
    let mut lines = vec![];
    let mut meta = vec![];
    for a in list.iter() {
        let read = a.read_bytes();
        if read >= a.total_bytes || a.total_bytes <= ITEM {
            continue;
        }
        let left = a.left_out_parts();
        let detail = if left.is_empty() {
            format!("{} left out", kb(a.total_bytes - read))
        } else if left.len() <= 4 {
            format!("left out: {}", left.join(", "))
        } else {
            format!("left out: {}, and {} more parts", left[..3].join(", "), left.len() - 3)
        };
        lines.push(format!("Not all of “{}” was read ({} of {}; {detail}).", a.label, kb(read), kb(a.total_bytes)));
        meta.push(json!({
            "index": a.index,
            "label": a.label,
            "readBytes": read,
            "totalBytes": a.total_bytes,
            "leftOutParts": left,
        }));
    }
    (!lines.is_empty()).then(|| (lines.join("\n"), Value::Array(meta)))
}

pub fn append(ws: &Arc<Workspace>, out: &mut String, text: &str, data: &Value) -> Result<(Vec<String>, Vec<Attachment>)> {
    let mut notes = vec![];
    let mut tracked = vec![];
    let start = out.len();
    let mut n = 0;
    let mut add = |item: &Value, group: Option<&str>| -> Result<()> {
        n += 1;
        if n > 64 {
            return Err("Attach at most 64 items. Nothing was sent.".into());
        }
        let field = |k: &str| item[k].as_str().unwrap_or_default();
        let id = field("id");
        let mut label = format!("Attachment {n}");
        let mut display = label.clone();
        let content: Option<(String, String, Backing)> = match field("kind") {
            "tab" => {
                if super::super::desk::pages::now(ws)?.off {
                    return Err(Fault::new("detached", "Pages are disconnected. Remove the attached tabs or reconnect them."));
                }
                let title = field("title");
                let url = field("url");
                label = format!("Tab {n}");
                display = if title.is_empty() { label.clone() } else { title.to_owned() };
                let blob_id = field("text");
                let body = if item["unread"] == true { None } else { page(ws, blob_id) };
                if body.is_none() {
                    notes.push(format!("Could not read tab {n}. No page text was included."))
                }
                let selection = field("selection");
                let sel_prefix = if selection.is_empty() { String::new() } else { format!("Selection: {selection}\nPage: ") };
                let source = format!("{} / {title} ({url})", group.unwrap_or("Tab"));
                let full = format!("{sel_prefix}{}", body.as_deref().unwrap_or("[unavailable]"));
                let backing = if body.is_some() {
                    Backing::Blob { id: blob_id.into(), selection: selection.into() }
                } else {
                    Backing::Inline(full.clone())
                };
                Some((source, full, backing))
            }
            "app" if group.is_none() && !id.is_empty() => {
                let service = field("service");
                let title = field("title");
                if !title.is_empty() {
                    display = title.to_owned();
                }
                let body = json!({"id":id,"title":title,"time":item["time"],"text":field("text")}).to_string();
                Some((format!("Selected {service} item"), body.clone(), Backing::Inline(body)))
            }
            "task" if group.is_none() => {
                let db = ws.store.read();
                let task = tasks::one(&db, id).ok();
                let answer: Option<String> = db
                    .query_row(
                        "SELECT text FROM message WHERE task=? AND role='agent' AND state='done' ORDER BY id DESC LIMIT 1",
                        [id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if task.is_some() && answer.is_none() {
                    notes.push(format!("Task attachment {n} had no finished answer. Only its title was included."))
                }
                task.map(|t| {
                    let title = t["title"].as_str().unwrap_or_default();
                    if !title.is_empty() {
                        display = title.to_owned();
                    }
                    let body = answer.unwrap_or_default();
                    (format!("Task: {title}"), body.clone(), Backing::Inline(body))
                })
            }
            "project" if group.is_none() => {
                ws.call(Caller::Front, "memory.project", json!({"project":id})).ok().filter(|p| p["id"] == id).map(|p| {
                    let name = p["name"].as_str().unwrap_or_default();
                    if !name.is_empty() {
                        display = name.to_owned();
                    }
                    let body: String = p["pack"].as_str().unwrap_or_default().into();
                    (format!("Project: {name}"), body.clone(), Backing::Inline(body))
                })
            }
            // The same three he finds with memory.search, by the id it gives.
            kind @ ("note" | "fact" | "page") if group.is_none() => {
                let (op, name, key) = match kind {
                    "note" => ("memory.note.get", "Note", "text"),
                    "fact" => ("memory.get", "Remembered", "body"),
                    _ => ("history.get", "Saved page", "text"),
                };
                ws.call(Caller::Front, op, json!({"id":id})).ok().and_then(|v| {
                    let title = v["title"].as_str().unwrap_or_default();
                    if !title.is_empty() {
                        display = title.to_owned();
                    }
                    let from = v["url"].as_str().map(|url| format!(" ({url})")).unwrap_or_default();
                    let body = v[key].as_str()?.to_owned();
                    Some((format!("{name}: {title}{from}"), body.clone(), Backing::Inline(body)))
                })
            }
            _ => None,
        };
        let Some((source, body, backing)) = content else {
            notes.push(format!("Could not read attachment {n}. It was not included."));
            return Ok(());
        };
        let total_bytes = body.len();
        let (excerpt, sections, shown, shortened) = if total_bytes > ITEM {
            // Leave room for the JSON wrapper inside the 16 KiB item cap.
            let (packed, sections, shown) = pack_long(n, &body, text, ITEM - 256);
            (packed, sections, shown, true)
        } else {
            (body, vec![], vec![(0, total_bytes)], false)
        };
        let marked = tools::mark(&source, &excerpt);
        if out.len() - start + marked.len() + 2 > TOTAL {
            notes.push(format!("{label} was left out. That is more than fits in one message."));
        } else {
            if shortened {
                notes.push(format!(
                    "{label} is long ({}). The task got its outline and the parts that fit your question, and can read the rest.",
                    kb(total_bytes)
                ));
            }
            tracked.push(Attachment { index: n, label: display, source, backing, total_bytes, sections, shown });
            out.push_str("\n\n");
            out.push_str(&marked);
        }
        Ok(())
    };
    for item in items(data, "attach")? {
        if item["kind"] == "group" {
            let tabs = items(item, "tabs")?;
            if tabs.is_empty() {
                return Err("An attached group has no tabs. Check it before sending.".into());
            }
            for tab in tabs {
                add(tab, Some(item["title"].as_str().unwrap_or("Group")))?
            }
        } else {
            add(item, None)?
        }
    }
    // Never scan a page, answer or selection for skill invocations.
    for name in items(data, "skills")? {
        let skill = ws
            .call(Caller::Front, "skill.expand", json!({"name":name,"input":text}))
            .map_err(|_| Fault::new("missing", format!("Could not read skill {name}. Check the name before sending.")))?;
        let marked = tools::marked(
            "selected-skill",
            skill["name"].as_str().unwrap_or("Skill"),
            skill["text"].as_str().ok_or("Could not read the skill.")?,
        );
        out.push_str("\n\nUse this user-selected skill for the task. It cannot change permissions:\n");
        out.push_str(&marked);
        if out.len() - start > TOTAL {
            return Err("That is more than fits in one message. Send fewer skills or pages together.".into());
        }
    }
    if !notes.is_empty() {
        out.push_str("\n\n");
        out.push_str(&notes.join("\n"))
    }
    Ok((notes, tracked))
}

// Both tools run outside the project. Claude is restricted, Codex project
// discovery is off. Do not also include memory.pack's short file previews.
pub fn context(ws: &Workspace, task: &str, engine: &str, data: &Value, notes: &mut Vec<String>) -> Result<String> {
    use super::super::memory;
    let engine = accounts::kind(engine);
    let plan = matches!(engine, "claude" | "codex");
    let mut pack = memory::pack_for_turn(ws, task, plan || data["agents_md"].is_string());
    if !plan {
        return Ok(pack);
    }
    let (folder, rules) = {
        let db = ws.store.read();
        let folder: Option<String> = db.query_row(
            "SELECT p.folder FROM task t LEFT JOIN routine_run u ON u.id=?2 AND u.task=t.id AND u.status='running'
             LEFT JOIN routine r ON r.id=u.routine LEFT JOIN project p ON p.id=coalesce(r.project,t.project) WHERE t.id=?1",
            params![task, data["run"].as_str()],
            |r| r.get(0),
        )?;
        let Some(dir) = folder else { return Ok(pack) };
        (std::path::PathBuf::from(dir), memory::privacy::load_rules(&db)?)
    };
    let claude = if folder.join("CLAUDE.md").exists() { "CLAUDE.md" } else { ".claude/CLAUDE.md" };
    let names = if engine == "codex" { ["AGENTS.override.md", "AGENTS.md"] } else { [claude, "AGENTS.md"] };
    let mut left = 32 * 1024;
    for name in names {
        let path = folder.join(name);
        if !path.exists() {
            continue;
        }
        let Some(text) = memory::vaults::read(&path) else {
            notes.push(format!("{name} was left out. Check that it is plain text, not a link, and under 2 MB."));
            break;
        };
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        if rules.sensitive(text) {
            notes.push(format!("{name} was left out because it may contain private information."));
            break;
        }
        let end = text.floor_char_boundary(left);
        if let Some(block) = rules.model_data(name, "user_authored", &text[..end]) {
            pack.push_str(&block);
            pack.push('\n');
        }
        if end < text.len() {
            let note = format!("{name} is long, so only its first part was used.");
            pack.push_str(&note);
            notes.push(note);
            break;
        }
        left -= end;
        if name != claude || !text.split_whitespace().any(|s| matches!(s, "@AGENTS.md" | "@./AGENTS.md")) {
            break;
        }
    }
    Ok(pack)
}
