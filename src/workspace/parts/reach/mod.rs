//! One private origin. Serve terminates TLS and writes to a Unix socket in our private state folder.
//! The QR carries no key: on iOS, pairing has to happen *after* opening the Home Screen app.
mod hook;
mod http;
mod push;

use super::desk;
use crate::jobs::now;
use crate::paths;
use crate::workspace::{Caller, Fault, Module, Op, Reply, Workspace, bridge};
use qrcode::{QrCode, render::unicode::Dense1x2};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::process::Command;
use std::sync::Arc;

pub const MODULE: Module = Module {
    name: "reach",
    migrations: &[
        "CREATE TABLE secret_phone (
        host TEXT PRIMARY KEY, until INTEGER NOT NULL, code BLOB, tries INTEGER DEFAULT 5,
        peer TEXT, pin BLOB, signing BLOB NOT NULL, endpoint TEXT, brief TEXT);",
        hook::TABLES,
    ],
    ops: &[("reach.phone", Op::Slow(configure)), ("reach.hook", Op::Slow(hook::configure))],
    start: |ws| {
        if let Err(e) = http::sync(ws) {
            eprintln!("Phone: {}", e.message)
        }
    },
};

fn socket() -> paths::Result<std::path::PathBuf> {
    Ok(paths::socket()?.with_extension("reach"))
}

pub fn command(words: Vec<String>) -> paths::Result<bool> {
    let path = socket()?;
    let path = path.to_string_lossy().replace('\'', "'\\''");
    match words.first().map(String::as_str) {
        Some("pair") => {
            let host = host()?;
            let reply = bridge::once("reach.phone", json!({"host":host}))?;
            let url = format!("https://{host}/");
            let qr = QrCode::new(&url).map_err(|e| e.to_string())?.render::<Dense1x2>().build();
            println!(
                "Once, on an unused port, run:\n  sudo tailscale serve --bg --https=8443 'unix:{}'\n\nScan this with your phone. On iPhone, add it to the Home Screen and open it there.\n{url}\n\x1b[30;107m{qr}\x1b[0m\nPair with {} within five minutes. This replaces any earlier phone for one day.",
                path,
                reply["code"].as_str().unwrap_or_default()
            );
        }
        Some("off") => {
            bridge::once("reach.phone", json!({"off":true}))?;
            println!("Phone access ended. To remove Serve too: sudo tailscale serve --https=8443 off");
        }
        None => {
            let state = bridge::once("reach.phone", json!({}))?;
            println!(
                "Connect both devices with Tailscale. Reserve HTTPS port 8443 for bloodline. Never use Funnel.\nRun bloodline phone pair to connect for one day, or bloodline phone off to revoke.\nApple or Google carries only an empty alert."
            );
            if let Some(until) = state["until"].as_i64().filter(|t| *t > 0) {
                let what = if state["paired"] == 0 {
                    "Waiting for a phone"
                } else if state["alerts"] == 0 {
                    "Paired without alerts"
                } else {
                    "Paired with alerts"
                };
                println!("{what}. {} minutes left.", (until - now() as i64 + 59) / 60)
            } else {
                println!("Phone access is off.")
            }
        }
        _ => return Err("Use bloodline phone [pair | off].".into()),
    }
    Ok(true)
}

/// This computer's name in his private network.
fn host() -> paths::Result<String> {
    let out = Command::new("tailscale").args(["status", "--json"]).output().map_err(|_| "Install Tailscale on both devices first.")?;
    let status: Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
    let name = status["Self"]["DNSName"].as_str().filter(|n| out.status.success() && !n.is_empty()).ok_or("Connect Tailscale first.")?;
    Ok(format!("{}:8443", name.trim_end_matches('.')))
}
/// What the panel shows to pair one: how far Tailscale is, and the one command that needs his password.
fn ready() -> paths::Result<Value> {
    let path = socket()?.to_string_lossy().into_owned();
    let serve = format!("sudo tailscale serve --bg --https=8443 'unix:{}'", path.replace('\'', "'\\''"));
    let served = Command::new("tailscale").args(["serve", "status", "--json"]).output();
    let served = served.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(&path));
    Ok(match host() {
        Err(why) => json!({"installed":paths::which("tailscale").is_some(),"why":why}),
        Ok(host) => {
            let url = format!("https://{host}/");
            let code = QrCode::new(&url).map_err(|e| e.to_string())?;
            let dark =
                code.to_colors().chunks(code.width()).map(|r| r.iter().map(|c| c.select('1', '0')).collect::<String>()).collect::<Vec<_>>();
            json!({"installed":true,"host":host,"url":url,"qr":dark,"serve":serve,"served":served})
        }
    })
}

fn check_host(host: &str) -> Result<(), Fault> {
    if !host.ends_with(".ts.net:8443")
        || !host.strip_suffix(":8443").unwrap_or_default().bytes().all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
    {
        return Err("Use your Tailscale DNS name and :8443.".into());
    }
    Ok(())
}
fn configure(ws: &Arc<Workspace>, caller: Caller, a: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can pair a phone."));
    }
    if let Some(host) = a["host"].as_str() {
        check_host(host)?;
        let code = format!("{:08}", u64::from_str_radix(&paths::random(), 16).unwrap() % 100_000_000);
        let signing = push::new_key()?;
        ws.change(|db, c| {
            db.execute("DELETE FROM secret_phone", [])?;
            db.execute(
                "INSERT INTO secret_phone(host,until,code,signing) VALUES(?,unixepoch()+300,?,?)",
                params![host, &Sha256::digest(&code)[..], signing],
            )?;
            c.add("reach", "phone", "local", json!({"pairing":true}));
            Ok(())
        })?;
        http::sync(ws)?;
        return Ok(json!({"code":code}));
    }
    if a["ready"] == true {
        return Ok(ready()?);
    }
    if a["off"] == true {
        ws.change(|db, c| {
            db.execute("DELETE FROM secret_phone", [])?;
            c.add("reach", "phone", "local", Value::Null);
            Ok(())
        })?;
        http::sync(ws)?;
    }
    Ok(ws
        .store
        .read()
        .query_row(
            "SELECT json_object('until',until,'paired',peer IS NOT NULL,'alerts',endpoint IS NOT NULL,'peer',peer)
        FROM secret_phone WHERE until>unixepoch()",
            [],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(json!({"until":0,"paired":0,"alerts":0})))
}

fn denied() -> Fault {
    Fault::new("unpaired", "Pair again at the desk. Run bloodline phone pair.")
}
fn pair(ws: &Workspace, host: &str, peer: &str, a: Value) -> Reply {
    let code = a["code"].as_str().ok_or_else(denied)?;
    let key = format!("{}{}{}{}", paths::random(), paths::random(), paths::random(), paths::random());
    let paired = ws.change(|db, c| {
        let n = db.execute(
            "UPDATE secret_phone SET code=NULL,peer=?,pin=?,until=unixepoch()+86400,
                brief=(SELECT id FROM routine_digest ORDER BY rowid DESC LIMIT 1)
            WHERE host=? AND until>unixepoch() AND tries>0 AND code=?",
            params![peer, &Sha256::digest(&key)[..], host, &Sha256::digest(code)[..]],
        )?;
        if n == 0 {
            db.execute("UPDATE secret_phone SET tries=tries-1 WHERE code IS NOT NULL AND tries>0", [])?;
        } else {
            c.add("reach", "phone", "local", json!({"paired":true}));
        }
        Ok(n)
    })?;
    if paired == 0 {
        return Err(denied());
    }
    Ok(json!({"key":key}))
}
fn away() -> bool {
    desk::quiet() == Some("away")
}

fn phone(ws: &Arc<Workspace>, path: &str, host: &str, peer: &str, key: &str, a: Value) -> Reply {
    if path == "/pair" {
        return pair(ws, host, peer, a);
    }
    let pin = Sha256::digest(key);
    let auth = |db: &rusqlite::Connection| {
        db.query_row(
            "SELECT until FROM secret_phone WHERE host=? AND peer=? AND pin=? AND until BETWEEN unixepoch()+1 AND unixepoch()+86400",
            params![host, peer, &pin[..]],
            |r| r.get::<_, i64>(0),
        )
        .map_err(|_| denied())
    };
    let until = auth(&ws.store.read())?;
    let call = |op, arg| ws.call(Caller::Front, op, arg);
    match path {
        "/list" => {
            let seq = http::wait(a["after"].as_str(), until);
            auth(&ws.store.read())?;
            if a["after"] == seq {
                return Ok(Value::Null);
            }
            let lock = desk::lock_id();
            let tasks = if a["tasks"] == true {
                let mut tasks = call("task.list", json!({"limit":1000}))?;
                for task in tasks.as_array_mut().into_iter().flatten() {
                    if let Some(fields) = task.as_object_mut() {
                        fields.retain(|name, _| matches!(name.as_str(), "id" | "state" | "title" | "engine" | "access"));
                    }
                }
                tasks
            } else {
                Value::Null
            };
            let (public, alerts) = push::settings(ws, &pin)?;
            // Changes to a task need not reload a long card or two 180 KB briefs.
            // Sample the immutable card hashes before loading, not after.
            let before = ws.store.seq()?;
            let ids: String = ws.store.read().query_row(
                "SELECT json_array(?1,(SELECT group_concat(hash) FROM ask WHERE ?1!=0 AND state='open'),
                 (SELECT id FROM routine_digest ORDER BY rowid DESC LIMIT 1))",
                [lock as i64],
                |r| r.get(0),
            )?;
            let version = format!("{:x}", Sha256::digest(ids));
            let mut list = json!({"seq":seq,"away":lock!=0,"lock":lock.to_string(),"until":until,"public":public,"alerts":alerts,
                "tasks":tasks,"paused":super::asks::paused(),"version":version});
            if a["known"] != version {
                list["asks"] = if lock != 0 { call("ask.list", json!({}))? } else { json!([]) };
                list["briefs"] = call("routine.digest", json!({"action":"list","limit":2}))?;
                if before != ws.store.seq()? {
                    list["version"] = Value::Null;
                }
            }
            if desk::lock_id() != lock {
                return Err(Fault::new("stale", "The screen lock changed."));
            }
            Ok(list)
        }
        "/pause" => call("agents.pause", json!({})),
        "/line" | "/stop" => {
            #[derive(serde::Deserialize)]
            #[serde(deny_unknown_fields)]
            struct Line {
                id: String,
                text: Option<String>,
                nonce: Option<String>,
            }
            let Line { id, text, nonce } = crate::workspace::args(a)?;
            if super::tasks::one(&ws.store.read(), &id)?["archived"] == true {
                return Err(Fault::missing("task"));
            }
            if path == "/stop" {
                let task = call("task.stop", json!({"id":id}))?;
                return Ok(json!({"state":task["state"]}));
            }
            let text = text
                .filter(|s| {
                    !s.trim().is_empty() && s.len() <= 1024 && !s.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
                })
                .ok_or_else(|| Fault::new("arguments", "Send one line of up to 1024 bytes."))?;
            let nonce = nonce
                .filter(|s| s.len() >= 16 && paths::safe_name(s).is_ok())
                .ok_or_else(|| Fault::new("arguments", "Missing message id."))?;
            call("task.send", json!({"id":id,"text":text,"key":format!("phone:{nonce}")}))
        }
        "/alerts" => push::subscribe(ws, &pin, &a),
        "/picture" | "/answer" => {
            let check = || {
                let lock = desk::lock_id();
                if lock == 0 || a["lock"].as_str().and_then(|s| s.parse().ok()) != Some(lock) {
                    return Err(Fault::new("stale", "The screen unlocked. Check where the question is now."));
                }
                Ok(())
            };
            check()?;
            let id = &a["id"];
            let q = call("ask.get", json!({"id":id}))?;
            if q["state"] != "open" || q["hash"] != a["hash"] {
                return Err(Fault::new("stale", "This question changed or closed."));
            }
            if path == "/picture" {
                return call("blob.get", json!({"id":q["picture"],"at":a["at"]}));
            }
            let mut answer = json!({"id":id,"hash":a["hash"],"choice":a["choice"],"took":a["took"]});
            if a["text"].is_string() && a["choice"] == "text" && q["free"] == true {
                answer["text"] = a["text"].clone()
            }
            super::asks::answer_if(ws, answer, |db| {
                auth(db)?;
                check()
            })
        }
        _ => Err(Fault::missing("action")),
    }
}
