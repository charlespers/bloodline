//! Chrome 159 writes a log of session changes. Don't replay it in Chrome:
//! it contains form state and can load pages before the user sees them.
//! Offer just the current web addresses and groups, for review.
use super::{allowed, note};
use crate::paths;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::Path,
};

#[derive(Default)]
struct Tab {
    window: u32,
    order: u32,
    selected: u32,
    pages: HashMap<u32, String>,
    group: Option<[u8; 16]>,
}

fn address(text: &str) -> Option<String> {
    let url = url::Url::parse(text).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || paths::sign_in(text)
        || !allowed(text)
        || text.len() > 8192
        || ["token=", "code=", "password="].iter().any(|k| text.to_ascii_lowercase().contains(k))
    {
        return None;
    }
    Some(url.into())
}
fn session(mut bytes: &[u8]) -> Option<Vec<Value>> {
    bytes = bytes.strip_prefix(b"SNSS\x03\0\0\0")?;
    let mut tabs = HashMap::<u32, Tab>::new();
    let mut groups = HashMap::<[u8; 16], Value>::new();
    while bytes.len() >= 3 {
        let n = u16::from_le_bytes([bytes[0], bytes[1]]) as usize;
        let (cmd, data) = bytes.get(2..2 + n)?.split_first()?;
        bytes = &bytes[2 + n..];
        let number = |i: usize| Some(u32::from_le_bytes(data.get(i..i + 4)?.try_into().ok()?));
        let id = || number(0);
        match cmd {
            0 => tabs.entry(number(4)?).or_default().window = id()?,
            2 => tabs.entry(id()?).or_default().order = number(4)?,
            6 => {
                let text = std::str::from_utf8(data.get(16..16 + number(12)? as usize)?).ok()?;
                tabs.entry(number(4)?).or_default().pages.insert(number(8)?, text.into());
            }
            7 => tabs.entry(id()?).or_default().selected = number(4)?,
            16 => {
                tabs.remove(&id()?);
            }
            17 => {
                let window = id()?;
                tabs.retain(|_, t| t.window != window);
            }
            25 => {
                tabs.entry(id()?).or_default().group = if *data.get(24)? != 0 { Some(data.get(8..24)?.try_into().ok()?) } else { None };
            }
            27 => {
                let group: [u8; 16] = data.get(4..20)?.try_into().ok()?;
                let end = 24 + 2 * number(20)? as usize;
                let title = String::from_utf16_lossy(
                    &data.get(24..end)?.as_chunks::<2>().0.iter().map(|p| u16::from_le_bytes(*p)).collect::<Vec<_>>(),
                );
                let color = number(end.next_multiple_of(4))?;
                groups.insert(group, json!({"name":title,"color":color}));
            }
            _ => {}
        }
    }
    let mut ordered: Vec<_> = tabs.into_values().collect();
    ordered.sort_by_key(|t| (t.window, t.order));
    Some(
        ordered
            .into_iter()
            .filter_map(|t| {
                let url = address(t.pages.get(&t.selected)?)?;
                let group = t.group.map(|key| json!({"id":u128::from_le_bytes(key).to_string(),"style":groups.get(&key)}));
                Some(json!({"url":url,"group":group}))
            })
            .collect(),
    )
}
pub(super) fn take(from: &Path, stage: &Path, result: &mut Value, preview: bool) -> paths::Result<()> {
    let Some(file) = fs::read_dir(from.join("Sessions"))
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().unwrap().as_encoded_bytes().starts_with(b"Session_"))
        .max()
    else {
        note(result, "No readable session for open tabs.");
        return Ok(());
    };
    let Some(tabs) = fs::read(file).ok().and_then(|b| session(&b)) else {
        note(result, "The session is still changing or encrypted. Tabs stayed behind.");
        return Ok(());
    };
    let data = serde_json::to_vec(&tabs).unwrap();
    if data.len() > 800000 {
        note(result, "There were too many tabs for one review. Tabs stayed behind.");
        return Ok(());
    }
    result["counts"]["Open web tabs"] = tabs.len().into();
    result["counts"]["Tab groups"] = tabs.iter().filter_map(|t| t["group"]["id"].as_str()).collect::<HashSet<_>>().len().into();
    if !tabs.is_empty() {
        note(result, "Review tabs before they load. Sign-in pages and private tabs stay behind.");
        if !preview {
            paths::write_private(&stage.join("tabs.json"), &data)?;
        }
    }
    Ok(())
}
