//! Chrome holds an exclusive lock. Let SQLite recover a private copy in tmpfs,
//! and keep up with new visits and deletions after the first import (MEM-05).
use super::*;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Import {
    profile: String,
    limit: Option<u32>,
    /// Also take in what comes later, until he stops it.
    #[serde(default)]
    follow: bool,
}

struct WatchState {
    watcher: RecommendedWatcher,
    dir: Option<PathBuf>,
}

static WATCH: OnceLock<Mutex<WatchState>> = OnceLock::new();
static SYNC_LOCK: Mutex<()> = Mutex::new(());

fn seconds(us: i64) -> f64 {
    (us as f64 / 1e6 - 11_644_473_600.).max(0.)
}

fn is_chrome_history_file(p: &Path) -> bool {
    matches!(p.file_name().and_then(|s| s.to_str()), Some("History" | "History-journal" | "History-wal" | "Bookmarks"))
}

pub fn spawn_watcher(ws: Arc<Workspace>) {
    let (send, rx) = mpsc::sync_channel(1);
    let Ok(w) = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if let Ok(e) = event
            && !e.kind.is_access()
            && (e.paths.is_empty() || e.paths.iter().any(|p| is_chrome_history_file(p)))
        {
            let _ = send.try_send(());
        }
    }) else {
        return;
    };
    if WATCH.set(Mutex::new(WatchState { watcher: w, dir: None })).is_err() {
        return;
    }
    std::thread::spawn(move || {
        let saved: Option<String> = ws
            .store
            .read()
            .query_row("SELECT value FROM privacy_state WHERE key='chrome_profile'", [], |r| r.get(0))
            .optional()
            .ok()
            .flatten()
            .filter(|s: &String| !s.is_empty());
        if let Some(dir) = saved
            && Path::new(&dir).is_dir()
        {
            watch_dir(Path::new(&dir));
            let _ = sync_saved(&ws);
        }
        loop {
            if rx.recv().is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(200));
            while rx.try_recv().is_ok() {}
            let _ = sync_saved(&ws);
        }
    });
}

fn watch_dir(dir: &Path) {
    let Some(w) = WATCH.get() else { return };
    let mut state = w.lock().unwrap();
    if state.dir.as_deref() == Some(dir) {
        return;
    }
    if let Some(old) = state.dir.take() {
        let _ = state.watcher.unwatch(&old);
    }
    if state.watcher.watch(dir, RecursiveMode::NonRecursive).is_ok() {
        state.dir = Some(dir.to_path_buf());
    }
}

struct ChromeSnapshot {
    visits: Vec<Visit>,
    passwords: HashSet<String>,
    has_history_db: bool,
    all_history_hashes: Option<HashSet<String>>,
    max_visit_us: i64,
}

fn read_history(dir: &Path, limit: u32, collect_all_hashes: bool, since_us: Option<i64>) -> Result<ChromeSnapshot, Fault> {
    if !dir.join("History").exists() {
        return Ok(ChromeSnapshot {
            visits: vec![],
            passwords: HashSet::new(),
            has_history_db: false,
            all_history_hashes: None,
            max_visit_us: 0,
        });
    }
    let tmp = paths::TempDir(Path::new("/dev/shm").join(paths::random()));
    paths::private_dir(&tmp.0)?;
    for name in ["History", "History-journal", "History-wal"] {
        let src = dir.join(name);
        if src.exists() {
            if !src.is_file() || src.is_symlink() {
                return Err("Choose a Chrome profile.".into());
            }
            fs::copy(src, tmp.0.join(name)).map_err(|e| e.to_string())?;
        }
    }
    let db = Connection::open(tmp.0.join("History"))?;
    if db.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))? != "ok" {
        return Err("Chrome changed the file. Try again.".into());
    }
    let annotated: bool =
        db.query_row("SELECT count(*) FROM pragma_table_info('content_annotations') WHERE name='password_state'", [], |r| r.get(0))?;
    let mut passwords = HashSet::new();
    // Tested against a clean Chrome 159 profile: schema 70 stores 1 for
    // a plain page and 2 for a password form. Unknown is not a clearance.
    // Older unversioned exports use a boolean password flag.
    let version = db.query_row("SELECT cast(value AS INTEGER) FROM meta WHERE key='version'", [], |r| r.get::<_, i64>(0)).ok();
    if version.is_some() && (version != Some(70) || !annotated) {
        return Err("Cannot verify password flags in this Chrome profile.".into());
    }
    if annotated {
        let mut stmt = db.prepare(
            "SELECT DISTINCT u.url FROM urls u LEFT JOIN visits v ON v.url=u.id LEFT JOIN content_annotations ON visit_id=v.id
                WHERE CASE WHEN ?1 THEN password_state IS NOT 1 ELSE password_state>0 END",
        )?;
        for url in stmt.query_map([version.is_some()], |r| r.get::<_, String>(0))? {
            if let Ok(key) = privacy::scrub_url(&url?) {
                passwords.insert(key);
            }
        }
    }
    let all_history_hashes = if collect_all_hashes {
        let mut set = HashSet::new();
        let mut all_q = db.prepare("SELECT url FROM urls")?;
        for u in all_q.query_map([], |r| r.get::<_, String>(0))? {
            if let Ok(clean) = privacy::scrub_url(&u?) {
                set.insert(paths::key(&clean));
            }
        }
        Some(set)
    } else {
        None
    };

    let mut max_visit_us = since_us.unwrap_or(0);
    let visits = if let Some(after) = since_us {
        let mut stmt = db.prepare(
            "SELECT url,coalesce(title,''),max(1,visit_count),last_visit_time FROM urls
             WHERE hidden=0 AND last_visit_time > ?1 ORDER BY last_visit_time DESC LIMIT ?2",
        )?;
        stmt.query_map(params![after, limit], |r| {
            let us: i64 = r.get(3)?;
            Ok((us, Visit { url: r.get(0)?, title: r.get(1)?, chrome_count: Some(r.get(2)?), at: Some(seconds(us)), ..Visit::default() }))
        })?
        .collect::<Result<Vec<_>, _>>()?
    } else {
        let mut stmt = db.prepare(
            "SELECT url,coalesce(title,''),max(1,visit_count),last_visit_time FROM urls WHERE hidden=0 ORDER BY last_visit_time DESC LIMIT ?",
        )?;
        stmt.query_map([limit], |r| {
            let us: i64 = r.get(3)?;
            Ok((us, Visit { url: r.get(0)?, title: r.get(1)?, chrome_count: Some(r.get(2)?), at: Some(seconds(us)), ..Visit::default() }))
        })?
        .collect::<Result<Vec<_>, _>>()?
    };
    let mut out = Vec::with_capacity(visits.len());
    for (us, v) in visits {
        if us > max_visit_us {
            max_visit_us = us;
        }
        out.push(v);
    }
    Ok(ChromeSnapshot { visits: out, passwords, has_history_db: true, all_history_hashes, max_visit_us })
}

fn bookmarks(node: &Value, folder: &str, out: &mut Vec<Visit>) {
    let name = node["name"].as_str().unwrap_or_default();
    if let Some(url) = node["url"].as_str() {
        let us = node["date_added"].as_str().and_then(|s| s.parse().ok()).unwrap_or_default();
        out.push(Visit {
            url: url.into(),
            title: name.into(),
            folder: folder.into(),
            at: Some(seconds(us)),
            kind: Some("bookmark".into()),
            chrome_count: Some(1),
            ..Visit::default()
        });
    } else if let Some(children) = node["children"].as_array() {
        let path = format!("{folder}/{name}");
        for item in children {
            bookmarks(item, path.trim_matches('/'), out)
        }
    }
}

fn read_bookmarks(dir: &Path) -> Result<(bool, Vec<Visit>), Fault> {
    let file = dir.join("Bookmarks");
    if !file.is_file() || file.is_symlink() {
        return Ok((false, vec![]));
    }
    let tree: Value = serde_json::from_slice(&fs::read(file).map_err(|e| e.to_string())?)?;
    let mut out = Vec::new();
    if let Some(roots) = tree["roots"].as_object() {
        for (k, node) in roots {
            bookmarks(node, k, &mut out);
        }
    }
    Ok((true, out))
}

/// The profiles of his browsers, the one used last first. Only their names: Chrome's file has his address too.
pub fn profiles(_: &Arc<Workspace>, caller: Caller, _: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can import Chrome history."));
    }
    let config = std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| paths::home().join(".config"), Into::into);
    let mut found = vec![];
    for (folder, app) in [("google-chrome", "Chrome"), ("chromium", "Chromium"), ("BraveSoftware/Brave-Browser", "Brave")] {
        let dir = config.join(folder);
        let state: Value = fs::read(dir.join("Local State")).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
        for (name, info) in state["profile"]["info_cache"].as_object().into_iter().flatten() {
            let path = dir.join(name);
            if let Ok(used) = path.join("History").metadata().and_then(|m| m.modified()) {
                found.push((used, json!({"path":path,"name":info["name"].as_str().unwrap_or(name),"app":app})));
            }
        }
    }
    found.sort_by_key(|(used, _)| std::cmp::Reverse(*used));
    Ok(found.into_iter().map(|(_, p)| p).collect())
}

pub fn import_chrome(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can import Chrome history."));
    }
    let a: Import = args(arg)?;
    let _guard = SYNC_LOCK.lock().unwrap();
    let start = Instant::now();
    let dir = Path::new(&a.profile);
    if !dir.is_dir() || dir.is_symlink() {
        return Err(Fault::missing("Chrome profile"));
    }
    let canon = dir.canonicalize().map_err(|e| e.to_string())?;
    let limit = a.limit.unwrap_or(250_000);
    let read = || read_history(&canon, limit, false, None);
    let mut snap = read().or_else(|_| read())?;
    let (_, bms) = read_bookmarks(&canon)?;
    snap.visits.extend(bms);

    let mut n = [0usize; 5];
    let mut bulk = {
        let db = ws.store.read();
        let url_tombstones: HashSet<String> =
            db.prepare("SELECT url_hash FROM history_tombstone")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        let domain_tombstones: HashSet<String> =
            db.prepare("SELECT domain_hash FROM history_domain_tombstone")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
        let fresh_empty = db.query_row("SELECT NOT EXISTS(SELECT 1 FROM history_extra)", [], |r| r.get::<_, bool>(0))?;
        BulkState { url_tombstones, domain_tombstones, fresh_empty, seen_hashes: HashSet::new() }
    };
    let mut done = 0;
    for chunk in snap.visits.chunks(25_000) {
        done += chunk.len();
        ws.change(|tx, c| {
            let rules = privacy::load_rules(tx)?;
            let mut mark_seen = tx.prepare_cached("INSERT OR REPLACE INTO history_chrome_seen(url_hash, kind) VALUES(?, ?)")?;
            for a in chunk {
                if a.has_password || (!snap.passwords.is_empty() && privacy::scrub_url(&a.url).is_ok_and(|u| snap.passwords.contains(&u))) {
                    n[2] += 1;
                    continue;
                }
                match save_inner(tx, &rules, a, Some(&mut bulk))? {
                    SaveOutcome::Recorded { url, .. } => {
                        let k = if a.kind.is_some() { "bookmark" } else { "history" };
                        mark_seen.execute(params![paths::key(&url), k])?;
                        n[usize::from(a.kind.is_some())] += 1;
                    }
                    SaveOutcome::Skipped("forgotten") => n[3] += 1,
                    SaveOutcome::Skipped(_) => n[4] += 1,
                }
            }
            tx.execute("INSERT OR REPLACE INTO privacy_state VALUES('last_chrome_import', ?)", [now().to_string()])?;
            c.add(
                "history",
                "import",
                "chrome",
                json!({"imported_history":n[0],"imported_bookmarks":n[1],"done":done,"of":snap.visits.len()}),
            );
            Ok(())
        })?;
    }
    if n[0] + n[1] >= 1000 {
        let _ = ws.change(|tx, _| {
            tx.execute("INSERT INTO search_fts(search_fts) VALUES('optimize')", [])?;
            Ok(())
        });
    }
    ws.change(|tx, _| {
        tx.execute("INSERT OR REPLACE INTO privacy_state VALUES('last_chrome_import', ?)", [now().to_string()])?;
        if let Some(p) = canon.to_str().filter(|_| a.follow) {
            tx.execute("INSERT OR REPLACE INTO privacy_state VALUES('chrome_profile', ?)", [p])?;
            tx.execute("INSERT OR REPLACE INTO privacy_state VALUES('chrome_last_visit_us', ?)", [snap.max_visit_us.to_string()])?;
        }
        Ok(())
    })?;
    if a.follow {
        watch_dir(&canon);
    }
    Ok(json!({"imported_history":n[0],"imported_bookmarks":n[1],"skipped_password":n[2],
        "skipped_tombstone":n[3],"skipped_privacy":n[4],"ms":start.elapsed().as_secs_f64()*1000.}))
}

pub fn sync_chrome_op(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can sync Chrome history."));
    }
    if arg["stop"] == true {
        let _guard = SYNC_LOCK.lock().unwrap();
        ws.change(|tx, _| Ok(tx.execute("DELETE FROM privacy_state WHERE key='chrome_profile'", [])?))?;
        if let Some(w) = WATCH.get() {
            let mut state = w.lock().unwrap();
            if let Some(dir) = state.dir.take() {
                let _ = state.watcher.unwatch(&dir);
            }
        }
        return Ok(json!({"synced":false,"reason":"stopped"}));
    }
    sync_saved(ws)
}

pub fn sync_saved(ws: &Arc<Workspace>) -> Reply {
    let _guard = SYNC_LOCK.lock().unwrap();
    let start = Instant::now();
    let (profile, last_us, seen): (Option<String>, i64, HashMap<String, String>) = {
        let db = ws.store.read();
        let profile = db
            .query_row("SELECT value FROM privacy_state WHERE key='chrome_profile'", [], |r| r.get::<_, String>(0))
            .optional()?
            .filter(|s| !s.is_empty());
        let last_us = db
            .query_row("SELECT value FROM privacy_state WHERE key='chrome_last_visit_us'", [], |r| r.get::<_, String>(0))
            .optional()?
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(0);
        let seen = db
            .prepare("SELECT url_hash, kind FROM history_chrome_seen")?
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
            .collect::<Result<HashMap<_, _>, _>>()?;
        (profile, last_us, seen)
    };
    let Some(profile) = profile else {
        return Ok(json!({"synced": false, "reason": "no_profile"}));
    };
    let dir = Path::new(&profile);
    if !dir.is_dir() || dir.is_symlink() {
        return Ok(json!({"synced": false, "reason": "missing_profile"}));
    }
    let read = || read_history(dir, 50_000, true, Some(last_us));
    let snap = read().or_else(|_| read())?;
    let (has_bm, bms) = read_bookmarks(dir)?;
    let bm_hashes: HashSet<String> = bms.iter().filter_map(|v| privacy::scrub_url(&v.url).ok().map(|u| paths::key(&u))).collect();

    // Compute URLs that came from Chrome and have since been deleted in Chrome.
    let mut deleted_hashes = Vec::new();
    for (hash, kind) in &seen {
        let present_hist = snap.all_history_hashes.as_ref().is_some_and(|s| s.contains(hash));
        let present_bm = bm_hashes.contains(hash);
        if !present_hist && !present_bm && ((kind == "history" && snap.has_history_db) || (kind == "bookmark" && has_bm)) {
            deleted_hashes.push(hash.clone());
        }
    }

    let mut new_visits = snap.visits;
    for bm in bms {
        if let Ok(clean) = privacy::scrub_url(&bm.url)
            && !seen.contains_key(&paths::key(&clean))
        {
            new_visits.push(bm);
        }
    }

    let mut n = [0usize; 5]; // hist, bm, pass, tomb, priv
    let mut deleted = 0usize;
    let mut evicted_urls = Vec::new();
    ws.change(|tx, c| {
        let rules = privacy::load_rules(tx)?;
        let mut mark_seen = tx.prepare_cached("INSERT OR REPLACE INTO history_chrome_seen(url_hash, kind) VALUES(?, ?)")?;
        for a in &new_visits {
            if a.has_password || (!snap.passwords.is_empty() && privacy::scrub_url(&a.url).is_ok_and(|u| snap.passwords.contains(&u))) {
                n[2] += 1;
                continue;
            }
            match save_inner(tx, &rules, a, None)? {
                SaveOutcome::Recorded { url, .. } => {
                    let k = if a.kind.is_some() { "bookmark" } else { "history" };
                    mark_seen.execute(params![paths::key(&url), k])?;
                    n[usize::from(a.kind.is_some())] += 1;
                }
                SaveOutcome::Skipped("forgotten") => n[3] += 1,
                SaveOutcome::Skipped(_) => n[4] += 1,
            }
        }
        for h in &deleted_hashes {
            // Chrome drops what is older than 90 days by itself. Only what is younger, or a bookmark, did he delete. A pin is his own word.
            let found: Option<(i64, String, String)> = tx
                .prepare_cached(
                    "SELECT d.doc_id, d.ref_id, d.url FROM history_extra e JOIN search_doc d USING(doc_id)
                    WHERE e.url_hash=? AND NOT e.pinned AND (d.kind='bookmark' OR d.ts>unixepoch()-80*86400)",
                )?
                .query_row([h], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                .optional()?;
            if let Some((doc, id, url)) = found {
                tx.prepare_cached("DELETE FROM history_snapshot WHERE doc_id=?")?.execute([doc])?;
                tx.prepare_cached("DELETE FROM search_fts WHERE rowid=?")?.execute([doc])?;
                tx.prepare_cached("DELETE FROM search_doc WHERE doc_id=?")?.execute([doc])?;
                tx.prepare_cached("DELETE FROM request WHERE json_extract(answer,'$.url')=?")?.execute([&url])?;
                c.add("history", "page", &id, Value::Null);
                evicted_urls.push(url);
                deleted += 1;
            }
            tx.prepare_cached("DELETE FROM history_chrome_seen WHERE url_hash=?")?.execute([h])?;
        }
        if deleted > 0 {
            tx.execute("INSERT INTO search_fts(search_fts) VALUES('optimize')", [])?;
        }
        tx.execute("INSERT OR REPLACE INTO privacy_state VALUES('last_chrome_import', ?)", [now().to_string()])?;
        tx.execute("INSERT OR REPLACE INTO privacy_state VALUES('chrome_last_visit_us', ?)", [snap.max_visit_us.to_string()])?;
        if n[0] + n[1] + deleted > 0 {
            c.add("history", "import", "chrome", json!({"imported_history":n[0],"imported_bookmarks":n[1],"deleted":deleted}));
        }
        Ok(())
    })?;
    for u in &evicted_urls {
        super::super::memory::tabs::evict(Some(u), None, None, false);
    }
    if deleted > 0 {
        super::super::memory::checkpoint(ws)?;
    }
    Ok(json!({
        "synced": true,
        "imported_history": n[0],
        "imported_bookmarks": n[1],
        "deleted": deleted,
        "skipped_password": n[2],
        "skipped_tombstone": n[3],
        "skipped_privacy": n[4],
        "ms": start.elapsed().as_secs_f64() * 1000.0
    }))
}
