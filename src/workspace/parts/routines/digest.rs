//! Quiet runs are marked delivered in the same transaction as the brief.
use super::*;

const PENDING: &str = "FROM routine_run u JOIN routine r ON r.id=u.routine
    WHERE r.delivery='digest' AND u.status='done' AND u.digest_id IS NULL
    AND (?1 IS NULL OR u.routine=?1) AND (?2 IS NULL OR r.project=?2)";

pub fn handle(ws: &Arc<Workspace>, caller: Caller, a: Value) -> Reply {
    let (routine, project) = (a["routine"].as_str(), a["project"].as_str());
    match a["action"].as_str().unwrap_or("build") {
        "list" => Ok(Value::Array(rows(
            &ws.store.read(),
            "SELECT json_object('id',id,'title',title,'body',body,'run_count',run_count,'at',at)
            FROM routine_digest ORDER BY at DESC,rowid DESC LIMIT ?",
            [a["limit"].as_u64().unwrap_or(20).min(200) as i64],
            |r| r.get(0),
        )?)),
        "pending" => Ok(
            json!({"pending":ws.store.read().query_row(&format!("SELECT count(*) {PENDING}"),params![routine,project],|r|r.get::<_,i64>(0))?}),
        ),
        "build" => {
            front(caller)?;
            ws.change(|db, c| build(db, c, a["title"].as_str(), routine, project, now_secs()))
        }
        _ => Err(bad("Choose build, list or pending.")),
    }
}
fn plain(s: &str) -> String {
    s.trim().replace('<', "(").replace('>', ")").chars().filter(|c| !c.is_control() || *c == '\n' || *c == '\t').collect()
}
pub fn build(db: &Connection, c: &mut Changes, title: Option<&str>, routine: Option<&str>, project: Option<&str>, now: f64) -> Reply {
    let z = TimeZone::load(None)?;
    let id = format!("dg{}", paths::random());
    let title = title.map(plain).filter(|s| !s.is_empty()).unwrap_or_else(|| format!("Routine brief ({})", z.windows(now as i64).2));
    let mut body = format!("{title}\n\n");
    let mut items = vec![];
    let sql = format!("SELECT u.*,r.name {PENDING} ORDER BY u.ended,u.rowid LIMIT 200");
    for (mut u, name) in rows(db, &sql, params![routine, project], |r| Ok((Run::row(r)?, r.get::<_, String>("name")?)))? {
        let at = u.ended.unwrap_or(u.started);
        let name = plain(&name);
        let summary = if u.summary.trim().is_empty() { "Finished.".into() } else { plain(&u.summary) };
        let when = z.format_local(at as i64);
        let mut line = format!("- {name} ({when}): {summary}\n");
        if let Some(diff) = u.diff_text.as_deref().filter(|d| !d.is_empty()) {
            line.push_str(&format!("  Change: {}\n", plain(diff).lines().take(6).collect::<Vec<_>>().join(" | ")))
        }
        if !items.is_empty() && body.len() + line.len() > 180000 {
            break;
        }
        body.push_str(&line);
        items.push(json!({"run":u.id,"routine":u.routine,"name":name,"summary":summary,"at":at}));
        u.digest_id = Some(id.clone());
        u.save(db, c)?;
    }
    if items.is_empty() {
        return Ok(json!({"id":null,"run_count":0,"body":"Nothing new since the last brief.","items":[]}));
    }
    db.execute("INSERT INTO routine_digest VALUES(?,?,?,?,?)", params![id, title, body, items.len() as i64, now])?;
    let rec = json!({"id":id,"title":title,"body":body,"run_count":items.len(),"items":items,"at":now});
    c.add("routines", "digest", &id, rec.clone());
    Ok(rec)
}
