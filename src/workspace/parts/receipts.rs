//! Write before release. No reply is not evidence that the site did nothing.
pub mod undo;
use crate::jobs::now;
use crate::paths;
use crate::workspace::{Caller, Changes, Fault, Module, Op, Reply, Workspace};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::sync::{Arc, mpsc};
use std::time::Duration;

pub const MODULE: Module = Module {
    name: "receipts",
    migrations: &[
        "CREATE TABLE receipt(id TEXT PRIMARY KEY,answer TEXT NOT NULL,task TEXT,source TEXT NOT NULL,
        made REAL NOT NULL,request TEXT NOT NULL,state TEXT NOT NULL,status INTEGER,ended REAL);
        CREATE INDEX receipt_task ON receipt(task,made);
        CREATE INDEX receipt_wait ON receipt(state);
        ALTER TABLE receipt ADD COLUMN resolved REAL;",
        undo::SCHEMA,
    ],
    ops: &[("receipt.undo", Op::Slow(undo::review)), ("receipt.list", Op::Read(list)), ("receipt.resolve", Op::Write(resolve))],
    start: |ws| {
        let _ = ws.change(|tx, changes| {
            undo::restart(tx)?;
            let mut q = tx.prepare("SELECT id FROM receipt WHERE state='pending'")?;
            let ids = q.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
            for id in ids {
                finish(tx, changes, &id, None)?;
            }
            Ok(())
        });
    },
};
const COLUMNS: &str = "id,answer,task,source,made,request,state,status,ended,resolved,undo";
fn row(r: &rusqlite::Row) -> rusqlite::Result<Value> {
    let state: String = r.get(6)?;
    let check = (state == "unknown").then_some("Check the site's sent items or order history before trying again.");
    let request: Value = serde_json::from_str(&r.get::<_, String>(5)?).unwrap_or_default();
    Ok(json!({"id":r.get::<_,String>(0)?,"answer":r.get::<_,String>(1)?,"task":r.get::<_,Option<String>>(2)?,
        "source":r.get::<_,String>(3)?,"made":r.get::<_,f64>(4)?,"request":request,"state":state,
        "status":r.get::<_,Option<u16>>(7)?,"ended":r.get::<_,Option<f64>>(8)?,"check":check,"undo":r.get::<_,Option<String>>(10)?,"resolved":r.get::<_,Option<f64>>(9)?}))
}
fn list(ws: &Arc<Workspace>, _: Caller, a: Value) -> Reply {
    let db = ws.store.read();
    let mut q = db.prepare(&format!(
        "SELECT {COLUMNS} FROM receipt WHERE (?1 IS NULL OR task=?1) AND (?2 IS NULL OR state=?2)
        AND (?3 IS NULL OR made<?3) AND (?4 IS NULL OR instr(lower(source||' '||request),?4)) ORDER BY made DESC LIMIT 100"
    ))?;
    let mut items = vec![];
    let mut size = 0;
    let words = a["query"].as_str().map(str::to_lowercase);
    for r in q.query_map(params![a["task"].as_str(), a["state"].as_str(), a["before"].as_f64(), words], row)? {
        let r = r?;
        size += r.to_string().len();
        if size > 850000 && !items.is_empty() {
            break;
        }
        items.push(r);
    }
    if let (Some(task), None, None, None) = (a["task"].as_str(), a["state"].as_str(), a["before"].as_f64(), words) {
        items.extend(unsent(&db, task)?);
        items.sort_by(|a, b| b["made"].as_f64().unwrap_or_default().total_cmp(&a["made"].as_f64().unwrap_or_default()));
    }
    Ok(Value::Array(items))
}
/// He said yes, and the request that was held for it never left. Only a held request can do that: a yes to reading, to a file, a link,
/// a sign-in or a command sends nothing, so nothing is missing after it. Right after his yes the receipt is still being written,
/// so this says something only once the task has stopped working.
fn unsent(db: &Connection, task: &str) -> Result<Vec<Value>, Fault> {
    let mut q = db.prepare(
        "SELECT id,source,closed,coalesce(edited,json_extract(body,'$.facts')) FROM ask WHERE task=? AND state='answered' AND choice='yes'
        AND json_extract(body,'$.kind')='act' AND json_extract(body,'$.facts[0][0]')='Method' AND json_extract(body,'$.facts[1][0]')='Address'
        AND NOT EXISTS(SELECT 1 FROM receipt WHERE answer=ask.id)",
    )?;
    let rows = q.query_map([task], |r| {
        let (id, request): (String, String) = (r.get(0)?, r.get(3)?);
        Ok(json!({"id":id,"answer":id,"task":task,"source":r.get::<_,String>(1)?,"made":r.get::<_,f64>(2)?,"state":"unsent",
            "request":serde_json::from_str::<Value>(&request).unwrap_or_default(),"status":null,"ended":null,"check":null,"undo":null,"resolved":null}))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
pub(super) fn tell(db: &Connection, c: &mut Changes, id: &str) -> Result<(), Fault> {
    let r = db.query_row(&format!("SELECT {COLUMNS} FROM receipt WHERE id=?"), [id], row)?;
    if let Some(task) = r["task"].as_str() {
        c.add(format!("task:{task}"), "receipt", id, r.clone())
    }
    c.add("asks", "receipt", id, r);
    Ok(())
}
pub(super) fn finish(db: &Connection, c: &mut Changes, id: &str, status: Option<u16>) -> Result<(), Fault> {
    let state = match status {
        None => "unknown",
        Some(200..400) => "sent",
        Some(_) => "failed",
    };
    db.execute("UPDATE receipt SET state=?,status=?,ended=? WHERE id=? AND state='pending'", params![state, status, now(), id])?;
    tell(db, c, id)
}

pub fn record(ws: &Arc<Workspace>, answer: &str, facts: &[(String, String)], granted: bool) -> Result<mpsc::Sender<u16>, Fault> {
    named(ws, answer, facts, granted).map(|(_, tx)| tx)
}
pub fn named(ws: &Arc<Workspace>, answer: &str, facts: &[(String, String)], granted: bool) -> Result<(String, mpsc::Sender<u16>), Fault> {
    let id = format!("r{}", paths::random());
    let request = json!(facts).to_string();
    ws.change(|tx, c| {
        if super::asks::paused() {
            return Err(Fault::new("paused", "Agents are paused."));
        }
        check(tx, facts)?;
        if granted {
            super::asks::consume(tx, c, answer)?;
        }
        let n = tx.execute(
            "INSERT INTO receipt(id,answer,task,source,made,request,state)
            SELECT ?,id,task,source,?,?,'pending' FROM ask WHERE id=? AND state='answered' AND choice='yes'
            AND json_extract(body,'$.kind')='act'
            AND (task IS NULL OR task IN (SELECT id FROM task WHERE NOT archived AND state NOT IN ('done','stopped')))
            AND (? OR (closed>=? AND coalesce(edited,json_extract(body,'$.facts'))=? AND NOT EXISTS(SELECT 1 FROM receipt WHERE answer=ask.id)))",
            params![id, now(), request, answer, granted, now() - 60., request],
        )?;
        if n != 1 {
            return Err(Fault::missing("approval"));
        }
        tell(tx, c, &id)
    })?;
    let (tx, rx) = mpsc::channel();
    let (ws, hold) = (ws.clone(), ws.hold("receipt"));
    let receipt = id.clone();
    std::thread::spawn(move || {
        let status = rx.recv_timeout(Duration::from_secs(60)).ok();
        let _ = ws.change(|db, c| finish(db, c, &id, status));
        drop(hold);
    });
    Ok((receipt, tx))
}

// Match even across tasks and nonce changes. Do this again in the write
// transaction: two tabs may have started asking before either released.
pub fn check(db: &Connection, facts: &[(String, String)]) -> Result<(), Fault> {
    let address = &facts.iter().find(|(key, _)| key == "Address").ok_or(Fault::missing("destination"))?.1;
    if db.query_row("SELECT EXISTS(SELECT 1 FROM site_block WHERE origin=?)", [crate::session::origin(address)], |r| r.get::<_, bool>(0))? {
        return Err(Fault::new("blocked", "This site is blocked."));
    }
    let waiting: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM receipt,json_each(request) f
        WHERE receipt.state IN ('pending','unknown') AND json_extract(f.value,'$[0]')='Address'
        AND json_extract(f.value,'$[1]') IN (?1,?2))",
        // After he has forgotten the site, only this is left of the address.
        [address, &paths::key(address)],
        |r| r.get(0),
    )?;
    if waiting {
        return Err(Fault::new(
            "unconfirmed",
            "An earlier request to this address has no confirmation. Check the site and the receipt first.",
        ));
    }
    Ok(())
}
fn resolve(ws: &Arc<Workspace>, caller: Caller, a: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only the user can confirm the result."));
    }
    let id = a["id"].as_str().ok_or(Fault::missing("receipt"))?;
    let Some(outcome @ ("sent" | "not-sent")) = a["outcome"].as_str() else {
        return Err(Fault::new("arguments", "Check the site. Choose sent or not-sent."));
    };
    ws.change(|tx, c| {
        if tx.execute("UPDATE receipt SET state=?,resolved=? WHERE id=? AND state='unknown'", params![outcome, now(), id])? != 1 {
            return Err(Fault::new("stale", "That receipt is not waiting for confirmation."));
        }
        tell(tx, c, id)?;
        Ok(json!({}))
    })
}

#[test]
fn an_address_that_was_forgotten_still_may_not_be_sent_to_twice() {
    let (_turn, _home) = paths::own_home();
    let ws = Workspace::open().unwrap();
    let to = |address: &str| vec![("Address".to_string(), address.to_string())];
    let left = json!([["Address", paths::key("https://shop.example/pay")]]).to_string();
    let sql = "INSERT INTO receipt(id,answer,source,made,request,state) VALUES('r','a','forgotten',1,?,'unknown')";
    ws.store.read().execute(sql, [left]).unwrap();
    assert_eq!(check(&ws.store.read(), &to("https://shop.example/pay")).unwrap_err().code, "unconfirmed");
    assert!(check(&ws.store.read(), &to("https://shop.example/other")).is_ok());
}

#[test]
fn only_a_held_request_he_said_yes_to_can_be_missing() {
    let (_turn, _home) = paths::own_home();
    let ws = Workspace::open().unwrap();
    let held = json!([["Method", "POST"], ["Address", "https://claims.example/file"], ["Request.total", "276"]]);
    let file =
        json!([["Page", "https://claims.example"], ["Destination", "https://claims.example/file"], ["File", "a.pdf"], ["Bytes", "9"]]);
    let link = json!([["Page", "https://claims.example"], ["Address", "https://claims.example/next"]]);
    let command = json!([["Folder", "/work"], ["Command", "npm test"]]);
    // What he was asked, his answer, the receipt there is, and what he reads of it.
    type Row<'a> = (&'a str, &'a str, &'a Value, &'a str, Option<&'a str>, &'a str);
    let table: &[Row] = &[
        ("sent", "act", &held, "yes", Some("sent"), "sent"),
        ("refused", "act", &held, "yes", Some("failed"), "failed"),
        ("no reply", "act", &held, "yes", Some("unknown"), "unknown"),
        ("on its way", "act", &held, "yes", Some("pending"), "pending"),
        ("settled", "act", &held, "yes", Some("not-sent"), "not-sent"),
        ("gone", "act", &held, "yes", None, "unsent"),
        ("no", "act", &held, "no", None, ""),
        ("file", "act", &file, "yes", None, ""),
        ("link", "act", &link, "yes", None, ""),
        ("command", "act", &command, "yes", None, ""),
        ("sign-in", "sign-in", &json!([]), "yes", None, ""),
        ("take over", "takeover", &json!([["Site", "https://claims.example"]]), "yes", None, ""),
        ("secret", "secret", &json!([]), "text", None, ""),
        ("reading", "question", &json!([]), "task", None, ""),
        ("choice", "question", &json!([]), "yes", None, ""),
    ];
    for (name, kind, facts, choice, receipt, _) in table {
        let body = json!({"kind":kind,"facts":facts}).to_string();
        let sql = "INSERT INTO ask(id,state,source,task,made,hash,body,choice,closed) VALUES(?1,'answered','task:t','t',1,'h',?2,?3,2)";
        ws.store.read().execute(sql, params![name, body, choice]).unwrap();
        if let Some(state) = receipt {
            let sql = "INSERT INTO receipt(id,answer,task,source,made,request,state) VALUES('r'||?1,?1,'t','task:t',3,?2,?3)";
            ws.store.read().execute(sql, params![name, facts.to_string(), state]).unwrap();
        }
    }
    let said = list(&ws, Caller::Front, json!({"task":"t"})).unwrap();
    for (name, .., expect) in table {
        let got: Vec<_> = said.as_array().unwrap().iter().filter(|r| r["answer"] == *name).map(|r| r["state"].as_str().unwrap()).collect();
        assert_eq!(got, if expect.is_empty() { vec![] } else { vec![*expect] }, "{name}");
    }
    // What went out in general is a list of what went out.
    assert!(!list(&ws, Caller::Front, json!({})).unwrap().to_string().contains("unsent"));
}
