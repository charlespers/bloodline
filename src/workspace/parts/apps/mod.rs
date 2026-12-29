//! Only a separate, turn-less Codex client sees the hosted tools. Model
//! processes still have no ambient MCP servers, even with full access.
mod call;
mod external;
pub use external::{Link, external, invoke};
mod search;
use super::{engines, tasks};
use crate::paths;
use crate::workspace::{Caller, Fault, Module, Op, Reply, Workspace, args};
pub(super) use call::{permitted, tool};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const MODULE: Module = Module {
    name: "apps",
    migrations: &[
        "CREATE TABLE app_access(task TEXT REFERENCES task ON DELETE CASCADE, service TEXT, binding TEXT, mode TEXT, revision TEXT,
        PRIMARY KEY(task,service));",
        // What a project may do its tasks may, unless a task says otherwise itself.
        "CREATE TABLE app_project(project TEXT REFERENCES project ON DELETE CASCADE, service TEXT, binding TEXT, mode TEXT, revision TEXT,
        PRIMARY KEY(project,service));
        CREATE VIEW app_right AS SELECT task,service,binding,mode,revision FROM app_access WHERE mode!='none'
        UNION ALL SELECT t.id,p.service,p.binding,p.mode,p.revision FROM app_project p JOIN task t ON t.project=p.project
        WHERE NOT EXISTS(SELECT 1 FROM app_access a WHERE a.task=t.id AND a.service=p.service);",
        // Only a personal task inherits a project. Freeze the rights when
        // the user queues each message, never when the model calls a tool.
        "DROP VIEW app_right;
        CREATE VIEW app_right AS SELECT task,service,binding,mode,revision FROM app_access WHERE mode!='none'
        UNION ALL SELECT t.id,p.service,p.binding,p.mode,p.revision FROM app_project p JOIN task t ON t.project=p.project
        WHERE t.source='user' AND NOT EXISTS(SELECT 1 FROM app_access a WHERE a.task=t.id AND a.service=p.service);
        CREATE TABLE app_turn(message INTEGER REFERENCES message ON DELETE CASCADE, revision TEXT, PRIMARY KEY(message, revision));
        CREATE TRIGGER app_queue AFTER INSERT ON message WHEN new.role='user' AND new.state='queued'
        AND json_type(new.data,'$.source') IS NULL AND json_type(new.data,'$.routine') IS NULL
        AND json_type(new.data,'$.wake') IS NULL AND json_type(new.data,'$.kind') IS NULL
        AND json_type(new.data,'$.run') IS NULL AND json_type(new.data,'$.untrusted') IS NULL
        BEGIN INSERT INTO app_turn SELECT new.id,revision FROM app_right WHERE task=new.task; END;",
    ],
    ops: &[
        ("app.list", Op::Slow(list)),
        ("app.allow", Op::Write(allow)),
        ("app.access", Op::Read(access)),
        ("app.search", Op::Slow(search::search)),
    ],
    start: |ws| {
        let ids = ws
            .store
            .read()
            .prepare("SELECT id FROM ask WHERE state='open' AND source LIKE 'thread:app:%' AND json_extract(body,'$.kind')='act'")
            .and_then(|mut q| q.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>());
        for id in ids.unwrap_or_default() {
            let _ = super::asks::withdraw(ws, &id, "The daemon restarted.");
        }
    },
};

const SERVICES: [(&str, &str, &str, &str); 5] = [
    ("gmail", "gmail", "Gmail", "https://mail.google.com"),
    ("slack", "slack", "Slack", "https://app.slack.com"),
    ("notion", "notion", "Notion", "https://www.notion.so"),
    ("github", "github", "GitHub", "https://github.com"),
    ("calendar", "google_calendar", "Google Calendar", "https://calendar.google.com"),
];
type Result<T> = std::result::Result<T, Fault>;

struct Catalog {
    path: String,
    plan: String,
    client: engines::Connectors,
    at: Instant,
}
static LIVE: Mutex<Option<Arc<Catalog>>> = Mutex::new(None);

fn plan(db: &Connection) -> Result<(String, String)> {
    let p = engines::first(db, "codex").ok_or("Connect Codex first.")?;
    Ok((p["path"].as_str().ok_or("Check Codex.")?.into(), p["account"].as_str().ok_or("Check the Codex account.")?.into()))
}
fn catalog(ws: &Workspace, refresh: bool) -> Result<Arc<Catalog>> {
    let (path, plan) = plan(&ws.store.read())?;
    let mut live = LIVE.lock().unwrap();
    if !refresh
        && let Some(c) = live.as_ref()
        && c.at.elapsed() < Duration::from_secs(60)
        && c.path == path
        && c.plan == plan
        && c.client.connected()
    {
        return Ok(c.clone());
    }
    live.take();
    let client = engines::Connectors::open(&path, &plan)?;
    engines::warm();
    let c = Arc::new(Catalog { path, plan, client, at: Instant::now() });
    *live = Some(c.clone());
    Ok(c)
}
pub(super) fn sweep(pressure: bool) {
    if let Ok(mut live) = LIVE.try_lock()
        && live.as_ref().is_some_and(|c| pressure || c.at.elapsed() >= Duration::from_secs(60))
    {
        live.take();
    }
}

// Positive allowlist AND an affirmative declaration. Even a new tool
// claiming to be a read needs a decision until we know what it does.
fn read(name: &str, t: &Value) -> bool {
    t["annotations"]["readOnlyHint"] == true
        && t["annotations"]["destructiveHint"] != true
        && matches!(
            name,
            "gmail.get_profile"
                | "google_calendar.get_profile"
                | "github.get_user_login"
                | "gmail.search_emails"
                | "gmail.read_email"
                | "gmail.read_email_thread"
                | "gmail.batch_read_email"
                | "gmail.list_labels"
                | "gmail.list_drafts"
                | "slack.slack_search_public_and_private"
                | "slack.slack_search_public"
                | "slack.slack_read_channel"
                | "slack.slack_read_thread"
                | "slack.slack_search_users"
                | "slack.slack_search_channels"
                | "slack.slack_read_user_profile"
                | "notion.search"
                | "notion.fetch"
                | "notion.notion_search"
                | "notion.notion-search"
                | "notion.notion-fetch"
                | "notion.notion_fetch"
                | "github.search_issues"
                | "github.search_prs"
                | "github.search"
                | "github.fetch_pr"
                | "github.fetch_issue"
                | "github.fetch_file"
                | "github.fetch_issue_comments"
                | "github.fetch_pr_comments"
                | "github.get_pr_diff"
                | "github.get_pr_statuses"
                | "github.search_repositories"
                | "google_calendar.search_events"
                | "google_calendar.read_event"
                | "google_calendar.list_calendars"
                | "google_calendar.get_availability"
        )
}

struct App<'a> {
    service: &'static str,
    origin: &'static str,
    binding: String,
    tools: Vec<(&'a str, &'a Value)>,
}
impl Catalog {
    fn app(&self, service: &str) -> Result<App<'_>> {
        let &(service, prefix, label, origin) = SERVICES.iter().find(|s| s.0 == service).ok_or(Fault::missing("service"))?;
        let mut binding = None;
        let mut tools = vec![];
        for (name, t) in self.client.tools.as_object().ok_or("No Codex tools.")? {
            let m = &t["_meta"];
            if name.split_once('.').is_none_or(|(p, _)| p != prefix)
                || m["connector_name"] != label
                || t["name"] != name.as_str()
                || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            {
                continue;
            }
            let link = m["link_id"].as_str().filter(|s| !s.is_empty()).ok_or("Could not identify the connected account.")?;
            let id = m["connector_id"].as_str().ok_or("Could not identify the app.")?;
            let key = paths::key(&json!([self.plan, self.path, id, link]).to_string());
            if binding.replace(key.clone()).is_some_and(|b| b != key) {
                return Err("More than one account is connected.".into());
            }
            tools.push((name.as_str(), t));
        }
        tools.sort_by_key(|(name, _)| *name);
        Ok(App { service, origin, binding: binding.ok_or("Not connected in Codex.")?, tools })
    }
}
fn front(caller: Caller) -> Result<()> {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user can choose apps."));
    }
    Ok(())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    task: Option<String>,
    project: Option<String>,
    #[serde(default)]
    refresh: bool,
}

fn list(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    front(caller)?;
    let a: List = args(arg)?;
    let catalog = catalog(ws, a.refresh);
    let db = ws.store.read();
    if let Some(task) = &a.task {
        tasks::one(&db, task)?;
    }
    SERVICES
        .iter()
        .map(|&(service, _, _, _)| {
            let mut item = json!({"service":service,"via":"codex","mode":"none","read":[],"ask":[]});
            match catalog.as_ref().map_err(|e| e.message.clone()).and_then(|c| c.app(service).map(|app| (app, c)).map_err(|e| e.message)) {
                Ok((app, c)) => {
                    item["binding"] = json!(app.binding);
                    item["account"] = json!(c.client.account);
                    item["origin"] = json!(app.origin);
                    let of = |sql, id: &Option<String>| id.clone().map(|id| (sql, id));
                    if let Some((sql, id)) = of("SELECT mode FROM app_right WHERE task=? AND service=? AND binding=?", &a.task)
                        .or_else(|| of("SELECT mode FROM app_project WHERE project=? AND service=? AND binding=?", &a.project))
                    {
                        item["mode"] = db
                            .query_row(sql, params![id, app.service, app.binding], |r| r.get::<_, String>(0))
                            .optional()?
                            .map(Value::String)
                            .unwrap_or(json!("none"));
                    }
                    for (name, t) in app.tools {
                        item[if read(name, t) { "read" } else { "ask" }].as_array_mut().unwrap().push(json!(name));
                    }
                }
                Err(why) => item["why"] = json!(why),
            }
            Ok(item)
        })
        .collect::<Result<Vec<_>>>()
        .map(Value::Array)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Allow {
    task: Option<String>,
    project: Option<String>,
    service: String,
    mode: String,
    binding: Option<String>,
}

fn allow(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    front(caller)?;
    let a: Allow = args(arg)?;
    if !SERVICES.iter().any(|s| s.0 == a.service) || !matches!(a.mode.as_str(), "none" | "read" | "ask") {
        return Err(Fault::new("arguments", "Choose a service and none, read or ask."));
    }
    let c = if a.mode == "none" { None } else { Some(LIVE.try_lock().ok().and_then(|l| l.clone()).ok_or("List the apps first.")?) };
    let _guard = super::asks::DISPATCH.lock().unwrap();
    ws.change(|tx, changes| {
        let (table, column, id) = match (&a.task, &a.project) {
            (Some(task), None) => {
                if tasks::one(tx, task)?["archived"] == true {
                    return Err(Fault::new("stale", "This task is archived."));
                }
                ("app_access", "task", task)
            }
            (None, Some(project)) => ("app_project", "project", project),
            _ => return Err(Fault::new("arguments", "Choose a task or a project.")),
        };
        if let Some(c) = c {
            let app = c.app(&a.service)?;
            let (path, account) = plan(tx)?;
            if path != c.path || account != c.plan || a.binding.as_ref() != Some(&app.binding) {
                return Err(Fault::new("stale", "Check the task and connected account again."));
            }
            tx.execute(
                &format!("INSERT OR REPLACE INTO {table} VALUES(?,?,?,?,?)"),
                params![id, a.service, app.binding, a.mode, paths::random()],
            )?;
        } else {
            tx.execute(&format!("DELETE FROM {table} WHERE {column}=? AND service=?"), params![id, a.service])?;
            // Remember a no even before a project allows it, or the task moves.
            if a.task.is_some() {
                tx.execute("INSERT INTO app_access VALUES(?,?,'','none',?)", params![id, a.service, paths::random()])?;
            }
        }
        let v = json!({column:id,"service":a.service,"mode":a.mode});
        changes.add(if a.task.is_some() { format!("task:{id}") } else { "tasks".into() }, "app", &a.service, v.clone());
        changes.add("asks", "app", &a.service, v.clone());
        Ok(v)
    })
    .inspect(|_| super::asks::moved())
}
/// Everything he has allowed, whoever has it. It needs no connection to the apps.
fn access(ws: &Arc<Workspace>, _: Caller, _: Value) -> Reply {
    let db = ws.store.read();
    let mut all = db.prepare(
        "SELECT json_object('task',task,'project',NULL,'service',service,'mode',mode) FROM app_access JOIN task ON task.id=task
        WHERE mode!='none' AND NOT archived
        UNION ALL SELECT json_object('task',NULL,'project',project,'service',service,'mode',mode) FROM app_project",
    )?;
    let rows = all.query_map([], |r| r.get::<_, String>(0))?.collect::<rusqlite::Result<Vec<_>>>()?;
    rows.iter().map(|r| Ok(serde_json::from_str(r)?)).collect::<Result<Vec<_>>>().map(Value::Array)
}
