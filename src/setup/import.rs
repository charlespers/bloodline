//! An export is not a Chrome profile. Pass only bookmarks to the existing
//! importer, never nearby history or sign-in files. Attach notes read-only.
use super::{Place, Result, fail};
use crate::paths;
use crate::workspace::{bridge, parts::desk::open};
use scraper::{ElementRef, Html, Selector};
use serde_json::{Value, json};
use std::fs;
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub fn run(root: &Path, apply: bool) -> Result<bool> {
    let root = root.canonicalize().map_err(fail(root))?;
    let (mut links, mut memory, mut passwords) = (Vec::new(), None, 0);
    for entry in fs::read_dir(&root).map_err(fail(&root))? {
        let entry = entry.map_err(fail(&root))?;
        let path = entry.path();
        let kind = entry.file_type().map_err(fail(&path))?;
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if kind.is_dir() && name == "memory" {
            if memory.is_some() {
                return Err("Choose one Memory folder.".into());
            }
            memory = Some(path)
        } else if kind.is_file() {
            if name.ends_with(".csv") && name.contains("password") {
                passwords += 1;
            } else if name.starts_with("bookmarks")
                && (name.ends_with(".html") || name.ends_with(".htm") || name.ends_with(".json") || name == "bookmarks")
            {
                read(&path, &mut links)?;
            }
        }
    }
    let notes = memory
        .as_ref()
        .map(|dir| {
            ignore::WalkBuilder::new(dir)
                .require_git(false)
                .follow_links(false)
                .build()
                .flatten()
                .filter(|f| {
                    f.file_type().is_some_and(|t| t.is_file())
                        && f.path().extension().is_some_and(|e| matches!(e.to_ascii_lowercase().to_str(), Some("md" | "markdown" | "txt")))
                })
                .count()
        })
        .unwrap_or_default();
    if links.is_empty() && memory.is_none() && passwords == 0 {
        return Err("No bookmarks, Memory folder or password CSV found. Choose the unpacked export folder.".into());
    }
    println!("Bookmarks: {}. Note files: {notes}. Password files: {passwords}.", links.len());
    if memory.is_some() {
        println!("Notes stay in the Memory folder. Keep it here for search.");
    }
    if passwords > 0 {
        println!("Only Chrome reads passwords. In Google Password Manager, choose Import passwords and select your CSV.");
    }
    if !apply {
        println!("Nothing changed. Run the same command with --yes to import.");
        return Ok(true);
    }
    if !links.is_empty() {
        let temp = paths::TempDir::new()?;
        let tree = json!({"roots":{"Imported":{"children":links}}});
        paths::write_private(&temp.0.join("Bookmarks"), tree.to_string().as_bytes())?;
        let result = bridge::once("history.import_chrome", json!({"profile":temp.0}))?;
        println!(
            "Bookmarks imported: {}. Skipped {} private and {} forgotten.",
            result["imported_bookmarks"], result["skipped_privacy"], result["skipped_tombstone"]
        );
    }
    if let Some(dir) = memory {
        let result = bridge::once("memory.vault.add", json!({"path":dir}))?;
        println!("Notes: {} added, {} updated, {} already there.", result["indexed"], result["updated"], result["unchanged"]);
    }
    if passwords > 0 {
        open::passwords(&Place::here())?;
    }
    Ok(true)
}

fn read(path: &Path, links: &mut Vec<Value>) -> Result<()> {
    let file = fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path).map_err(fail(path))?;
    let mut text = String::new();
    const LIMIT: u64 = 32 << 20;
    if file.take(LIMIT + 1).read_to_string(&mut text).map_err(fail(path))? as u64 > LIMIT {
        return Err("Use a bookmarks file under 32 MB.".into());
    }
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if text.starts_with('<') {
        let html = Html::parse_document(text);
        for link in html.select(&Selector::parse("a[href]").unwrap()) {
            let folders = link
                .ancestors()
                .filter_map(ElementRef::wrap)
                .filter(|e| e.value().name() == "dl")
                .filter_map(|dl| dl.prev_siblings().filter_map(ElementRef::wrap).find(|e| e.value().name() == "h3"))
                .take(20)
                .map(|h| h.text().collect::<String>())
                .collect::<Vec<_>>();
            let name = link.text().collect::<String>();
            let mut item = json!({"name":name,"url":link.attr("href")});
            for folder in folders {
                item = json!({"name":folder,"children":[item]});
            }
            links.push(item)
        }
    } else {
        let tree: Value = serde_json::from_str(text).map_err(|_| "Cannot read the bookmarks. Use a bookmarks HTML or JSON export.")?;
        collect(&tree, "", links);
    }
    Ok(())
}

fn collect(node: &Value, folder: &str, links: &mut Vec<Value>) {
    let name = node["name"].as_str().or(node["title"].as_str()).unwrap_or_default();
    if let Some(url) = node["url"].as_str() {
        let folder = node["folder"].as_str().unwrap_or(folder);
        links.push(json!({"name":folder,"children":[{"name":name,"url":url,"date_added":node["date_added"].as_str()}]}))
    } else if let Some(roots) = node["roots"].as_object() {
        for group in roots.values() {
            collect(group, "", links)
        }
    } else if let Some(items) = node.as_array().or(node["children"].as_array()).or(node["bookmarks"].as_array()) {
        let folder = format!("{folder}/{name}");
        for child in items {
            collect(child, folder.trim_matches('/'), links)
        }
    }
}
