//! Plain-file sync for Git or Syncthing (MEM-21): facts, routine notes, never-record list, hashed tombstones.
use super::{learned, privacy};
use crate::workspace::{Caller, Changes, Fault, Reply, Workspace};
use crate::{jobs::now, paths};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::{fs, path::Path, sync::Arc, time::Instant};

struct Ctx<'a>(&'a Connection, &'a Path, &'a Path, f64, [usize; 3], Vec<Value>);
impl Ctx<'_> {
    fn base(&self, rel: &str) -> Result<String, Fault> {
        Ok(self.0.query_row("SELECT text FROM memory_sync_base WHERE rel_path=?", [rel], |r| r.get(0)).optional()?.unwrap_or_default())
    }
    fn save_base(&self, rel: &str, text: &str) -> Result<(), Fault> {
        self.0.execute("INSERT OR REPLACE INTO memory_sync_base VALUES(?,?,?,?)", params![rel, paths::key(text), text, self.3])?;
        Ok(())
    }
}
fn front(c: Caller) -> Result<(), Fault> {
    (c == Caller::Front).then_some(()).ok_or_else(|| Fault::new("forbidden", "Only you can manage memory sync."))
}
fn state(db: &Connection, k: &str) -> Result<Option<String>, Fault> {
    Ok(db.query_row("SELECT value FROM privacy_state WHERE key=?", [k], |r| r.get(0)).optional()?)
}
fn read(p: &Path) -> Result<String, Fault> {
    if p.is_symlink() {
        return Err("Remove links from the sync folder.".into());
    }
    fs::read_to_string(p).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(String::new()) } else { Err(e.to_string().into()) })
}
fn write(p: &Path, text: &str) -> Result<(), Fault> {
    p.parent().map(paths::private_dir).transpose()?;
    paths::write_private(p, text.as_bytes()).map_err(Into::into)
}
fn names(a: &Path, b: &Path, suf: &str) -> BTreeSet<String> {
    [(a, ""), (b, suf)]
        .into_iter()
        .flat_map(|(d, s)| fs::read_dir(d).into_iter().flatten().flatten().map(move |e| (e.file_name(), s)))
        .filter_map(|(n, s)| paths::safe_name(n.to_string_lossy().strip_suffix(s).unwrap_or(&n.to_string_lossy())).ok().map(str::to_owned))
        .collect()
}
fn merge_set(l: &BTreeSet<String>, r: &BTreeSet<String>, b: &BTreeSet<String>) -> BTreeSet<String> {
    l.union(r).filter(|x| (l.contains(*x) && r.contains(*x)) || !b.contains(&paths::key(x))).cloned().collect()
}
pub fn status_op(ws: &Arc<Workspace>, caller: Caller, _: Value) -> Reply {
    front(caller)?;
    let db = ws.store.read();
    let path = state(&db, "sync_folder")?.filter(|s| !s.is_empty());
    let last_sync = state(&db, "last_folder_sync")?.and_then(|s| s.parse::<f64>().ok());
    let conflicts: Value = state(&db, "sync_conflicts")?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_else(|| json!([]));
    Ok(json!({"enabled": path.is_some(), "path": path, "last_sync": last_sync, "conflicts": conflicts}))
}
pub fn set_op(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    front(caller)?;
    let raw = arg["path"].as_str().ok_or("Give a sync folder path.")?.trim();
    let dir = &raw.strip_prefix("~/").map_or_else(|| raw.into(), |rest| paths::home().join(rest));
    let resolved = if raw.is_empty() {
        String::new()
    } else if !dir.is_absolute() || dir.is_symlink() || !dir.is_dir() {
        return Err(Fault::missing("sync folder"));
    } else {
        dir.canonicalize().map_err(|e| e.to_string())?.to_str().ok_or("Choose a UTF-8 path.")?.into()
    };
    ws.change(|tx, c| {
        tx.execute("INSERT OR REPLACE INTO privacy_state VALUES('sync_folder', ?)", [&resolved])?;
        let out = json!({"enabled": !resolved.is_empty(), "path": (!resolved.is_empty()).then_some(&resolved)});
        c.add("memory", "sync", "sync", out.clone());
        Ok(out)
    })
}

fn sync_tombs(ctx: &mut Ctx, c: &mut Changes) -> Result<BTreeSet<String>, Fault> {
    let mut tombs: BTreeMap<(char, String), f64> = read(&ctx.2.join("tombstones.txt"))?
        .lines()
        .filter_map(|l| {
            let mut p = l.split_whitespace();
            let (ch, h, at) = (p.next()?.chars().next()?, p.next()?, p.next()?.parse::<f64>().ok()?);
            (matches!(ch, 'u' | 'd' | 'f') && h.len() == 32 && h.bytes().all(|b| b.is_ascii_hexdigit())).then_some(((ch, h.into()), at))
        })
        .collect();
    for (ch, tbl, col) in [
        ('u', "history_tombstone", "url_hash"),
        ('d', "history_domain_tombstone", "domain_hash"),
        ('f', "memory_fact_tombstone", "id_hash"),
    ] {
        for r in ctx
            .0
            .prepare(&format!("SELECT {col},deleted_at FROM {tbl}"))?
            .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?)))?
        {
            let (h, at) = r?;
            tombs.entry((ch, h)).and_modify(|e| *e = e.max(at)).or_insert(at);
        }
    }
    let mut ft = BTreeSet::new();
    for ((ch, h), at) in &tombs {
        let (tbl, col) = match ch {
            'u' => ("history_tombstone", "url_hash"),
            'd' => ("history_domain_tombstone", "domain_hash"),
            _ => ("memory_fact_tombstone", ""),
        };
        ctx.0.execute(&format!("INSERT OR REPLACE INTO {tbl} VALUES(?,?)"), params![h, at])?;
        if col.is_empty() {
            ft.insert(h.clone());
        } else {
            let q = format!("SELECT d.doc_id,d.ref_id FROM history_extra h JOIN search_doc d USING(doc_id) WHERE h.{col}=?");
            for (doc, id) in
                ctx.0.prepare(&q)?.query_map([h], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?.collect::<Result<Vec<_>, _>>()?
            {
                ctx.0.execute_batch(&format!("DELETE FROM search_fts WHERE rowid={doc}; DELETE FROM search_doc WHERE doc_id={doc};"))?;
                c.add("history", "page", &id, Value::Null);
                ctx.4[2] += 1;
            }
        }
    }
    if !ft.is_empty() {
        let gone = learned::purge_facts_matching(ctx.0, c, |f| ft.contains(&paths::key(&f.id)))?;
        learned::rewrite(ctx.0, &gone)?;
        ctx.4[2] += gone.len();
    }
    write(&ctx.2.join("tombstones.txt"), &tombs.iter().map(|((ch, h), at)| format!("{ch} {h} {at:.3}\n")).collect::<String>())?;
    Ok(ft)
}

fn sync_privacy(ctx: &mut Ctx) -> Result<(), Fault> {
    let (mut lr, rr, br): (privacy::Rules, privacy::Rules, privacy::Rules) = (
        privacy::load_rules(ctx.0)?,
        toml::from_str(&read(&ctx.2.join("privacy.toml"))?).unwrap_or_default(),
        serde_json::from_str(&ctx.base("privacy.toml")?).unwrap_or_default(),
    );
    let (blocked, allow) =
        (merge_set(&lr.blocked, &rr.blocked, &br.blocked), merge_set(&lr.snapshot_allow, &rr.snapshot_allow, &br.snapshot_allow));
    let mode = if rr.snapshot_mode.is_empty() || rr.snapshot_mode == lr.snapshot_mode || rr.snapshot_mode == br.snapshot_mode {
        lr.snapshot_mode
    } else if lr.snapshot_mode == br.snapshot_mode || (br.snapshot_mode.is_empty() && lr.snapshot_mode == "all_safe") {
        rr.snapshot_mode
    } else {
        ctx.5.push(json!({"file":"privacy.toml","kind":"privacy","local":lr.snapshot_mode,"remote":rr.snapshot_mode}));
        lr.snapshot_mode
    };
    for (k, set) in [("block", &blocked), ("snapshot_allow", &allow)] {
        ctx.0.execute("DELETE FROM privacy_rule WHERE kind=?", [k])?;
        for d in set {
            ctx.0.execute("INSERT INTO privacy_rule VALUES(?,?,unixepoch())", [k, d])?;
        }
    }
    ctx.0.execute("INSERT OR REPLACE INTO privacy_state VALUES('snapshot_mode',?)", [&mode])?;
    (lr.blocked, lr.snapshot_allow, lr.snapshot_mode) = (blocked.clone(), allow.clone(), mode);
    write(&ctx.1.join("privacy.toml"), &toml::to_string(&lr).map_err(|e| e.to_string())?)?;
    lr.paused = false;
    write(&ctx.2.join("privacy.toml"), &toml::to_string(&lr).map_err(|e| e.to_string())?)?;
    (lr.blocked, lr.snapshot_allow) = (blocked.iter().map(|s| paths::key(s)).collect(), allow.iter().map(|s| paths::key(s)).collect());
    ctx.save_base("privacy.toml", &serde_json::to_string(&lr)?)
}

fn sync_facts(ctx: &mut Ctx, proj: Option<String>, ft: &BTreeSet<String>) -> Result<(), Fault> {
    let rel = proj.as_ref().map_or_else(|| "facts/global.md".into(), |p| format!("facts/projects/{p}.md"));
    let (lp, rp) = (proj.as_ref().map_or_else(|| ctx.1.join("memory/global.md"), |p| learned::project_memory_file(p)), ctx.2.join(&rel));
    let lm: BTreeMap<_, _> = learned::parse_facts(&read(&lp)?, &lp, proj.clone()).into_iter().map(|f| (f.id.clone(), f)).collect();
    let rm: BTreeMap<_, _> = learned::parse_facts(&read(&rp)?, &rp, proj).into_iter().map(|f| (f.id.clone(), f)).collect();
    let bm: BTreeMap<String, String> = serde_json::from_str(&ctx.base(&rel)?).unwrap_or_default();
    let sig = |f: &learned::Fact| paths::key(&format!("{}\0{}\0{}", f.title, f.body, f.site.as_deref().unwrap_or("")));
    let mut merged = BTreeMap::new();
    for id in lm.keys().chain(rm.keys()).cloned().collect::<BTreeSet<_>>().into_iter().filter(|id| !ft.contains(&paths::key(id))) {
        let (l, r, b) = (lm.get(&id), rm.get(&id), bm.get(&paths::key(&id)).map(String::as_str));
        let (ls, rs) = (l.map(sig), r.map(sig));
        if ls == rs || rs.as_deref() == b || ls.as_deref() == b {
            let side = usize::from(ls != rs && rs.as_deref() != b);
            if let Some(f) = [l, r][side] {
                ctx.4[side] += usize::from(ls != rs);
                merged.insert(id, f.clone());
            } else {
                ctx.4[2] += 1;
            }
        } else if let (Some(lf), Some(rf)) = (l, r) {
            ctx.5.push(json!({"file":rel,"kind":"fact","id":id,"local":lf.body,"remote":rf.body}));
            let mut alt = rf.clone();
            alt.id = format!("{id}-r{}", &paths::key(&rf.body)[..6]);
            merged.extend([(id, lf.clone()), (alt.id.clone(), alt)]);
        } else if let Some(f) = l.or(r) {
            ctx.4[usize::from(l.is_none())] += 1;
            merged.insert(id, f.clone());
        }
    }
    let text = learned::render_facts(&merged.values().collect::<Vec<_>>());
    for p in [&lp, &rp].into_iter().filter(|p| !merged.is_empty() || p.exists()) {
        write(p, &text)?;
    }
    let bs: BTreeMap<_, _> = merged.iter().map(|(id, f)| (paths::key(id), sig(f))).collect();
    ctx.save_base(&rel, &serde_json::to_string(&bs)?)
}

/// With what the other computer has put there while this one slept. Only when he has chosen a folder.
pub fn at_start(ws: &Arc<Workspace>) {
    if state(&ws.store.read(), "sync_folder").is_ok_and(|p| p.is_some_and(|p| !p.is_empty())) {
        let ws = ws.clone();
        std::thread::spawn(move || sync_op(&ws, Caller::Front, Value::Null));
    }
}
pub fn sync_op(ws: &Arc<Workspace>, caller: Caller, _: Value) -> Reply {
    front(caller)?;
    let start = Instant::now();
    learned::sync_from_disk(ws)?;
    let path = state(&ws.store.read(), "sync_folder")?.filter(|s| !s.is_empty()).ok_or("Set a sync folder first.")?;
    let root = Path::new(&path);
    if !root.is_dir() || root.is_symlink() {
        return Err(Fault::missing("sync folder"));
    }
    let (ts, cfg) = (now(), privacy::config_dir());
    let mut conflicts: Vec<Value> = ["", "facts", "facts/projects", "routines"]
        .into_iter()
        .flat_map(|s| fs::read_dir(root.join(s)).into_iter().flatten().flatten())
        .filter(|e| e.file_name().to_string_lossy().contains("sync-conflict"))
        .map(|e| json!({"file": e.path(), "kind": "syncthing"}))
        .collect();
    let scopes: Vec<Option<String>> =
        std::iter::once(None).chain(names(&cfg.join("projects"), &root.join("facts/projects"), ".md").into_iter().map(Some)).collect();
    let rids = names(&cfg.join("routines"), &root.join("routines"), ".md");
    let (n, conflicts) = ws.change(|tx, c| {
        let mut ctx = Ctx(tx, &cfg, root, ts, [0; 3], std::mem::take(&mut conflicts));
        let ft = sync_tombs(&mut ctx, c)?;
        sync_privacy(&mut ctx)?;
        for proj in scopes {
            sync_facts(&mut ctx, proj, &ft)?;
        }
        for rid in rids {
            let (rel, lp, rp) =
                (format!("routines/{rid}.md"), cfg.join("routines").join(&rid).join("MEMORY.md"), root.join(format!("routines/{rid}.md")));
            let (lt, rt, bh) = (read(&lp)?, read(&rp)?, ctx.base(&rel)?);
            let out = if lt == rt || paths::key(&rt) == bh || (bh.is_empty() && rt.is_empty()) {
                ctx.4[0] += usize::from(lt != rt);
                lt
            } else if paths::key(&lt) == bh || (bh.is_empty() && lt.is_empty()) {
                ctx.4[1] += 1;
                rt
            } else {
                ctx.5.push(json!({"file":rel,"kind":"routine","id":rid,"local":lt,"remote":rt}));
                format!("<<<<<<< local\n{lt}\n=======\n{rt}\n>>>>>>> remote\n")
            };
            for p in [&lp, &rp].into_iter().filter(|_| !out.is_empty()) {
                write(p, &out)?;
            }
            ctx.save_base(&rel, &paths::key(&out))?;
        }
        let _ = (ctx.4[2] > 0).then(|| tx.execute("INSERT INTO search_fts(search_fts) VALUES('optimize')", [])).transpose()?;
        tx.execute(
            "INSERT OR REPLACE INTO privacy_state VALUES('last_folder_sync',?1),('sync_conflicts',?2)",
            params![ts.to_string(), json!(ctx.5).to_string()],
        )?;
        c.add("memory", "sync", "sync", json!({"synced":true,"conflicts":ctx.5.len()}));
        Ok((ctx.4, ctx.5))
    })?;
    learned::sync_from_disk(ws)?;
    let _ = (n[2] > 0).then(|| super::checkpoint(ws)).transpose()?;
    Ok(
        json!({"synced":true,"path":root,"exported":n[0],"imported":n[1],"forgotten":n[2],"conflicts":conflicts,"ms":start.elapsed().as_secs_f64()*1000.}),
    )
}
