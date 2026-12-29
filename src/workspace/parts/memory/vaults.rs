//! Only the index changes. Never follow a link out of a notes folder.
use super::{super::skills::split_frontmatter, privacy};
use crate::{
    jobs::now,
    paths,
    workspace::{Caller, Fault, Reply, Workspace, args},
};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    path::Path,
    sync::{Arc, Mutex, OnceLock, mpsc},
    time::{Duration, Instant, UNIX_EPOCH},
};

static WATCH: OnceLock<Mutex<RecommendedWatcher>> = OnceLock::new();
static SCAN: Mutex<()> = Mutex::new(());

fn watch(root: &Path) -> Result<(), Fault> {
    WATCH.get().ok_or("Cannot watch files.")?.lock().unwrap().watch(root, RecursiveMode::Recursive).map_err(|e| e.to_string().into())
}
pub fn spawn_watcher(ws: Arc<Workspace>) {
    let (send, rx) = mpsc::sync_channel(1);
    let Ok(w) = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if !event.is_ok_and(|e| {
            e.kind.is_access()
                || e.paths.iter().all(|p| {
                    p.is_file() && !matches!(p.file_name().and_then(|s| s.to_str()), Some(".gitignore" | ".ignore")) && !note_file(p)
                })
        }) {
            let _ = send.try_send(());
        }
    }) else {
        return;
    };
    if WATCH.set(Mutex::new(w)).is_err() {
        return;
    }
    std::thread::spawn(move || {
        if let Ok(roots) = list(&ws, Caller::Front, Value::Null) {
            for root in roots.as_array().unwrap() {
                let _ = watch(Path::new(root["path"].as_str().unwrap()));
            }
        }
        loop {
            let _ = sync_op(&ws, Caller::Front, json!({}));
            if rx.recv().is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(150));
            let _ = rx.try_recv();
        }
    });
}

fn note_file(path: &Path) -> bool {
    matches!(path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase().as_str(), "md" | "markdown" | "txt")
}
pub(crate) fn read(path: &Path) -> Option<String> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    if path.canonicalize().ok()? != path {
        return None;
    }
    let f = fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path).ok()?;
    if !f.metadata().ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    let cap = 2 << 20;
    (f.take(cap + 1).read_to_string(&mut text).ok()? <= cap as usize).then_some(text)
}

fn note(path: &Path, raw: &str) -> Value {
    let (fm, body) = split_frontmatter(raw).unwrap_or_else(|_| (Default::default(), raw.into()));
    let mut tags = BTreeSet::new();
    for tag in fm
        .lists
        .get("tags")
        .into_iter()
        .flatten()
        .map(String::as_str)
        .chain(fm.scalars.get("tags").into_iter().flat_map(|s| s.split([',', ' '])))
    {
        if !tag.is_empty() {
            tags.insert(tag.trim().trim_start_matches('#'));
        }
    }
    for word in body.split(|c: char| c.is_whitespace() || "([,".contains(c)) {
        if let Some(tag) = word.strip_prefix('#').filter(|s| s.starts_with(char::is_alphabetic)) {
            tags.insert(tag.split(|c: char| !c.is_alphanumeric() && !"_-/".contains(c)).next().unwrap());
        }
    }
    let links: BTreeSet<_> = body
        .split("[[")
        .skip(1)
        .filter_map(|s| s.split_once("]]"))
        .filter(|(s, _)| !s.contains('\n'))
        .map(|(s, _)| s.split(['|', '#']).next().unwrap().trim())
        .filter(|s| !s.is_empty())
        .collect();
    let title = fm
        .scalars
        .get("title")
        .map(String::as_str)
        .or_else(|| body.lines().find_map(|l| l.strip_prefix("# ")))
        .or_else(|| path.file_stem()?.to_str())
        .unwrap_or("note");
    let mut meta = json!(fm.scalars);
    for (k, v) in &fm.lists {
        meta[k] = json!(v);
    }
    json!({"title":title,"tags":tags,"links":links,"frontmatter":meta,"body":body.trim()})
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sync {
    id: Option<String>,
}

pub fn sync_op(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    let _scan = SCAN.lock().unwrap();
    let a: Sync = args(arg)?;
    let start = Instant::now();
    let mut n = [0usize; 4];
    let roots = list(ws, Caller::Front, Value::Null)?;
    if a.id.is_some() && !roots.as_array().unwrap().iter().any(|v| v["id"] == a.id.as_deref().unwrap()) {
        return Err(Fault::missing("vault"));
    }
    for v in roots.as_array().unwrap() {
        let id = v["id"].as_str().unwrap();
        if a.id.as_deref().is_some_and(|i| i != id) {
            continue;
        }
        let root = Path::new(v["path"].as_str().unwrap());
        let (mut old, rules) = {
            let db = ws.store.read();
            let old = db
                .prepare("SELECT path,doc_id,content_hash FROM note_file WHERE vault_id=?")?
                .query_map([id], |r| Ok((r.get::<_, String>(0)?, (r.get::<_, i64>(1)?, r.get::<_, String>(2)?))))?
                .collect::<Result<HashMap<_, _>, _>>()?;
            (old, privacy::load_rules(&db)?)
        };
        let mut updates = vec![];
        for file in ignore::WalkBuilder::new(root).require_git(false).follow_links(false).build().flatten() {
            let path = file.path();
            if !file.file_type().is_some_and(|t| t.is_file()) || !note_file(path) {
                continue;
            }
            let Some(name) = path.to_str() else { continue };
            let Some(raw) = read(path) else { continue };
            if rules.sensitive(&raw) || rules.sensitive(name) {
                continue;
            }
            let hash = paths::key(&raw);
            if old.get(name).is_some_and(|(_, h)| h == &hash) {
                old.remove(name);
                n[2] += 1;
                continue;
            }
            let mtime = path
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or_else(now, |d| d.as_secs_f64());
            let parsed = note(path, &raw);
            updates.push((name.to_owned(), mtime, hash, parsed, raw.len() as i64));
        }
        if old.is_empty() && updates.is_empty() && v["synced"] != 0.0 {
            continue;
        }
        ws.change(|tx, c| {
            for (doc, _) in old.values() {
                tx.execute("DELETE FROM search_fts WHERE rowid=?", [doc])?;
                tx.execute("DELETE FROM search_doc WHERE doc_id=?", [doc])?;
            }
            n[3] += old.len();
            for (name, mtime, hash, p, size) in updates {
                if old.contains_key(&name) {
                    n[1] += 1;
                    n[3] -= 1
                } else {
                    n[0] += 1
                }
                let title = p["title"].as_str().unwrap();
                let body = p["body"].as_str().unwrap();
                let key = format!("n{}", &paths::key(&name)[..12]);
                tx.execute(
                    "INSERT INTO search_doc(kind,ref_id,url,title,snippet,trust,ts) VALUES('note',?,?,?,substr(?,1,300),'user_authored',?)",
                    params![key, name, title, body, mtime],
                )?;
                let doc = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO note_file VALUES(?,?,?,?,?,?,?,?,?)",
                    params![name, id, doc, mtime, size, hash, p["tags"].to_string(), p["links"].to_string(), p["frontmatter"].to_string()],
                )?;
                tx.execute(
                    "INSERT INTO search_fts(rowid,title,url,body) VALUES(?,?,?,?)",
                    params![
                        doc,
                        title,
                        Path::new(&name).strip_prefix(root).unwrap().to_string_lossy(),
                        format!("{} {} {}", body, p["tags"], p["links"])
                    ],
                )?;
            }
            tx.execute("UPDATE vault SET synced=? WHERE id=?", params![now(), id])?;
            c.add("memory", "vault", id, json!({"id":id,"indexed":n[0],"updated":n[1],"removed":n[3]}));
            Ok(())
        })?;
    }
    Ok(json!({"indexed":n[0],"updated":n[1],"unchanged":n[2],"removed":n[3],"ms":start.elapsed().as_secs_f64()*1000.}))
}

pub fn list(ws: &Arc<Workspace>, _: Caller, _: Value) -> Reply {
    let db = ws.store.read();
    let rows:String=db.query_row("SELECT json_group_array(json_object('id',id,'name',name,'path',path,'kind',kind,'made',made,
        'synced',synced,'read_only',json('true'),'notes',(SELECT count(*) FROM note_file WHERE vault_id=vault.id)) ORDER BY name COLLATE NOCASE)
        FROM vault",[],|r|r.get(0))?;
    Ok(serde_json::from_str(&rows)?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Add {
    path: String,
    name: Option<String>,
    kind: Option<String>,
}
pub fn add(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can attach notes."));
    }
    let a: Add = args(arg)?;
    let path = &a.path.strip_prefix("~/").map_or_else(|| a.path.clone().into(), |rest| paths::home().join(rest));
    if !path.is_absolute() || !path.is_dir() {
        return Err(Fault::missing("notes folder"));
    }
    let root = path.canonicalize().map_err(|e| e.to_string())?;
    let name = a.name.unwrap_or_else(|| root.file_name().unwrap_or_default().to_string_lossy().into());
    let kind = a.kind.as_deref().unwrap_or(if root.join(".obsidian").is_dir() {
        "obsidian"
    } else if root.join(".git").exists() {
        "git"
    } else {
        "folder"
    });
    if !matches!(kind, "obsidian" | "git" | "folder") {
        return Err("Choose a folder, Git repo or Obsidian vault.".into());
    }
    let path = root.to_str().ok_or("Choose a UTF-8 path.")?;
    for v in list(ws, caller, Value::Null)?.as_array().unwrap() {
        let attached = Path::new(v["path"].as_str().unwrap());
        if attached != root && (root.starts_with(attached) || attached.starts_with(&root)) {
            return Err("That folder overlaps an attached folder.".into());
        }
    }
    watch(&root)?;
    let id = format!("v{}", &paths::key(path)[..12]);
    let id = ws.change(|db, c| {
        db.execute("INSERT OR IGNORE INTO vault(id,name,path,kind,made) VALUES(?,?,?,?,unixepoch())", params![id, name, path, kind])?;
        let id: String = db.query_row("SELECT id FROM vault WHERE path=?", [path], |r| r.get(0))?;
        c.add("memory", "vault", &id, json!({"id":id,"name":name,"path":path,"kind":kind}));
        Ok(id)
    })?;
    let mut v = sync_op(ws, caller, json!({"id":id}))?;
    v["id"] = json!(id);
    v["path"] = json!(path);
    v["kind"] = json!(kind);
    v["name"] = json!(name);
    v["read_only"] = json!(true);
    Ok(v)
}

pub fn drop_vault(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can detach notes."));
    }
    let _scan = SCAN.lock().unwrap();
    let id = arg["id"].as_str().ok_or("Choose a folder.")?;
    let path: String = ws.change(|db, c| {
        let path = db.query_row("SELECT path FROM vault WHERE id=?", [id], |r| r.get(0))?;
        db.execute("DELETE FROM search_fts WHERE rowid IN(SELECT doc_id FROM note_file WHERE vault_id=?)", [id])?;
        db.execute("DELETE FROM search_doc WHERE doc_id IN(SELECT doc_id FROM note_file WHERE vault_id=?)", [id])?;
        db.execute("DELETE FROM vault WHERE id=?", [id])?;
        db.execute("INSERT INTO search_fts(search_fts) VALUES('optimize')", [])?;
        c.add("memory", "vault", id, Value::Null);
        Ok(path)
    })?;
    if let Some(w) = WATCH.get() {
        let _ = w.lock().unwrap().unwatch(Path::new(&path));
    }
    super::checkpoint(ws)?;
    Ok(json!({"deleted":id}))
}

pub fn reindex_all(tx: &rusqlite::Connection) -> Result<usize, Fault> {
    let mut stmt = tx.prepare(
        "SELECT n.doc_id, n.path, v.path, d.title, n.tags, n.links
         FROM note_file n JOIN vault v ON v.id = n.vault_id JOIN search_doc d ON d.doc_id = n.doc_id",
    )?;
    let rows: Vec<(i64, String, String, String, String, String)> =
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?.collect::<Result<_, _>>()?;
    let mut count = 0;
    for (doc, name, root, title, tags, links) in rows {
        let path = Path::new(&name);
        let body = read(path).map(|raw| note(path, &raw)["body"].as_str().unwrap_or_default().to_string()).unwrap_or_default();
        let rel = path.strip_prefix(Path::new(&root)).unwrap_or(path).to_string_lossy();
        tx.prepare_cached("INSERT INTO search_fts(rowid,title,url,body) VALUES(?,?,?,?)")?.execute(params![
            doc,
            title,
            rel,
            format!("{body} {tags} {links}")
        ])?;
        count += 1;
    }
    Ok(count)
}

pub fn note_get(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    let db = ws.store.read();
    let agent_scope = if caller == Caller::Agent {
        let scope = super::scopes::resolve(&db, arg["agent"].as_str())?;
        if !scope.notes {
            let query = arg["id"].as_str().or(arg["path"].as_str()).unwrap_or("").to_string();
            drop(db);
            super::scopes::log_query(ws, &scope.agent, "memory.note.get", &query, &[], false);
            return Err(Fault::new("forbidden", "This agent cannot read notes."));
        }
        Some(scope)
    } else {
        None
    };
    let (ref_id, name, id, hash): (String, String, String, String) = db
        .query_row(
            "SELECT ref_id,path,vault_id,content_hash FROM note_file JOIN search_doc USING(doc_id)
        WHERE ref_id=? OR path=?",
            params![arg["id"].as_str(), arg["path"].as_str()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?
        .ok_or_else(|| Fault::missing("note"))?;
    let rules = privacy::load_rules(&db)?;
    drop(db);
    let path = Path::new(&name);
    let raw = read(path).filter(|s| paths::key(s) == hash && !rules.sensitive(s)).ok_or_else(|| Fault::missing("note"))?;
    if let Some(scope) = agent_scope {
        let env = rules.model_data(&name, "user_authored", &raw).ok_or_else(|| Fault::missing("note"))?;
        super::scopes::log_query(ws, &scope.agent, "memory.note.get", &ref_id, std::slice::from_ref(&ref_id), true);
        return Ok(json!({"id":ref_id,"vault_id":id,"read_only":true,"trust":"user_authored","envelope":env}));
    }
    let mut p = note(path, &raw);
    p["path"] = json!(name);
    p["vault_id"] = json!(id);
    p["text"] = json!(raw);
    p["read_only"] = json!(true);
    p["trust"] = json!("user_authored");
    Ok(p)
}
