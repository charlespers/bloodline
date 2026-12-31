//! Work that starts by itself: at a time, or when something changed.
//! Routines create tasks via `parts/tasks.rs`; the engines part runs them.
mod budget;
mod config;
mod digest;
mod dryrun;
mod files;
mod fire;
mod mail;
mod memory;
mod offer;
mod records;
mod run;
mod schedule;
mod systemd;
#[cfg(test)]
mod tests;
mod tz;
mod waits;
mod watch;

use super::{asks, blobs, engines, tasks};
use crate::jobs;
use crate::paths;
use crate::workspace::{Caller, Changes, Fault, Module, Op, Reply, Workspace, args};
use config::*;
pub(crate) use config::{WatchProposal, propose_watch, watch_from_user};
use fire::*;
use records::*;
use run::*;
use rusqlite::{Connection, OptionalExtension, Row, params};
pub(super) use schedule::Schedule;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::{env, fs, thread};
pub(super) use systemd::nudge;
use systemd::sync_timer;
pub(super) use tz::TimeZone;
use watch::check;

pub const MODULE: Module = Module {
    name: "routines",
    migrations: &[
        include_str!("schema.sql"),
        "
        ALTER TABLE routine_run ADD COLUMN reported INTEGER NOT NULL DEFAULT 0;
        CREATE INDEX routine_running ON routine_run(routine) WHERE status='running';
        CREATE INDEX routine_file ON routine(kind,enabled,deleted);
        CREATE INDEX routine_ask ON routine(proposal_ask) WHERE proposal_ask IS NOT NULL;
        CREATE TABLE routine_end(seq INTEGER PRIMARY KEY AUTOINCREMENT, routine TEXT UNIQUE, task TEXT, detail TEXT);
        CREATE TRIGGER routine_finished AFTER UPDATE OF state ON task
        WHEN NEW.state IN ('done','failed','stopped') AND NEW.state!=OLD.state
        BEGIN
            INSERT OR REPLACE INTO routine_end(routine,task,detail)
            SELECT id, NEW.id, json_object('title',NEW.title,'line',NEW.line,'state',NEW.state)
            FROM routine WHERE enabled AND NOT deleted AND (kind='task' OR (kind='wait' AND trigger_json->>'wait_kind'='task'))
            AND NEW.source!='routine:'||id AND target_task IS NOT NEW.id
            AND (trigger_json->>'project' IS NULL OR trigger_json->>'project'=NEW.project)
            AND coalesce(trigger_json->>'watch_task',trigger_json->>'task',
                CASE WHEN NEW.source NOT LIKE 'routine:%' THEN NEW.id END)=NEW.id
            AND CASE WHEN json_array_length(trigger_json,'$.states')>0
                THEN NEW.state IN (SELECT value FROM json_each(trigger_json,'$.states')) ELSE NEW.state='done' END;
        END;
    ",
        "
        CREATE TABLE routine_global_budget (
            id INTEGER PRIMARY KEY CHECK (id=1),
            budget_json TEXT NOT NULL DEFAULT '{}',
            tz TEXT,
            warned_day TEXT NOT NULL DEFAULT '{}',
            warned_week TEXT NOT NULL DEFAULT '{}',
            stopped_reason TEXT,
            stopped_at REAL,
            updated REAL NOT NULL DEFAULT 0
        );
        INSERT OR IGNORE INTO routine_global_budget(id) VALUES(1);
        CREATE TABLE routine_run_trace (
            run TEXT PRIMARY KEY REFERENCES routine_run ON DELETE CASCADE,
            chain_json TEXT NOT NULL DEFAULT '[]',
            wall_started REAL NOT NULL DEFAULT 0,
            wall_ended REAL
        );
        CREATE INDEX routine_run_trace_wall ON routine_run_trace(wall_started, wall_ended);
        CREATE TABLE routine_mail_seen (
            routine TEXT NOT NULL REFERENCES routine ON DELETE CASCADE,
            msg_key TEXT NOT NULL,
            status TEXT NOT NULL,
            seen_at REAL NOT NULL,
            PRIMARY KEY (routine, msg_key)
        );
        ALTER TABLE routine ADD COLUMN keep_awake INTEGER NOT NULL DEFAULT 1;
    ",
        "CREATE INDEX routine_usage ON routine_run(started) WHERE task IS NOT NULL;",
        "ALTER TABLE routine ADD COLUMN budget_until INTEGER;
         CREATE INDEX routine_reset ON routine(budget_until) WHERE budget_until IS NOT NULL;",
        "ALTER TABLE routine_watch_state ADD COLUMN recent_json TEXT NOT NULL DEFAULT '{}';",
        super::engines::ROUTINE_SITES,
    ],
    ops: &[
        ("task.local", Op::Read(local)),
        ("routine.list", Op::Read(list)),
        ("routine.get", Op::Read(get)),
        ("routine.put", Op::Slow(|ws, who, a| keyed(ws, who, a, "put", put))),
        ("routine.propose", Op::Slow(|ws, who, a| keyed(ws, who, a, "propose", propose))),
        ("routine.set", Op::Slow(|ws, who, a| keyed(ws, who, a, "set", set))),
        ("routine.run", Op::Slow(run_now)),
        ("routine.try", Op::Slow(dryrun::run)),
        ("routine.preview", Op::Read(preview)),
        ("routine.tick", Op::Slow(tick)),
        ("routine.alerts", Op::Read(alerts_list)),
        ("routine.budget", Op::Read(budget::get)),
        ("routine.budget.set", Op::Write(budget::set)),
        ("routine.digest", Op::Write(digest::handle)),
        ("routine.memory.get", Op::Read(memory::get)),
        ("routine.memory.put", Op::Write(memory::put)),
        ("routine.memory.rollback", Op::Write(memory::rollback)),
        ("routine.wait", Op::Slow(|ws, who, a| keyed(ws, who, a, "wait_put", wait_put))),
        ("routine.waits", Op::Read(wait_list)),
        ("routine.unwait", Op::Slow(|ws, who, a| keyed(ws, who, a, "wait_cancel", wait_cancel))),
        ("run.list", Op::Read(run_list)),
        ("run.get", Op::Read(run_get)),
        ("run.report", Op::Write(run_report)),
        ("run.resume", Op::Slow(run_resume)),
    ],
    start,
};

/// Current epoch seconds. Respects `$BLOODLINE_HOME/fake_clock` when `BLOODLINE_HOME` is set for tests.
pub(crate) fn now_secs() -> f64 {
    if env::var_os("BLOODLINE_HOME").is_some()
        && let Ok(text) = fs::read_to_string(paths::state().join("fake_clock"))
        && let Ok(t) = text.trim().parse::<f64>()
    {
        return t;
    }
    jobs::now()
}

pub(crate) fn is_consumer_plan_engine(engine: Option<&str>) -> bool {
    match engine.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("none" | "local" | "ollama" | "lmstudio" | "api" | "openai-api" | "anthropic-api" | "openrouter" | "mock") => false,
        // Consumer plan CLIs (`claude`, `codex`, `agy`, `copilot`, `grok`) and unset default engine require `plan_ok`.
        _ => true,
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Budget {
    pub runs_day: Option<u32>,
    pub runs_week: Option<u32>,
    pub runs_hour: Option<u32>,
    pub minutes_run: Option<f64>,
    pub minutes_day: Option<f64>,
    pub minutes_week: Option<f64>,
    pub tokens_run: Option<u64>,
    pub tokens_day: Option<u64>,
    pub tokens_week: Option<u64>,
    pub cents_day: Option<f64>,
    pub cents_week: Option<f64>,
}

impl Budget {
    fn raises(&self, other: &Self) -> bool {
        fn up<T: PartialOrd>(a: Option<T>, b: Option<T>) -> bool {
            a.is_some_and(|x| b.is_none_or(|y| y > x))
        }
        up(self.runs_day, other.runs_day)
            || up(self.runs_week, other.runs_week)
            || up(self.runs_hour, other.runs_hour)
            || up(self.cents_day, other.cents_day)
            || up(self.cents_week, other.cents_week)
            || up(self.tokens_run, other.tokens_run)
            || up(self.tokens_day, other.tokens_day)
            || up(self.tokens_week, other.tokens_week)
            || up(self.minutes_run, other.minutes_run)
            || up(self.minutes_day, other.minutes_day)
            || up(self.minutes_week, other.minutes_week)
    }
}
fn alerts_list(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    Ok(Value::Array(rows(
        &ws.store.read(),
        "SELECT json_object('id',id,'routine',routine,'kind',kind,'message',message,'at',at)
        FROM routine_alert WHERE (?1 IS NULL OR routine=?1) ORDER BY at DESC,rowid DESC LIMIT ?2",
        params![arg["routine"].as_str(), arg["limit"].as_u64().unwrap_or(50).min(500) as i64],
        |r| r.get(0),
    )?))
}

fn bad(why: impl Into<String>) -> Fault {
    Fault::new("arguments", why)
}
fn required<'a>(a: &'a Value, k: &str) -> Result<&'a str, Fault> {
    a[k].as_str().ok_or_else(|| bad(format!("Provide {k}.")))
}
fn forbidden() -> Fault {
    Fault::new("forbidden", "Only you can allow this.")
}
fn front(caller: Caller) -> Result<(), Fault> {
    if caller == Caller::Agent { Err(forbidden()) } else { Ok(()) }
}
fn stale() -> Fault {
    Fault::new("conflict", "This changed. Check it again.")
}

/// Unlike a manual run, an external trigger must not start a disabled or replaced routine.
pub(super) fn webhook(ws: &Arc<Workspace>, id: &str, slot: &str, allowed: impl FnOnce(&Connection) -> Result<bool, Fault>) -> Reply {
    let _hold = ws.hold("webhook");
    let r = Routine::current(&ws.store.read(), id)?;
    if !r.enabled || r.proposal_ask.is_some() || !allowed(&ws.store.read())? {
        return Err(forbidden());
    }
    fire(ws, &r, Run::due(&r, "webhook", slot.into()), Input::Manual)
}

fn start(ws: &Arc<Workspace>) {
    if let Err(e) = reconcile(ws, true) {
        eprintln!("Routine restart: {}", e.message)
    }
    if let Ok((a, b)) = UnixStream::pair() {
        let line = crate::workspace::hub::Line::new(a);
        ws.hub.watch(&line, vec!["tasks".into(), "asks".into()]);
        // Hub is only a bell. The trigger and ask answer survive restart or a lost connection.
        thread::spawn(move || {
            let _line = line;
            for msg in BufReader::new(b).lines().map_while(Result::ok) {
                let Ok(v) = serde_json::from_str::<Value>(&msg) else { continue };
                if v["kind"] == "ask" && v["now"].is_null() || matches!(v["now"]["state"].as_str(), Some("done" | "failed" | "stopped")) {
                    systemd::nudge()
                }
            }
        });
    }
    let ws = ws.clone();
    thread::spawn(move || {
        let ids = rows(&ws.store.read(), "SELECT id FROM routine WHERE enabled=1 AND deleted=0", [], |r| r.get(0));
        if let Ok(ids) = ids {
            keep_routine_threads_fresh(&ids)
        }
        systemd::supervise(&ws)
    });
}
fn pending(ws: &Arc<Workspace>) -> Result<(), Fault> {
    let answered = rows(
        &ws.store.read(),
        "SELECT proposal_ask FROM routine JOIN ask ON ask.id=proposal_ask
        WHERE proposal_ask IS NOT NULL AND ask.state!='open' AND deleted=0",
        [],
        |r| r.get::<_, String>(0),
    )?;
    for id in answered {
        on_ask_closed(ws, &id)?
    }
    if asks::paused() {
        return Ok(());
    }
    let ends = rows(
        &ws.store.read(),
        "SELECT r.*,e.seq,e.task,e.detail FROM routine_end e JOIN routine r ON e.routine=r.id
        WHERE r.enabled AND NOT r.deleted ORDER BY e.seq",
        [],
        |row| Ok((Routine::row(row)?, row.get::<_, i64>("seq")?, row.get::<_, String>("task")?, row.get::<_, Value>("detail")?)),
    )?;
    for (r, seq, id, detail) in ends {
        fire(ws, &r, Run::due(&r, "task", format!("task:{seq}")), Input::Task(seq, &id, &detail))?;
    }
    Ok(())
}

fn tick(ws: &Arc<Workspace>, caller: Caller, a: Value) -> Reply {
    front(caller)?;
    if asks::paused() {
        return Err(Fault::new("paused", "Agents are paused."));
    }
    let _hold = ws.hold("routine.tick");
    // Before the routines, where one that can't be read would end this here.
    if a["id"].is_null() {
        super::show::tick(ws)?;
    }
    super::eye::due(ws);
    let reason = a["reason"].as_str().unwrap_or("timer");
    let now = now_secs();
    reconcile(ws, false)?;
    reset_daily(ws, now as i64)?;
    let due = rows(
        &ws.store.read(),
        "SELECT * FROM routine WHERE deleted=0 AND enabled=1 AND next_due<=?1 AND (?2 IS NULL OR id=?2)
        UNION ALL SELECT * FROM routine WHERE deleted=0 AND enabled=1 AND kind IN ('file','mail','wait')
        AND (kind='file' OR (kind='wait' AND trigger_json->>'wait_kind'='file') OR
            ((kind='mail' OR trigger_json->>'wait_kind'='mail') AND (trigger_json->>'maildir' IS NOT NULL OR ?2 IS NOT NULL))) AND (next_due IS NULL OR next_due>?1)
        AND (?2 IS NULL OR id=?2) ORDER BY next_due",
        params![now, a["id"].as_str()],
        Routine::row,
    )?;
    let mut fired = vec![];
    let mut skipped = vec![];
    // Batch all due PR waits on the same repository into a single `gh` request.
    let pr_batch = waits::prefetch_prs(&due);
    // Routines on the same calendar share one catch-up calculation and cutoff.
    let mut slots = std::collections::HashMap::new();
    for r in &due {
        if let Some(folder) = r.folder() {
            files::scan(ws, r, folder, reason, &mut fired)?;
        } else if r.trigger() == "mail" {
            mail::scan(ws, r, reason, &mut fired)?;
        } else {
            let first = r.next_due.ok_or_else(stale)? as i64;
            let spec = r.schedule.as_deref().ok_or_else(stale)?;
            let key = (spec, r.tz.as_deref(), first);
            let (count, last, next) = match slots.entry(key) {
                std::collections::hash_map::Entry::Occupied(entry) => *entry.get(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    let z = TimeZone::load(key.1)?;
                    *entry.insert(Schedule::parse(spec)?.coalesce(&z, first, now as i64))
                }
            };
            let skip = !r.catch_up && (count > 1 || now - first as f64 > 60.);
            let mut u = Run::due(r, reason, format!("slot:{last}"));
            let input = Input::Clock { last, next, prs: &pr_batch };
            u.coalesced_slots = count as i64;
            if skip {
                skipped.push((r, u, input))
            } else {
                u.coalesced_slots -= 1;
                fired.push(fire(ws, r, u, input)?);
            }
        }
    }
    // Skips need no I/O outside SQLite. Share the fsync, but bound writer time.
    for batch in skipped.chunks_mut(32) {
        ws.change(|db, c| {
            for (r, u, input) in batch {
                if let Some(mut job) = input.claim(db, c, r, u)? {
                    u.transition(db, c, &mut job, State::Skipped("skipped", "Catch-up is off."))?;
                    fired.push(json!(u));
                }
            }
            Ok(())
        })?;
    }
    let armed = sync_timer(ws);
    Ok(json!({"now":now,"reason":reason,"fired":fired,"next_timer":armed.as_ref().ok(),"systemd_warning":armed.err().map(|e|e.message)}))
}
fn keep_routine_threads_fresh(routine_ids: &[String]) {
    let threads_dir = paths::state().join("threads");
    if threads_dir.is_symlink() {
        return;
    }
    for id in routine_ids {
        let file = threads_dir.join(format!("{}.json", paths::key(&format!("routine:{id}"))));
        if !file.is_symlink()
            && file.is_file()
            && let Ok(f) = fs::OpenOptions::new().write(true).open(&file)
        {
            let _ = f.set_modified(std::time::SystemTime::now());
        }
    }
}

// Slow writes still honour the workspace request key.
fn keyed(ws: &Arc<Workspace>, who: Caller, mut a: Value, name: &str, op: fn(&Arc<Workspace>, Caller, Value) -> Reply) -> Reply {
    let _hold = ws.hold("routine edit");
    let Some(Value::String(key)) = a.as_object_mut().and_then(|v| v.remove("key")) else { return op(ws, who, a) };
    ws.store.once(&key, &paths::key(&format!("{who:?} {name} {a}")), || op(ws, who, a))
}
