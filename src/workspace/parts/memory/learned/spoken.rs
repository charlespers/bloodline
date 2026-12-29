//! An explicit instruction in a personal message. Never use a tab, title or model paraphrase.
use super::*;
use crate::workspace::parts::{asks, tasks};
use regex::Regex;
use std::sync::LazyLock;

// Only single-valued fields. "My phone" isn't "our office phone", and two
// preferences starting with "I like" need not contradict one another.
fn field(text: &str, value: Option<&str>) -> Option<String> {
    let (owner, name) = text.split_once(' ')?;
    if !matches!(owner, "my" | "our") {
        return None;
    }
    let name = name.strip_prefix("new ").or_else(|| name.strip_prefix("old ")).unwrap_or(name);
    let name = match name {
        "phone" | "phone number" | "telephone" | "telephone number" | "mobile" | "mobile number" | "cell number"
            if value.is_none_or(|v| v.chars().filter(char::is_ascii_digit).count() >= 4) =>
        {
            "phone"
        }
        "email" | "email address" | "e-mail" | "e-mail address" if value.is_none_or(|v| v.contains('@')) => "email",
        "invoices" | "invoice address" | "billing address" => "billing address",
        "home address" | "address" => "address",
        "timezone" | "time zone" => "time zone",
        "shipping address" | "work address" | "name" | "city" | "birthday" | "pronouns" | "work phone" | "company" | "job title" => name,
        _ => return None,
    };
    Some(format!("{owner} {name}"))
}

fn key(text: &str) -> Option<String> {
    static VERB: LazyLock<Regex> = LazyLock::new(|| Regex::new(r" (?:is|(?:has )?changed(?: to|[,.]? it(?: is|'s))|go to) ").unwrap());
    let low = text.to_ascii_lowercase();
    let m = VERB.find(&low)?;
    let value = low[m.end()..].trim();
    if value.starts_with("not ") || value.is_empty() {
        return None;
    }
    field(&low[..m.start()], Some(value))
}

fn forget(text: &str) -> Option<String> {
    let low = text.trim_end_matches(['.', '!']).to_ascii_lowercase();
    let what = low.strip_prefix("please ").unwrap_or(&low).strip_prefix("forget ")?;
    field(what, None)
}

// A single note may also contain his table preference. Split only before another clause.
fn parts(text: &str) -> Vec<&str> {
    static JOIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)(?:[,.;]\s+(?:and )?| and )(my|our|i|we) ").unwrap());
    let mut parts = vec![];
    let mut start = 0;
    for m in JOIN.captures_iter(text) {
        parts.push(&text[start..m.get(0).unwrap().start()]);
        start = m.get(1).unwrap().start();
    }
    parts.push(&text[start..]);
    parts
}

fn fresh(db: &Connection, c: &mut Changes, project: &Option<String>, body: &str) -> Result<Fact, Fault> {
    if privacy::load_rules(db)?.sensitive(body) {
        return Err(Fault::new("forbidden", "Leave out private details."));
    }
    let f = Fact {
        id: format!("m{}", &paths::random()[..10]),
        source: "user".into(),
        trust: "user_authored".into(),
        state: "active".into(),
        scope: if project.is_some() { "project" } else { "global" }.into(),
        project: project.clone(),
        body: body.into(),
        made: now(),
        updated: now(),
        ..Fact::default()
    };
    insert(db, &f)?;
    c.add("memory", "fact", &f.id, f.value());
    Ok(f)
}

pub(super) fn restore(db: &Connection, c: &mut Changes, id: &str) -> Result<(), Fault> {
    let old: String = db
        .query_row("SELECT previous FROM memory_undo WHERE id=?", [id], |r| r.get(0))
        .optional()?
        .ok_or_else(|| Fault::new("stale", "That memory changed. Check it in Memory."))?;
    let f = get_fact(db, id)?;
    for body in serde_json::from_str::<Vec<String>>(&old)? {
        fresh(db, c, &f.project, &body)?;
    }
    Ok(())
}

pub(crate) fn personal<'a>(text: &'a str, data: &Value) -> Option<&'a str> {
    if tasks::excerpt(data) || ["source", "routine", "wake", "run"].iter().any(|k| data.get(*k).is_some()) {
        return None;
    }
    Some(text.split("\n<untrusted_data ").next()?.trim())
}

/// The tool can point at his words, not supply words. Read them back from this turn.
pub fn review(ws: &Arc<Workspace>, task: &str, number: i64, quote: &str, confirm: impl FnOnce(asks::Ask) -> Result<bool, Fault>) -> Reply {
    static SAVE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\b(remember|keep|memory|save|note|from now on|next time|future)\b").unwrap());
    let (text, data, project): (String, Value, Option<String>) = ws.store.read().query_row(
        "SELECT m.text,m.data,t.project FROM message m JOIN task t ON t.id=m.task
         WHERE m.id=? AND t.id=? AND t.source='user' AND m.role='user'",
        params![number, task],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    let quote = quote.trim();
    let words = personal(&text, &data).unwrap_or_default();
    if !(3..=2000).contains(&quote.len())
        || quote.chars().any(char::is_control)
        || !words.contains(quote)
        || !SAVE.is_match(words)
        || privacy::load_rules(&ws.store.read())?.sensitive(quote)
    {
        return Err("Only a fact in the user's own message can be kept.".into());
    }
    let mut ask = crate::ask::card(asks::Kind::Question, "Keep this in memory?", "", "Keep");
    ask.choices[0].danger = true;
    ask.facts = vec![
        ("Your words".into(), quote.into()),
        ("Where".into(), if project.is_some() { "This project" } else { "Personal memory" }.into()),
    ];
    if parts(quote).into_iter().any(|part| key(part).is_some()) {
        ask.facts.push(("Change".into(), "Replaces the same detail if already saved. You can take it back.".into()));
    }
    if !confirm(ask)? {
        return Err("Not kept.".into());
    }
    Ok(Value::String(apply(ws, task, number, quote, None, Some(project))?))
}

pub fn local(text: &str) -> bool {
    forget(text).is_some() || extract_remember(text).is_some_and(|(_, pure)| pure)
}

pub fn remember_from_user(ws: &Arc<Workspace>, task: &str, number: i64, text: &str, data: &Value) -> Result<Option<(String, bool)>, Fault> {
    let Some(raw) = personal(text, data) else {
        return Ok(None);
    };
    let drop = forget(raw);
    let (body, pure) = if drop.is_some() {
        (String::new(), true)
    } else if let Some(kept) = extract_remember(raw) {
        kept
    } else {
        return Ok(None);
    };
    Ok(Some((apply(ws, task, number, &body, drop, None)?, pure)))
}

fn apply(
    ws: &Arc<Workspace>,
    task: &str,
    number: i64,
    body: &str,
    drop: Option<String>,
    reviewed: Option<Option<String>>,
) -> Result<String, Fault> {
    let keys: HashSet<_> = drop.iter().cloned().chain(parts(body).into_iter().filter_map(key)).collect();
    sync_from_disk(ws)?;
    ws.change(|db, c| {
        let project: Option<String> = db.query_row("SELECT project FROM task WHERE id=? AND source='user'", [task], |r| r.get(0))?;
        if reviewed.is_some_and(|p| p != project) {
            return Err("The project changed. Ask again.".into());
        }
        let mut previous = vec![];
        let mut files = BTreeSet::new();
        if !keys.is_empty() {
            for f in all(db)?
                .into_iter()
                .filter(|f| f.project == project && f.site.is_none() && f.source == "user" && f.state == "active" && f.title.is_empty())
            {
                let (old, keep): (Vec<_>, Vec<_>) = parts(&f.body).into_iter().partition(|s| key(s).is_some_and(|k| keys.contains(&k)));
                if old.is_empty() {
                    continue;
                }
                previous.extend(old.into_iter().map(str::to_owned));
                files.insert(f.path());
                erase(db, c, &f)?;
                if !keep.is_empty() {
                    fresh(db, c, &project, &keep.join(", and "))?;
                }
            }
        }
        let mut data = json!({"message":number});
        let line = if let Some(field) = drop {
            let field = field.split_once(' ').unwrap().1;
            if previous.is_empty() {
                format!("No saved {field} found here. Check Memory for other wording.")
            } else {
                format!("Removed the {field} from memory. Earlier chats are unchanged.")
            }
        } else {
            let f = fresh(db, c, &project, body)?;
            files.insert(f.path());
            db.execute("INSERT INTO memory_undo VALUES(?,?)", params![f.id, serde_json::to_string(&previous)?])?;
            data["memory"] = json!({"id":f.id,"body":f.body,"undo":true});
            let how = if previous.is_empty() { "Kept in memory" } else { "Updated in memory" };
            let short: String = body.chars().take(140).collect();
            let end = if short.len() < body.len() { "…" } else { "" };
            format!("{how}: “{short}{end}”")
        };
        write(db, files, |_| false)?;
        tasks::say(db, c, task, "note", "done", &line, &data)?;
        Ok(line)
    })
}
