//! A fresh read-only turn. Never transfer a session, an approval or a CLI resume handle.
use super::super::{engines, memory::privacy::secret, tasks};
use super::*;
use jobs::digest;
use rusqlite::OptionalExtension;
use std::path::Path;

fn git(dir: &Path, args: &[&str]) -> Result<String, Fault> {
    let t = Instant::now();
    let out = paths::output(
        Command::new("git").current_dir(dir).args(["-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false"]).args(args),
        || t.elapsed() > Duration::from_secs(12),
    )
    .map_err(|_| "Install git.")?;
    if !out.status.success() || out.stdout.len() > 96000 {
        return Err("Check the project root and keep the patch below 96 KB.".into());
    }
    String::from_utf8(out.stdout).map_err(|_| "Move text files only.".into())
}
fn diff(dir: &Path) -> Reply {
    let base = git(dir, &["rev-parse", "HEAD"])?;
    if !git(dir, &["rev-parse", "--show-prefix"])?.trim().is_empty() {
        return Err("Use the root of the repository.".into());
    }
    let names = git(dir, &["diff", "--name-only", "--no-renames", "-z", "HEAD"])?;
    for path in names.split_terminator('\0') {
        let low = path.to_ascii_lowercase();
        if path.split('/').any(|p| p.starts_with('.'))
            || dir.join(path).is_symlink()
            || ["secret", "credential", "login", "cookie", "token", "password", "auth", "session"].iter().any(|k| low.contains(k))
            || !matches!(
                low.rsplit('.').next(),
                Some("rs" | "js" | "ts" | "tsx" | "py" | "css" | "html" | "txt" | "md" | "go" | "c" | "h" | "cpp" | "java" | "jsx")
            )
        {
            return Err("Set private files and non-source changes aside before handing over.".into());
        }
    }
    let mut args = vec![
        "--literal-pathspecs",
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--no-renames",
        "--full-index",
        base.trim(),
        "--",
    ];
    args.extend(names.split_terminator('\0'));
    let patch = if names.is_empty() { String::new() } else { git(dir, &args)? };
    if patch.contains("Binary files ") || patch.lines().any(|l| l.contains("mode 120000")) || secret(&patch) {
        return Err("The patch may contain a secret or a link. Set it aside first.".into());
    }
    Ok(json!({"base":base.trim(),"patch":patch}))
}
pub(super) fn stage(ws: &Arc<Workspace>, who: Caller, a: Value) -> Reply {
    front(who)?;
    static STAGE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _stage = STAGE.lock().unwrap();
    let name = field(&a, "name")?;
    let base = field(&a, "base")?;
    let folder: String =
        ws.store
            .read()
            .query_row("SELECT min(folder) FROM project WHERE name=? AND NOT archived HAVING count(*)=1", [name], |r| r.get(0))?;
    let root = Path::new(&folder);
    if git(root, &["rev-parse", "HEAD"])?.trim() != base {
        return Err("Check out the same commit there.".into());
    }
    let dir = paths::state().join(format!("handoff-{}", digest(&a)));
    let path = dir.to_str().ok_or("Choose a UTF-8 folder.")?;
    if !dir.exists() {
        git(root, &["worktree", "add", "--detach", path, base])?;
        if let Some(patch) = a["patch"].as_str().filter(|p| !p.is_empty()) {
            let temp = paths::TempDir::new()?;
            let file = temp.0.join("patch");
            paths::write_private(&file, patch.as_bytes())?;
            git(&dir, &["apply", "--index", "--whitespace=nowarn", file.to_str().ok_or("Invalid folder.")?])?;
        }
    }
    let check = diff(&dir)?;
    if check["base"] != base || check["patch"] != a["patch"] {
        return Err("The worktree changed. Check there.".into());
    }
    let p = ws.call(who, "project.put", json!({"id":format!("p{}",&digest(&a)[..32]),"name":format!("{name} · handoff"),"folder":path}))?;
    ws.change(|db, _| Ok(db.execute("INSERT OR REPLACE INTO secret_far_stage VALUES(?,?)", params![p["id"].as_str(), path])?))?;
    Ok(p["id"].clone())
}
pub(super) fn seal(db: &rusqlite::Connection, task: &str, to: &str, epoch: &str) -> Result<(), Fault> {
    if db.execute("UPDATE far_fence SET sent=?1 WHERE task=?2 AND epoch=?3 AND (sent IS NULL OR sent=?1)", params![to, task, epoch])? != 1 {
        return Err("This task already moved or the handoff was cancelled.".into());
    }
    Ok(())
}
fn freeze(ws: &Arc<Workspace>, task: &str, cancel: bool) -> Reply {
    if cancel {
        return ws.change(|db, _| {
            if db.execute("DELETE FROM far_fence WHERE task=? AND sent IS NULL", [task])? == 0 {
                return Err("No pending handoff. Check the task list.".into());
            }
            Ok(json!({}))
        });
    }
    let (waiting, epoch): (String, String) = ws.change(|db, _| {
        if db.prepare("SELECT 1 FROM message WHERE task=? AND state='queued'")?.exists([task])? {
            return Err("Wait for the queue to settle.".into());
        }
        db.execute(
            "INSERT OR IGNORE INTO far_fence(task,waiting)
            SELECT ?1,coalesce(group_concat(body->>'title'), '') FROM ask WHERE task=?1 AND state='open' AND body->>'kind' IN ('question','act')",
            [task],
        )?;
        Ok(db.query_row("SELECT waiting,epoch FROM far_fence WHERE task=?", [task], |r| Ok((r.get(0)?, r.get(1)?)))?)
    })?;
    engines::stop(ws, task)?;
    let t = Instant::now();
    while engines::running(task) {
        if t.elapsed() > Duration::from_secs(12) {
            return Err("Still stopping. Check again.".into());
        }
        thread::sleep(Duration::from_millis(10))
    }
    if ws.store.read().prepare("SELECT 1 FROM receipt WHERE task=? AND state IN ('pending','unknown')")?.exists([task])? {
        return Err("Check the outstanding receipts before moving.".into());
    }
    let history = ws.call(Caller::Front, "task.get", json!({"id":task,"limit":200}))?;
    if history["more"] == true {
        return Err("This conversation is too long to move.".into());
    }
    let mut context = String::new();
    if history["task"]["source"].as_str().is_some_and(|s| s.starts_with("far:")) {
        context.push_str(history["messages"][0]["data"]["attachments"][0]["text"].as_str().unwrap_or_default());
        context.push('\n')
    }
    for m in history["messages"].as_array().unwrap() {
        if matches!(m["role"].as_str(), Some("agent" | "user")) {
            context.push_str(&format!("{} ({}): {}\n", m["role"], m["state"], m["text"].as_str().unwrap_or_default()));
        }
    }
    context.push_str(&format!("Waiting for: {waiting}\nNo approvals carry over. Do not retry earlier actions."));
    if secret(&context) {
        return Err("The conversation may contain a secret. Start a new task instead.".into());
    }
    let mut project = Value::Null;
    if let Some(id) = history["task"]["project"].as_str() {
        let (name, path): (String, String) =
            ws.store.read().query_row("SELECT name,folder FROM project WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        project = diff(Path::new(&path))?;
        project["name"] = json!(name);
    }
    Ok(json!({"context":context,"project":project,"epoch":epoch}))
}

pub(super) fn take(ws: &Arc<Workspace>, who: Caller, a: Value) -> Reply {
    front(who)?;
    let task: String =
        ws.store.read().query_row("SELECT task FROM far_in WHERE id=? AND routine IS NULL", [field(&a, "id")?], |r| r.get(0))?;
    if let Some(to) = a["seal"].as_str() {
        return ws.change(|db, _| {
            seal(db, &task, to, field(&a, "epoch")?)?;
            Ok(json!({}))
        });
    }
    freeze(ws, &task, a["cancel"] == true)
}
pub(super) fn transfer(ws: &Arc<Workspace>, who: Caller, a: Value) -> Reply {
    front(who)?;
    let id = field(&a, "id")?;
    let back = id.starts_with('f');
    let cancel = a["cancel"] == true;
    if !cancel {
        let engine = plan(&a)?;
        if secret(field(&a, "text")?) {
            return Err("Take private values out of the instructions.".into());
        }
        if back && !ws.call(who, "engine.list", json!({}))?.as_array().unwrap().iter().any(|e| e["id"] == engine && e["enabled"] == true) {
            return Err("Connect this plan here first.".into());
        }
    }
    let (name, from) = if back {
        ws.store.read().query_row("SELECT name,view->>'from' FROM far_job WHERE id=? AND NOT view->>'scheduled'", [id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
        })?
    } else {
        if tasks::one(&ws.store.read(), id)?["source"] != "user" {
            return Err("Choose a personal task.".into());
        }
        (field(&a, "name")?.to_owned(), Some(id.into()))
    };
    let _power = (name.starts_with("bx_") && (back || a["review"].is_string())).then(|| boat::POWER.lock().unwrap());
    if _power.is_some() && boat::sleeping(ws, &name, true)? {
        return Err("Resume agents first.".into());
    }
    let snapshot =
        if back { call(&*jobs::link(ws, &name)?, "far.take", json!({"id":id,"cancel":cancel}))? } else { freeze(ws, id, cancel)? };
    if cancel {
        return Ok(json!({}));
    }
    let engine = plan(&a)?;
    let text = field(&a, "text")?;
    let context = field(&snapshot, "context")?;
    let project = &snapshot["project"];
    let key = format!("move:{id}");
    let review = digest(&json!([node(ws)?, key, name, engine, text, snapshot]));
    if snapshot.to_string().len() + text.len() > 100000 {
        return Err("Shorten the handoff to 100 KB.".into());
    }
    if a["review"].is_null() {
        return Ok(json!({"context":context,"patch":project["patch"].as_str(),"base":project["base"].as_str(),"review":review}));
    }
    if a["review"] != review || asks::paused() {
        return Err("Review the handoff again.".into());
    }
    let mut context = context.to_owned();
    if let Some(patch) = project["patch"].as_str() {
        context.push('\n');
        context.push_str(patch)
    }
    let link = jobs::link(ws, &name)?;
    if !back {
        let p = if project.is_null() {
            Value::Null
        } else {
            let mut work = project.clone();
            work["run"] = json!(id);
            call(&link, "far.stage", work)
                .map_err(|e| if e.code == "offline" { e } else { "Check the same project name and Git commit there.".into() })?
        };
        return jobs::enqueue(
            ws,
            json!({"name":name,"engine":engine,"text":text,"key":key}),
            json!({"from":id,"context":context,"project":p,"epoch":snapshot["epoch"]}),
            Value::Null,
        );
    }
    // Never apply bytes or open paths from a peer. Reproduce the reviewed
    // change from the original project in a separate local worktree.
    let p: Option<String> = ws.store.read().query_row("SELECT project FROM task WHERE id=?", [from], |r| r.get(0)).optional()?.flatten();
    let p = if let Some(local) = p {
        let (name, path): (String, String) =
            ws.store.read().query_row("SELECT name,folder FROM project WHERE id=?", [local], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let mut own = diff(Path::new(&path))?;
        if own["base"] != project["base"] || own["patch"] != project["patch"] {
            return Err("The project differs. Reconcile the files by hand before taking it back.".into());
        }
        own["name"] = json!(name);
        own["run"] = json!(id);
        stage(ws, who, own)?
    } else {
        Value::Null
    };
    let run = format!("back-{id}");
    call(&link, "far.take", json!({"id":id,"seal":review,"epoch":snapshot["epoch"]}))?;
    jobs::receive(ws, who, json!({"id":run,"engine":engine,"text":text,"transfer":{"context":context,"project":p}}))?;
    let task: String = ws.store.read().query_row("SELECT task FROM far_in WHERE id=?", [run], |r| r.get(0))?;
    Ok(json!({"task":task}))
}
