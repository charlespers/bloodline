//! An inventory, never an installer. Resolve icons only inside that
//! extension. The panel constructs store links from ids, not manifest URLs.
use super::read;
use crate::{paths, setup::Place, workspace::parts::blobs};
use serde_json::{Value, json};
use std::{fs, path::Path};

fn picture(folder: &Path, manifest: &Value) -> Option<String> {
    for size in ["32", "48", "24", "16", "64", "128"] {
        let Some(file) = manifest["icons"][size].as_str() else { continue };
        let path = folder.join(file.trim_start_matches('/')).canonicalize().ok()?;
        if path.starts_with(folder) && path.is_file() && path.metadata().ok()?.len() <= 24_000 {
            let bytes = fs::read(path).ok()?;
            if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                return Some(blobs::encode(&bytes));
            }
        }
    }
    None
}

pub(super) fn take(from: &Path, stage: &Path, prefs: &Value, result: &mut Value, preview: bool) -> paths::Result<()> {
    let secure = read(&from.join("Secure Preferences")).unwrap_or_default();
    let settings = &secure["extensions"]["settings"];
    let settings = if settings.is_object() { settings } else { &prefs["extensions"]["settings"] };
    let ours = Place::here().id();
    let mut list = vec![];
    let mut room = 800_000;
    for (id, info) in settings.as_object().into_iter().flatten() {
        if id.len() != 32
            || !id.bytes().all(|b| (b'a'..=b'p').contains(&b))
            || Some(id) == ours.as_ref()
            || info["location"] == 5
            || info["was_installed_by_default"] == true
        {
            continue;
        }
        let root = from.canonicalize().map_err(|e| e.to_string())?.join("Extensions").join(id);
        let folder =
            info["path"].as_str().and_then(|p| from.join("Extensions").join(p).canonicalize().ok()).filter(|p| p.starts_with(&root));
        let disk = folder.as_ref().and_then(|f| read(&f.join("manifest.json")));
        let manifest = disk.as_ref().unwrap_or(&info["manifest"]);
        let name = info["manifest"]["name"].as_str().or_else(|| manifest["name"].as_str()).unwrap_or(id);
        let localized = name.strip_prefix("__MSG_").and_then(|n| n.strip_suffix("__")).and_then(|key| {
            let locale = manifest["default_locale"].as_str().unwrap_or("en");
            paths::safe_name(locale).ok()?;
            let folder = folder.as_ref()?;
            let file = folder.join("_locales").join(locale).join("messages.json").canonicalize().ok()?;
            if !file.starts_with(folder) {
                return None;
            }
            read(&file)?[key]["message"].as_str().map(String::from)
        });
        let name = localized.as_deref().unwrap_or(name);
        let pinned = prefs["extensions"]["pinned_extensions"].as_array().is_some_and(|all| all.contains(&json!(id)));
        let off = info["disable_reasons"].as_array().is_some_and(|a| !a.is_empty()) || info["state"] == 0;
        let status = if off {
            "Off"
        } else if pinned {
            "Pinned"
        } else {
            "On"
        };
        let mut row =
            json!({"name":name.chars().take(120).collect::<String>(),"status":status,"id":id,"store":info["from_webstore"]==true});
        if !preview
            && let Some(icon) = folder.and_then(|f| picture(&f, manifest))
            && icon.len() + 500 < room
        {
            row["icon"] = icon.into()
        }
        let bytes = row.to_string().len() + 1;
        if bytes > room {
            super::note(result, "There were too many extensions to list them all.");
            break;
        }
        room -= bytes;
        list.push(row);
    }
    if !list.is_empty() {
        result["extensions"] = list.len().into();
        if !preview {
            list.sort_by_key(|e| {
                if e["status"] == "Pinned" {
                    0
                } else if e["status"] == "On" {
                    1
                } else {
                    2
                }
            });
            paths::write_private(&stage.join("extensions.json"), &serde_json::to_vec(&list).unwrap())?;
        }
    }
    Ok(())
}
