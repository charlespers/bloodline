//! Pictures, PDFs and page texts, which are too long for one message. Kept as files, and named by an id.
use crate::paths::{self, Result as Plain};
use crate::script::decode;
use crate::workspace::{Caller, Fault, Module, Op, Reply, Workspace, args};
use serde::Deserialize;
use serde_json::{Value, json};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

/// In bytes, before base64. A front end sends and gets parts no larger than this.
const PART: usize = 128 * 1024;
const LARGEST: u64 = 64 << 20;

pub const MODULE: Module = Module {
    name: "blobs",
    migrations: &[
        "CREATE TABLE blob (id TEXT PRIMARY KEY, type TEXT NOT NULL, name TEXT NOT NULL, size INTEGER NOT NULL, whole INTEGER NOT NULL,
        kept INTEGER NOT NULL DEFAULT 0, at REAL NOT NULL);",
    ],
    ops: &[("blob.put", Op::Slow(put)), ("blob.get", Op::Read(get))],
    start: |ws| {
        let ws = ws.clone();
        std::thread::spawn(move || {
            loop {
                let _ = tidy(&ws);
                std::thread::sleep(Duration::from_secs(6 * 3600));
            }
        });
    },
};

fn file(id: &str) -> Plain<PathBuf> {
    let dir = paths::state().join("blobs");
    paths::private_dir(&dir)?;
    Ok(dir.join(paths::safe_name(id)?))
}
/// For other modules: keeps this, and gives its id. `kept` ones stay until `drop`, others for a day.
#[allow(dead_code)]
pub fn keep(ws: &Workspace, kind: &str, name: &str, data: &[u8], kept: bool) -> Result<String, Fault> {
    let id = paths::random();
    paths::write_private(&file(&id)?, data)?;
    let row = rusqlite::params![id, kind, name, data.len() as i64, kept];
    ws.store.read().execute("INSERT INTO blob VALUES (?, ?, ?, ?, 1, ?, unixepoch())", row)?;
    Ok(id)
}
#[allow(dead_code)]
pub fn path(id: &str) -> Plain<PathBuf> {
    file(id)
}
/// The first part has no id and gets one. The last has `"last": true`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Put {
    id: Option<String>,
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    name: String,
    /// Where this part begins.
    #[serde(default)]
    at: u64,
    data: String,
    #[serde(default)]
    last: bool,
}
fn put(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    let a: Put = args(arg)?;
    let data = decode(&a.data)?;
    if data.len() > PART || a.at > LARGEST - data.len() as u64 {
        return Err(Fault::new("large", "A part can be 128 KB, and all of it 64 MB."));
    }
    let size = (a.at + data.len() as u64) as i64;
    let id = a.id.clone().unwrap_or_else(paths::random);
    let path = file(&id)?;
    let db = ws.store.read();
    if a.id.is_some() {
        let offset = db.query_row("SELECT size FROM blob WHERE id = ? AND NOT whole", [&id], |r| r.get::<_, i64>(0))? as u64;
        let mut f = fs::OpenOptions::new().write(true).open(path).map_err(|e| e.to_string())?;
        if offset != a.at || f.metadata().map_err(|e| e.to_string())?.len() < offset {
            return Err("Send the parts in order.".into());
        }
        f.seek(SeekFrom::Start(offset)).and_then(|_| f.write_all(&data)).and_then(|_| f.set_len(size as u64)).map_err(|e| e.to_string())?;
        db.execute("UPDATE blob SET size = ?, whole = ? WHERE id = ?", rusqlite::params![size, a.last, id])?;
    } else if a.at == 0 {
        paths::write_private(&path, &data)?;
        db.execute("INSERT INTO blob VALUES (?, ?, ?, ?, ?, 0, unixepoch())", rusqlite::params![id, a.kind, a.name, size, a.last])?;
    } else {
        return Err("Send the first part at zero.".into());
    }
    Ok(json!({ "id": id, "size": size }))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Get {
    id: String,
    #[serde(default)]
    at: u64,
}
fn get(ws: &Arc<Workspace>, _: Caller, arg: Value) -> Reply {
    let a: Get = args(arg)?;
    let (kind, name, size): (String, String, i64) =
        ws.store
            .read()
            .query_row("SELECT type, name, size FROM blob WHERE id = ? AND whole", [&a.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let mut f = fs::File::open(file(&a.id)?).map_err(|e| e.to_string())?;
    if f.metadata().map_err(|e| e.to_string())?.len() != size as u64 {
        return Err("The file is incomplete.".into());
    }
    let mut data = Vec::new();
    f.seek(SeekFrom::Start(a.at)).and_then(|_| f.take(PART as u64).read_to_end(&mut data)).map_err(|e| e.to_string())?;
    let last = a.at + data.len() as u64 >= size as u64;
    Ok(json!({ "type": kind, "name": name, "size": size, "at": a.at, "data": encode(&data), "last": last }))
}
pub fn encode(data: &[u8]) -> String {
    const SIGNS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for three in data.chunks(3) {
        let n = three.iter().fold(0u32, |n, b| n << 8 | *b as u32) << (8 * (3 - three.len()));
        for i in 0..4 {
            out.push(if i <= three.len() { SIGNS[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' })
        }
    }
    out
}
fn tidy(ws: &Workspace) -> Result<(), Fault> {
    let old: Vec<String> = {
        let db = ws.store.read();
        let mut ask = db.prepare("SELECT id FROM blob WHERE NOT kept AND at < unixepoch() - 86400")?;
        ask.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
    };
    for id in old {
        let _ = fs::remove_file(file(&id)?);
        ws.store.read().execute("DELETE FROM blob WHERE id = ?", [&id])?;
    }
    Ok(())
}
#[test]
fn what_is_encoded_decodes_to_the_same() {
    for n in 0..50 {
        let data: Vec<u8> = (0..n).map(|i| (i * 37 + 200) as u8).collect();
        assert_eq!(decode(&encode(&data)).unwrap(), data);
    }
}
