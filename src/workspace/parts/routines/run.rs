//! A run starts due (in memory). A check can leave it waiting, skip it, or start it.
//! Running -> done, failed or cut ("interrupted"). Only cut can resume, as a new run.
//! A reporter may take over a failed dispatch. Waiting and skipped are final for that slot. Keep the older wire
//! names for skips. A running report takes ownership from task notifications.
//! The cursor, observation, task message, run and alerts commit together. Never
//! infer non-delivery from a missing reply: on restart cut, don't replay.
use super::*;

pub(super) enum State<'a> {
    Waiting,
    Offline(&'a str),
    Skipped(&'a str, &'a str),
    Running,
    Done,
    Failed(&'a str),
    Cut(&'a str),
}
use State::*;

impl Routine {
    pub(super) fn alert(&self, db: &Connection, c: &mut Changes, kind: &str, why: &str) -> Result<(), Fault> {
        let (id, at, msg) = (format!("al{}", paths::random()), now_secs(), format!("{}: {why}", self.name));
        db.execute("INSERT INTO routine_alert VALUES(?,?,?,?,?)", params![id, self.id, kind, msg, at])?;
        c.add("routines", "alert", &id, json!({"id":id,"routine":self.id,"kind":kind,"message":msg,"at":at}));
        Ok(())
    }
    fn pause(&mut self, reason: &str) {
        self.budget_until = None;
        self.enabled = false;
        self.paused_reason = Some(reason.into())
    }
}
impl Run {
    pub(super) fn due(r: &Routine, reason: &str, slot: String) -> Self {
        Self {
            id: format!("run{}", paths::random()),
            routine: r.id.clone(),
            slot_key: slot,
            reason: reason.into(),
            started: now_secs(),
            checkpoint_json: json!({}),
            ..Default::default()
        }
    }
    pub(super) fn transition(&mut self, db: &Connection, c: &mut Changes, r: &mut Routine, state: State) -> Result<(), Fault> {
        let now = now_secs();
        // A first explicit report can supply usage after a fast engine completion.
        let amendment = self.status == "done" && matches!(state, Done);
        if !amendment {
            self.ended = (!matches!(state, Running)).then_some(now);
            self.duration_ms = ((now - self.started).max(0.) * 1000.) as i64;
        }
        if self.status == "failed" && matches!(state, Running) {
            r.consecutive_failures = r.consecutive_failures.saturating_sub(1);
            db.execute("UPDATE routine_run_trace SET wall_ended=NULL WHERE run=?", [&self.id])?;
        }
        self.resumable = matches!(state, Cut(_));
        self.error = match state {
            Failed(e) | Cut(e) | Offline(e) => Some(e.into()),
            _ => None,
        };
        self.status = match state {
            Running => "running",
            Done => "done",
            Cut(_) => "interrupted",
            Failed(_) => "failed",
            Waiting | Offline(_) => {
                self.stage0_skipped = true;
                self.summary = "Still waiting.".into();
                "skipped"
            }
            Skipped(code, msg) => {
                self.summary = msg.into();
                code
            }
        }
        .into();
        match state {
            Failed(why) => {
                r.consecutive_failures += 1;
                if !r.alerted_streak {
                    r.alerted_streak = true;
                    r.alert(db, c, "failure", why)?
                }
                if r.consecutive_failures == 3 {
                    r.pause("failures");
                    r.alert(db, c, "paused", "Paused after three failures.")?
                }
            }
            Done | Waiting | Skipped(..) if !amendment && (self.stage0_skipped || matches!(state, Done)) => {
                if r.alerted_streak {
                    r.alert(db, c, "recovery", "Working again.")?
                }
                r.alerted_streak = false;
                r.consecutive_failures = 0;
                if matches!(state, Done) && r.trigger() == "page" && self.diff_text.is_some() {
                    let msg = watch::change_summary(self.diff_text.as_deref().unwrap_or(""), &self.summary);
                    r.alert(db, c, "change", &msg)?;
                }
            }
            _ => (),
        }
        self.save(db, c)?;
        if self.task.is_some() && self.ended.is_some() {
            db.execute("UPDATE routine_run_trace SET wall_ended=coalesce(wall_ended,?) WHERE run=?", params![jobs::now(), self.id])?;
            r.budget(db, c, Some(self))?;
        }
        r.changed = now;
        r.save(db, c)
    }

    fn find(db: &Connection, a: &Value) -> Result<Self, Fault> {
        if let Some(id) = a["id"].as_str() {
            return Self::load(db, id);
        }
        Ok(db.query_row("SELECT * FROM routine_run WHERE task=? ORDER BY rowid DESC LIMIT 1", [required(a, "task")?], Self::row)?)
    }
}

pub(super) fn run_report(ws: &Arc<Workspace>, caller: Caller, a: Value) -> Reply {
    front(caller)?;
    let result = ws.change(|db, c| {
        let mut u = Run::find(db, &a)?;
        let mut r = Routine::load(db, &u.routine)?;
        let status = required(&a, "status")?;
        // An explicit reporter can take over a failed dispatch, not reopen a completed or superseded run.
        let amendment = u.status == "done" && status == "done" && !u.reported && u.digest_id.is_none() && u.task.is_some();
        let takeover = u.status == "failed" && !u.reported && status == "running" && u.task.is_some();
        if u.status != "running" && !amendment && !takeover {
            if u.status == status {
                return Ok(json!(u));
            }
            return Err(stale());
        }
        if db.query_row(
            "SELECT EXISTS(SELECT 1 FROM routine_run WHERE (routine=?1 OR task=?2) AND task IS NOT NULL
                AND rowid>(SELECT rowid FROM routine_run WHERE id=?3))",
            params![u.routine, u.task, u.id],
            |row| row.get::<_, bool>(0),
        )? {
            return Err(stale());
        }
        let mut v = json!(u);
        for key in ["summary", "tokens_in", "tokens_out", "cost_cents", "diff", "diff_blob", "checkpoint"] {
            if !a[key].is_null() {
                v[key] = a[key].clone()
            }
        }
        u = args(v)?;
        if u.tokens_in < 0 || u.tokens_out < 0 || u.cost_cents < 0. || !u.checkpoint_json.is_object() {
            return Err(bad("Check the cost and checkpoint."));
        }
        u.reported = true;
        let msg = a["error"].as_str().unwrap_or("The run stopped.");
        let (state, task_state) = match status {
            "running" => (Running, "working"),
            "done" => (Done, "done"),
            "failed" if a["offline"] == true => (Offline(msg), "idle"),
            "failed" => (Failed(msg), "failed"),
            "interrupted" | "cut" => (Cut(msg), "stopped"),
            _ => return Err(bad("Unknown run status.")),
        };
        if !amendment && let Some(id) = &u.task {
            tasks::now(db, c, id, task_state, if u.summary.is_empty() { status } else { &u.summary })?
        }
        u.transition(db, c, &mut r, state)?;
        Ok(json!(u))
    });
    systemd::sync_inhibit(ws);
    systemd::nudge();
    result
}

// Recheck the ledger under the writer lock. Hub events can be delayed or lost.
pub(super) fn reconcile(ws: &Arc<Workspace>, restart: bool) -> Result<(), Fault> {
    let running = rows(&ws.store.read(), "SELECT id FROM routine_run WHERE status='running'", [], |r| r.get::<_, String>(0))?;
    for id in running {
        let stop = ws.change(|db, c| {
            let mut u = Run::load(db, &id)?;
            if u.status != "running" {
                return Ok(None);
            }
            let mut r = Routine::load(db, &u.routine)?;
            let task = u.task.as_deref().map(|id| tasks::one(db, id)).transpose()?.unwrap_or_default();
            let elapsed = now_secs() - u.started;
            let max_min = r.budget_json["minutes_run"].as_f64().unwrap_or_else(|| budget::default_minutes_run(db));
            let timeout = elapsed < -60. || elapsed >= max_min * 60.;
            let line = task["line"].as_str().unwrap_or("");
            let finished = !u.reported && matches!(task["state"].as_str(), Some("done" | "failed"));
            // One that waited for him was not slow.
            let late = if task["state"] == "asking" {
                "It asked you something, and no answer came in time."
            } else {
                "Stopped at the time limit."
            };
            let state = if restart && !finished {
                Cut("The daemon restarted. Check before resuming.")
            } else if timeout && !finished {
                Failed(late)
            } else if u.reported {
                return Ok(None);
            } else {
                match task["state"].as_str() {
                    Some("done") => {
                        u.summary = line.into();
                        if let Some((text, data)) = db
                            .query_row(
                                "SELECT text,data FROM message WHERE task=? AND role='agent' ORDER BY id DESC LIMIT 1",
                                [&u.task],
                                |r| Ok((r.get::<_, String>(0)?, r.get::<_, Value>(1)?)),
                            )
                            .optional()?
                        {
                            u.summary = text.chars().take(2000).collect();
                            u.tokens_in = data["tokens"]["input"].as_i64().unwrap_or(0);
                            u.tokens_out = data["tokens"]["output"].as_i64().unwrap_or(0);
                            if let Some(cents) = data["cost_cents"].as_f64() {
                                u.cost_cents = cents;
                            }
                        }
                        Done
                    }
                    Some("stopped") => Cut(line),
                    Some("failed") => Failed(line),
                    _ => return Ok(None),
                }
            };
            if timeout
                && !finished
                && !restart
                && let Some(tid) = &u.task
            {
                tasks::now(db, c, tid, "stopped", late)?
            }
            u.transition(db, c, &mut r, state)?;
            Ok(if timeout && !finished && !restart { u.task } else { None })
        })?;
        if let Some(task) = stop {
            engines::stop(ws, &task)?
        }
    }
    systemd::sync_inhibit(ws);
    Ok(())
}

pub(super) fn run_now(ws: &Arc<Workspace>, caller: Caller, a: Value) -> Reply {
    front(caller)?;
    let _hold = ws.hold("routine.run");
    reconcile(ws, false)?;
    let r = Routine::current(&ws.store.read(), required(&a, "id")?)?;
    if r.trigger() == "mail" && a["force"] != true {
        let mut fired = vec![];
        mail::scan(ws, &r, "manual", &mut fired)?;
        return Ok(fired.into_iter().next().unwrap_or_else(|| json!({"routine":r.id,"status":"skipped","summary":"No matching mail."})));
    }
    let u = Run::due(&r, "manual", format!("manual:{}", paths::random()));
    fire(ws, &r, u, if a["force"] == true { Input::Force } else { Input::Manual })
}
pub(super) fn run_resume(ws: &Arc<Workspace>, caller: Caller, a: Value) -> Reply {
    front(caller)?;
    let _hold = ws.hold("run.resume");
    let old = Run::find(&ws.store.read(), &a)?;
    if !old.resumable || old.status != "interrupted" {
        return Err(stale());
    }
    let r = Routine::current(&ws.store.read(), &old.routine)?;
    let mut u = Run::due(&r, "resume", format!("resume:{}", old.id));
    u.checkpoint_json = old.checkpoint_json.clone();
    if !u.checkpoint_json.is_object() {
        u.checkpoint_json = json!({})
    }
    u.checkpoint_json["resumed_from"] = json!(old.id);
    u.checkpoint_json["thread"] = json!(format!("routine:{}", r.id));
    u.diff_text = old.diff_text.clone();
    fire(ws, &r, u, Input::Resume(&old))
}
