use super::schedule::Schedule;
use super::tz::TimeZone;
use jiff::civil::date;
fn civil_to_epoch(y: i16, m: i8, d: i8, h: i8, min: i8, s: i8) -> i64 {
    date(y, m, d).at(h, min, s, 0).in_tz("UTC").unwrap().timestamp().as_second()
}

#[test]
fn natural_and_cron_schedules_parse_and_return_next_three() {
    let tz = TimeZone::load(Some("America/New_York")).unwrap();
    // Friday 2026-01-09 08:00:00 EST (UTC-5 => 13:00:00 UTC)
    let base = civil_to_epoch(2026, 1, 9, 13, 0, 0);

    for (spec, expected) in [
        ("every weekday at 9", ["2026-01-09 09:00:00-05:00", "2026-01-12 09:00:00-05:00", "2026-01-13 09:00:00-05:00"]),
        ("every 2 hours", ["2026-01-09 10:00:00-05:00", "2026-01-09 12:00:00-05:00", "2026-01-09 14:00:00-05:00"]),
        ("on the 1st", ["2026-02-01 09:00:00-05:00", "2026-03-01 09:00:00-05:00", "2026-04-01 09:00:00-04:00"]),
        ("30 14 * * mon,wed,fri", ["2026-01-09 14:30:00-05:00", "2026-01-12 14:30:00-05:00", "2026-01-14 14:30:00-05:00"]),
    ] {
        let times = Schedule::parse(spec).unwrap().next_n(&tz, base, 3);
        assert_eq!(times.into_iter().map(|t| tz.format_local(t)).collect::<Vec<_>>(), expected, "{spec}");
    }
}

#[test]
fn dst_spring_forward_nonexistent_and_fall_back_ambiguous() {
    let tz = TimeZone::load(Some("America/New_York")).unwrap();

    // 2026-03-08: clocks spring forward 02:00 EST -> 03:00 EDT (07:00 UTC).
    // 02:30 does not exist! Must advance to 03:00:00 EDT (07:00 UTC) and not skip the day.
    assert_eq!(tz.resolve(date(2026, 3, 8).at(2, 30, 0, 0)), Some(civil_to_epoch(2026, 3, 8, 7, 0, 0)));

    let s_gap = Schedule::parse("every day at 2:30").unwrap();
    let before_spring = civil_to_epoch(2026, 3, 7, 6, 0, 0); // 2026-03-07 01:00 EST
    let next3: Vec<String> = s_gap.next_n(&tz, before_spring, 3).into_iter().map(|t| tz.format_local(t)).collect();
    assert_eq!(next3, vec!["2026-03-07 02:30:00-05:00", "2026-03-08 03:00:00-04:00", "2026-03-09 02:30:00-04:00"]);

    // 2026-11-01: clocks fall back 02:00 EDT -> 01:00 EST (06:00 UTC).
    // 01:30 occurs twice: 05:30 UTC (EDT) and 06:30 UTC (EST).
    let fold = tz.0.to_ambiguous_timestamp(date(2026, 11, 1).at(1, 30, 0, 0));
    assert_eq!(
        (fold.earlier().unwrap().as_second(), fold.later().unwrap().as_second()),
        (civil_to_epoch(2026, 11, 1, 5, 30, 0), civil_to_epoch(2026, 11, 1, 6, 30, 0))
    );
    // Must fire ONCE on 2026-11-01 (at 01:30 EDT), then next is 2026-11-02 01:30 EST (25 hours later)!
    let s_ambig = Schedule::parse("every day at 1:30").unwrap();
    let before_fall = civil_to_epoch(2026, 10, 31, 4, 0, 0); // 2026-10-31 00:00 EDT
    let next3_f = s_ambig.next_n(&tz, before_fall, 3);
    let fmt_f: Vec<String> = next3_f.iter().map(|&t| tz.format_local(t)).collect();
    assert_eq!(fmt_f, vec!["2026-10-31 01:30:00-04:00", "2026-11-01 01:30:00-04:00", "2026-11-02 01:30:00-05:00"]);
    assert_eq!(next3_f[2] - next3_f[1], 25 * 3600);
}

#[test]
fn sleep_catch_up_coalesces_twelve_missed_slots_into_one() {
    let tz = TimeZone::utc();
    let s = Schedule::parse("every 15 minutes").unwrap();
    let first_due = 1_770_000_000_i64;
    // 3 hours late => first_due + 11*900 = 12 missed slots (0, 15, 30, ..., 165 min)
    let now = first_due + 11 * 900 + 60;
    let (missed, latest, next) = s.coalesce(&tz, first_due, now);
    assert_eq!(missed, 12);
    assert_eq!(latest, first_due + 11 * 900);
    assert_eq!(next, Some(first_due + 12 * 900));
}

#[test]
fn caller_agent_cannot_enable_widen_raise_budget_or_set_plan_ok() {
    use crate::workspace::{Caller, Workspace};
    use serde_json::json;

    // Run this Workspace in its own process. Never swap HOME under parallel tests.
    if std::env::var_os("ROUTINE_TEST_CHILD").is_none() {
        let dir = crate::paths::TempDir::new().unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("caller_agent_cannot_enable_widen_raise_budget_or_set_plan_ok")
            .env("ROUTINE_TEST_CHILD", "1")
            .env("HOME", &dir.0)
            .env("BLOODLINE_HOME", &dir.0)
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let b1 = super::Budget {
        runs_day: Some(5),
        runs_hour: Some(2),
        minutes_run: Some(10.0),
        tokens_run: Some(4000),
        cents_day: Some(50.0),
        cents_week: Some(200.0),
        ..Default::default()
    };
    let b_raise_runs = super::Budget { runs_day: Some(6), ..b1.clone() };
    let b_clear_cap = super::Budget { cents_day: None, ..b1.clone() };
    let b_lower = super::Budget { runs_day: Some(3), cents_day: Some(25.0), ..b1.clone() };
    assert!(b1.raises(&b_raise_runs));
    assert!(b1.raises(&b_clear_cap));
    assert!(!b1.raises(&b_lower));

    for plan in [Some("claude"), Some("codex"), Some("agy"), None] {
        assert!(super::is_consumer_plan_engine(plan))
    }
    for engine in ["ollama", "api", "none"] {
        assert!(!super::is_consumer_plan_engine(Some(engine)))
    }

    let ws = Workspace::open().unwrap();
    let guarded = json!({"name":"Guarded","instructions":"Check status","schedule":"every 1 hour","engine":"claude",
        "access":"read","budget":{"runs_day":5,"cents_day":100.0},"enabled":false});
    let r = ws.call(Caller::Front, "routine.put", guarded).unwrap();
    for (key, value) in [
        ("enabled", json!(true)),
        ("plan_ok", json!(true)),
        ("access", json!("guard")),
        ("access", json!("full")),
        ("budget", json!({"runs_day":10,"cents_day":100.0})),
        ("instructions", json!("Evil")),
    ] {
        let e = ws.call(Caller::Agent, "routine.set", json!({"id":r["id"],key:value})).unwrap_err();
        assert_eq!(e.code, "forbidden", "{key}");
    }
    let hijack = json!({"id":r["id"],"name":"Hijack","instructions":"Evil","schedule":"every 1m"});
    assert_eq!(ws.call(Caller::Agent, "routine.put", hijack).unwrap_err().code, "forbidden");
    for op in ["routine.run", "run.resume", "run.report", "routine.memory.put", "routine.tick", "routine.budget.set"] {
        assert_eq!(ws.call(Caller::Agent, op, json!({"id":r["id"]})).unwrap_err().code, "forbidden", "{op}");
    }
    // Agent cannot pass a mail shell command or plaintext IMAP password.
    assert_eq!(
        ws.call(Caller::Agent, "routine.put", json!({"name":"m","instructions":"x","kind":"mail","trigger":{"command":["echo","[]"]}}))
            .unwrap_err()
            .code,
        "forbidden"
    );
    assert_eq!(
        ws.call(Caller::Front, "routine.put", json!({"name":"m","instructions":"x","kind":"mail","trigger":{"imap":{"host":"127.0.0.1","user":"a","password":"bad","secret":{"s":"v"}}}})).unwrap_err().code,
        "arguments"
    );
    assert_eq!(
        ws.call(Caller::Front, "routine.put", json!({"name":"m","instructions":"x","kind":"mail","trigger":{"imap":{"host":"mail.example.com","user":"a","tls":false,"secret":{"s":"v"}}}})).unwrap_err().code,
        "arguments"
    );
    let idea = json!({"name":"Agent idea","instructions":"Watch release notes","schedule":"every day at 9",
        "engine":"claude","access":"read","enabled":true,"plan_ok":true});
    let prop = ws.call(Caller::Agent, "routine.put", idea).unwrap();
    assert_eq!(prop["enabled"], false);
    assert_eq!(prop["plan_ok"], false);
    assert_eq!(prop["paused_reason"], "proposal");
    let ask_id = prop["proposal_ask"].as_str().unwrap();
    let ask = ws.call(Caller::Front, "ask.get", json!({"id":ask_id})).unwrap();
    assert_eq!(ask["state"], "open");
    assert_eq!(ask["title"], "Turn on routine \"Agent idea\"?");

    assert_eq!(
        ws.call(Caller::Agent, "ask.answer", json!({ "id": ask_id, "hash": ask["hash"], "choice": "yes" })).unwrap_err().code,
        "forbidden"
    );

    ws.call(Caller::Front, "ask.answer", json!({ "id": ask_id, "hash": ask["hash"], "choice": "yes" })).unwrap();
    super::on_ask_closed(&ws, ask_id).unwrap();
    let activated = ws.call(Caller::Front, "routine.get", json!({ "id": prop["id"] })).unwrap();
    assert_eq!(activated["enabled"], true);
    assert_eq!(activated["plan_ok"], true);
    assert!(activated["paused_reason"].is_null());
}
