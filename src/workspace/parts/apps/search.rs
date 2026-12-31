use super::*;
use std::sync::{
    atomic::{AtomicUsize, Ordering::Relaxed},
    mpsc,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Search {
    service: String,
    query: String,
    limit: Option<u32>,
    task: Option<String>,
}

// Bound both the time the composer waits and the work left behind. A cold
// inventory load warms the next search; never queue a stale query behind it.
static BUSY: AtomicUsize = AtomicUsize::new(0);
const SLOW: &str = "The app took too long. Try the search again.";
pub(super) fn search(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    front(caller)?;
    let a: Search = args(arg)?;
    if a.query.trim().is_empty() || a.query.len() > 512 || !SERVICES.iter().any(|s| s.0 == a.service) {
        return Err(Fault::new("arguments", "Choose a service and a short search."));
    }
    if BUSY.fetch_add(1, Relaxed) >= 4 {
        BUSY.fetch_sub(1, Relaxed);
        return Ok(json!({"items":[],"why":"Another search is still running."}));
    }
    let end = Instant::now() + Duration::from_millis(850);
    let (tx, rx) = mpsc::sync_channel(1);
    let ws = ws.clone();
    std::thread::spawn(move || {
        let _hold = ws.hold("app search");
        let result = run(&ws, a, end);
        BUSY.fetch_sub(1, Relaxed);
        let _ = tx.send(result);
    });
    let result = rx.recv_timeout(end.saturating_duration_since(Instant::now())).unwrap_or_else(|_| Err(SLOW.into()));
    Ok(match result {
        Ok(items) => json!({"items":items}),
        Err(e) => json!({"items":[],"why":e.message}),
    })
}

fn run(ws: &Workspace, a: Search, end: Instant) -> Reply {
    let c = catalog(ws, false)?;
    let app = c.app(&a.service)?;
    let limit = a.limit.unwrap_or(5).clamp(1, 8);
    let q = a.query.trim();
    let (name, args) = match app.service {
        "gmail" => ("gmail.search_emails", json!({"query":q,"max_results":limit})),
        "github" => ("github.search_prs", json!({"query":q,"topn":limit})),
        "calendar" => ("google_calendar.search_events", json!({"query":q,"max_results":limit})),
        "slack" => ("slack.slack_search_public_and_private", json!({"keywords":q.split_whitespace().collect::<Vec<_>>(),"limit":limit})),
        _ => (
            ["notion.search", "notion.notion_search", "notion.notion-search"]
                .into_iter()
                .find(|name| app.tools.iter().any(|t| t.0 == *name))
                .ok_or("No Notion search tool.")?,
            json!({"query":q}),
        ),
    };
    if !app.tools.iter().any(|(n, t)| *n == name && read(n, t)) {
        return Err("No known read-only search for this app.".into());
    }
    let check = || {
        if super::super::asks::paused() {
            return Err(Fault::new("paused", "Agents are paused."));
        }
        if let Some(task) = &a.task {
            call::permission(ws, task, &app, &c).map_err(|_| "Allow this app for the task first.")?;
        } else {
            // The user's own @ search is not a grant to any model.
            let db = ws.store.read();
            if plan(&db)? != (c.path.clone(), c.plan.clone())
                || db.query_row("SELECT EXISTS(SELECT 1 FROM site_block WHERE origin=?)", [app.origin], |r| r.get::<_, bool>(0))?
            {
                return Err("Check the connected account and blocked sites.".into());
            }
        }
        Ok(())
    };
    check()?;
    if Instant::now() >= end {
        return Err(SLOW.into());
    }
    let result = c.client.call(name, args, || Instant::now() < end && check().is_ok())?;
    check()?;
    if result["isError"] == true {
        return Err("The app refused this search.".into());
    }
    let data: Value = serde_json::from_str(&call::text(&result)).map_err(|_| "The app did not return a list of items.")?;
    let rows = data
        .as_array()
        .or_else(|| ["emails", "issues", "events", "results", "matches", "messages"].iter().find_map(|k| data[*k].as_array()))
        .or_else(|| data["messages"]["matches"].as_array())
        .ok_or("Could not read the app's search format.")?;
    let items: Vec<_> = rows.iter().filter_map(|row| item(app.service, row)).take(limit as usize).collect();
    if items.is_empty() && !rows.is_empty() {
        return Err("No usable item ids in the search result.".into());
    }
    Ok(Value::Array(items))
}

fn item(service: &str, row: &Value) -> Option<Value> {
    let find = |keys: &[&str]| keys.iter().find_map(|k| row[*k].as_str().filter(|s| !s.trim().is_empty()));
    let id =
        find(&["id", "display_url", "permalink", "url", "ts"]).map(String::from).or_else(|| row["id"].as_u64().map(|n| n.to_string()))?;
    if id.len() > 1024 {
        return None;
    }
    let title = find(&["subject", "summary", "title", "display_title", "text", "name"]).unwrap_or("Untitled");
    let time = ["start", "email_ts", "ts", "updated_at", "last_edited_time", "created_at"].iter().find_map(|k| {
        let v = &row[*k];
        let number = v.as_f64().or_else(|| v.as_str()?.parse::<f64>().ok());
        if let Some(n) = number.filter(|n| n.is_finite()) {
            return Some(if n > 1e12 { n / 1000. } else { n });
        }
        Some(v.as_str()?.parse::<jiff::Timestamp>().ok()?.as_second() as f64)
    });
    let text = find(&["snippet", "text", "description"]).unwrap_or("");
    Some(
        json!({"service":service,"title":&title[..title.floor_char_boundary(240)],"id":id,"time":time,"text":&text[..text.floor_char_boundary(1024)]}),
    )
}
