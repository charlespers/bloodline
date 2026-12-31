//! Public reads. The same read-only tab as a run, but never its login or state.
use crate::browser::light;
use crate::paths::{self, Result};
use crate::session::Session;
use crate::workspace::parts::{asks, memory::privacy};
use crate::workspace::{Module, Workspace};
use rusqlite::params;
use serde_json::{Value, json};
use std::sync::Mutex;
use url::Url;

pub const MODULE: Module = Module {
    name: "pick",
    migrations: &["CREATE TABLE page_engine(site TEXT PRIMARY KEY, engine TEXT, why TEXT NOT NULL, checked REAL NOT NULL);
        CREATE TRIGGER forget_engines AFTER INSERT ON history_forgot BEGIN DELETE FROM page_engine; END;
        CREATE TRIGGER block_engine AFTER INSERT ON site_block BEGIN DELETE FROM page_engine WHERE site=NEW.origin; END;"],
    ops: &[],
    start: |_| {},
};

/// Normalize a raw address. The daemon's own read path keeps the continuation cache now.
fn address(raw: &str) -> Result<Url> {
    let local = ["localhost", "127.", "[::1]"].iter().any(|prefix| raw.starts_with(prefix));
    let full = raw.contains("://") || !local && raw.split_once(':').is_some_and(|(_, p)| !p.starts_with(|c: char| c.is_ascii_digit()));
    let url = if full { privacy::web(raw) } else { privacy::web(&format!("{}{raw}", if local { "http://" } else { "https://" })) }
        .ok_or("read takes http and https addresses.")?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Use a public address without a sign-in.".into());
    }
    if asks::blocked(url.as_str()) {
        return Err("This read is blocked.".into());
    }
    Ok(url)
}

const ORDER: [&str; 3] = ["blood", light::NAME, "chrome"];
fn preferred(ws: &Workspace, site: &str) -> Option<&'static str> {
    let name: String = ws
        .store
        .read()
        .query_row("SELECT engine FROM page_engine WHERE site=? AND checked BETWEEN unixepoch()-86400 AND unixepoch()+1", [site], |r| {
            r.get(0)
        })
        .ok()?;
    ORDER.into_iter().find(|&e| name == e)
}
/// Which engine last worked for this site, for a caller that renders on its own rather than through `read`.
pub fn choice(ws: &Workspace, site: &str) -> Option<&'static str> {
    preferred(ws, site)
}
/// Record such a render's outcome, so later reads of the same site remember it too.
pub fn remember_choice(ws: &Workspace, url: &Url, engine: &str, why: &str) {
    remember(ws, url, Some(engine), why, crate::jobs::now());
}

/// A run can contain arbitrary code. Only use a known first address. Never replay a
/// script or switch a live tab, a saved session, or a browser doing work for him.
pub fn start(ws: &Workspace, session: &Mutex<Session>, code: &str) {
    if !session.lock().unwrap().unpicked {
        return;
    }
    let code = code.trim_start().strip_prefix("await ").unwrap_or(code.trim_start());
    let Some(arg) = code.strip_prefix("open(").or_else(|| code.strip_prefix("page.goto(")) else { return };
    let arg = arg.trim_start();
    let Some(quote @ ('\'' | '"' | '`')) = arg.chars().next() else { return };
    let Some((raw, rest)) = arg[1..].split_once(quote) else { return };
    if raw.contains(['\\', '$']) || !rest.trim_start().starts_with([',', ')']) {
        return;
    }
    let Ok(url) = address(raw) else { return };
    let Some(engine) = preferred(ws, &url.origin().ascii_serialization()) else { return };
    if engine == light::NAME && paths::which(engine).is_none() || engine == "chrome" && paths::chrome().is_err() {
        return;
    }
    let mut s = session.lock().unwrap();
    if s.unpicked && !s.saved.key.starts_with("task-") && !s.saved.key.starts_with("routine:") && !s.private() && !s.saved.his {
        s.saved.engine = engine.into();
        s.unpicked = false;
    }
}

fn remember(ws: &Workspace, url: &Url, engine: Option<&str>, why: &str, start: f64) {
    let site = url.origin().ascii_serialization();
    let _ = ws.change(|tx, _| {
        if privacy::load_rules(tx)?.page(url.as_str(), false, false, &[]).is_err() {
            return Ok(());
        }
        tx.execute(
            "INSERT OR REPLACE INTO page_engine SELECT ?1,?2,?3,?4 WHERE NOT EXISTS(SELECT 1 FROM history_forgot WHERE at>=?4)
             AND NOT EXISTS(SELECT 1 FROM site_block WHERE origin=?1)
             AND NOT EXISTS(SELECT 1 FROM page_engine WHERE site=?1 AND checked>?4)",
            params![site, engine, why, start],
        )?;
        tx.execute(
            "DELETE FROM page_engine WHERE checked<unixepoch()-86400 OR rowid IN
             (SELECT rowid FROM page_engine ORDER BY checked DESC LIMIT -1 OFFSET 128)",
            [],
        )?;
        Ok(())
    });
}

pub fn status(ws: &Workspace) -> Value {
    let rows = || -> rusqlite::Result<Vec<Value>> {
        let db = ws.store.read();
        let mut stmt =
            db.prepare("SELECT site,engine,why,checked FROM page_engine WHERE checked>=unixepoch()-86400 ORDER BY checked DESC LIMIT 20")?;
        stmt.query_map([], |r| {
            Ok(json!({
                "site": r.get::<_,String>(0)?, "engine": r.get::<_,Option<String>>(1)?,
                "why": r.get::<_,String>(2)?, "recheck": r.get::<_,f64>(3)? + 86400.
            }))
        })?
        .collect()
    };
    json!({"lightpanda":paths::which(light::NAME).is_some(),"sites":rows().unwrap_or_default()})
}
