use super::super::{
    asks::{self, Ask, Choice, Kind},
    receipts,
};
use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Call {
    service: String,
    tool: Option<String>,
    arguments: Option<Value>,
}

pub fn permitted(db: &Connection, task: &str, message: Option<i64>) -> Result<Vec<String>> {
    Ok(db
        .prepare("SELECT service FROM app_right WHERE task=? AND (?2 IS NULL OR revision IN (SELECT revision FROM app_turn WHERE message=?2)) ORDER BY service")?
        .query_map(params![task,message], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?)
}
pub(super) fn permission(ws: &Workspace, task: &str, app: &App, c: &Catalog) -> Result<(String, String)> {
    if asks::paused() {
        return Err("Agents are paused.".into());
    }
    let db = ws.store.read();
    let (path, id) = plan(&db)?;
    if path != c.path || id != c.plan {
        return Err("The account changed.".into());
    }
    Ok(db.query_row(
        "SELECT CASE WHEN t.access='read' THEN 'read' ELSE a.mode END,a.revision FROM app_right a
        JOIN task t ON t.id=a.task WHERE t.id=? AND NOT t.archived AND service=? AND binding=?
        AND NOT EXISTS (SELECT 1 FROM site_block WHERE origin=?)",
        params![task, app.service, app.binding, app.origin],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}

// Identify the sender from the service when it has a known current-user
// read. Never use a recipient or account suggested by the model as identity.
fn sender(c: &Catalog, app: &App, ended: &dyn Fn() -> bool) -> Result<Option<String>> {
    let name = match app.service {
        "gmail" => "gmail.get_profile",
        "calendar" => "google_calendar.get_profile",
        "github" => "github.get_user_login",
        "slack" => "slack.slack_read_user_profile",
        _ => return Ok(None),
    };
    if !app.tools.iter().any(|(n, t)| *n == name && read(n, t)) {
        return Ok(None);
    }
    let result = c.client.call(name, json!({}), || !ended())?;
    if result["isError"] == true {
        return Err("Check the connected account.".into());
    }
    let profile: Value = serde_json::from_str(&text(&result)).unwrap_or_default();
    Ok([&profile["email"], &profile["login"], &profile["user"]["id"], &profile["id"]]
        .into_iter()
        .find_map(|s| s.as_str())
        .filter(|s| !s.is_empty() && s.len() <= 256 && !s.contains(char::is_control))
        .map(String::from))
}

fn facts(c: &Catalog, app: &App, name: &str, a: &Value) -> Result<Vec<(String, String)>> {
    let mut facts = vec![
        ("Service".into(), app.service.into()),
        ("Account".into(), format!("Codex: {} · link {}", c.client.account, &app.binding[..12])),
        ("Tool".into(), name.into()),
        ("Address".into(), app.origin.into()),
    ];
    let raw = a.to_string();
    if raw.len() > 32000
        || raw.contains(['\u{061c}', '\u{200e}', '\u{200f}'])
        || raw.chars().any(|c| matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
    {
        return Err("The request is too large or contains hidden direction changes.".into());
    }
    for key in [
        "to",
        "cc",
        "bcc",
        "recipient",
        "recipients",
        "channel_id",
        "attendees",
        "from_address",
        "repository_full_name",
        "repo_full_name",
        "thread_ts",
        "reply_message_id",
        "subject",
        "message",
        "payload",
        "text",
        "body",
    ] {
        if let Some(value) = a.get(key) {
            let label = match key {
                "to" | "channel_id" | "recipients" | "recipient" | "attendees" => "Recipient",
                "message" | "payload" | "text" | "body" => "Text",
                _ => key,
            };
            facts.push((label.into(), value.as_str().map(String::from).unwrap_or_else(|| value.to_string())));
        }
    }
    facts.push(("Arguments".into(), raw));
    Ok(facts)
}

fn question(name: &str, facts: Vec<(String, String)>) -> Ask {
    Ask {
        kind: Kind::Act,
        title: format!("Allow {name} once?"),
        facts,
        choices: [("yes", "Allow once"), ("no", "No")]
            .into_iter()
            .map(|(key, label)| Choice { key: key.into(), label: label.into(), danger: key == "yes" })
            .collect(),
        ..Default::default()
    }
}

pub fn tool(
    ws: &Arc<Workspace>,
    task: &str,
    message: Option<i64>,
    write: bool,
    input: Value,
    stopped: impl Fn() -> bool,
    review: impl FnOnce(Ask, &dyn Fn() -> bool) -> Result<String>,
) -> Reply {
    let request: Call = args(input)?;
    if stopped() || !permitted(&ws.store.read(), task, message)?.contains(&request.service) {
        return Err("App not allowed.".into());
    }
    let c = catalog(ws, false)?;
    let app = c.app(&request.service)?;
    let grant = permission(ws, task, &app, &c)?;
    if let Some(number) = message
        && !ws.store.read().prepare("SELECT 1 FROM app_turn WHERE message=? AND revision=?")?.exists(params![number, grant.1])?
    {
        return Err("The permission changed. Send a new message.".into());
    }
    let write = write && grant.0 == "ask";
    let Some(name) = request.tool else {
        let names: Vec<_> = app.tools.iter().filter(|(n, t)| write || read(n, t)).map(|(n, _)| *n).collect();
        return marked(&request.service, names.join(", "));
    };
    let (_, t) = app.tools.iter().find(|(n, _)| *n == name).ok_or("Unknown app tool.")?;
    let read = read(&name, t);
    if !read && !write {
        return Err("Read-only app.".into());
    }
    let Some(a) = request.arguments else { return marked(&name, t["inputSchema"].to_string()) };
    if !a.is_object() {
        return Err("Give arguments as an object.".into());
    }
    let ended = || stopped() || permission(ws, task, &app, &c).ok().as_ref() != Some(&grant);
    let mut receipt = None;
    let live = if read {
        c.clone()
    } else {
        let mut facts = facts(&c, &app, &name, &a)?;
        receipts::check(&ws.store.read(), &facts)?;
        let account = sender(&c, &app, &ended)?;
        if let Some(id) = &account {
            facts.insert(1, ("Connected user".into(), id.clone()));
        }
        let answer = review(question(&name, facts.clone()), &ended)?;
        // A question can stand for hours. Don't release after a relink, tool
        // change, revocation (including revoke/regrant), stop or cancellation.
        let live = catalog(ws, true)?;
        let now = live.app(&request.service)?;
        if now.binding != app.binding
            || live.client.account != c.client.account
            || live.client.tools[&name] != **t
            || ended()
            || sender(&live, &now, &ended)? != account
        {
            return Err("The request changed.".into());
        }
        receipt = Some((receipts::record(ws, &answer, &facts, false)?, answer));
        live
    };
    if ended() {
        return Err("Stopped.".into());
    }
    let result = live.client.call(&name, a, || !ended())?;
    if !result["content"].is_array() {
        return Err("No confirmation. Check the app.".into());
    }
    let ok = result["isError"] != true;
    if let Some((pending, answer)) = receipt {
        // MCP confirms a call, not an HTTP status. Keep status null.
        // On disconnect the normal receipt watcher records unknown.
        ws.change(|tx, _| {
            tx.execute(
                "UPDATE receipt SET state=?,ended=unixepoch('subsec') WHERE answer=? AND state='pending'",
                params![if ok { "sent" } else { "failed" }, answer],
            )?;
            Ok(())
        })?;
        drop(pending); // receipt watcher publishes the final row
    }
    if !ok || ended() {
        return Err("Check the app before trying again.".into());
    }
    marked(&name, text(&result))
}

// Only data, never resource links, UI directives, binary content or metadata.
pub(super) fn text(result: &Value) -> String {
    if !result["structuredContent"].is_null() {
        return result["structuredContent"].to_string();
    }
    result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v["type"] == "text")
        .filter_map(|v| v["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn marked(name: &str, mut text: String) -> Reply {
    if text.len() > 32_000 {
        text.truncate(text.floor_char_boundary(32_000));
        text.push_str("\n[Shortened. Request a smaller result.]");
    }
    Ok(json!(engines::marked("untrusted-app", name, &text)))
}
