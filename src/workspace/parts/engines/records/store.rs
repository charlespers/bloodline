//! The original record_schema and record_batch migration belongs to
//! memory. Keep the on-disk format and watch scope.
use super::*;
use crate::{
    jobs::now,
    paths,
    workspace::{Caller, args},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Key {
    id: Option<String>,
    name: Option<String>,
}
fn key(arg: Value) -> Result<String> {
    let a: Key = args(arg)?;
    a.id.or(a.name).ok_or_else(|| Fault::new("arguments", "Give id or name."))
}
fn schema(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    let fields: Value = serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default();
    Ok(json!({"id":r.get::<_,String>(0)?,"name":r.get::<_,String>(1)?,"strict":r.get::<_,bool>(2)?,"fields":fields,
        "made":r.get::<_,f64>(4)?,"updated":r.get::<_,f64>(5)?}))
}
const SCHEMA: &str = "SELECT id,name,strict,fields,made,updated FROM record_schema";
fn load(db: &Connection, key: &str) -> Reply {
    db.query_row(&format!("{SCHEMA} WHERE id=?1 OR name=?1 ORDER BY id=?1 DESC"), [key], schema).optional()?.ok_or(Fault::missing("schema"))
}
pub fn resolve(ws: &Workspace, data: &mut Value) -> Result<()> {
    if let Some(key) = data["schema"].as_str() {
        let mut stored = load(&ws.store.read(), key)?;
        stored.as_object_mut().unwrap().retain(|k, _| matches!(k.as_str(), "name" | "strict" | "fields"));
        data["schema"] = stored
    }
    Ok(())
}

pub fn schema_list(ws: &Arc<Workspace>, _: Caller, _: Value) -> Reply {
    let db = ws.store.read();
    let mut q = db.prepare(&format!("{SCHEMA} ORDER BY name COLLATE NOCASE"))?;
    Ok(q.query_map([], schema)?.collect::<rusqlite::Result<Vec<_>>>()?.into())
}
pub fn schema_get(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    load(&ws.store.read(), &key(arg)?)
}
pub fn schema_put(ws: &Arc<Workspace>, caller: Caller, mut arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user can change a schema."));
    }
    let id: Option<String> = args(arg.as_object_mut().and_then(|o| o.remove("id")).unwrap_or_default())?;
    let id = id.unwrap_or_else(|| format!("sc{}", paths::random()));
    let spec = Spec::parse(&arg)?;
    if spec.json_schema {
        return Err(Fault::new("arguments", "Give a name and fields to save a schema."));
    }
    ws.change(|tx, c| {
        tx.execute(
            "INSERT INTO record_schema(id,name,strict,fields,made,updated) VALUES(?1,?2,?3,?4,?5,?5)
            ON CONFLICT(name) DO UPDATE SET strict=?3,fields=?4,updated=?5",
            params![id, spec.name, spec.strict, json!(spec.fields).to_string(), now()],
        )?;
        let out = tx.query_row(&format!("{SCHEMA} WHERE name=?"), [spec.name], schema)?;
        c.add("memory", "schema", out["id"].as_str().unwrap(), out.clone());
        Ok(out)
    })
}
pub fn schema_drop(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user can delete a schema."));
    }
    let key = key(arg)?;
    ws.change(|tx, c| {
        let spec = load(tx, &key)?;
        let id = spec["id"].as_str().unwrap();
        tx.execute("DELETE FROM record_schema WHERE id=?", [id])?;
        c.add("memory", "schema", id, Value::Null);
        Ok(json!({"deleted":id}))
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    schema: Value,
    rows: Option<Value>,
    text: Option<String>,
    task: Option<String>,
    routine: Option<String>,
    #[serde(default)]
    save: bool,
    #[serde(default)]
    source: String,
}
pub fn record_check(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    let a: Check = args(arg)?;
    if a.save && caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user can store records."));
    }
    let mut data = json!({"schema":a.schema});
    resolve(ws, &mut data)?;
    let spec = Spec::parse(&data["schema"])?;
    let rows = match (a.rows, a.text) {
        (Some(v), _) => Some(v),
        (_, Some(s)) => serde_json::from_str(&s).ok().or_else(|| {
            let body = s.split_once("```")?.1.split_once('\n')?.1.split_once("```")?.0;
            serde_json::from_str(body).ok()
        }),
        _ => return Err(Fault::new("arguments", "Give rows or text.")),
    };
    let errors = rows.as_ref().map_or_else(|| vec![error("parse", "Expected JSON.")], |v| spec.errors(v));
    if !errors.is_empty() {
        return Ok(json!({"valid":false,"accepted":false,"batch_id":null,"rows":[],"errors":errors}));
    }
    let mut batch = None;
    if a.save {
        let key = a.schema.as_str().ok_or(Fault::new("arguments", "Choose a saved schema first."))?;
        let id = format!("rb{}", paths::random());
        let rows = rows.as_ref().unwrap();
        let count = rows.as_array().unwrap().len() as i64;
        let text = rows.to_string();
        ws.change(|tx, c| {
            let current = load(tx, key)?;
            if ["name", "strict", "fields"].iter().any(|k| current[k] != data["schema"][k]) {
                return Err(Fault::new("stale", "The schema changed. Check the rows again."));
            }
            let sid = current["id"].as_str().unwrap();
            tx.execute(
                "INSERT INTO record_batch(id,schema_id,task,routine,source,rows,row_count,made) VALUES(?,?,?,?,?,?,?,?)",
                params![id, sid, a.task, a.routine, a.source, text, count, now()],
            )?;
            c.add("memory", "records", &id, json!({"id":id,"schema_id":sid,"routine":a.routine,"row_count":count}));
            Ok(())
        })?;
        batch = Some(id)
    }
    Ok(json!({"valid":true,"accepted":a.save,"batch_id":batch,"rows":rows,"errors":[]}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    schema: Option<String>,
    task: Option<String>,
    routine: Option<String>,
    limit: Option<u32>,
}
const BATCH: &str = "id,schema_id,task,routine,source,row_count,made";
fn batch(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    Ok(json!({"id":r.get::<_,String>(0)?,"schema_id":r.get::<_,String>(1)?,"task":r.get::<_,Option<String>>(2)?,
        "routine":r.get::<_,Option<String>>(3)?,"source":r.get::<_,String>(4)?,"row_count":r.get::<_,i64>(5)?,"made":r.get::<_,f64>(6)?}))
}
pub fn record_list(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    let a: List = args(arg)?;
    let db = ws.store.read();
    let spec = a.schema.map(|key| load(&db, &key)).transpose()?.unwrap_or_default();
    let mut q = db.prepare(&format!(
        "SELECT {BATCH} FROM record_batch WHERE (?1 IS NULL OR schema_id=?1)
        AND (?2 IS NULL OR task=?2) AND (?3 IS NULL OR routine=?3) ORDER BY made DESC LIMIT ?4"
    ))?;
    let rows = q.query_map(params![spec["id"].as_str(), a.task, a.routine, a.limit.unwrap_or(50).min(500)], batch)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?.into())
}
pub fn record_get(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Id {
        id: String,
    }
    let a: Id = args(arg)?;
    let db = ws.store.read();
    let (mut result, text) =
        db.query_row(&format!("SELECT {BATCH},rows FROM record_batch WHERE id=?"), [a.id], |r| Ok((batch(r)?, r.get::<_, String>(7)?)))?;
    result["rows"] = serde_json::from_str(&text)?;
    Ok(result)
}
