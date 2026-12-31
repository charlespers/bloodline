//! One writer for global and project bullet lists. Routine files belong to routines.
use super::privacy::{self, clean_domain, config_dir};
use crate::{
    jobs::now,
    paths,
    workspace::{Caller, Changes, Fault, Reply, Workspace, args},
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Serialize, Default, Clone)]
pub struct Fact {
    pub id: String,
    #[serde(skip)]
    pub doc_id: Option<i64>,
    pub scope: String,
    pub project: Option<String>,
    pub routine: Option<String>,
    pub site: Option<String>,
    pub title: String,
    pub body: String,
    pub source: String,
    pub trust: String,
    pub state: String,
    pub made: f64,
    pub updated: f64,
}
impl Fact {
    fn path(&self) -> PathBuf {
        if self.state == "proposed" {
            config_dir().join("memory/inbox.jsonl")
        } else if let Some(p) = &self.project {
            project_memory_file(p)
        } else {
            global_file()
        }
    }
    fn value(&self) -> Value {
        let mut v = json!(self);
        v["file"] = json!(self.path());
        v
    }
    fn line(&self) -> String {
        if self.state == "proposed" {
            return format!("{}\n", self.value());
        }
        let title = if self.title.is_empty() { String::new() } else { format!("**{}**: ", self.title) };
        let site = self.site.as_ref().map(|s| format!(" site:{s}")).unwrap_or_default();
        format!(
            "<!-- id:{} scope:{} source:{} made:{}{} -->\n- {title}{}\n\n",
            self.id, self.scope, self.source, self.made, site, self.body
        )
    }
}
fn global_file() -> PathBuf {
    config_dir().join("memory/global.md")
}
pub fn project_memory_file(id: &str) -> PathBuf {
    config_dir().join("projects").join(paths::safe_name(id).unwrap_or("invalid")).join("MEMORY.md")
}
pub const FACT_COLS: &str = "id, doc_id, scope, project, routine, site, title, body, source, trust, state, made, updated";

pub fn from_row(r: &Row) -> rusqlite::Result<Fact> {
    Ok(Fact {
        id: r.get(0)?,
        doc_id: r.get(1)?,
        scope: r.get(2)?,
        project: r.get(3)?,
        routine: r.get(4)?,
        site: r.get(5)?,
        title: r.get(6)?,
        body: r.get(7)?,
        source: r.get(8)?,
        trust: r.get(9)?,
        state: r.get(10)?,
        made: r.get(11)?,
        updated: r.get(12)?,
    })
}

pub fn get_fact(db: &Connection, id: &str) -> Result<Fact, Fault> {
    db.query_row(&format!("SELECT {FACT_COLS} FROM memory_fact WHERE id = ?"), [id], from_row)
        .optional()?
        .ok_or_else(|| Fault::missing("memory"))
}

fn all(db: &Connection) -> Result<Vec<Fact>, Fault> {
    Ok(db
        .prepare(&format!("SELECT {FACT_COLS} FROM memory_fact WHERE scope!='routine' ORDER BY made,id"))?
        .query_map([], from_row)?
        .collect::<Result<_, _>>()?)
}
fn remove(db: &Connection, f: &Fact) -> Result<(), Fault> {
    db.execute("DELETE FROM search_fts WHERE rowid=?", [f.doc_id])?;
    db.execute("DELETE FROM search_doc WHERE doc_id=?", [f.doc_id])?;
    db.execute("DELETE FROM memory_fact WHERE id=?", [&f.id])?;
    db.execute("DELETE FROM request WHERE json_extract(answer,'$.id')=?", [&f.id])?;
    Ok(())
}
fn insert(db: &Connection, f: &Fact) -> Result<(), Fault> {
    let mut doc = None;
    if f.state == "active" {
        let title = if f.title.is_empty() { f.body.chars().take(80).collect() } else { f.title.clone() };
        db.execute(
            "INSERT INTO search_doc(kind,ref_id,url,title,snippet,project,site,trust,ts)
            VALUES('memory',?1,coalesce(?2,''),?3,substr(?4,1,300),?5,?2,?6,?7)",
            params![f.id, f.site, title, f.body, f.project, f.trust, f.updated],
        )?;
        doc = Some(db.last_insert_rowid());
        db.execute("INSERT INTO search_fts(rowid,title,url,body) VALUES(?,?,?,?)", params![doc, title, f.site, f.body])?;
    }
    db.execute(
        &format!("INSERT INTO memory_fact({FACT_COLS}) VALUES(?,?,?,?,NULL,?,?,?,?,?,?,?,?)"),
        params![f.id, doc, f.scope, f.project, f.site, f.title, f.body, f.source, f.trust, f.state, f.made, f.updated],
    )?;
    Ok(())
}

fn remember(db: &Connection, path: &Path, content: &str) -> Result<(), Fault> {
    db.execute("INSERT OR REPLACE INTO memory_file_sync VALUES(?,?,unixepoch())", params![path.to_string_lossy(), paths::key(content)])?;
    Ok(())
}
type SyncStamp = Vec<(PathBuf, bool, u64, u64, i64, i64, i64, i64)>;
static DISK_CACHE: std::sync::OnceLock<std::sync::Mutex<HashMap<(usize, PathBuf), SyncStamp>>> = std::sync::OnceLock::new();

fn invalidate_disk_cache() {
    if let Some(c) = DISK_CACHE.get() {
        c.lock().unwrap().clear();
    }
}

/// Lines of his files that agents don't get, because they look private or name a site he keeps out. Only the files have them.
pub fn private(db: &Connection) -> Result<Vec<(PathBuf, Fact)>, Fault> {
    let rules = privacy::load_rules(db)?;
    let known: HashSet<_> = all(db)?.into_iter().map(|f| f.id).collect();
    let paths =
        db.prepare("SELECT path FROM memory_file_sync")?.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
    let of = |path: PathBuf| {
        let text = if path.extension().is_some_and(|e| e == "md") { fs::read_to_string(&path).unwrap_or_default() } else { String::new() };
        parse(&text, &path, None).into_iter().map(move |f| (path.clone(), f)).collect::<Vec<_>>()
    };
    Ok(paths.into_iter().map(PathBuf::from).flat_map(of).filter(|(_, f)| !known.contains(&f.id) && rules.sensitive(&f.line())).collect())
}
/// Writes the files anew. What isn't in the store stays in them, unless it is `gone`.
fn write(db: &Connection, files: BTreeSet<PathBuf>, gone: impl Fn(&Fact) -> bool) -> Result<(), Fault> {
    if files.is_empty() {
        return Ok(());
    }
    invalidate_disk_cache();
    let facts = all(db)?;
    let private = private(db)?;
    for file in files {
        let mut text = if file.ends_with("inbox.jsonl") { String::new() } else { "# Memory\n\n".into() };
        for f in &facts {
            if f.path() == file {
                text.push_str(&f.line());
            }
        }
        for (_, f) in private.iter().filter(|(path, f)| path == &file && !gone(f)) {
            text.push_str(&f.line());
        }
        let dir = file.parent().unwrap();
        if dir.is_symlink() || dir.parent().is_some_and(Path::is_symlink) {
            return Err("Choose a regular memory folder.".into());
        }
        paths::private_dir(dir)?;
        paths::write_private(&file, text.as_bytes())?;
        remember(db, &file, &text)?;
    }
    Ok(())
}

pub(super) fn render_facts(facts: &[&Fact]) -> String {
    let mut text = String::from("# Memory\n\n");
    for f in facts {
        text.push_str(&f.line());
    }
    text
}

pub(super) fn parse_facts(text: &str, path: &Path, project: Option<String>) -> Vec<Fact> {
    parse(text, path, project)
}

/// Takes facts out of the store, and gives them with the files they are in. `rewrite` takes them out of the files.
pub fn purge_facts_matching(db: &Connection, c: &mut Changes, matching: impl Fn(&Fact) -> bool) -> Result<Vec<(PathBuf, Fact)>, Fault> {
    let private = private(db)?;
    let gone: Vec<_> = all(db)?.into_iter().filter(|f| matching(f)).map(|f| (f.path(), f)).collect();
    for (_, f) in &gone {
        erase(db, c, f)?;
    }
    Ok(gone.into_iter().chain(private.into_iter().filter(|(_, f)| matching(f))).collect())
}
fn erase(db: &Connection, c: &mut Changes, f: &Fact) -> Result<(), Fault> {
    remove(db, f)?;
    db.execute("INSERT OR REPLACE INTO memory_fact_tombstone VALUES(?,unixepoch('subsec'))", [paths::key(&f.id)])?;
    c.add("memory", "fact", &f.id, Value::Null);
    Ok(())
}
pub fn rewrite(db: &Connection, gone: &[(PathBuf, Fact)]) -> Result<(), Fault> {
    write(db, gone.iter().map(|(path, _)| path.clone()).collect(), |f| gone.iter().any(|(_, g)| g.id == f.id))
}

// The directory defines scope. Comments may preserve ids from this file, not
// move another project's memory or make a proposal active.
fn parse(text: &str, path: &Path, project: Option<String>) -> Vec<Fact> {
    let mut facts: Vec<Fact> = vec![];
    let mut meta = HashMap::new();
    let mut open = false; // whether the line before belongs to a fact, which may go on
    for l in text.lines().map(str::trim) {
        if l.is_empty() || l.starts_with('#') {
            open = false;
            continue;
        }
        if let Some(note) = l.strip_prefix("<!--").and_then(|s| s.strip_suffix("-->")) {
            meta = note.split_whitespace().filter_map(|w| w.split_once(':')).collect();
            open = false;
            continue;
        }
        if l.starts_with("<!--") || !l.contains(char::is_alphanumeric) {
            continue;
        }
        let item = l.strip_prefix("- ").or_else(|| l.strip_prefix("* "));
        if item.is_none()
            && open
            && let Some(last) = facts.last_mut()
        {
            last.body = format!("{} {l}", last.body);
            continue;
        }
        open = true;
        let line = item.unwrap_or(l);
        let (title, body) = line.strip_prefix("**").and_then(|s| s.split_once("**:")).unwrap_or(("", line));
        let site = meta.get("site").and_then(|s| clean_domain(s));
        let scope = if project.is_some() {
            "project"
        } else if site.is_some() {
            "site"
        } else {
            "global"
        };
        let id = meta
            .get("id")
            .and_then(|s| paths::safe_name(s).ok())
            .map(String::from)
            .unwrap_or_else(|| format!("m{}", &paths::key(&format!("{path:?} {} {line}", facts.len()))[..12]));
        facts.push(Fact {
            id,
            scope: scope.into(),
            project: project.clone(),
            site,
            title: title.trim().into(),
            body: body.trim().into(),
            source: meta.get("source").unwrap_or(&"file").to_string(),
            trust: "user_authored".into(),
            state: "active".into(),
            made: meta.get("made").and_then(|m| m.parse().ok()).filter(|n: &f64| n.is_finite()).unwrap_or_else(now),
            updated: now(),
            ..Fact::default()
        });
        meta.clear();
    }
    facts
}

pub fn sync_from_disk(ws: &Workspace) -> Result<(), Fault> {
    use std::os::unix::fs::MetadataExt;

    let mut files = vec![(global_file(), None)];
    let projects = config_dir().join("projects");
    if !projects.is_symlink()
        && let Ok(dirs) = fs::read_dir(&projects)
    {
        for d in dirs.flatten() {
            let name = d.file_name().to_string_lossy().to_string();
            if d.file_type().is_ok_and(|t| t.is_dir()) && paths::safe_name(&name).is_ok() {
                files.push((project_memory_file(&name), Some(name)));
            }
        }
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut stamp = Vec::with_capacity(files.len());
    let mut symlink_found = false;
    for (path, _) in &files {
        if path.parent().is_some_and(Path::is_symlink) {
            symlink_found = true;
            break;
        }
        match fs::symlink_metadata(path) {
            Ok(m) if m.file_type().is_symlink() => {
                symlink_found = true;
                break;
            }
            Ok(m) => stamp.push((path.clone(), true, m.ino(), m.len(), m.mtime(), m.mtime_nsec(), m.ctime(), m.ctime_nsec())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => stamp.push((path.clone(), false, 0, 0, 0, 0, 0, 0)),
            Err(_) => {
                symlink_found = true;
                break;
            }
        }
    }
    let cache_key = (ws as *const Workspace as usize, config_dir());
    if !symlink_found {
        let cache = DISK_CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
        if cache.lock().unwrap().get(&cache_key).is_some_and(|prev| prev == &stamp) {
            return Ok(());
        }
    }

    ws.change(|db, c| {
        let r = privacy::load_rules(db)?;
        for (path, project) in files {
            if path.is_symlink() || path.parent().unwrap().is_symlink() {
                return Err("Choose a regular memory file.".into());
            }
            let prev = db
                .query_row("SELECT hash FROM memory_file_sync WHERE path=?", [path.to_string_lossy().as_ref()], |r| r.get::<_, String>(0))
                .optional()?;
            let text = match fs::read_to_string(&path) {
                Ok(t) => t,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    if prev.is_none() {
                        continue;
                    }
                    String::new()
                }
                Err(e) => return Err(e.to_string().into()),
            };
            if prev.as_ref() == Some(&paths::key(&text)) {
                continue;
            }
            let mut old = HashMap::new();
            for f in all(db)?.into_iter().filter(|f| f.path() == path) {
                remove(db, &f)?;
                old.insert(f.id.clone(), f);
            }
            for mut f in parse(&text, &path, project) {
                if r.sensitive(&f.line()) {
                    continue;
                }
                if let Some(was) = old.remove(&f.id) {
                    f.source = was.source;
                    f.trust = was.trust;
                }
                insert(db, &f)?;
                c.add("memory", "fact", &f.id, f.value());
            }
            for id in old.keys() {
                c.add("memory", "fact", id, Value::Null);
            }
            remember(db, &path, &text)?;
        }
        Ok(())
    })?;
    if !symlink_found {
        let cache = DISK_CACHE.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
        let mut map = cache.lock().unwrap();
        if map.len() > 64 {
            map.clear();
        }
        map.insert(cache_key, stamp);
    }
    Ok(())
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct ListArg {
    scope: Option<String>,
    project: Option<String>,
    routine: Option<String>,
    site: Option<String>,
    /// "active" (default), "proposed", or "all".
    state: Option<String>,
    limit: Option<u32>,
    offset: Option<u32>,
}

pub fn list(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller == Caller::Agent {
        return Err(Fault::new("forbidden", "Use memory search."));
    }
    let a: ListArg = args(arg)?;
    sync_from_disk(ws)?;
    let state = a.state.as_deref().unwrap_or("active");
    if !["active", "proposed", "all"].contains(&state) {
        return Err(Fault::new("arguments", "state must be \"active\", \"proposed\", or \"all\"."));
    }
    let site_filter = a.site.as_deref().and_then(clean_domain);
    let db = ws.store.read();
    let mut stmt = db.prepare(&format!(
        "SELECT {FACT_COLS} FROM memory_fact
         WHERE scope != 'routine' AND (?1 = 'all' OR state = ?1)
           AND (?2 IS NULL OR scope = ?2)
           AND (?3 IS NULL OR project = ?3)
           AND (?4 IS NULL OR routine = ?4)
           AND (?5 IS NULL OR site = ?5)
         ORDER BY updated DESC, id ASC
         LIMIT ?6 OFFSET ?7"
    ))?;
    let limit = a.limit.unwrap_or(200).min(1000);
    let mut rows = vec![];
    let mut room = 850_000usize; // Chrome takes 1 MB
    for f in stmt.query_map(params![state, a.scope, a.project, a.routine, site_filter, limit, a.offset.unwrap_or(0)], from_row)? {
        let f = f?.value();
        room = room.saturating_sub(f.to_string().len());
        if room == 0 && !rows.is_empty() {
            break;
        }
        rows.push(f);
    }
    Ok(Value::Array(rows))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdArg {
    id: String,
    #[serde(default)]
    agent: Option<String>,
}
pub fn get(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    let a: IdArg = args(arg)?;
    sync_from_disk(ws)?;
    let db = ws.store.read();
    if caller == Caller::Front {
        let f = get_fact(&db, &a.id)?;
        if f.scope == "routine" {
            return Err(Fault::missing("memory"));
        }
        return Ok(f.value());
    }
    let scope = super::scopes::resolve(&db, a.agent.as_deref())?;
    let f = match get_fact(&db, &a.id) {
        Ok(f) => f,
        Err(e) => {
            drop(db);
            super::scopes::log_query(ws, &scope.agent, "memory.get", &a.id, &[], false);
            return Err(e);
        }
    };
    let allowed = f.scope != "routine"
        && f.state == "active"
        && match &f.project {
            None => scope.facts,
            Some(p) => scope.project.as_deref() == Some(p.as_str()),
        };
    if !allowed {
        drop(db);
        super::scopes::log_query(ws, &scope.agent, "memory.get", &a.id, &[], false);
        return Err(Fault::new("forbidden", "This agent cannot read this memory."));
    }
    let envelope = privacy::load_rules(&db)?
        .model_data(&f.source, &f.trust, &format!("{}\n{}", f.title, f.body))
        .ok_or_else(|| Fault::missing("memory"))?;
    drop(db);
    super::scopes::log_query(ws, &scope.agent, "memory.get", &a.id, std::slice::from_ref(&f.id), true);
    Ok(json!({"id":f.id,"envelope":envelope,"state":f.state,"trust":f.trust}))
}

#[derive(Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Edit {
    id: Option<String>,
    title: Option<String>,
    body: Option<String>,
    scope: Option<String>,
    project: Option<String>,
    site: Option<String>,
    source: Option<String>,
    propose: bool,
    from_page: bool,
}
pub fn put(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    edit(ws, caller, args(arg)?, false)
}
pub fn accept(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can accept a proposal."));
    }
    edit(ws, caller, args(arg)?, true)
}
fn edit(ws: &Workspace, caller: Caller, a: Edit, accept: bool) -> Reply {
    if a.from_page {
        return Err(Fault::new("forbidden", "A page cannot write memory."));
    }
    sync_from_disk(ws)?;
    let id = a.id.unwrap_or_else(|| format!("m{}", &paths::random()[..10]));
    paths::safe_name(&id)?;
    ws.change(|db, c| {
        let rules = privacy::load_rules(db)?;
        let old = db.query_row(&format!("SELECT {FACT_COLS} FROM memory_fact WHERE id=?"), [&id], from_row).optional()?;
        if accept && old.as_ref().is_none_or(|f| f.state != "proposed") {
            return Err(Fault::missing("proposal"));
        }
        let mut f = old.clone().unwrap_or_else(|| Fact { id: id.clone(), made: now(), source: "user".into(), ..Fact::default() });
        let mut files = BTreeSet::new();
        if let Some(old) = &old {
            if caller == Caller::Agent || old.scope == "routine" || (!accept && old.state == "proposed") {
                return Err(Fault::new("forbidden", "Review the proposal first."));
            }
            files.insert(old.path());
            remove(db, old)?;
        }
        if let Some(t) = a.title {
            f.title = t.trim().replace(['\r', '\n'], " ")
        }
        if let Some(b) = a.body {
            f.body = b.trim().replace(['\r', '\n'], " ")
        }
        if f.body.is_empty() {
            return Err("Give the memory text.".into());
        }
        if let Some(p) = a.project {
            f.project = if p.is_empty() { None } else { Some(paths::safe_name(&p)?.into()) }
        }
        if let Some(s) = a.site {
            f.site = if s.is_empty() { None } else { Some(clean_domain(&s).ok_or("Give a site.")?) }
        }
        let scope = if f.project.is_some() {
            "project"
        } else if f.site.is_some() {
            "site"
        } else {
            "global"
        };
        if a.scope.is_some_and(|s| s != scope) {
            return Err("Check the project or site for this memory.".into());
        }
        f.scope = scope.into();
        if !accept && let Some(source) = a.source {
            f.source = source.trim().into()
        }
        if let Some(page) = f.source.strip_prefix("page:") {
            f.source = if page.contains("://") { page.into() } else { format!("https://{page}") };
        }
        let web = privacy::web(&f.source).is_some();
        if web {
            f.source = rules.address(&f.source, &[]).map_err(|_| "Its page is one that is kept private, so nothing from it is kept.")?.url;
        }
        if f.source.contains(char::is_whitespace) || f.source.contains("-->") {
            return Err("Check the source.".into());
        }
        let proposal = !accept
            && (caller == Caller::Agent || a.propose || (f.source != "user" && old.as_ref().is_none_or(|prev| prev.source != f.source)));
        if proposal && old.is_some() {
            return Err("Propose a new memory instead.".into());
        }
        if proposal && f.source == "user" {
            f.source = "agent".into() // once he keeps it, it still says whose words they were
        }
        f.state = if proposal { "proposed" } else { "active" }.into();
        f.trust = if !proposal {
            "user_authored"
        } else if web || f.source.starts_with("page:") {
            "untrusted_web"
        } else {
            "agent_chat"
        }
        .into();
        f.updated = now();
        if rules.sensitive(&format!("{} {} {}", f.source, f.title, f.body))
            || f.site.as_ref().is_some_and(|s| rules.address(&format!("https://{s}"), &[]).is_err())
        {
            return Err(Fault::new("forbidden", "Leave out private details."));
        }
        insert(db, &f)?;
        files.insert(f.path());
        write(db, files, |_| false)?;
        c.add("memory", "fact", &id, f.value());
        Ok(f.value())
    })
}

pub fn drop_fact(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can delete memory."));
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Drop {
        id: String,
        #[serde(default)]
        undo: bool,
    }
    let a: Drop = args(arg)?;
    sync_from_disk(ws)?;
    ws.change(|db, c| {
        if a.undo {
            spoken::restore(db, c, &a.id)?;
        }
        let gone = purge_facts_matching(db, c, |f| f.id == a.id)?;
        if gone.is_empty() {
            return Err(Fault::missing("memory"));
        }
        rewrite(db, &gone)?;
        db.execute("INSERT INTO search_fts(search_fts) VALUES('optimize')", [])?;
        Ok(())
    })?;
    super::checkpoint(ws)?;
    Ok(json!({"deleted":a.id}))
}

mod spoken;
pub(crate) use spoken::{local, personal, remember_from_user, review};

fn extract_remember(raw: &str) -> Option<(String, bool)> {
    if raw.is_empty() || raw.len() > 2000 {
        return None;
    }
    let (first_line, rest_lines) = raw.split_once('\n').map_or((raw, ""), |(a, b)| (a.trim(), b.trim()));
    if first_line.ends_with('?') {
        return None;
    }
    let low = first_line.to_ascii_lowercase();
    static AFTER: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)[.,;: ]+\s*(?:please )?(?:remember|save) (?:that|this|it)[.!]?$").unwrap());
    let body_raw = if let Some(end) = AFTER.find(first_line) {
        let before = &low[..end.start()];
        if !["my ", "our ", "i ", "we "].iter().any(|s| before.starts_with(s)) || before.contains('?') {
            return None;
        }
        &first_line[..end.start()]
    } else if let Some(rest) = low.strip_prefix("from now on") {
        let rest = rest.trim_start_matches([',', ' ', ':']);
        if !["use ", "always ", "never ", "i ", "my ", "we ", "our ", "call me ", "write ", "answer ", "reply ", "prefer "]
            .iter()
            .any(|s| rest.starts_with(s))
        {
            return None;
        }
        &first_line[first_line.len() - rest.len()..]
    } else {
        [
            ("please remember that ", false),
            ("please remember: ", false),
            ("please remember:", false),
            ("please remember, ", false),
            ("remember that ", false),
            ("remember: ", false),
            ("remember:", false),
            ("remember, ", false),
            ("keep in mind that ", false),
            ("keep in mind: ", false),
            ("don't forget that ", false),
            ("do not forget that ", false),
            ("remember i ", true),
            ("remember my ", true),
            ("remember our ", true),
            ("remember we ", true),
        ]
        .into_iter()
        .find_map(|(prefix, keep_pronoun)| {
            low.strip_prefix(prefix)?;
            let skip = if keep_pronoun { "remember ".len() } else { prefix.len() };
            Some(first_line[skip..].trim())
        })?
    };
    let body = body_raw.trim_matches(['"', '“', '”']).trim();
    let body_low = body.to_ascii_lowercase();
    if body.len() < 3
        || matches!(body_low.as_str(), "that" | "this" | "it" | "that for next time" | "this for next time" | "this for later")
    {
        return None;
    }
    let (fact, more) = beyond(body);
    Some((fact.to_owned(), rest_lines.is_empty() && !more))
}
/// What to keep, and whether he goes on to ask for something. If in doubt he does: a turn too many costs little, a request nobody hears a lot.
fn beyond(body: &str) -> (&str, bool) {
    static NEXT: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)\p{L}{3,}([.;!?])\s+|,?\s+(?:and|then)\s+(?:then\s+|now\s+|please\s+)?").unwrap()
    });
    // Words a fact goes on with. A request starts with a verb.
    const FACT: [&str; 18] =
        ["i", "my", "we", "our", "he", "she", "his", "her", "they", "their", "it", "its", "the", "a", "an", "that", "this", "not"];
    for m in NEXT.captures_iter(body) {
        let all = m.get(0).unwrap();
        let next: String = body[all.end()..].chars().take_while(|c| c.is_alphabetic()).flat_map(char::to_lowercase).collect();
        if next.is_empty() || FACT.contains(&next.as_str()) {
            continue;
        }
        return (m.get(1).map_or(&body[..all.start()], |end| &body[..end.end()]), true);
    }
    (body, false)
}

#[cfg(test)]
mod beyond_a_fact {
    use super::*;
    #[test]
    fn a_request_after_the_fact_is_not_swallowed() {
        for whole in [
            "Remember: I live in Hamburg, my project is Northwind Rail, and I never book anything before 10.",
            "Remember that my doctor is Dr. Weber in Altona.",
            "Remember that I like short answers. My wife hates them.",
        ] {
            assert!(extract_remember(whole).unwrap().1, "{whole}");
        }
        assert_eq!(extract_remember("Remember that I like tea. Now sum up this page."), Some(("I like tea.".into(), false)));
        for more in
            ["Remember that the report is due Friday, and draft the intro", "Remember that I use metric units then check the forecast"]
        {
            assert!(!extract_remember(more).unwrap().1, "{more}");
        }
    }
}
