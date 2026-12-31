//! Copy only site settings, never Preferences as a whole. In particular,
//! extensions, notification grants, payment details and sync don't move.
use super::{allowed, note, read};
use crate::paths::{self, TempDir};
use rusqlite::Connection;
use rusty_leveldb::{DB, LdbIterator, Options};
use serde_json::{Value, json};
use std::{collections::HashSet, fs, io, path::Path};

pub(super) fn take(
    from: &Path,
    to: &Path,
    prefs: &mut Value,
    result: &mut Value,
    preview: bool,
    progress: &dyn Fn(&str),
) -> paths::Result<()> {
    progress("Site settings");
    let source = read(&from.join("Preferences")).unwrap_or_default();
    super::extensions::take(from, to.parent().unwrap(), &source, result, preview)?;
    let zoom = &source["partition"]["per_host_zoom_levels"];
    if let Some(partitions) = zoom.as_object() {
        let n: usize = partitions.values().filter_map(Value::as_object).map(|p| p.len()).sum();
        result["counts"]["Site zoom levels"] = n.into();
        prefs["partition"] = json!({"per_host_zoom_levels":zoom});
    }
    let mut n = 0;
    for (permission, sites) in source["profile"]["content_settings"]["exceptions"].as_object().into_iter().flatten() {
        for (pair, rule) in sites.as_object().into_iter().flatten() {
            // Don't re-grant camera, microphone, location or notifications.
            if (rule["setting"] == 2
                || (rule["setting"] == 1 && matches!(permission.as_str(), "cookies" | "javascript" | "images" | "sound")))
                && (pair.starts_with("https://") || pair.starts_with("http://"))
            {
                prefs["profile"]["content_settings"]["exceptions"][permission][pair] = rule.clone();
                n += 1;
            }
        }
    }
    result["counts"]["Site permissions"] = n.into();
    if from.join("Web Data").is_file() {
        match web(from, to, preview) {
            Ok((searches, addresses)) => {
                result["counts"]["Search engines"] = searches.into();
                result["counts"]["Saved addresses"] = addresses.into();
            }
            Err(_) => note(result, "Search engines and addresses stayed behind. The file was busy or unreadable."),
        }
    }
    progress("Site storage");
    let local = from.join("Local Storage/leveldb");
    if local.is_dir() {
        match local_storage(&local, to, preview) {
            Ok(n) => result["counts"]["Sites with local storage"] = n.into(),
            Err(_) => note(result, "Local storage could not be read. You may need to sign in again."),
        }
    }
    if from.join("IndexedDB").is_dir() {
        match indexed(&from.join("IndexedDB"), to, preview) {
            Ok(n) => result["counts"]["Site databases"] = n.into(),
            Err(_) => note(result, "Site databases changed during the copy. They stayed behind."),
        }
    }
    note(result, "Includes web storage even on sites without cookies. Cards, notification grants and device access stay behind.");
    Ok(())
}

// Web Data also contains payment instruments and a token service. Read
// only these tables, even for the working copy. Fail closed on a live write.
fn web(from: &Path, to: &Path, preview: bool) -> Result<(i64, i64), Box<dyn std::error::Error>> {
    let file = from.join("Web Data");
    let before = file.metadata()?.modified()?;
    let mut uri = url::Url::from_file_path(&file).map_err(|_| "relative path")?;
    uri.set_query(Some("mode=ro&immutable=1"));
    let db = Connection::open_in_memory()?;
    db.execute("ATTACH ? AS old", [uri.as_str()])?;
    let count = |sql: &str| db.query_row(sql, [], |r| r.get(0));
    let n = count("SELECT count(*) FROM old.keywords WHERE starter_pack_id=0 AND NOT created_by_policy")?;
    let addresses = count("SELECT count(*) FROM old.addresses WHERE record_type=0")?;
    if !preview {
        for (name, condition) in [
            ("meta", "1"),
            ("keywords", "NOT created_by_policy"),
            ("addresses", "record_type=0"),
            ("address_type_tokens", "guid IN (SELECT guid FROM main.addresses)"),
        ] {
            let schema: String = db.query_row("SELECT sql FROM old.sqlite_schema WHERE type='table' AND name=?", [name], |r| r.get(0))?;
            if !schema.starts_with("CREATE TABLE ") {
                return Err("unknown schema".into());
            }
            db.execute(&schema, [])?;
            db.execute(&format!("INSERT INTO main.{name} SELECT * FROM old.{name} WHERE {condition}"), [])?;
        }
    }
    if before != file.metadata()?.modified()?
        || ["Web Data-wal", "Web Data-journal"].iter().any(|f| from.join(f).metadata().is_ok_and(|m| m.len() > 0))
    {
        return Err("busy".into());
    }
    if !preview {
        db.execute("VACUUM main INTO ?", [to.join("Web Data").to_string_lossy()])?;
    }
    Ok((n, addresses))
}

// LevelDB must only recover a copy. Copy immutable tables before the
// manifest and log. Reject links and special files, even in blob folders.
fn tree(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    let mut entries = fs::read_dir(from)?.collect::<io::Result<Vec<_>>>()?;
    entries.sort_by_key(|e| !e.path().extension().is_some_and(|s| s == "ldb"));
    for e in entries {
        let path = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            tree(&e.path(), &path)?
        } else if e.file_type()?.is_file() && e.file_name() != "LOCK" {
            fs::copy(e.path(), path)?;
        }
    }
    Ok(())
}

fn local_storage(from: &Path, to: &Path, preview: bool) -> Result<usize, Box<dyn std::error::Error>> {
    let temp = crate::session::profile()?;
    tree(from, &temp.0)?;
    let mut db = DB::open(&temp.0, Options { create_if_missing: false, paranoid_checks: true, ..Default::default() })?;
    let stage = TempDir(to.join("local.new"));
    let mut dest = (!preview).then(|| DB::open(stage.0.join("leveldb"), Options::default())).transpose()?;
    let mut sites = HashSet::new();
    let mut rows = db.new_iter()?;
    while let Some((key, value)) = rows.next() {
        if key != b"VERSION" {
            let Some(origin) = [b"_".as_slice(), b"META:", b"METAACCESS:"]
                .iter()
                .find_map(|prefix| key.strip_prefix(*prefix))
                .and_then(|b| b.split(|n| *n == 0).next())
                .and_then(|b| std::str::from_utf8(b).ok())
            else {
                continue;
            };
            if origin.contains('^') || !origin.starts_with("https://") && !origin.starts_with("http://") || !allowed(origin) {
                continue;
            }
            if key.starts_with(b"_") {
                sites.insert(origin.to_owned());
            }
        }
        if let Some(out) = &mut dest {
            out.put(&key, &value)?;
        }
    }
    if let Some(mut out) = dest {
        out.close()?;
        fs::rename(&stage.0, to.join("Local Storage"))?;
    }
    Ok(sites.len())
}
fn indexed(from: &Path, to: &Path, preview: bool) -> io::Result<usize> {
    let stage = TempDir(to.join("indexed.new"));
    let mut n = 0;
    for entry in fs::read_dir(from)? {
        let e = entry?;
        let name = e.file_name();
        let name = name.to_string_lossy();
        let Some((scheme, rest)) = name.split_once('_') else { continue };
        let Some((host, tail)) = rest.rsplit_once('_') else { continue };
        if !matches!(scheme, "http" | "https") || !allowed(host) || !e.file_type()?.is_dir() {
            continue;
        }
        if tail.ends_with(".indexeddb.leveldb") {
            n += 1;
        } else if !tail.ends_with(".indexeddb.blob") {
            continue;
        }
        if !preview {
            tree(&e.path(), &stage.0.join(&*name))?;
        }
    }
    if n > 0 && !preview {
        fs::rename(&stage.0, to.join("IndexedDB"))?;
    }
    Ok(n)
}
