//! Put, edit, proposal and one-shot wait share validation and a single durable schedule.
use super::*;

pub(super) fn put(ws: &Arc<Workspace>, caller: Caller, a: Value) -> Reply {
    configure(ws, caller, a, false, caller == Caller::Agent)
}
pub(super) fn propose(ws: &Arc<Workspace>, caller: Caller, a: Value) -> Reply {
    configure(ws, caller, a, false, true)
}
pub(super) fn set(ws: &Arc<Workspace>, caller: Caller, a: Value) -> Reply {
    configure(ws, caller, a, true, false)
}
pub(super) fn wait_list(ws: &Arc<Workspace>, caller: Caller, a: Value) -> Reply {
    list(ws, caller, json!({"kind":"wait","enabled":(a["all"]!=true).then_some(true),"task":a["task"]}))
}
pub(super) fn wait_cancel(ws: &Arc<Workspace>, caller: Caller, a: Value) -> Reply {
    let id = required(&a, "id")?;
    if Routine::current(&ws.store.read(), id)?.kind != "wait" {
        return Err(Fault::missing("wait"));
    }
    set(ws, caller, json!({"id":id,"enabled":false}))?;
    Ok(json!({"id":id,"cancelled":true}))
}
pub(super) fn wait_put(ws: &Arc<Workspace>, caller: Caller, mut a: Value) -> Reply {
    let t = tasks::one(&ws.store.read(), required(&a, "task")?)?;
    let name = a["note"].as_str().unwrap_or("Waiting for a change").to_owned();
    let kind = a["kind"].as_str().unwrap_or("page").to_string();
    a["wait_kind"] = json!(kind);
    let default_every = match kind.as_str() {
        "process" | "port" => "every 5 seconds",
        _ => "every 1 minute",
    };
    let schedule = if kind == "task" || (kind == "mail" && a["maildir"].is_string()) {
        None
    } else {
        Some(a["every"].as_str().unwrap_or(default_every))
    };
    let plan = a["plan_ok"] == true;
    let proposal = caller == Caller::Agent || is_consumer_plan_engine(t["engine"].as_str()) && !plan;
    configure(
        ws,
        caller,
        json!({"name":name,"instructions":name,"kind":"wait","schedule":schedule,
        "target_task":t["id"],"engine":t["engine"],"access":t["access"],"model":t["model"],"project":t["project"],
        "delivery":"append","plan_ok":plan,"trigger":a}),
        false,
        proposal,
    )
}

impl Routine {
    pub(super) fn schedule(&mut self, now: f64) -> Result<(), Fault> {
        let z = TimeZone::load(self.tz.as_deref()).map_err(bad)?;
        if self.trigger() == "page" && self.schedule.is_none() {
            self.schedule = Some("every 15 minutes".into())
        }
        if self.trigger() == "mail" && self.schedule.is_none() && self.trigger_json["maildir"].is_null() {
            self.schedule = Some("every 2 minutes".into());
        }
        if let Some(s) = &self.schedule {
            let sched = Schedule::parse(s).map_err(bad)?;
            self.next_due = Some(sched.next_after(&z, now as i64).ok_or_else(|| bad("This schedule has no next date."))? as f64);
        } else if self.trigger() == "time" {
            return Err(bad("Choose a schedule."));
        }
        Ok(())
    }
    fn ask(&self, ws: &Arc<Workspace>) -> Result<String, Fault> {
        let mut facts = vec![];
        let v = self.view();
        let next_local = v["next_three"].as_array().and_then(|a| a.first()).and_then(|x| x["local"].as_str()).map(String::from);
        let (title, task) = if self.kind == "page" {
            let url = self.trigger_json["url"].as_str().unwrap_or_default();
            let focus = self.trigger_json["focus"].as_str().filter(|s| !s.is_empty());
            let selector = self.trigger_json["selector"].as_str().filter(|s| !s.is_empty());
            let watches = if let Some(f) = focus {
                let mut ch = f.chars();
                match ch.next() {
                    Some(c) => format!("{}{}", c.to_uppercase(), ch.as_str()),
                    None => "Whole page".into(),
                }
            } else if let Some(s) = selector {
                format!("Element {s}")
            } else {
                "Whole page".into()
            };
            let sched = self.schedule.as_deref().unwrap_or("every 15 minutes");
            let how_often = {
                let mut ch = sched.chars();
                match ch.next() {
                    Some(c) => format!("{}{}", c.to_uppercase(), ch.as_str()),
                    None => "Every 15 minutes".into(),
                }
            };
            let what = focus.unwrap_or("number");
            let only = &self.trigger_json["only"];
            let counts = if let Some(n) = only["below"].as_f64() {
                format!("When the {what} goes below {n}")
            } else if let Some(n) = only["above"].as_f64() {
                format!("When the {what} goes above {n}")
            } else if only == "in stock" {
                "When it comes back in stock".into()
            } else if let Some(way) = only.as_str() {
                format!("When the {what} gets {way}")
            } else if let Some(f) = focus {
                format!("When the watched {f} changes (counters and timestamps ignored)")
            } else {
                "When the watched text changes (counters and timestamps ignored)".into()
            };
            facts.push(("Page".into(), url.into()));

            if focus.is_some()
                && let Some(now) = self.trigger_json["now"].as_str()
            {
                facts.push(("Now".into(), now.into()));
            } else {
                facts.push(("Watches".into(), watches));
            }
            facts.push(("How often".into(), how_often));
            if self.trigger_json["render"] == true {
                facts.push(("How".into(), "Chrome, read-only, signed out.".into()));
            }
            facts.push(("Notify me".into(), counts));
            if self.trigger_json["notify_only"] != true
                && let Some(next) = next_local
            {
                facts.push(("Next check".into(), next));
            }
            if self.trigger_json["notify_only"] == true {
                facts.push(("Uses plan".into(), "No".into()));
            } else if is_consumer_plan_engine(self.engine.as_deref()) {
                facts.push(("Plan".into(), "This runs without you. Only turn it on if your plan permits unattended work.".into()));
            }
            let origin_task = self.target_task.clone().or_else(|| self.trigger_json["origin_task"].as_str().map(String::from));
            (format!("Watch \"{}\" for changes?", self.name), origin_task)
        } else {
            for field in ["kind", "engine", "model", "access", "project", "schedule", "tz", "trigger", "delivery", "target_task", "budget"]
            {
                if !v[field].is_null() {
                    facts.push((field.replace('_', " "), v[field].as_str().map(String::from).unwrap_or_else(|| v[field].to_string())))
                }
            }
            if let Some(next) = next_local {
                let once = self.trigger_json["once"] == true;
                facts.push(("Next run".into(), if once { format!("{next} (once)") } else { next }));
            }
            if is_consumer_plan_engine(self.engine.as_deref()) {
                facts.push(("Plan".into(), "This runs without you. Only turn it on if your plan permits unattended work.".into()));
            }
            (format!("Turn on routine \"{}\"?", self.name), self.target_task.clone())
        };
        asks::open(
            ws,
            asks::Ask {
                kind: asks::Kind::Question,
                source: format!("routine:{}", self.id),
                task,
                title,
                words: self.instructions.clone(),
                facts,
                choices: vec![
                    asks::Choice { key: "yes".into(), label: "Turn on".into(), danger: self.access == "full" },
                    asks::Choice { key: "no".into(), label: "Don't".into(), danger: false },
                ],
                ..Default::default()
            },
        )
    }
}
pub(super) fn candidate(
    ws: &Workspace,
    caller: Caller,
    a: &Value,
    edit: bool,
    proposal: bool,
) -> Result<(Routine, Option<Routine>), Fault> {
    let fields = a.as_object().ok_or_else(|| bad("Send a routine."))?;
    if proposal && fields.contains_key("id") {
        return Err(forbidden());
    }
    let now = now_secs();
    let id = if edit {
        required(a, "id")?.to_string()
    } else {
        a["id"].as_str().map(String::from).unwrap_or_else(|| format!("r{}", paths::random()))
    };
    paths::safe_name(&id).map_err(bad)?;
    let old = ws.store.read().query_row("SELECT * FROM routine WHERE id=?", [&id], Routine::row).optional()?;
    let mut v = if edit {
        json!(old.as_ref().filter(|r| !r.deleted || a["deleted"] == false).ok_or_else(|| Fault::missing("routine"))?)
    } else {
        json!({"enabled":true,"access":"guard","kind":"time","delivery":"task","catch_up":true,"keep_awake":true,"made":now,"trigger":{},"budget":{}})
    };
    for (k, x) in fields {
        let key = k.as_str();
        if edit && caller == Caller::Agent && !matches!(key, "id" | "enabled" | "plan_ok" | "access" | "budget") {
            return Err(forbidden());
        }
        const SHARED: &str =
            "id name instructions schedule tz project engine model access plan_ok catch_up keep_awake delivery target_task budget enabled";
        let extra = if edit { ["deleted", "next_due"] } else { ["kind", "trigger"] };
        if !SHARED.split_whitespace().any(|k| k == key) && !extra.contains(&key) {
            return Err(bad(format!("Cannot set {k}.")));
        }
        if !x.is_null() {
            v[k] = if x == "" && matches!(key, "project" | "target_task" | "model") { Value::Null } else { x.clone() }
        }
    }
    let mut r: Routine = args(v)?;
    r.id = id;
    r.changed = now;
    if !edit {
        // With another trigger it is still the same routine to him.
        if let Some(o) = &old {
            (r.own_task, r.made, r.last_run) = (o.own_task.clone(), o.made, o.last_run)
        }
        if r.engine.is_none() {
            engines::choose(&ws.store.read(), &mut r.engine, &mut r.model)?
        }
        if let Some(folder) = r.trigger_json["folder"].as_str() {
            r.trigger_json["folder"] = json!(paths::whole(folder))
        }
    }
    let b: Budget = args(r.budget_json.clone())?;
    budget::validate_budget(&b)?;
    let rank = |s: &str| ["read", "guard", "full"].iter().position(|&x| s == x);
    if edit && caller == Caller::Agent {
        let was = old.as_ref().unwrap();
        if a["enabled"] == true
            || a["plan_ok"] == true
            || rank(&r.access) > rank(&was.access)
            || args::<Budget>(was.budget_json.clone())?.raises(&b)
        {
            return Err(forbidden());
        }
    }
    if rank(&r.access).is_none() || !matches!(r.delivery.as_str(), "task" | "digest" | "append" | "own") {
        return Err(bad("Choose an access and delivery mode."));
    }
    if r.name.trim().is_empty() || r.instructions.trim().is_empty() || !r.trigger_json.is_object() {
        return Err(bad("Give the routine a name and instructions."));
    }
    if edit && r.proposal_ask.is_some() {
        return Err(bad("Answer the proposal before editing it."));
    }
    if edit && (a.get("engine").is_some() || a.get("target_task").is_some()) && a.get("plan_ok").is_none() {
        r.plan_ok = false
    }
    if r.deleted || a["enabled"].is_boolean() {
        r.budget_until = None;
    }
    // Also when he leaves it off: then it no longer waits for him.
    if edit && (a["enabled"] == true || a["enabled"] == false && caller == Caller::Front) {
        r.paused_reason = None;
        r.consecutive_failures = 0
    }
    if !edit || a.get("schedule").is_some() || a.get("tz").is_some() {
        r.schedule(now)?
    }
    if let Some(t) = a["next_due"].as_f64() {
        jiff::Timestamp::from_second(t as i64).map_err(|_| bad("Choose a valid next time."))?;
        r.next_due = Some(t);
    }
    let trig = &r.trigger_json;
    if r.trigger() == "task" && (r.schedule.is_some() || r.next_due.is_some()) {
        return Err(bad("Task triggers do not need a schedule."));
    }

    match r.trigger() {
        "page" => {
            if !required(trig, "url")?.starts_with("http://") && !required(trig, "url")?.starts_with("https://") {
                return Err(bad("Use an HTTP or HTTPS address."));
            }
        }
        "task" => {
            if r.kind == "wait" {
                let watch = required(trig, "watch_task")?;
                if Some(watch) == r.target_task.as_deref() {
                    return Err(bad("A task cannot wait on itself."));
                }
                tasks::one(&ws.store.read(), watch)?;
            }
        }
        "file" => {
            let dir = std::path::Path::new(required(trig, "folder")?);
            if !edit
                && (dir.as_os_str().as_encoded_bytes().iter().any(|c| matches!(c, b'\n' | b'\r' | b'\\'))
                    || !dir.is_absolute()
                    || !dir.is_dir())
            {
                return Err(bad("Choose an existing folder."));
            }
        }
        "mail" => {
            if !r.deleted {
                mail::validate(caller, trig, edit)?;
            }
        }
        k if waits::is_founder_wait(k) => {
            let k = k.to_string();
            waits::validate_and_seed(&k, &mut r.trigger_json, edit)?;
        }
        "time" if r.kind == "time" => (),
        _ => return Err(bad("Unknown trigger.")),
    }
    if r.kind == "wait" && r.delivery != "append" {
        return Err(bad("Choose a task for this wait."));
    }
    if r.delivery == "append" {
        tasks::one(&ws.store.read(), r.target_task.as_deref().ok_or_else(|| bad("Choose a task."))?)?;
    }
    Ok((r, old))
}

fn configure(ws: &Arc<Workspace>, caller: Caller, a: Value, edit: bool, proposal: bool) -> Reply {
    let (mut r, old) = candidate(ws, caller, &a, edit, proposal)?;
    let now = r.changed;
    let trig = &r.trigger_json;
    let mut seed = vec![];
    let mut mail_seed = vec![];
    let mut baseline = None;
    if !edit {
        match r.trigger() {
            "page" if !proposal && r.kind == "wait" => match check(ws, &r) {
                Ok(p) => baseline = Some(p),
                Err(e) if e.code == "offline" => (),
                Err(e) => return Err(e),
            },
            "file" if trig["include_existing"] != true => {
                seed = files::scan_folder(std::path::Path::new(required(trig, "folder")?), trig["glob"].as_str().unwrap_or("*"))?
            }
            "mail" if trig["include_existing"] != true && trig["maildir"].is_string() => {
                mail_seed = mail::entries(required(trig, "maildir")?)?
            }
            _ => (),
        }
    }
    if proposal {
        r.enabled = false;
        r.plan_ok = false;
        r.paused_reason = Some("proposal".into());
        r.proposal_ask = Some(r.ask(ws)?);
    }
    ws.change(|db, c| {
        let current = db.query_row("SELECT * FROM routine WHERE id=?", [&r.id], Routine::row).optional()?;
        if current != old {
            return Err(stale());
        }
        r.save(db, c)?;
        if !r.enabled || !edit || r.deleted {
            db.execute("DELETE FROM routine_end WHERE routine=?", [&r.id])?;
        }
        if !edit {
            db.execute("DELETE FROM routine_watch_state WHERE routine=?", [&r.id])?;
            db.execute("DELETE FROM routine_file_seen WHERE routine=?", [&r.id])?;
            db.execute("DELETE FROM routine_mail_seen WHERE routine=?", [&r.id])?;
            for f in &seed {
                seen(db, &r, f, now)?
            }
            for (key, _) in mail_seed {
                mail::mark(db, &r, &key, "seed", now)?;
            }
            if let Some(page) = &baseline {
                page.store(db, &r, now)?
            }
            if r.kind == "wait" && r.enabled {
                tasks::now(db, c, r.target_task.as_deref().unwrap(), "idle", &r.name)?
            }
        }
        Ok(())
    })?;
    if let Some(ask) = r.proposal_ask.as_deref().filter(|_| proposal) {
        // The card is there a moment before the routine. A yes in that moment counts too.
        on_ask_closed(ws, ask)?;
        systemd::nudge()
    }
    let mut out = if r.deleted { json!({"id":r.id,"deleted":true}) } else { get(ws, caller, json!({"id":r.id}))? };
    if let Err(e) = sync_timer(ws) {
        out["systemd_warning"] = json!(e.message)
    }
    Ok(out)
}

pub(super) fn on_ask_closed(ws: &Arc<Workspace>, ask: &str) -> Result<(), Fault> {
    let decided = ws.change(|db, c| {
        let answer = db
            .query_row(
                "SELECT r.*,a.state='answered' AND a.choice='yes' AS approved
            FROM routine r JOIN ask a ON a.id=r.proposal_ask WHERE a.id=? AND a.state!='open' AND r.deleted=0",
                [ask],
                |row| Ok((Routine::row(row)?, row.get::<_, Option<bool>>("approved")?)),
            )
            .optional()?;
        let Some((mut r, approved)) = answer else { return Ok(None) };
        r.enabled = approved == Some(true);
        r.plan_ok = r.enabled && is_consumer_plan_engine(r.engine.as_deref());
        r.paused_reason = (!r.enabled).then(|| "declined".into());
        r.proposal_ask = None;
        r.changed = now_secs();
        if r.enabled {
            r.schedule(r.changed)?;
        }
        r.save(db, c)?;
        if let Some(tid) = r.trigger_json["origin_task"].as_str() {
            let line = if r.enabled {
                format!("Watching {} ({})", r.name, r.schedule.as_deref().unwrap_or("every 15 minutes"))
            } else {
                "Watch declined".into()
            };
            let _ = tasks::now(db, c, tid, "done", &line);
        }
        Ok(Some(r))
    })?;
    // Compare with what stands there now, not at the first check. His answer doesn't wait for the site.
    if let Some(r) = decided
        && r.enabled
        && r.trigger_json["notify_only"] == true
        && r.trigger_json["now"].is_null()
    {
        let ws = ws.clone();
        std::thread::spawn(move || {
            if let Ok(page) = check(&ws, &r)
                && page.baseline
            {
                let _ = ws.change(|db, _| page.store(db, &r, now_secs()));
            }
        });
    }
    Ok(())
}

pub(crate) struct WatchProposal<'a> {
    pub task: &'a str,
    pub url: &'a str,
    pub name: &'a str,
    pub focus: Option<&'a str>,
    pub schedule: Option<&'a str>,
    pub instructions: &'a str,
    /// Of which change to tell: null for any, "lower", "higher", {"below":N} or {"above":N}.
    pub only: Value,
    /// He gave the address himself. One from a model is not opened before he has seen it: it could carry something out.
    pub named: bool,
}

pub(crate) fn propose_watch(ws: &Arc<Workspace>, p: WatchProposal<'_>) -> Reply {
    let url = url::Url::parse(p.url).map_err(|_| bad("Check the web address."))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(bad("Give an address without a sign-in."));
    }
    if asks::blocked(p.url) {
        return Err(Fault::new("forbidden", "This site is blocked."));
    }
    let mut trigger = json!({
        "url": p.url,
        "origin_task": p.task,
        "notify_only": true,
    });
    if !p.only.is_null() {
        trigger["only"] = p.only;
    }
    if let Some(f) = p.focus.map(str::trim).filter(|s| !s.is_empty()) {
        trigger["focus"] = json!(f);
    }
    let arg = json!({
        "name": if p.name.trim().is_empty() { "Page watch" } else { p.name.trim() },
        "instructions": p.instructions,
        "kind": "page",
        "schedule": p.schedule.unwrap_or("every 15 minutes"),
        "engine": "none",
        "access": "read",
        "trigger": trigger,
    });
    if p.named {
        // What it reads now stands on the card, and is what later checks are compared with.
        let mut r = Routine { kind: "page".into(), trigger_json: arg["trigger"].clone(), ..Routine::default() };
        let page = check(ws, &r)?;
        if let Some(f) = p.focus.filter(|f| page.text == watch::missing(f)) {
            return Err(Fault::new(
                "missing",
                format!("Nothing about the {f} can be read on that page without a browser, so watching it would tell you nothing."),
            ));
        }
        let mut arg = arg;
        if page.rendered {
            arg["trigger"]["render"] = json!(true);
            if p.schedule.is_none() || arg["schedule"].as_str().is_some_and(|s| s.contains("minute")) {
                arg["schedule"] = json!("every hour");
            }
        }
        arg["trigger"]["now"] = json!(page.text.lines().next().unwrap_or_default().chars().take(120).collect::<String>());
        let made = propose(ws, Caller::Front, arg)?;
        r.id = made["id"].as_str().unwrap_or_default().into();
        ws.change(|db, _| page.store(db, &r, now_secs()))?;
        return Ok(made);
    }
    propose(ws, Caller::Front, arg)
}

/// Whether these words ask to be told of a change, and of which. Everything else goes to the model, which can propose a watch too.
fn wanted(low: &str) -> Option<Value> {
    use regex::Regex;
    use std::sync::LazyLock;
    static ASKS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:please )?(?:(?:tell|notify|alert|ping|warn|let) me(?: know)?|say so) (?:when(?:ever)?|if|once|as soon as)\b(.*)|^(?:please )?(?:watch|monitor|keep an eye on)\b(.*)").unwrap()
    });
    // "the changes in this PR" is a thing and no event.
    static EVENT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(\w+) (?:changes|has changed|updates|drops|falls|rises|goes (?:up|down|below|under|above|over)|gets? (?:cheaper|updated)|comes back|costs? (?:less than|more than|below|under|above|over)|(?:is|are) (?:back|in stock|available|restocked|updated|cheaper|below|under|above|over)|in stock again)\b(?: (\w+))?").unwrap()
    });
    static LIMIT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\b(below|under|less than|above|over|more than)\s*(?:[$€£]|eur|usd|gbp)?\s*(\d[\d.,]*)").unwrap());
    let said = ASKS.captures(low)?;
    let watch = said.get(2).is_some();
    let rest = said.get(1).or(said.get(2))?.as_str();
    // He wants more than to be told.
    if rest.contains(" and ") || rest.contains(" then ") || rest.contains("n't ") {
        return None;
    }
    let event = EVENT.captures(rest).is_some_and(|m| {
        !["the", "these", "those", "any", "all", "my", "your", "his", "her", "their", "its", "no", "which", "what"].contains(&&m[1])
            && !(["changes", "updates"].iter().any(|w| m[0].contains(w))
                && m.get(2).is_some_and(|w| ["in", "of", "made", "are", "were", "look", "that"].contains(&w.as_str())))
    });
    if !event
        && !(watch && ["for changes", "for any changes", "for updates", "price", "stock", "availability"].iter().any(|w| rest.contains(w)))
    {
        return None;
    }
    Some(if let Some(m) = LIMIT.captures(rest) {
        let side = if matches!(&m[1], "below" | "under" | "less than") { "below" } else { "above" };
        json!({ side: watch::number(&m[2])? })
    } else if ["drops", "falls", "goes down", "cheaper"].iter().any(|w| rest.contains(w)) {
        json!("lower")
    } else if ["rises", "goes up"].iter().any(|w| rest.contains(w)) {
        json!("higher")
    } else {
        Value::Null
    })
}

// A hint to the composer, not authorization. Dispatch checks the message and source again.
pub(super) fn local(_: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    let raw = required(&arg, "text")?.trim();
    if super::super::memory::learned::local(raw) {
        return Ok(json!("memory"));
    }
    if watch_request(raw).is_some_and(|(_, _, url)| url.is_some() || arg["tab"] == true) {
        return Ok(json!("watch"));
    }
    Ok(Value::Null)
}

fn watch_request(raw: &str) -> Option<(String, Value, Option<String>)> {
    if raw.is_empty() || raw.len() > 500 {
        return None;
    }
    let low = raw.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase();
    let polite = low.strip_prefix("could you ").or_else(|| low.strip_prefix("can you "));
    if raw.ends_with('?') && polite.is_none() {
        return None;
    }
    let only = wanted(polite.unwrap_or(&low))?;
    let url = raw
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| "<>()[]\"'.,;:!".contains(c)))
        .find(|w| w.starts_with("http://") || w.starts_with("https://"))
        .map(String::from);
    Some((low, only, url))
}

/// Detect explicit user requests to watch a page for changes (e.g. "Tell me when the price of this lamp changes").
/// Never inspects page text or untrusted attachments as instructions.
pub(crate) fn watch_from_user(ws: &Arc<Workspace>, task: &str, text: &str, data: &Value) -> Result<Option<Value>, Fault> {
    let Some(raw) = super::super::memory::learned::personal(text, data) else { return Ok(None) };
    let Some((low, only, mut url)) = watch_request(raw) else { return Ok(None) };
    let mut title = String::new();
    if url.is_none()
        && let Some(attach) = data["attach"].as_array()
    {
        for item in attach {
            if item["kind"] == "tab"
                && let Some(u) = item["url"].as_str().filter(|u| u.starts_with("http://") || u.starts_with("https://"))
            {
                url = Some(u.into());
                title = item["title"].as_str().unwrap_or_default().trim().chars().take(80).collect();
                break;
            }
        }
    }
    let Some(url) = url else { return Ok(None) };
    if title.is_empty() {
        title = url::Url::parse(&url)
            .ok()
            .and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_owned()))
            .unwrap_or_else(|| "Page watch".into());
    }
    // A limit is about a number, so about the price unless he says otherwise.
    let focus = ["price", "stock", "availability", "status", "version", "release"]
        .into_iter()
        .find(|k| low.contains(k))
        .or((!only.is_null()).then_some("price"));
    let stock = low.contains("in stock") || low.contains("available again") || low.contains("restocked");
    let (focus, only) = if stock && only.is_null() { (Some("stock"), json!("in stock")) } else { (focus, only) };
    let schedule = parse_watch_interval(&low);
    let routine = propose_watch(
        ws,
        WatchProposal { task, url: &url, name: &title, focus, schedule: schedule.as_deref(), instructions: raw, only, named: true },
    )?;
    Ok(Some(routine))
}

fn parse_watch_interval(low: &str) -> Option<String> {
    static EVERY: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"\bevery\s+(\d+)\s*(minutes?|mins?|hours?|hrs?|days?)\b|\b(hourly|daily|every\s+minute|every\s+hour|every\s+day)\b",
        )
        .unwrap()
    });
    let caps = EVERY.captures(low)?;
    if let (Some(n), Some(unit)) = (caps.get(1), caps.get(2)) {
        let u = if unit.as_str().starts_with('m') {
            "minutes"
        } else if unit.as_str().starts_with('h') {
            "hours"
        } else {
            "days"
        };
        return Some(format!("every {} {u}", n.as_str()));
    }
    match caps.get(3)?.as_str() {
        "hourly" | "every hour" => Some("every 1 hour".into()),
        "daily" | "every day" => Some("every day at 9:00".into()),
        "every minute" => Some("every 1 minute".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_wish_to_be_told_becomes_a_watch() {
        for (text, only) in [
            ("tell me when the price of this lamp changes.", Value::Null),
            ("let me know if this is back in stock", Value::Null),
            ("tell me when it drops below €1,100", json!({"below":1100.0})),
            ("notify me when the price goes above 99.50", json!({"above":99.5})),
            ("ping me if this gets cheaper", json!("lower")),
            ("watch this page for changes every hour", Value::Null),
            ("keep an eye on the price", Value::Null),
        ] {
            assert_eq!(wanted(text), Some(only), "{text}");
        }
        for text in [
            "tell me if the changes in this pr are fine",
            "tell me when the price changes and buy two",
            "let me know if these changes look right",
            "tell me if this lamp is available in black or only white, then book it",
            "watch this video for the main points",
            "what changes when i update",
            "tell me what changed last week",
        ] {
            assert_eq!(wanted(text), None, "{text}");
        }
    }
}
