//! One private, unpublished profile. Rename it into place only when it is complete.
#[path = "move_again.rs"]
pub(super) mod again;
#[path = "move_extensions.rs"]
mod extensions;
#[path = "move_sites.rs"]
mod sites;
#[path = "move_tabs.rs"]
mod tabs;
use super::{dir, running};
use crate::paths::{self, Result, TempDir};
use crate::workspace::parts::{
    desk::kin,
    logins::bring::{PLANS, copy, site},
};
use crate::workspace::{Caller, Fault, Reply, Workspace, args};
use rusqlite::{Connection, functions::FunctionFlags};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Move {
    action: Option<String>,
    profile: Option<PathBuf>,
    revision: Option<String>,
}

fn read(path: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

pub fn move_in(ws: &Arc<Workspace>, caller: Caller, arg: Value) -> Reply {
    if caller != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can bring a browser profile."));
    }
    crate::workspace::parts::logins::vault::present(ws)?;
    let Move { action, profile, revision } = args(arg)?;
    let _lock = again::lock()?;
    let current = fs::read_to_string(dir().join("move-id")).ok();
    if revision.is_some() && revision != current {
        return Err(Fault::new("stale", "The browser changed. Open Move to Bloodline again."));
    }

    let action = action.as_deref().unwrap_or("list");
    let saved = dir().join("tabs.json");
    if action == "extensions" {
        return Ok(read(&dir().join("extensions.json")).unwrap_or(json!([])));
    }
    if action == "tabs" {
        return Ok(read(&saved).unwrap_or(json!([])));
    }
    if action == "forgetTabs" {
        fs::remove_file(saved).map_err(|_| "No saved tabs to remove.")?;
        return Ok(json!({}));
    }

    if action == "list" {
        let profiles: Vec<_> = kin::source::profiles().iter().map(|p| p.info()).collect();
        let installed = dir().join("Default").exists();
        return Ok(json!({"profiles":profiles,"revision":current,"installed":installed,"running":running(),"tabs":saved.is_file(),
            "result":read(&dir().join("move.json")),"changes":again::status()}));
    }
    let installed = dir().join("Default").exists();
    if installed && matches!(action, "again" | "undoAgain" | "undo" | "cancel") {
        if action == "again" && profile.is_some() && profile != again::source() {
            return Err("The original profile changed. Check again.".into());
        }
        return Ok(again::choose(action)?);
    }
    if installed || running() {
        return Err("Bloodline already has a browser profile. Nothing changed.".into());
    }
    let mut result = json!({"counts":{},"notes":[]});
    let stage = TempDir(again::stage());
    paths::private_dir(&stage.0)?;
    paths::write_private(&stage.0.join("move-id"), paths::random().as_bytes())?;
    let to = stage.0.join("Default");
    paths::private_dir(&to)?;
    let mut prefs = json!({"session":{"restore_on_startup":1},"browser":{"has_seen_welcome_page":true},"vertical_tabs":{"enabled":true}});
    let place = crate::setup::Place::here();
    let mut engine = place.primary();
    if action != "skip" {
        if !matches!(action, "preview" | "bring") {
            return Err("Choose a move.".into());
        }
        let from = profile.ok_or("Choose a profile.")?;
        let choice = kin::source::find(&from)?;
        if let Some(app) = choice.chromium()
            && place.has_policy(app)
            && app.program().is_some()
        {
            engine = app;
        }
        result["source"] = choice.info();
        result["refresh"] = (Some(engine) == choice.chromium()).into();
        let progress = |part: &str| ws.hub.live("desk", json!({"moving":part}));
        let preview = action == "preview";
        if choice.chromium().is_some() {
            bring(&from, &to, &mut result, preview, &progress)?;
            tabs::take(&from, &stage.0, &mut result, preview)?;
            sites::take(&from, &to, &mut prefs, &mut result, preview, &progress)?;
        } else {
            let tree = super::super::fox::bookmarks(&from)?;
            result["counts"]["Bookmarks"] = links(&tree["roots"]["bookmark_bar"]).into();
            note(
                &mut result,
                "Only web bookmarks, without folders. Use History and forgetting for visits, and Set up → Sign-ins for agent accounts.",
            );
            if !preview {
                paths::write_private(&to.join("Bookmarks"), tree.to_string().as_bytes())?;
            }
        }
        if action == "preview" {
            return Ok(result);
        }
        paths::write_private(&stage.0.join("came-from"), from.as_os_str().as_encoded_bytes())?;
    }
    paths::write_private(&stage.0.join("engine"), engine.id.as_bytes())?;
    paths::write_private(&to.join("Preferences"), prefs.to_string().as_bytes())?;
    paths::write_private(&stage.0.join("First Run"), b"")?;
    paths::write_private(&stage.0.join("move.json"), result.to_string().as_bytes())?;
    crate::workspace::parts::logins::vault::present(ws)?;
    fs::rename(&stage.0, dir()).map_err(|_| "Could not put the profile in place. Check the browser folder.")?;
    let _ = fs::remove_file(again::last());
    Ok(result)
}
fn links(v: &Value) -> usize {
    usize::from(v["type"] == "url") + v["children"].as_array().map_or(0, |c| c.iter().map(links).sum())
}
/// Those on this computer and those of his Google account, which Chrome keeps apart and shows as one.
fn together(here: Option<Value>, account: Option<Value>) -> Option<Value> {
    let (mut tree, more) = match (here, account) {
        (Some(here), more) => (here, more),
        (None, more) => (more?, None),
    };
    for root in ["bookmark_bar", "other", "synced"] {
        let more = more.as_ref().and_then(|m| m["roots"][root]["children"].as_array()).cloned().unwrap_or_default();
        if let Some(all) = tree["roots"][root]["children"].as_array_mut() {
            all.extend(more)
        }
    }
    // Without its sum Chrome numbers them anew, which two trees in one need.
    for old in ["checksum", "sync_metadata"] {
        tree.as_object_mut()?.shift_remove(old);
    }
    Some(tree)
}

// Do not export the rest of the identity or sync databases. Keep the
// encrypted columns encrypted. Never send a row to the front.
fn allowed(s: &str) -> bool {
    let host = url::Url::parse(s).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_else(|| s.to_string());
    !PLANS.contains(&site(host.trim_end_matches('.')).as_str())
}
fn snapshot(from: &Path, temp: &Path, name: &str) -> Result<Connection> {
    let db = copy(&from.join(name), &temp.join(name))?;
    db.create_scalar_function("allowed", 1, FunctionFlags::SQLITE_DETERMINISTIC, |c| Ok(allowed(&c.get::<String>(0)?)))
        .map_err(|e| e.to_string())?;
    Ok(db)
}

fn filter_cookies(db: &Connection) -> Result<()> {
    db.execute(
        "DELETE FROM cookies WHERE NOT allowed(host_key) OR NOT allowed(top_frame_site_key)
        OR (has_expires AND expires_utc < (unixepoch()+11644473600)*1000000)",
        [],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn note(result: &mut Value, text: &str) {
    result["notes"].as_array_mut().unwrap().push(text.into())
}
fn bring(from: &Path, to: &Path, result: &mut Value, preview: bool, progress: &dyn Fn(&str)) -> Result<()> {
    let temp = crate::session::profile()?;
    let count = |db: &Connection, sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string());
    let save = |db: Connection, name: &str| -> Result<()> {
        if !preview {
            db.execute("VACUUM INTO ?", [to.join(name).to_string_lossy()]).map_err(|e| e.to_string())?;
        }
        Ok(())
    };
    let folder = if from.join("Network/Cookies").is_file() { from.join("Network") } else { from.to_owned() };
    let same = result["refresh"] == true;
    let counts = &mut result["counts"];
    if same {
        progress("Sign-ins");
        counts["Sites with cookies"] = 0.into();
        if folder.join("Cookies").exists() {
            let db = snapshot(&folder, &temp.0, "Cookies")?;
            filter_cookies(&db)?;
            counts["Sites with cookies"] = count(&db, "SELECT count(DISTINCT host_key) FROM cookies")?.into();
            save(db, "Cookies")?;
        }
        progress("Passwords");
        counts["Saved passwords"] = 0.into();
        let names = ["Login Data", "Login Data For Account"];
        let mut files = names.iter().filter(|n| from.join(n).exists());
        if let Some(name) = files.next() {
            let db = snapshot(from, &temp.0, name)?;
            passwords(&db, files.next().map(|name| snapshot(from, &temp.0, name)).transpose()?).map_err(|e| e.to_string())?;
            counts["Saved passwords"] = count(&db, "SELECT count(*) FROM logins WHERE NOT blacklisted_by_user")?.into();
            save(db, "Login Data")?;
        }
    }
    progress("History");
    // A history can be gigabytes. The estimate needs only urls. If there is a
    // pending journal, recover a snapshot instead. Always snapshot to commit.
    let pages = "SELECT count(*) FROM urls WHERE hidden=0";
    let estimate = || crate::workspace::parts::logins::bring::estimate(&from.join("History"), |db| count(db, pages));
    counts["History pages"] = if !from.join("History").exists() {
        0
    } else {
        match preview.then(estimate).flatten() {
            Some(n) => n,
            None => count(&snapshot(from, to, "History")?, pages)?,
        }
    }
    .into();
    let icons_failed = !preview && from.join("Favicons").exists() && snapshot(from, to, "Favicons").is_err();
    progress("Bookmarks");
    let tree = |name: &str| -> Result<Option<Value>> {
        let file = from.join(name);
        if !file.exists() {
            return Ok(None);
        }
        let what = if name == "AccountBookmarks" { "account bookmarks" } else { "bookmarks" };
        read(&file).map(Some).ok_or_else(|| format!("Your {what} could not be read. Check again in a moment."))
    };
    counts["Bookmarks"] = 0.into();
    if let Some(tree) = together(tree("Bookmarks")?, tree("AccountBookmarks")?) {
        counts["Bookmarks"] = tree["roots"].as_object().map_or(0, |r| r.values().map(links).sum::<usize>()).into();
        if !preview {
            paths::write_private(&to.join("Bookmarks"), tree.to_string().as_bytes())?;
        }
    }
    if icons_failed {
        for name in ["Favicons", "Favicons-wal", "Favicons-shm", "Favicons-journal"] {
            let _ = fs::remove_file(to.join(name));
        }
        note(result, "Site icons could not be read. They will load as you visit.");
    }
    if !same {
        note(
            result,
            "Cookies and passwords stay behind. This browser uses a different key. Set up the panel in the source browser for those.",
        )
    } else {
        note(result, "AI plan sign-ins stay behind. Some sites may ask you to sign in again.")
    }
    Ok(())
}
fn passwords(db: &Connection, more: Option<Connection>) -> rusqlite::Result<()> {
    if let Some(more) = more {
        let path = more.path().ok_or(rusqlite::Error::InvalidQuery)?.to_owned();
        drop(more);
        let columns = db
            .prepare("SELECT name FROM pragma_table_info('logins') WHERE name <> 'id'")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .join(", ");
        db.execute("ATTACH ? AS more", [path])?;
        db.execute(&format!("INSERT OR IGNORE INTO logins ({columns}) SELECT {columns} FROM more.logins"), [])?;
        db.execute("DETACH more", [])?;
    }
    db.execute("DELETE FROM logins WHERE NOT allowed(origin_url) OR NOT allowed(signon_realm)", [])?;
    for table in ["sync_entities_metadata", "sync_model_metadata", "insecure_credentials", "password_notes", "stats"] {
        if db.table_exists(None, table)? {
            db.execute(&format!("DELETE FROM {table}"), [])?;
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bookmarks_of_the_computer_and_the_account_come_as_one_tree() {
        let tree = |url: &str| json!({"checksum":"x","roots":{"bookmark_bar":{"type":"folder","children":[{"type":"url","url":url}]},"other":{"type":"folder","children":[]}},"version":1});
        let both = together(Some(tree("https://a.example")), Some(tree("https://b.example"))).unwrap();
        assert_eq!(links(&both["roots"]["bookmark_bar"]), 2);
        assert!(both["checksum"].is_null());
        assert_eq!(links(&together(None, Some(tree("https://b.example"))).unwrap()["roots"]["bookmark_bar"]), 1);
        assert!(together(None, None).is_none());
    }
}
