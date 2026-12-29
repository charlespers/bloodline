use super::*;

// Installed after both asks and routines. Like app access this belongs to
// the workspace, never to the browser or the model's conversation.
pub const TABLE: &str = "
    CREATE TABLE routine_site(id TEXT PRIMARY KEY REFERENCES ask ON DELETE CASCADE,
        routine TEXT NOT NULL REFERENCES routine ON DELETE CASCADE, origin TEXT NOT NULL, UNIQUE(routine,origin));
    CREATE TRIGGER end_site AFTER INSERT ON site_block
        BEGIN DELETE FROM routine_site WHERE origin=new.origin; END;
    CREATE TRIGGER end_routine_sites AFTER UPDATE OF deleted ON routine WHEN new.deleted
        BEGIN DELETE FROM routine_site WHERE routine=new.id; END;";

pub fn access(ws: &Arc<Workspace>, caller: Caller, _: Value) -> Reply {
    if caller != Caller::Front {
        return Err("Only you can review site access.".into());
    }
    let db = ws.store.read();
    let mut list =
        db.prepare("SELECT s.id,s.routine,s.origin,r.name FROM routine_site s JOIN routine r ON r.id=s.routine ORDER BY r.name,s.origin")?;
    let rows = list.query_map([], |r| {
        Ok(json!({"id":r.get::<_,String>(0)?,"routine":r.get::<_,String>(1)?,"origin":r.get::<_,String>(2)?,"name":r.get::<_,String>(3)?}))
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?.into())
}
pub fn revoke(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err("Only you can take back site access.".into());
    }
    let id = arg["id"].as_str().ok_or("Choose a permission.")?;
    ws.change(|tx, c| {
        tx.execute("DELETE FROM routine_site WHERE id=?", [id])?;
        c.add("asks", "site", id, Value::Null);
        Ok(json!({}))
    })
}

impl Scope {
    // Only the actual scheduled message, even in a task reused for other work.
    pub(super) fn routine_read(&self, ws: &Arc<Workspace>, key: &str, url: &url::Url) -> Result<bool> {
        let Some(routine) = self.thread.strip_prefix("routine:") else { return Ok(false) };
        let origin = url.origin().ascii_serialization();
        let row: Option<(String, String, bool)> = ws
            .store
            .read()
            .query_row(
                "SELECT r.name,r.instructions,EXISTS(SELECT 1 FROM routine_site WHERE routine=r.id AND origin=?4)
             FROM routine r JOIN routine_run u ON u.routine=r.id JOIN message m ON m.task=u.task
             WHERE r.id=?1 AND u.task=?2 AND m.id=?3 AND u.id=json_extract(m.data,'$.run')
             AND json_type(m.data,'$.source') IS NULL AND u.status='running' AND NOT r.deleted
             AND NOT EXISTS(SELECT 1 FROM site_block WHERE origin=?4)",
                params![routine, self.task, self.number, origin],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((name, instructions, allowed)) = row else { return Ok(false) };
        // Only offer lasting access to a site in the routine's own instructions.
        if !Named::site(url, &instructions) {
            return Ok(false);
        }
        if allowed {
            return Ok(true);
        }
        let mut ask = crate::ask::card(
            asks::Kind::Question,
            "Let this routine read this site?",
            "Reading only. No saved sign-in. Take it back in What agents may do.",
            "Read once",
        );
        ask.facts = vec![("Routine".into(), name), ("Site".into(), origin.clone()), ("Page".into(), url.to_string())];
        ask.choices.insert(1, Choice { key: "routine".into(), label: "Allow for this routine".into(), danger: true });
        let id = self.open(ws, key, ask)?;
        match self.wait(ws, key, &id).map(|a| a.choice).as_deref() {
            Some("yes") => Ok(true),
            Some("routine") => ws.change(|tx, c| {
                let added = tx.execute(
                    "INSERT INTO routine_site SELECT ?1,id,?3 FROM routine WHERE id=?2 AND NOT deleted
                  AND instructions=?4 AND NOT EXISTS(SELECT 1 FROM site_block WHERE origin=?3)",
                    params![id, routine, origin, instructions],
                )?;
                if added != 1 {
                    return Err("The routine or site changed.".into());
                }
                c.add("asks", "site", &id, json!({"routine":routine,"origin":origin}));
                Ok(true)
            }),
            _ => Err(self.refused("You did not allow this routine to read the site.")),
        }
    }
}
