//! Written instructions (SKILL.md folders) that a user or an agent can call on by name.
//! Reads ~/.config/bloodline/skills plus ~/.claude/skills, ~/.codex/skills, and ~/.agents/skills without copying.
use super::asks::{self, Ask, Choice, Kind, Mark};
use super::history::codec::line_diff;
use super::memory::privacy::{self, config_dir};
use super::memory::sanitize;
use crate::jobs::now;
use crate::paths;
use crate::workspace::{Caller, Fault, Module, Op, Reply, Workspace, args};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

pub const MODULE: Module = Module {
    name: "skills",
    migrations: &[
        "
        CREATE TABLE skill_proposal (
            id TEXT PRIMARY KEY,
            slug TEXT NOT NULL,
            name TEXT NOT NULL,
            ask_id TEXT,
            diff TEXT NOT NULL,
            raw TEXT NOT NULL,
            sites TEXT NOT NULL DEFAULT '[]',
            tools TEXT NOT NULL DEFAULT '[]',
            state TEXT NOT NULL DEFAULT 'pending',
            source TEXT NOT NULL DEFAULT 'agent',
            made REAL NOT NULL,
            closed REAL
        );
    ",
        "ALTER TABLE skill_proposal ADD COLUMN base TEXT;",
    ],
    ops: &[
        ("skill.list", Op::Slow(list)),
        ("skill.get", Op::Slow(get)),
        ("skill.put", Op::Write(put)),
        ("skill.match", Op::Slow(list)),
        ("skill.expand", Op::Slow(expand)),
        ("skill.proposals", Op::Slow(proposals)),
        ("skill.accept", Op::Write(|w, c, a| decide(w, c, a, "yes"))),
        ("skill.reject", Op::Write(|w, c, a| decide(w, c, a, "no"))),
        ("skill.validate", Op::Slow(validate_op)),
        ("skill.install", Op::Slow(install_op)),
    ],
    start: |w| {
        let _ = settle(w);
    },
};

#[derive(Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Skill {
    slug: String,
    name: String,
    description: String,
    sites: Vec<String>,
    tools: Vec<String>,
    approval: String,
    read_only: bool,
    source: String,
    #[serde(skip_deserializing)]
    path: PathBuf,
    body: String,
    raw: String,
}
impl Skill {
    fn summary(&self) -> Value {
        let mut v = json!(self);
        let obj = v.as_object_mut().unwrap();
        obj.remove("raw");
        obj.remove("body");
        v
    }
    fn render(&self) -> Result<String, Fault> {
        let mut out = format!("---\nname: {}\ndescription: {}\n", self.name, self.description);
        for (key, items) in [("sites", &self.sites), ("tools", &self.tools)] {
            if !items.is_empty() {
                out.push_str(&format!("{key}:\n"));
            }
            for item in items {
                out.push_str(&format!("  - {item}\n"));
            }
        }
        if !self.approval.is_empty() {
            out.push_str(&format!("approval: {}\n", self.approval));
        }
        if self.read_only {
            out.push_str("read_only: true\n");
        }
        if [&self.name, &self.description, &self.approval]
            .into_iter()
            .chain(&self.sites)
            .chain(&self.tools)
            .any(|s| s.contains(['\r', '\n']))
        {
            return Err("Use one line for each field.".into());
        }
        Ok(format!("{out}---\n\n{}\n", self.body.trim()))
    }
}

#[derive(Default)]
pub struct Frontmatter {
    pub scalars: BTreeMap<String, String>,
    pub lists: BTreeMap<String, Vec<String>>,
}

// The flat string and string-list subset shared by notes and skills. Keep
// accepting unquoted site globs, which a general YAML reader sees as aliases.
pub fn split_frontmatter(raw: &str) -> Result<(Frontmatter, String), String> {
    let text = raw.trim_start_matches('\u{feff}');
    let mut lines = text.lines();
    let mut fm = Frontmatter::default();
    if lines.next().map(str::trim) != Some("---") {
        return Ok((fm, text.into()));
    }
    let mut current = None;
    let clean = |s: &str| s.trim().trim_matches(['\'', '"']).to_string();
    let mut block: Option<String> = None; // the key whose text goes on over indented lines
    while let Some(l) = lines.next() {
        if let Some(key) = &block {
            if l.starts_with([' ', '\t']) || l.trim().is_empty() {
                let text: &mut String = fm.scalars.entry(key.clone()).or_default();
                *text = format!("{text} {}", l.trim()).trim().into();
                continue;
            }
            block = None;
        }
        let l = l.trim();
        if l == "---" {
            return Ok((fm, lines.collect::<Vec<_>>().join("\n")));
        }
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if let Some(item) = l.strip_prefix("- ") {
            fm.lists.get_mut(current.as_ref().ok_or("List needs a key.")?).unwrap().push(clean(item));
            continue;
        }
        let (k, v) = l.split_once(':').ok_or("Use key: value in the header.")?;
        let k = k.trim().to_lowercase();
        if k.is_empty() || fm.lists.contains_key(&k) || fm.scalars.contains_key(&k) {
            return Err("Missing or repeated header key.".into());
        }
        current = None;
        let v = v.trim();
        if matches!(v, ">" | "|" | ">-" | "|-" | ">+" | "|+") {
            fm.scalars.insert(k.clone(), String::new());
            block = Some(k);
        } else if v.is_empty() {
            current = Some(k.clone());
            fm.lists.insert(k, vec![]);
        } else if let Some(items) = v.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            fm.lists.insert(k, items.split(',').map(clean).filter(|s| !s.is_empty()).collect());
        } else {
            fm.scalars.insert(k, clean(v));
        }
    }
    Err("Close the header with ---.".into())
}

fn parse(path: PathBuf, source: &str, slug: &str, raw: String) -> Result<Skill, String> {
    let (mut fm, body) = split_frontmatter(&raw)?;
    let mut scalar = |k: &str| fm.scalars.remove(k).unwrap_or_default();
    let mut s = Skill {
        slug: slug.into(),
        name: scalar("name"),
        description: scalar("description"),
        approval: scalar("approval"),
        read_only: scalar("read_only").eq_ignore_ascii_case("true"),
        source: source.into(),
        path,
        body: body.trim().into(),
        raw,
        ..Skill::default()
    };
    for (k, dst) in [("tools", &mut s.tools), ("sites", &mut s.sites)] {
        *dst = fm.lists.remove(k).unwrap_or_else(|| fm.scalars.remove(k).into_iter().collect());
    }
    Ok(s)
}

fn own() -> PathBuf {
    config_dir().join("skills")
}
fn read(path: &Path) -> Result<String, Fault> {
    if path.is_symlink() || !path.is_file() || path.metadata().is_ok_and(|m| m.len() > 1 << 20) {
        return Err(Fault::missing("SKILL.md"));
    }
    fs::read_to_string(path).map_err(|e| e.to_string().into())
}
fn discover() -> BTreeMap<String, Skill> {
    let mut roots = vec![("bloodline", own())];
    if let Some(home) = env::var_os("HOME") {
        for source in ["claude", "codex", "agents"] {
            roots.push((source, Path::new(&home).join(format!(".{source}/skills"))));
        }
    }
    let mut found = BTreeMap::new();
    for (source, root) in roots {
        let Ok(entries) = fs::read_dir(root) else { continue };
        for e in entries.flatten() {
            let file = e.path().join("SKILL.md");
            let Ok(slug) = e.file_name().into_string() else { continue };
            if found.contains_key(&slug) || paths::safe_name(&slug).is_err() {
                continue;
            }
            let Ok(raw) = read(&file) else { continue };
            if let Ok(mut s) = parse(file, source, &slug, raw) {
                if s.name.is_empty() {
                    s.name = slug.clone();
                }
                if s.description.is_empty() {
                    s.description = s.body.lines().find(|l| !l.is_empty() && !l.starts_with('#')).unwrap_or("").chars().take(160).collect();
                }
                found.insert(slug, s);
            }
        }
    }
    found
}
fn find(ws: &Arc<Workspace>, name: &str) -> Result<Skill, Fault> {
    settle(ws)?;
    let name = name.trim_start_matches('$');
    let mut skills = discover();
    skills
        .remove(name)
        .or_else(|| skills.into_values().find(|s| s.slug.eq_ignore_ascii_case(name) || s.name.eq_ignore_ascii_case(name)))
        .ok_or_else(|| Fault::missing("skill"))
}
fn score(q: &str, s: &Skill) -> usize {
    let fields = [s.slug.to_lowercase(), s.name.to_lowercase()];
    if fields.iter().any(|k| k == q) {
        return 5;
    }
    if fields.iter().any(|k| k.starts_with(q)) {
        return 4;
    }
    if fields.iter().any(|k| k.contains(q)) {
        return 3;
    }
    if s.description.to_lowercase().contains(q) {
        return 2;
    }
    usize::from(fields.iter().any(|k| {
        let mut chars = k.chars();
        q.chars().all(|c| chars.any(|x| x == c))
    }))
}
fn glob(pattern: &str, s: &str) -> bool {
    let re = regex::escape(pattern).replace("\\*", ".*").replace("\\?", ".");
    regex::Regex::new(&format!("(?i)^{re}$")).is_ok_and(|r| r.is_match(s))
}
fn matches_site(pattern: &str, url: &url::Url) -> bool {
    let host = url.host_str().unwrap().trim_end_matches('.');
    let pat = pattern.split_once("://").map_or(pattern, |(_, p)| p);
    let (base, path) = pat.split_once('/').unwrap_or((pat, ""));
    let base = base.to_ascii_lowercase();
    let ok = if let Some(d) = base.strip_prefix("*.") {
        privacy::domain_matches(host, d)
    } else {
        (!base.starts_with('*') || base == "*") && glob(&base, host)
    };
    ok && (path.is_empty() || glob(path, &url.path()[1..]))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Filter {
    query: Option<String>,
    source: Option<String>,
    url: Option<String>,
}
fn list(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    let a: Filter = args(arg)?;
    settle(ws)?;
    let q = a.query.unwrap_or_default().trim_start_matches('$').to_lowercase();
    let mut rows = vec![];
    for s in discover().into_values() {
        if a.source.as_ref().is_some_and(|src| src != &s.source) {
            continue;
        }
        if let Some(url) = &a.url
            && !privacy::web(url).is_some_and(|u| s.sites.iter().any(|p| matches_site(p, &u)))
        {
            continue;
        }
        let n = score(&q, &s);
        if n > 0 {
            rows.push((n, s.summary()));
        }
    }
    rows.sort_by_key(|(n, _)| std::cmp::Reverse(*n));
    Ok(Value::Array(rows.into_iter().map(|(_, s)| s).collect()))
}
fn get(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    Ok(json!(find(ws, arg["name"].as_str().ok_or("Choose a skill.")?)?))
}

fn save(ws: &Workspace, s: &Skill) -> Reply {
    paths::private_dir(&own())?;
    paths::private_dir(s.path.parent().unwrap())?;
    paths::write_private(&s.path, s.raw.as_bytes())?;
    ws.change(|_, c| {
        c.add("skills", "skill", &s.slug, s.summary());
        Ok(json!(s))
    })
}

fn put(ws: &Arc<Workspace>, caller: Caller, mut arg: Value) -> Reply {
    if arg.as_object_mut().and_then(|o| o.remove("from_page")).is_some_and(|v| v != false) {
        return Err(Fault::new("forbidden", "A page cannot write skills."));
    }
    let proposal = arg.as_object_mut().and_then(|o| o.remove("propose")).is_some_and(|v| v != false) || caller == Caller::Agent;
    let mut s: Skill = args(arg)?;
    if s.slug.is_empty() {
        s.slug = s.name.clone();
    }
    let slug = paths::safe_name(&s.slug)?;
    if s.name.is_empty() {
        s.name = slug.into();
    }
    let file = own().join(slug).join("SKILL.md");
    let raw = if s.raw.is_empty() { s.render()? } else { s.raw };
    let skill = parse(file, "bloodline", slug, raw)?;
    check(&skill, false)?;
    if !proposal {
        return save(ws, &skill);
    }
    let old = if skill.path.exists() { read(&skill.path)? } else { String::new() };
    let diff = line_diff(&old, &skill.raw);
    let source = if s.source.is_empty() { "agent".into() } else { s.source };
    let mut marks = Vec::new();
    if !skill.tools.is_empty() {
        marks.push(Mark { fact: 2, why: "Check the tools this skill can use.".into() });
    }
    if !skill.sites.is_empty() {
        marks.push(Mark { fact: 1, why: "Check where this skill appears.".into() });
    }
    let ask = asks::open(
        ws,
        Ask {
            kind: Kind::Act,
            source: source.clone(),
            title: format!("Save skill {slug}?"),
            words: format!("{}\n\n{diff}", skill.description),
            facts: vec![
                ("Skill".into(), skill.name.clone()),
                ("Sites".into(), skill.sites.join(", ")),
                ("Tools".into(), skill.tools.join(", ")),
                ("Read-only".into(), skill.read_only.to_string()),
                ("Approval".into(), skill.approval.clone()),
            ],
            marks,
            choices: vec![
                Choice { key: "yes".into(), label: "Save skill".into(), danger: false },
                Choice { key: "no".into(), label: "Discard".into(), danger: false },
            ],
            ..Ask::default()
        },
    )?;
    let id = format!("sp{}", &paths::random()[..10]);
    ws.change(|tx,c|{
        tx.execute("INSERT INTO skill_proposal(id,slug,name,ask_id,diff,raw,sites,tools,source,made,base) VALUES(?,?,?,?,?,?,?,?,?,?,?)",
            params![id,slug,skill.name,ask,diff,skill.raw,json!(skill.sites).to_string(),json!(skill.tools).to_string(),source,now(),paths::key(&old)])?;
        let v=json!({"id":id,"slug":slug,"name":skill.name,"ask_id":ask,"diff":diff,"sites":skill.sites,"tools":skill.tools,"state":"pending","proposed":true});
        c.add("skills","proposal",&id,v.clone());
        Ok(v)
    })
}

// Only an answered card decides. A yes cannot overwrite a newer edit.
fn settle(ws: &Workspace) -> Result<(), Fault> {
    ws.change(|tx, c| {
        let mut q = tx.prepare(
            "SELECT p.id,slug,raw,choice,base FROM skill_proposal p JOIN ask a ON ask_id=a.id
            WHERE p.state='pending' AND a.state!='open' ORDER BY p.made",
        )?;
        let rows = q
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for (id, slug, raw, choice, base) in rows {
            let dir = own().join(paths::safe_name(&slug)?);
            let file = dir.join("SKILL.md");
            let state = if choice.as_deref() != Some("yes") {
                "rejected"
            } else {
                let old = if file.exists() { read(&file)? } else { String::new() };
                if old != raw && Some(paths::key(&old)) != base {
                    "stale"
                } else {
                    paths::private_dir(&own())?;
                    paths::private_dir(&dir)?;
                    paths::write_private(&file, raw.as_bytes())?;
                    c.add("skills", "skill", &slug, parse(file, "bloodline", &slug, raw)?.summary());
                    "accepted"
                }
            };
            tx.execute("UPDATE skill_proposal SET state=?,closed=unixepoch() WHERE id=?", [state, &id])?;
            c.add("skills", "proposal", &id, json!({"id":id,"state":state}));
        }
        Ok(())
    })
}
fn proposals(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    settle(ws)?;
    let state = arg["state"].as_str().unwrap_or("pending");
    let rows: String = ws.store.read().query_row(
        "SELECT json_group_array(json_object('id',id,'slug',slug,'name',name,'ask_id',ask_id,
        'diff',diff,'sites',json(sites),'tools',json(tools),'state',state,'source',source,'made',made,'closed',closed) ORDER BY made DESC)
        FROM skill_proposal WHERE state=?1 OR ?1='all'",
        [state],
        |r| r.get(0),
    )?;
    Ok(serde_json::from_str(&rows)?)
}
fn decide(ws: &Arc<Workspace>, caller: Caller, arg: Value, choice: &str) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can review skills."));
    }
    let id = arg["id"].as_str().ok_or("Choose a proposal.")?;
    let (ask, hash, slug): (String, String, String) = ws.store.read().query_row(
        "SELECT ask_id,hash,slug FROM skill_proposal p JOIN ask a ON a.id=ask_id
        WHERE p.id=? AND p.state='pending'",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    ws.call(caller, "ask.answer", json!({"id":ask,"hash":hash,"choice":choice}))?;
    settle(ws)?;
    if choice == "yes" {
        if !ws.store.read().query_row("SELECT state='accepted' FROM skill_proposal WHERE id=?", [id], |r| r.get::<_, bool>(0))? {
            return Err(Fault::new("stale", "The skill changed. Review a new proposal."));
        }
        get(ws, caller, json!({"name":slug}))
    } else {
        Ok(json!({"rejected":id}))
    }
}

fn check(s: &Skill, install: bool) -> Result<(), String> {
    paths::safe_name(&s.slug)?;
    if s.body.is_empty() || install && (s.name.is_empty() || s.description.is_empty()) {
        return Err("Give a name, description and instructions.".into());
    }
    if !sanitize::sanitize_untrusted(&s.raw).stripped.is_empty() {
        return Err("Remove hidden content.".into());
    }
    if s.sites.iter().any(|p| {
        p.is_empty() || p.contains(char::is_whitespace) || p.trim_start_matches("https://").trim_start_matches("http://").contains(':')
    }) {
        return Err("Check the site patterns.".into());
    }
    if !matches!(s.approval.as_str(), "" | "ask" | "guard" | "read-only" | "draft-only") {
        return Err("Unknown approval rule.".into());
    }
    if s.tools.iter().any(|t| matches!(t.to_ascii_lowercase().as_str(), "run" | "exec" | "shell" | "write" | "send" | "delete" | "pay"))
        && (s.read_only || !matches!(s.approval.as_str(), "ask" | "guard"))
    {
        return Err("Write tools need approval: ask or guard.".into());
    }
    Ok(())
}
/// Against the one that is used now under this name. Empty when there is none, or nothing changes.
fn changes(slug: &str, raw: &str) -> String {
    discover().get(slug).map_or_else(String::new, |now| line_diff(&now.raw, raw))
}
fn warnings(s: &Skill) -> Vec<&'static str> {
    if s.sites.iter().any(|p| matches!(p.as_str(), "*" | "*/*")) { vec!["Matches every site."] } else { vec![] }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Validate {
    path: Option<PathBuf>,
    name: Option<String>,
    slug: Option<String>,
    raw: Option<String>,
}

fn validate_op(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    let a: Validate = args(arg)?;
    let (slug, path, raw) = if let Some(raw) = a.raw {
        (a.slug.or(a.name).unwrap_or_else(|| "skill".into()), PathBuf::from("SKILL.md"), raw)
    } else if let Some(mut p) = a.path {
        if p.is_dir() {
            p.push("SKILL.md")
        }
        let name = p.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy();
        (a.slug.unwrap_or_else(|| name.into()), p.clone(), read(&p)?)
    } else {
        let skill = find(ws, &a.name.ok_or("Choose a skill.")?)?;
        (skill.slug, skill.path, skill.raw)
    };
    let diff = changes(&slug, &raw);
    Ok(match parse(path, "bloodline", &slug, raw).and_then(|s| check(&s, true).map(|_| s)) {
        Ok(s) => json!({"valid":true,"slug":slug,"errors":[],"warnings":warnings(&s),"skill":s.summary(),"diff":diff}),
        Err(e) => json!({"valid":false,"slug":slug,"errors":[e],"warnings":[],"skill":null,"diff":diff}),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Install {
    source: String,
    slug: Option<String>,
    #[serde(default)]
    overwrite: bool,
    /// Only show it: nothing is written.
    #[serde(default)]
    look: bool,
    /// From the look. With it, only what he was shown is installed.
    review: Option<String>,
}
fn install_op(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can install a skill."));
    }
    let a: Install = args(arg)?;
    if let Some(slug) = &a.slug {
        paths::safe_name(slug)?;
    }
    let mut src = PathBuf::from(&a.source);
    let tmp;
    if let Some(rest) = a.source.strip_prefix("~/") {
        src = paths::home().join(rest);
    }
    if !src.is_dir() || !src.join("SKILL.md").exists() && (src.join(".git").exists() || src.join("HEAD").is_file()) {
        tmp = paths::TempDir::new()?;
        src = tmp.0.join("repo");
        let result = Command::new("timeout")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ALLOW_PROTOCOL", "file:https:http:ssh")
            .args(["60", "git", "clone", "--depth", "1", "--", &a.source])
            .arg(&src)
            .output()
            .map_err(|e| e.to_string())?;
        if !result.status.success() {
            return Err("Could not clone the skill repository.".into());
        }
    }
    if !src.join("SKILL.md").exists() {
        let several = src.join("skills");
        match &a.slug {
            Some(slug) => src = several.join(slug),
            None => {
                let dirs = fs::read_dir(several).into_iter().flatten().flatten().filter(|d| d.path().join("SKILL.md").exists());
                let mut names: Vec<_> = dirs.map(|d| d.file_name().to_string_lossy().into_owned()).collect();
                names.sort();
                if !names.is_empty() {
                    return Err(format!("There are several skills in it. Give the name of one: {}.", names.join(", ")).into());
                }
            }
        }
    }
    if src.is_symlink() || src.parent().is_some_and(Path::is_symlink) {
        return Err("Choose a regular folder.".into());
    }
    let raw = read(&src.join("SKILL.md"))?;
    let s = split_frontmatter(&raw)?.0;
    let slug = a.slug.or_else(|| s.scalars.get("name").cloned()).ok_or("Give a skill name.")?;
    paths::safe_name(&slug)?;
    let dst = own().join(&slug);
    let skill = parse(dst.join("SKILL.md"), "bloodline", &slug, raw)?;
    check(&skill, true)?;
    if dst.exists() && !a.overwrite && !a.look {
        return Err(Fault::new("conflict", "This skill already exists."));
    }
    // Inspect the whole tree before publishing SKILL.md. Do not recurse
    // through links, dot directories or into the install destination.
    let src = src.canonicalize().map_err(|e| e.to_string())?;
    if dst.starts_with(&src) {
        return Err("Choose another source folder.".into());
    }
    let mut files = vec![];
    let mut size = 0;
    for e in ignore::WalkBuilder::new(&src)
        .standard_filters(false)
        .filter_entry(|e| e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.'))
        .build()
    {
        let e = e.map_err(|e| e.to_string())?;
        if e.path_is_symlink() {
            return Err("Remove links from the skill folder.".into());
        }
        if e.file_type().is_some_and(|t| t.is_file()) && e.path() != src.join("SKILL.md") {
            size += e.metadata().map_or(0, |m| m.len());
            if size > 32 << 20 {
                return Err("This folder is larger than 32 MB. Choose one that holds only the skill.".into());
            }
            let path = e.into_path();
            files.push((path.strip_prefix(&src).unwrap().to_owned(), fs::read(&path).map_err(|e| e.to_string())?));
        }
    }
    files.sort();
    let mut whole = Sha256::new();
    for (name, data) in files.iter().map(|(n, d)| (n.to_string_lossy(), d.as_slice())).chain([("".into(), skill.raw.as_bytes())]) {
        whole.update(json!([name, data.len()]).to_string());
        whole.update(data);
    }
    let review = format!("{:x}", whole.finalize());
    if a.look {
        let names: Vec<_> = files.iter().map(|(n, _)| n).collect();
        return Ok(json!({"installed":false,"slug":slug,"skill":skill,"files":names,"warnings":warnings(&skill),
            "diff":changes(&slug, &skill.raw),"exists":dst.exists(),"review":review}));
    }
    if a.review.is_some_and(|r| r != review) {
        return Err(Fault::new("stale", "It is not the same any more as what you looked at. Look again."));
    }
    paths::private_dir(&own())?;
    paths::private_dir(&dst)?;
    for (rel, data) in files {
        let mut dir = dst.clone();
        for component in rel.parent().unwrap() {
            dir.push(component);
            paths::private_dir(&dir)?;
        }
        paths::write_private(&dst.join(rel), &data)?;
    }
    save(ws, &skill)?;
    Ok(json!({"installed":true,"slug":slug,"path":skill.path,"warnings":warnings(&skill),"skill":skill.summary()}))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExpandArg {
    name: String,
    #[serde(default)]
    input: String,
    #[serde(default)]
    from_page: bool,
}

fn expand(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    let a: ExpandArg = args(arg)?;
    if a.from_page || caller == Caller::Agent {
        return Err(Fault::new("forbidden", "Only the user can start a skill."));
    }
    let skill = find(ws, &a.name)?;
    let expanded = if skill.body.contains("{{input}}") {
        skill.body.replace("{{input}}", &a.input)
    } else if a.input.trim().is_empty() {
        skill.body.clone()
    } else {
        format!("{}\n\n{}", skill.body, a.input)
    };
    Ok(json!({
        "slug": skill.slug,
        "name": skill.name,
        "source": skill.source,
        "text": expanded,
    }))
}
