//! Profile names are labels, not paths. Use the actual directory for every step after selection.
use super::*;
use serde_json::{Value, json};
use std::collections::BTreeSet;

pub struct Profile {
    pub path: PathBuf,
    pub browser: &'static str,
    pub app: String,
    pub name: String,
    pub native: bool,
}

fn homes(app: App) -> [(PathBuf, &'static str); 5] {
    let snap = paths::home().join("snap").join(app.snap);
    [
        (app.dir(), ""),
        (paths::home().join(".var/app").join(app.flatpak).join("config").join(app.folder), "Flatpak"),
        (snap.join("common").join(app.folder), "Snap"),
        (snap.join("common/.config").join(app.folder), "Snap"),
        (snap.join("current/.config").join(app.folder), "Snap"),
    ]
}

pub fn profiles() -> Vec<Profile> {
    let mut found = Vec::new();
    let mut seen = BTreeSet::new();
    // Chromium and its ungoogled build may own the very same native home.
    let chosen = selected();
    for app in chosen.iter().copied().chain(ALL) {
        for (dir, package) in homes(app) {
            if !dir.is_dir() || !seen.insert(dir.clone()) {
                continue;
            }
            let app = if package.is_empty() && app.program().is_none() {
                ALL.iter().find(|b| b.folder == app.folder && b.program().is_some()).unwrap_or(app)
            } else {
                app
            };
            let state: Value = fs::read(dir.join("Local State")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
            let cache = &state["profile"]["info_cache"];
            let mut add = |path: PathBuf, key: &str| {
                if path.is_symlink() || !path.is_dir() {
                    return;
                }
                let used = ["History", "Cookies", "Network/Cookies", "Bookmarks"]
                    .into_iter()
                    .find_map(|file| path.join(file).metadata().ok()?.modified().ok());
                if let Some(used) = used {
                    let name = cache[key]["name"].as_str().filter(|n| !n.trim().is_empty()).unwrap_or(key).to_owned();
                    let label = if package.is_empty() { app.name.to_owned() } else { format!("{} ({package})", app.name) };
                    found.push((used, Profile { path, browser: app.id, app: label, name, native: package.is_empty() }));
                }
            };
            // Opera can keep a single profile directly under its configuration folder.
            if app.id == "opera" {
                add(dir.clone(), "Default");
            }
            for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
                let Ok(key) = entry.file_name().into_string() else { continue };
                if key == "Default" || key.starts_with("Profile ") || cache.get(&key).is_some() {
                    add(entry.path(), &key)
                }
            }
        }
    }
    super::super::fox::profiles(&mut found);
    found.sort_by_key(|(used, _)| std::cmp::Reverse(*used));
    found.into_iter().map(|(_, p)| p).collect()
}

impl Profile {
    pub fn chromium(&self) -> Option<App> {
        ALL.iter().find(|app| app.id == self.browser)
    }
    pub fn info(&self) -> Value {
        json!({"app":self.app,"name":self.name,"path":self.path,"browser":self.browser})
    }
}

pub fn find(path: &Path) -> Result<Profile> {
    profiles().into_iter().find(|p| p.path == path).ok_or_else(|| "That browser profile isn't here. Choose another.".into())
}
fn last(app: App) -> Option<Profile> {
    profiles().into_iter().find(|p| p.native && p.chromium().is_some_and(|b| b.folder == app.folder))
}
pub fn latest() -> Option<Profile> {
    match selected().first() {
        Some(app) => last(app),
        None => profiles().into_iter().find(|p| p.native),
    }
}

/// Both imports accept --from and --profile. Never treat a mistyped option as a site.
pub fn options(words: &mut Vec<String>) -> Result<Profile> {
    let mut app = None;
    let mut profile = None;
    let mut rest = Vec::new();
    let mut args = std::mem::take(words).into_iter();
    while let Some(word) = args.next() {
        match word.as_str() {
            "--from" if app.is_none() => {
                let id = args.next().ok_or("Give a browser after --from.")?.to_ascii_lowercase();
                app = Some(match id.as_str() {
                    "firefox" => "firefox",
                    "zen" => "zen",
                    _ => named(&id).map_err(|why| format!("{why} Also available for import: firefox, zen."))?.id,
                });
            }
            "--profile" if profile.is_none() => profile = Some(args.next().ok_or("Give a name after --profile.")?),
            w if w.starts_with('-') => return Err("Choose one browser with --from NAME and one profile with --profile NAME.".into()),
            _ => rest.push(word),
        }
    }
    *words = rest;
    let missing = "No matching browser profile. See bloodline ws history.chrome.";
    let mut fits = profiles().into_iter().filter(|p| {
        app.is_none_or(|a| {
            a == p.browser
                || p.native && matches!(a, "chromium" | "ungoogled-chromium") && matches!(p.browser, "chromium" | "ungoogled-chromium")
        }) && profile.as_ref().is_none_or(|n| p.name == *n || p.path.file_name() == Some(n.as_ref()) || p.path == Path::new(n))
    });
    let first = fits.next().ok_or(missing)?;
    if fits.next().is_some() {
        return Err("More than one profile matches. Use --profile with the full path from bloodline ws history.chrome.".into());
    }
    Ok(first)
}

impl Profile {
    pub fn offer(&self) -> String {
        let folder = self.path.file_name().unwrap_or_default().to_string_lossy();
        let detail = if folder == self.name { String::new() } else { format!(" · {folder}") };
        format!("{} · {}{detail}. Agents get a copy of this sign-in. No window opens.", self.app, self.name)
    }
}

/// Filter a private copy before the browser opens it. No keys or values are needed.
pub fn keep(db: &rusqlite::Connection, allowed: impl Fn(&str) -> bool) -> rusqlite::Result<()> {
    let hosts = db
        .prepare("SELECT DISTINCT host_key FROM cookies")?
        .query_map([], |r| r.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let tx = db.unchecked_transaction()?;
    for host in hosts {
        if !allowed(&host) {
            tx.execute("DELETE FROM cookies WHERE host_key=?", [host])?;
        }
    }
    tx.commit()
}
