//! A field has the same name on disk and on the wire except for the original JSON and diff columns.
use super::*;

macro_rules! record {
    ($name:ident, $table:literal, $kind:literal, $($(#[$attr:meta])* $field:ident:$ty:ty),+ $(,)?) => {
        #[derive(Serialize, Deserialize, Default, PartialEq)]
        #[serde(default, deny_unknown_fields)]
        pub(super) struct $name {
            pub id: String,
            $($(#[$attr])* pub $field: $ty),+
        }
        impl $name {
            pub fn row(r: &Row) -> rusqlite::Result<Self> {
                Ok(Self { id: r.get("id")?, $($field: r.get(stringify!($field))?),+ })
            }
            pub fn load(db: &Connection, id: &str) -> Result<Self, Fault> {
                let sql = concat!("SELECT * FROM ", $table, " WHERE id=?");
                Ok(db.prepare_cached(sql)?.query_row([id], Self::row)?)
            }
            pub fn save(&self, db: &Connection, c: &mut Changes) -> Result<(), Fault> {
                let sql = concat!(
                    "INSERT INTO ", $table, "(id", $(",", stringify!($field),)+
                    ") VALUES (:id", $(",:", stringify!($field),)+
                    ") ON CONFLICT(id) DO UPDATE SET id=excluded.id",
                    $(",", stringify!($field), "=excluded.", stringify!($field)),+
                );
                db.prepare_cached(sql)?.execute(params![self.id, $(self.$field),+])?;
                let rec = json!(self);
                c.add("routines", $kind, &self.id, if rec["deleted"] == true { Value::Null } else { rec });
                Ok(())
            }
        }
    }
}

record!(Routine, "routine", "routine",
    name: String, instructions: String, kind: String, schedule: Option<String>, tz: Option<String>,
    #[serde(rename="trigger")] trigger_json: Value, project: Option<String>, engine: Option<String>, model: Option<String>,
    access: String, plan_ok: bool, catch_up: bool, keep_awake: bool, delivery: String, target_task: Option<String>, own_task: Option<String>,
    #[serde(rename="budget")] budget_json: Value, enabled: bool, paused_reason: Option<String>, proposal_ask: Option<String>,
    next_due: Option<f64>, last_due: Option<f64>, last_run: Option<f64>, consecutive_failures: u32, alerted_streak: bool,
    budget_until: Option<i64>, budget_warned_day: Option<String>, budget_warned_week: Option<String>, made: f64, changed: f64, deleted: bool,
);
record!(Run, "routine_run", "run",
    routine: String, slot_key: String, reason: String, status: String, stage0_skipped: bool, coalesced_slots: i64,
    task: Option<String>, summary: String, error: Option<String>, #[serde(rename="diff")] diff_text: Option<String>,
    diff_blob: Option<String>, tokens_in: i64, tokens_out: i64, cost_cents: f64, duration_ms: i64, resumable: bool,
    #[serde(rename="checkpoint")] checkpoint_json: Value, digest_id: Option<String>, started: f64, ended: Option<f64>, reported: bool,
);

pub(super) fn rows<T>(
    db: &Connection,
    sql: &str,
    p: impl rusqlite::Params,
    read: fn(&Row) -> rusqlite::Result<T>,
) -> Result<Vec<T>, Fault> {
    Ok(db.prepare_cached(sql)?.query_map(p, read)?.collect::<rusqlite::Result<_>>()?)
}
fn times(s: &Schedule, z: &TimeZone, after: i64, n: usize) -> Value {
    Value::Array(
        s.next_n(z, after, n).into_iter().map(|t| json!({"at":t,"local":z.format_local(t),"utc":TimeZone::format_utc(t)})).collect(),
    )
}
pub(super) fn preview(_: &Arc<Workspace>, _: Caller, a: Value) -> Reply {
    let z = TimeZone::load(a["tz"].as_str()).map_err(bad)?;
    let s = Schedule::parse(required(&a, "schedule")?).map_err(bad)?;
    let now = a["now"].as_i64().unwrap_or_else(|| now_secs() as i64);
    let next = times(&s, &z, now, a["count"].as_u64().unwrap_or(3).clamp(1, 20) as usize);
    Ok(json!({"tz":z.0.iana_name().unwrap_or("local"),"schedule":s,"next":next}))
}
impl Routine {
    pub fn current(db: &Connection, id: &str) -> Result<Self, Fault> {
        let r = Self::load(db, id)?;
        if r.deleted {
            return Err(Fault::missing("routine"));
        }
        Ok(r)
    }
    pub fn trigger(&self) -> &str {
        if self.kind == "wait" { self.trigger_json["wait_kind"].as_str().unwrap_or("page") } else { &self.kind }
    }
    pub fn folder(&self) -> Option<&str> {
        if self.trigger() == "file" { self.trigger_json["folder"].as_str() } else { None }
    }
    pub fn view(&self) -> Value {
        let mut v = json!(self);
        let count = if self.trigger_json["once"] == true { 1 } else { 3 };
        v["next_three"] = match (&self.schedule, self.next_due) {
            (Some(s), Some(t)) => match (Schedule::parse(s), TimeZone::load(self.tz.as_deref())) {
                (Ok(Schedule::Interval { seconds }), Ok(z)) => Value::Array(
                    (0..count as i64)
                        .filter_map(|i| (t as i64).checked_add(i.checked_mul(seconds)?))
                        .map(|at| json!({"at":at,"local":z.format_local(at),"utc":TimeZone::format_utc(at)}))
                        .collect(),
                ),
                (Ok(s), Ok(z)) => times(&s, &z, (t as i64).saturating_sub(1), count),
                _ => json!([]),
            },
            _ => json!([]),
        };
        v
    }
    pub fn context(&self, ws: &Workspace) -> Reply {
        let Some(id) = &self.project else { return Ok(json!({})) };
        let folder: Option<String> = ws.store.read().query_row("SELECT folder FROM project WHERE id=?", [id], |r| r.get(0))?;
        let Some(folder) = folder else { return Ok(json!({})) };
        let md = ["AGENTS.md", "CLAUDE.md"]
            .map(|name| std::path::Path::new(&folder).join(name))
            .into_iter()
            .find(|p| p.is_file() && !p.is_symlink());
        Ok(json!({"project_folder":folder,"agents_md":md}))
    }
}

pub(super) fn get(ws: &Arc<Workspace>, _: Caller, a: Value) -> Reply {
    let r = Routine::current(&ws.store.read(), required(&a, "id")?)?;
    let mut v = r.view();
    v.as_object_mut().unwrap().extend(r.context(ws)?.as_object().unwrap().clone());
    Ok(v)
}
pub(super) fn list(ws: &Arc<Workspace>, _: Caller, a: Value) -> Reply {
    let all = rows(
        &ws.store.read(),
        "SELECT * FROM routine WHERE deleted=0 AND (?1 IS NULL OR project=?1)
        AND (?2 IS NULL OR enabled=?2) AND (?3 IS NULL OR kind=?3) AND (?4 IS NULL OR target_task=?4) ORDER BY made DESC",
        params![a["project"].as_str(), a["enabled"].as_bool(), a["kind"].as_str(), a["task"].as_str()],
        Routine::row,
    )?;
    Ok(Value::Array(all.iter().map(Routine::view).collect()))
}
pub(super) fn run_get(ws: &Arc<Workspace>, _: Caller, a: Value) -> Reply {
    Ok(json!(Run::load(&ws.store.read(), required(&a, "id")?)?))
}
pub(super) fn run_list(ws: &Arc<Workspace>, _: Caller, a: Value) -> Reply {
    Ok(json!(rows(
        &ws.store.read(),
        "SELECT * FROM routine_run WHERE (?1 IS NULL OR routine=?1) AND (?2 IS NULL OR status=?2)
         ORDER BY started DESC,rowid DESC LIMIT ?3",
        params![a["routine"].as_str(), a["status"].as_str(), a["limit"].as_u64().unwrap_or(50).min(500) as i64],
        Run::row
    )?))
}
