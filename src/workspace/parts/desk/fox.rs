//! Firefox and Zen on Linux. Only operate on private SQLite copies: the
//! running browser can have committed changes in the WAL and an exclusive lock.
use super::*;
use crate::workspace::parts::logins::bring;
use crate::{paths, session};
use std::path::{Path, PathBuf};

use super::kin::source::Profile;
pub(super) fn profiles(out: &mut Vec<(std::time::SystemTime, Profile)>) {
    let home = paths::home();
    let config = kin::config();
    for (app, dir) in [
        ("Firefox", home.join(".mozilla/firefox")),
        ("Firefox", home.join("snap/firefox/common/.mozilla/firefox")),
        ("Firefox", config.join("mozilla/firefox")),
        ("Firefox", home.join(".var/app/org.mozilla.firefox/.mozilla/firefox")),
        ("Zen", home.join(".zen")),
        ("Zen", config.join("zen")),
        ("Zen", home.join(".var/app/app.zen_browser.zen/.zen")),
    ] {
        let ini = std::fs::read_to_string(dir.join("profiles.ini")).unwrap_or_default();
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_symlink() || !path.is_dir() {
                continue;
            }
            let Some(used) =
                ["places.sqlite", "cookies.sqlite"].into_iter().find_map(|file| path.join(file).metadata().ok()?.modified().ok())
            else {
                continue;
            };
            let Ok(key) = entry.file_name().into_string() else { continue };
            let name = ini
                .split("[Profile")
                .skip(1)
                .find_map(|part| {
                    let mut lines = part.split('[').next()?.lines();
                    if lines.clone().any(|s| s.strip_prefix("Path=") == Some(&key)) {
                        lines.find_map(|s| s.strip_prefix("Name=")).map(String::from)
                    } else {
                        None
                    }
                })
                .unwrap_or(key);
            let browser = if app == "Zen" { "zen" } else { "firefox" };
            out.push((used, Profile { path, browser, app: app.into(), name, native: false }));
        }
    }
}
fn front(c: Caller) -> Result<(), Fault> {
    if c != Caller::Front {
        return Err(Fault::new("forbidden", "Only you can import a profile."));
    }
    Ok(())
}
fn snapshot(profile: &Path, temp: &Path, name: &str) -> Result<rusqlite::Connection, Fault> {
    if !kin::source::find(profile).is_ok_and(|p| p.chromium().is_none())
        || ["", "-wal", "-journal"].iter().any(|ext| profile.join(format!("{name}{ext}")).is_symlink())
    {
        return Err(Fault::missing("Firefox or Zen profile"));
    }
    bring::copy(&profile.join(name), &temp.join(name))
        .map_err(|_| Fault::new("import", format!("Could not copy {name}. Check the profile and try again.")))
}

// No private, partitioned or container cookies. A container might be a
// different account even for the same host, path and cookie name.
pub(crate) fn cookies(profile: &Path, sites: &[String]) -> Result<Vec<Value>, Fault> {
    let temp = session::profile()?;
    let db = snapshot(profile, &temp.0, "cookies.sqlite")?;
    let has_flag: bool =
        db.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('moz_cookies') WHERE name='isPartitionedAttributeSet')", [], |r| {
            r.get(0)
        })?;
    let extra = if has_flag { " AND isPartitionedAttributeSet=0" } else { "" };
    let mut list = db.prepare(&format!("SELECT id,host,expiry,isHttpOnly,isSecure FROM moz_cookies WHERE originAttributes=''{extra}"))?;
    let mut read = db.prepare("SELECT name,value,path,isSecure,isHttpOnly,sameSite FROM moz_cookies WHERE id=?")?;
    let wanted = sites.iter().map(|s| bring::site(s)).collect::<std::collections::HashSet<_>>();
    let mut all = vec![];
    for row in list.query_map([], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?, r.get::<_, bool>(3)?, r.get::<_, bool>(4)?))
    })? {
        let (id, domain, mut expiry, http_only, secure) = row?;
        let site = bring::site(domain.trim_end_matches('.'));
        if !sites.is_empty() && !wanted.contains(&site)
            || bring::PLANS.contains(&site.as_str())
            || asks::blocked(&format!("https://{site}/"))
        {
            continue;
        }
        // New Firefox uses milliseconds; older stores have seconds.
        if expiry > 100_000_000_000 {
            expiry /= 1000
        }
        if expiry as f64 <= crate::jobs::now() {
            continue;
        }
        // An empty selection lists likely sites, without reading names or values.
        if sites.is_empty() {
            if http_only && (secure || site == "127.0.0.1") {
                all.push(json!(site));
            }
            continue;
        }
        let c = read.query_row([id], |r| {
            let same = match r.get::<_, Option<i64>>(5)? {
                Some(0) => Some("None"),
                Some(1) => Some("Lax"),
                Some(2) => Some("Strict"),
                _ => None,
            };
            Ok(json!({"domain":domain,"name":r.get::<_,String>(0)?,"value":r.get::<_,String>(1)?,"path":r.get::<_,String>(2)?,
                "secure":r.get::<_,bool>(3)?,"httpOnly":r.get::<_,bool>(4)?,"sameSite":same,"expires":expiry}))
        })?;
        if c["value"] != "" {
            all.push(c)
        }
    }
    Ok(all)
}

// Bookmarks are portable. Never put unencrypted Firefox cookies into Chrome.
pub(super) fn bookmarks(profile: &Path) -> Result<Value, Fault> {
    let temp = session::profile()?;
    let db = snapshot(profile, &temp.0, "places.sqlite")?;
    let mut q = db.prepare(
        "SELECT p.url,coalesce(b.title,p.title,p.url) FROM moz_bookmarks b JOIN moz_places p ON p.id=b.fk WHERE b.type=1 ORDER BY b.id",
    )?;
    let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut links = vec![];
    for pair in rows {
        let (url, name) = pair?;
        if url::Url::parse(&url).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.username().is_empty() && u.password().is_none())
            && !paths::sign_in(&url)
        {
            links.push(json!({"type":"url","url":url,"name":name,"id":(links.len()+4).to_string()}));
        }
    }
    let folder = |id: &str, children: Value| json!({"type":"folder","children":children,"id":id,"name":""});
    Ok(json!({"version":1,"roots":{"bookmark_bar":folder("1",json!(links)),"other":folder("2",json!([])),"synced":folder("3",json!([]))}}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Import {
    profile: PathBuf,
}

pub fn import(ws: &Arc<Workspace>, c: Caller, arg: Value) -> Reply {
    use crate::workspace::parts::{history, memory::privacy};
    front(c)?;
    let Import { profile } = args(arg)?;
    let temp = session::profile()?;
    let db = snapshot(&profile, &temp.0, "places.sqlite")?;
    let mut sql = db.prepare(
        "SELECT url,coalesce(title,''),visit_count,last_visit_date,NULL FROM moz_places
        WHERE hidden=0 AND visit_count>0 AND last_visit_date>0
        UNION ALL
        SELECT p.url,coalesce(b.title,p.title,''),max(1,p.visit_count),b.dateAdded,coalesce(f.title,'')
        FROM moz_bookmarks b JOIN moz_places p ON p.id=b.fk LEFT JOIN moz_bookmarks f ON f.id=b.parent WHERE b.type=1",
    )?;
    let mut rows = sql.query_map([], |r| {
        let folder: Option<String> = r.get(4)?;
        let url: String = r.get(0)?;
        let item = json!({"url":url,"title":r.get::<_,String>(1)?,"at":r.get::<_,i64>(3)? as f64/1e6,
            "kind":folder.as_ref().map(|_|"bookmark"),"folder":folder.unwrap_or_default(),"has_password":paths::sign_in(&url)});
        Ok((item, r.get::<_, i64>(2)?))
    })?;
    let (mut visits, mut bookmarks, mut skipped) = (0, 0, 0);
    loop {
        let batch = rows.by_ref().take(1000).collect::<Result<Vec<_>, _>>()?;
        if batch.is_empty() {
            break;
        }
        ws.change(|tx, changes| {
            let rules = privacy::load_rules(tx)?;
            for (item, count) in batch {
                let bookmark = item["kind"] == "bookmark";
                if !history::imported(tx, &rules, item, count)? {
                    skipped += 1
                } else if bookmark {
                    bookmarks += 1
                } else {
                    visits += 1
                }
            }
            changes.add(
                "history",
                "import",
                "firefox",
                json!({"imported_history":visits,"imported_bookmarks":bookmarks,"skipped":skipped}),
            );
            Ok(())
        })?
    }
    Ok(json!({"imported_history":visits,"imported_bookmarks":bookmarks,"skipped":skipped}))
}
