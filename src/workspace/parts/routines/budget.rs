//! The ledger is the counter. Admission, warnings and the budget view use the same calculation.
use super::*;

const CONTINUE: &str = "Raise the limit with routine.budget.set or wait for the next day or week.";

fn defaults() -> Value {
    json!({"runs_day":100,"runs_week":500,"minutes_run":30.0,"minutes_day":120.0,"minutes_week":600.0,
        "tokens_day":2_000_000,"tokens_week":10_000_000,"cents_day":500.0,"cents_week":2000.0})
}

pub(super) fn validate_budget(b: &Budget) -> Result<(), Fault> {
    if b.minutes_run.is_some_and(|v| v <= 0.)
        || [b.minutes_day, b.minutes_week, b.cents_day, b.cents_week].into_iter().flatten().any(|v| v < 0.)
    {
        return Err(bad("Use a positive run time and non-negative limits."));
    }
    Ok(())
}

pub(super) fn default_minutes_run(db: &Connection) -> f64 {
    db.prepare_cached("SELECT budget_json->>'minutes_run' FROM routine_global_budget")
        .and_then(|mut q| q.query_row([], |r| r.get(0)))
        .unwrap_or(30.)
}

struct Meter {
    daily: bool,
    view: Value,
    stop: Option<String>,
    warnings: Vec<(String, String)>,
}

struct Limits {
    caps: Value,
    tz: Option<String>,
    warned: [Value; 2],
    stop: Option<String>,
}

impl Limits {
    fn global(db: &Connection) -> Result<Self, Fault> {
        let mut g = db
            .prepare_cached("SELECT budget_json,tz,warned_day,warned_week,stopped_reason FROM routine_global_budget")?
            .query_row([], |r| Ok(Self { caps: r.get(0)?, tz: r.get(1)?, warned: [r.get(2)?, r.get(3)?], stop: r.get(4)? }))?;
        let mut caps = defaults();
        caps.as_object_mut().unwrap().extend(g.caps.as_object().ok_or("Check the global limits.")?.clone());
        g.caps = caps;
        Ok(g)
    }

    fn save(&self, db: &Connection, c: &mut Changes, view: &Value) -> Result<(), Fault> {
        let now = now_secs();
        db.execute(
            "UPDATE routine_global_budget SET budget_json=?,tz=?,warned_day=?,warned_week=?,stopped_reason=?,stopped_at=?,updated=?",
            params![self.caps, self.tz, self.warned[0], self.warned[1], self.stop, self.stop.as_ref().map(|_| now), now],
        )?;
        c.add("routines", "budget", "global", view.clone());
        Ok(())
    }

    fn measure(&self, db: &Connection, id: Option<&str>, run: Option<&Run>) -> Result<Meter, Fault> {
        let now = now_secs();
        let tz = TimeZone::load(self.tz.as_deref()).map_err(bad)?;
        let (day, week, day_key, week_key) = tz.windows(now as i64);
        let mut query = db.prepare_cached(
            "SELECT count(*),total(max(0,coalesce(ended,?3)-started))/60,total(tokens_in+tokens_out),total(cost_cents)
            FROM routine_run WHERE task IS NOT NULL AND started>=?1 AND (?2 IS NULL OR routine=?2)",
        )?;
        let mut usage = json!({});
        for (window, since, key) in [("day", day, day_key), ("week", week, week_key)] {
            usage[window] = query.query_row(params![since, id, now], |row| {
                Ok(json!({
                    "key":key,"runs":row.get::<_,i64>(0)?,"minutes":row.get::<_,f64>(1)?,
                    "tokens":row.get::<_,f64>(2)? as i64,"cents":row.get::<_,f64>(3)?
                }))
            })?;
        }
        if self.caps["runs_hour"].is_number() {
            usage["hour"] = json!({"runs":query.query_row(params![now-3600.,id,now],|row|row.get::<_,i64>(0))?});
        }
        usage["run"] = json!({"tokens":run.map_or(0,|u|u.tokens_in.saturating_add(u.tokens_out))});
        let mut stop = None;
        let mut daily = false;
        let mut warnings = vec![];
        for (field, cap) in self.caps.as_object().ok_or("Check the limits.")? {
            let Some(limit) = cap.as_f64() else { continue };
            let Some((metric, window)) = field.split_once('_') else { continue };
            let Some(used) = usage[window][metric].as_f64() else { continue };
            let label = format!("{limit} {metric} per {window}");
            if used >= limit {
                daily = window == "day" && limit > 0.;
                stop = Some(if id.is_none() {
                    format!("Stopped at the global limit of {label}. {CONTINUE}")
                } else if daily {
                    format!("Daily limit reached: {label}. The limit resets at midnight.")
                } else {
                    format!("Paused at the limit of {label}. Check the budget with routine.set before enabling again.")
                });
                break;
            }
            if used >= 0.8 * limit {
                warnings.push((field.clone(), label));
            }
        }
        let view = json!({"caps":self.caps,"defaults":defaults(),"tz":tz.0.iana_name().unwrap_or("local"),"usage":usage,
            "stopped":stop.is_some(),"stopped_reason":stop,"how_to_continue":stop.as_ref().map(|_|CONTINUE)});
        Ok(Meter { view, stop, warnings, daily })
    }

    fn check(
        &mut self,
        db: &Connection,
        c: &mut Changes,
        r: &mut Routine,
        local: bool,
        run: Option<&Run>,
    ) -> Result<Option<String>, Fault> {
        let Meter { view, stop, warnings, daily } = self.measure(db, local.then_some(&r.id), run)?;
        let mut dirty = false;
        for (field, label) in warnings {
            let weekly = field.ends_with("_week");
            let key = &view["usage"][if weekly { "week" } else { "day" }]["key"];
            let warned = &mut self.warned[weekly as usize];
            if warned != key && warned[&field] != *key {
                warned[field] = key.clone();
                let scope = if local { "Routine" } else { "Global" };
                r.alert(db, c, "budget_warn", &format!("{scope} budget reached 80% of {label}."))?;
                dirty = true;
            }
        }
        if stop != self.stop {
            if let Some(msg) = &stop
                && !(local && r.paused_reason.as_deref() == Some("budget"))
            {
                r.alert(db, c, "budget_paused", msg)?;
            }
            self.stop = stop.clone();
            dirty = true;
        }
        if local {
            if dirty {
                r.budget_warned_day = Some(self.warned[0].to_string());
                r.budget_warned_week = Some(self.warned[1].to_string());
            }
            if stop.is_some() {
                if r.enabled && daily {
                    r.budget_until = r.tomorrow(now_secs() as i64)?;
                }
                r.enabled = false;
                r.paused_reason = Some("budget".into());
            }
        } else if dirty {
            self.save(db, c, &view)?
        }
        Ok(stop)
    }
}

impl Routine {
    pub(super) fn budget(&mut self, db: &Connection, c: &mut Changes, run: Option<&Run>) -> Result<Option<String>, Fault> {
        let global = Limits::global(db)?.check(db, c, self, false, run)?;
        if self.budget_json == json!({}) {
            return Ok(global);
        }
        let mut local = self.limits();
        Ok(local.check(db, c, self, true, run)?.or(global))
    }
    fn limits(&self) -> Limits {
        let warned = [&self.budget_warned_day, &self.budget_warned_week]
            .map(|s| s.as_deref().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_else(|| json!({})));
        Limits { caps: self.budget_json.clone(), tz: self.tz.clone(), warned, stop: None }
    }
    pub(super) fn budget_blocker(&self, db: &Connection) -> Result<Option<String>, Fault> {
        if let Some(reason) = Limits::global(db)?.measure(db, None, None)?.stop {
            return Ok(Some(reason));
        }
        Ok(self.limits().measure(db, Some(&self.id), None)?.stop)
    }
}

pub(super) fn get(ws: &Arc<Workspace>, _: Caller, _: Value) -> Reply {
    let db = ws.store.read();
    Ok(Limits::global(&db)?.measure(&db, None, None)?.view)
}

pub(super) fn set(ws: &Arc<Workspace>, caller: Caller, a: Value) -> Reply {
    front(caller)?;
    let fields = a.as_object().ok_or_else(|| bad("Send budget limits."))?;
    ws.change(|db, c| {
        let mut g = Limits::global(db)?;
        if a["reset"] == true {
            g.caps = defaults();
            g.tz = None;
            g.warned = [json!({}), json!({})];
        }
        for (k, v) in fields {
            match k.as_str() {
                "reset" if v.is_boolean() => (),
                "tz" => g.tz = args(v.clone())?,
                "tokens_run" | "runs_hour" => return Err(bad("Set this limit on a routine.")),
                _ => g.caps[k] = v.clone(),
            }
        }
        validate_budget(&args(g.caps.clone())?)?;
        let view = g.measure(db, None, None)?.view;
        g.stop = None;
        g.save(db, c, &view)?;
        Ok(view)
    })
}

// Follow actual task deliveries. For files the writer is unknown; overlap with
// a run is only evidence, so require two bounces for a single folder.
pub(super) fn chain(db: &Connection, r: &Routine, input: &Input) -> Result<Vec<String>, Fault> {
    let prior: Option<String> = match input {
        Input::Task(_, task, _) => db
            .query_row(
                "SELECT chain_json FROM routine_run_trace t JOIN routine_run u ON u.id=t.run WHERE u.task=?1 AND u.id=(
                SELECT data->>'run' FROM message WHERE task=?1 AND role='user' ORDER BY id DESC LIMIT 1)",
                [task],
                |row| row.get(0),
            )
            .optional()?,
        Input::File(f) => db
            .query_row(
                "SELECT chain_json FROM routine_run_trace WHERE wall_started<=?1+0.01 AND (wall_ended IS NULL OR wall_ended>=?1)
             ORDER BY wall_started DESC LIMIT 1",
                [f.mtime_ns as f64 / 1e9],
                |row| row.get(0),
            )
            .optional()?,
        _ => None,
    };
    let mut ids: Vec<String> = serde_json::from_str(prior.as_deref().unwrap_or("[]"))?;
    if let Some(first) = ids.iter().position(|id| id == &r.id)
        && (!matches!(input, Input::File(_)) || ids.len() - first > 1)
    {
        let mut names = vec![];
        for id in &ids[first..] {
            names.push(db.query_row("SELECT name FROM routine WHERE id=?", [id], |row| row.get::<_, String>(0))?);
        }
        names.push(r.name.clone());
        return Err(Fault::new("loop", format!("Stopped runaway loop: {}. Check the triggers before enabling again.", names.join(" → "))));
    }
    ids.push(r.id.clone());
    Ok(ids)
}
