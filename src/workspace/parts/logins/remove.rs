//! Retire the name before cancellation. Otherwise an old job can put
//! the sign-in back, or a schedule can inherit a different account.
use super::*;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static TURN: Mutex<()> = Mutex::new(());
fn path(prefix: &str, name: &str) -> PathBuf {
    paths::state().join("logins").join(format!(".{prefix}-{name}"))
}
pub(super) fn available(name: &str) -> paths::Result<()> {
    paths::safe_name(name)?;
    if ["pending", "retired"].iter().any(|p| path(p, name).try_exists().unwrap_or(true)) {
        return Err("This sign-in was removed. Use a new name.".into());
    }
    Ok(())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Forget {
    name: String,
    confirm: String,
    revision: Option<String>,
}

pub(super) fn forget(ws: &Arc<Workspace>, c: Caller, a: Value) -> Reply {
    user(c)?;
    let Forget { name, confirm, revision } = args(a)?;
    if confirm != name {
        return Err(Fault::new("arguments", "Confirm the sign-in name."));
    }
    let _turn = TURN.try_lock().map_err(|_| "Another removal is in progress.")?;
    let file = login::file(&name)?;
    let pending = path("pending", &name);
    if !pending.exists() {
        if !file.exists() {
            return Err(Fault::missing("sign-in"));
        }
        if vault::enrolled() && !vault::unlocked() {
            return Err("Unlock sign-ins first.".into());
        }
        super::check::deletion()?;
        let mut keys = ws.daemon()?.signed_in(&name).into_iter().collect::<BTreeSet<_>>();
        let _lock = login::lock()?;
        if let Some(revision) = revision
            && paths::key(&login::load(&name)?.signed) != revision
        {
            return Err(Fault::new("stale", "That sign-in changed. Check the account again."));
        }
        for n in names("threads")? {
            let path = paths::state().join("threads").join(format!("{n}.json"));
            let s: session::Saved = serde_json::from_slice(&vault::read(&path)?)?;
            if s.login.is_some_and(|l| l.name == name) && paths::key(&s.key) == n {
                keys.insert(s.key);
            }
        }
        // A crash after this point can only continue this removal.
        vault::write(&pending, serde_json::to_vec(&keys)?, !vault::enrolled())?;
    }
    finish(ws, &name)
}

pub(super) fn resume(ws: &Arc<Workspace>) -> Result<(), Fault> {
    let _turn = TURN.lock().unwrap();
    for entry in fs::read_dir(paths::state().join("logins")).map_err(|e| e.to_string())?.flatten() {
        if let Some(name) = entry.file_name().to_str().and_then(|f| f.strip_prefix(".pending-")) {
            finish(ws, name)?;
        }
    }
    Ok(())
}

fn delete(file: &Path) -> Result<(), Fault> {
    match fs::remove_file(file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string().into()),
        _ => Ok(()),
    }
}
fn finish(ws: &Arc<Workspace>, name: &str) -> Reply {
    let file = login::file(name)?;
    let pending = path("pending", name);
    let keys: BTreeSet<String> = serde_json::from_slice(&vault::read(&pending)?)?;
    let daemon = ws.daemon()?;
    crate::browser::close_windows(Some(name));
    for key in &keys {
        if let Some(id) = crate::workspace::parts::owner(key).strip_prefix("routine:") {
            match ws.call(Caller::Front, "routine.set", json!({"id":id,"enabled":false})) {
                Err(e) if e.code != "missing" => return Err(e),
                _ => {}
            }
        }
        let path = paths::state().join("threads").join(format!("{}.json", paths::key(key)));
        if path.exists() {
            let s: session::Saved = serde_json::from_slice(&vault::read(&path)?)?;
            if !s.login.is_some_and(|l| l.name == name) {
                continue;
            }
        }
        daemon.close_session(key)?;
        delete(&path)?;
    }
    let tasks = ws.change(|tx, c| {
        tx.execute("DELETE FROM login_choice WHERE name=?", [name])?;
        tx.execute("DELETE FROM login_last WHERE name=?", [name])?;
        let mut tasks = BTreeSet::<String>::new();
        for row in tx.prepare("DELETE FROM reviewed WHERE account=? RETURNING task")?.query_map([name], |r| r.get(0))? {
            tasks.insert(row?);
        }
        for key in keys.iter().map(|k| crate::workspace::parts::owner(k)) {
            if let Some(task) = key.strip_prefix("task-") {
                tasks.insert(task.into());
            }
            if let Some(r) = key.strip_prefix("routine:") {
                for row in tx
                    .prepare("SELECT task FROM routine_run WHERE routine=? AND task IS NOT NULL AND status='running'")?
                    .query_map([r], |r| r.get(0))?
                {
                    tasks.insert(row?);
                }
            }
        }
        for task in &tasks {
            for id in tx
                .prepare("UPDATE allowance SET revoked=1 WHERE task=? AND NOT revoked RETURNING id")?
                .query_map([task], |r| r.get::<_, String>(0))?
            {
                c.add("asks", "grant", &id?, Value::Null)
            }
        }
        let resource = format!("login:{name}");
        tx.execute("DELETE FROM agent_claim WHERE resource=?", [&resource])?;
        c.add("threads", "claim", &resource, Value::Null);
        Ok(tasks)
    })?;
    for task in tasks {
        super::super::engines::stop(ws, &task)?;
    }
    for id in names("jobs")? {
        if crate::jobs::Record::load(&id).is_some_and(|j| keys.contains(&j.thread)) {
            for ext in ["txt", "json"] {
                delete(&crate::jobs::dir().join(format!("{id}.{ext}")))?;
            }
        }
    }
    {
        let _lock = login::lock()?;
        let sync = || fs::File::open(file.parent().unwrap()).and_then(|d| d.sync_all()).map_err(|e| e.to_string());
        fs::File::create(path("retired", name)).map_err(|e| e.to_string())?;
        delete(&file)?;
        sync()?;
        delete(&pending)?;
        sync()?;
    }
    tell(ws, name, Value::Null)?;
    Ok(
        json!({"forgotten":name,"threads":keys,"remote":"Use the site to revoke sessions. This cannot erase other devices, backups or text already shared."}),
    )
}
