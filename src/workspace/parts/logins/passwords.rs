//! His passwords, for agents to sign in with. They lie in one file under the same key as the sign-ins. An agent sees names and user
//! names for the site it is on, never a password: that goes from here into a field of exactly that site.
use super::*;
use crate::workspace::parts::desk::kin::source::{self, Profile};
use aes::cipher::{BlockDecrypt, KeyInit, generic_array::GenericArray};
use paths::Result;
use ring::pbkdf2;
use serde::Serialize;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use zeroize::Zeroizing;

#[derive(Clone, Deserialize, Serialize)]
struct Entry {
    name: String,
    /// Scheme, host and port. Nothing else ever gets it.
    site: String,
    user: String,
    password: Zeroizing<String>,
    /// The Chrome folder it came from. What he gave himself is never replaced from there.
    #[serde(default)]
    from: Option<String>,
}
static TURN: Mutex<()> = Mutex::new(());

fn file() -> PathBuf {
    paths::state().join("passwords/all")
}
fn load() -> Result<Vec<Entry>> {
    if !vault::enrolled() {
        return Ok(vec![]);
    }
    if !file().try_exists().map_err(|e| e.to_string())? {
        return Ok(vec![]);
    }
    serde_json::from_slice(&vault::read(&file())?).map_err(|_| "The file with your passwords can't be read.".into())
}
fn save(all: &[Entry]) -> Result<()> {
    paths::private_dir(file().parent().unwrap())?;
    vault::write(&file(), serde_json::to_vec(all).map_err(|e| e.to_string())?, false)
}
/// The site as a page names its own origin.
fn site(url: &str) -> Result<String> {
    Ok(login::sign_in_address(url)?.origin().ascii_serialization())
}
fn plan(site: &str) -> bool {
    url::Url::parse(site).ok().and_then(|u| u.host_str().map(|h| bring::PLANS.contains(&bring::site(h).as_str()))).unwrap_or(true)
}
/// What an agent may know for the page it is on.
pub fn here(url: &str) -> Result<Value> {
    let origin = url::Url::parse(url).map(|u| u.origin().ascii_serialization()).unwrap_or_default();
    if asks::blocked(url) {
        return Ok(json!([]));
    }
    Ok(load()?.iter().filter(|e| e.site == origin).map(|e| json!({"name":e.name,"user":e.user})).collect())
}
pub(super) fn fill(name: &str, origin: &str) -> Result<(String, Zeroizing<String>)> {
    let entry =
        load()?.into_iter().find(|e| e.name == name && e.site == origin).ok_or("Check passwords() for this site. It was not filled in.")?;
    Ok((entry.user, entry.password))
}
fn put(all: &mut Vec<Entry>, site: String, user: String, password: Zeroizing<String>, from: Option<String>) -> Option<String> {
    if let Some(had) = all.iter_mut().find(|e| e.site == site && e.user == user) {
        if from.is_some() && had.from.is_none() {
            return None;
        }
        (had.password, had.from) = (password, from);
        return Some(had.name.clone());
    }
    let base = site.split("://").nth(1).unwrap_or(&site).trim_start_matches("www.").to_string();
    let name = std::iter::once(base.clone()).chain((2..).map(|n| format!("{base}-{n}"))).find(|n| all.iter().all(|e| e.name != *n))?;
    all.push(Entry { name: name.clone(), site, user, password, from });
    Some(name)
}

pub fn list(_: &Arc<Workspace>, c: Caller, _: Value) -> Reply {
    user(c)?;
    Ok(load()?.iter().map(|e| json!({"name":e.name,"site":e.site,"user":e.user,"chrome":e.from.is_some()})).collect())
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct New {
    site: String,
    user: String,
    password: Zeroizing<String>,
}
pub fn add(ws: &Arc<Workspace>, c: Caller, a: Value) -> Reply {
    user(c)?;
    vault::present(ws)?;
    let New { site: at, user, password } = args(a)?;
    if user.len() > 256 || user.chars().any(char::is_control) || password.is_empty() || password.len() > 4096 {
        return Err(Fault::new("arguments", "Give a user name and a password."));
    }
    let _turn = TURN.lock().unwrap();
    let at = if at.contains("://") { at } else { format!("https://{at}") };
    let (mut all, at) = (load()?, site(&at)?);
    if plan(&at) {
        return Err(Fault::new("blocked", "It holds an AI plan of yours, and those stay with their own programs."));
    }
    let name = put(&mut all, at, user, password, None);
    save(&all)?;
    tell(ws, "", json!({"passwords":all.len()}))?;
    Ok(json!({"name":name}))
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Name {
    name: String,
}
pub fn forget(ws: &Arc<Workspace>, c: Caller, a: Value) -> Reply {
    user(c)?;
    let Name { name } = args(a)?;
    vault::present(ws)?;
    check::deletion()?;
    let _turn = TURN.lock().unwrap();
    let mut all = load()?;
    let before = all.len();
    all.retain(|e| e.name != name);
    if all.len() == before {
        return Err(Fault::new("missing", "No password has that name."));
    }
    save(&all)?;
    tell(ws, "", json!({"passwords":all.len()}))?;
    Ok(json!({}))
}

// ---- from Chrome
/// Chrome keeps the word for its key in the keyring, under the name of the program.
fn word(profile: &Profile) -> Result<Zeroizing<String>> {
    let app = match profile.browser {
        "chromium" | "ungoogled-chromium" => "chromium",
        "brave" => "brave",
        _ if profile.chromium().is_some() => "chrome",
        _ => return Err(format!("Passwords can't be copied from {} yet. Use bloodline password add.", profile.app)),
    };
    keys::read("timeout", &["-k", "1", "5", "secret-tool", "lookup", "application", app])
        .map_err(|_| "Chrome's key isn't in the keyring, or the keyring is locked.".into())
}
type Block = Zeroizing<[u8; 16]>;
fn chromes(word: &[u8]) -> Block {
    let mut key = Zeroizing::new([0; 16]);
    pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA1, NonZeroU32::MIN, b"saltysalt", word, &mut *key);
    key
}
/// AES-128 in CBC with spaces as the first block, the way Chrome writes on Linux.
fn open(key: &Block, sealed: &[u8]) -> Option<Zeroizing<String>> {
    let body = sealed.strip_prefix(b"v11")?;
    if body.is_empty() || !body.len().is_multiple_of(16) {
        return None;
    }
    let (cipher, mut last) = (aes::Aes128::new(GenericArray::from_slice(&**key)), [b' '; 16]);
    let mut plain = Zeroizing::new(Vec::with_capacity(body.len()));
    for part in body.as_chunks::<16>().0 {
        let mut block = GenericArray::from(*part);
        cipher.decrypt_block(&mut block);
        plain.extend(block.iter().zip(last).map(|(a, b)| a ^ b));
        last = *part;
    }
    let pad = *plain.last()? as usize;
    if !(1..=16).contains(&pad) || !plain[plain.len() - pad..].iter().all(|b| *b as usize == pad) {
        return None;
    }
    let end = plain.len() - pad;
    plain.truncate(end);
    String::from_utf8(plain.to_vec()).ok().map(Zeroizing::new)
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct From {
    profile: Option<PathBuf>,
    /// Without any, all of them.
    #[serde(default)]
    sites: Vec<String>,
    /// These not, by the name people have for a site.
    #[serde(default)]
    not: Vec<String>,
}
/// Copies what Chrome has saved. Nothing of a password is in the answer.
pub fn from_chrome(ws: &Arc<Workspace>, c: Caller, a: Value) -> Reply {
    user(c)?;
    vault::present(ws)?;
    if !vault::unlocked() {
        return Err(Fault::new("locked", "Unlock sign-ins first. Run bloodline ws login.protect to set up storage."));
    }
    let From { profile, sites, not } = args(a)?;
    let profile = match profile {
        Some(path) => source::find(&path)?,
        None => {
            let mut profiles = source::profiles().into_iter().filter(|p| p.browser == "chrome");
            let first = profiles.next().ok_or("No matching browser profile. See bloodline ws history.chrome.")?;
            if profiles.next().is_some() {
                return Err("More than one profile. Give password.bring a profile path from bloodline ws history.chrome.".into());
            }
            first
        }
    };
    let key = chromes(word(&profile)?.as_bytes());
    let profile = profile.path;
    let temp = session::profile()?;
    let _turn = TURN.lock().unwrap();
    let mut all = load()?;
    let (mut saved, mut left) = (vec![], vec![]);
    for source in ["Login Data", "Login Data For Account"] {
        if !profile.join(source).is_file() {
            continue;
        }
        let db = bring::copy(&profile.join(source), &temp.0.join(source))?;
        let mut rows = db.prepare(
            "SELECT origin_url, username_value, password_value FROM logins WHERE blacklisted_by_user = 0 ORDER BY date_last_used",
        )?;
        for row in rows.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Vec<u8>>(2)?)))? {
            let (url, who, sealed) = row?;
            let Ok(at) = site(&url) else { continue };
            let short = url::Url::parse(&at).ok().and_then(|u| u.host_str().map(bring::site)).unwrap_or_default();
            if not.contains(&short) || !sites.is_empty() && !sites.contains(&short) {
                continue;
            }
            let why = if plan(&at) {
                "It holds an AI plan of yours, and those stay with their own programs."
            } else if asks::blocked(&at) {
                "That site is blocked."
            } else {
                match open(&key, &sealed).filter(|p| !p.is_empty()) {
                    None => "Chrome has no password there that can be read.",
                    Some(password) => match put(&mut all, at.clone(), who.clone(), password, Some(profile.display().to_string())) {
                        Some(name) => {
                            saved.push(json!({"name":name,"site":at,"user":who}));
                            continue;
                        }
                        None => "You gave this one yourself, and it stays.",
                    },
                }
            };
            left.push(json!({"site":at,"why":why}));
        }
    }
    save(&all)?;
    tell(ws, "", json!({"passwords":all.len()}))?;
    Ok(json!({"saved":saved,"left":left}))
}

/// `bloodline password`: what there is, what Chrome has, one more, one less.
pub fn command(words: &[String]) -> Result<bool> {
    use crate::workspace::bridge::once;
    let text = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_string();
    let ready = || -> Result<()> {
        if once("login.status", json!({}))?["enrolled"] != true {
            once("login.protect", json!({}))?;
        }
        Ok(())
    };
    match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => {
            for e in once("password.list", json!({}))?.as_array().into_iter().flatten() {
                println!("{}  {}", text(e, "name"), text(e, "user"));
            }
        }
        ["--from-chrome", ref sites @ ..] => {
            ready()?;
            let done = once("password.bring", json!({"sites":sites}))?;
            for s in done["saved"].as_array().into_iter().flatten() {
                println!("{}  {}", text(s, "name"), text(s, "user"));
            }
            for s in done["left"].as_array().into_iter().flatten() {
                println!("Not {}: {}", text(s, "site"), text(s, "why"));
            }
        }
        ["add", site, user] => {
            ready()?;
            let password = hidden()?;
            println!(
                "Agents can use it as {}.",
                text(&once("password.add", json!({"site":site,"user":user,"password":*password}))?, "name")
            );
        }
        ["forget", name] => {
            once("password.forget", json!({"name":name}))?;
        }
        _ => return Err("Usage: bloodline password [--from-chrome [SITE...] | add ADDRESS USER | forget NAME]".into()),
    }
    Ok(true)
}
/// Typed without showing it, or from a pipe. Never an argument: every program can read those.
fn hidden() -> Result<Zeroizing<String>> {
    use std::io::{IsTerminal, stdin};
    let shown = stdin().is_terminal();
    let echo = |mode| Command::new("stty").arg(mode).status().is_ok_and(|s| s.success());
    if shown {
        if !echo("-echo") {
            return Err("Cannot hide the password in this terminal. Nothing was read.".into());
        }
        eprint!("Password: ")
    }
    let mut line = Zeroizing::new(String::new());
    let got = stdin().read_line(&mut line);
    if shown {
        echo("echo");
        eprintln!()
    }
    got.map_err(|e| e.to_string())?;
    let end = line.trim_end_matches(['\r', '\n']).len();
    line.truncate(end);
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aes::cipher::BlockEncrypt;

    #[test]
    fn reads_what_chrome_writes() {
        let key = chromes(b"a word");
        let seal = |text: &str| {
            let (cipher, mut last, mut out) = (aes::Aes128::new(GenericArray::from_slice(&*key)), [b' '; 16], b"v11".to_vec());
            let mut text = text.as_bytes().to_vec();
            let pad = 16 - text.len() % 16;
            text.extend(vec![pad as u8; pad]);
            for part in text.as_chunks::<16>().0 {
                let mut block = GenericArray::from(std::array::from_fn::<u8, 16, _>(|i| part[i] ^ last[i]));
                cipher.encrypt_block(&mut block);
                last = block.into();
                out.extend(last);
            }
            out
        };
        for text in ["", "short", "exactly sixteen!", "longer than one block, with ü"] {
            assert_eq!(open(&key, &seal(text)).unwrap().as_str(), text);
        }
        assert!(open(&chromes(b"another"), &seal("short")).is_none_or(|t| t.as_str() != "short"));
        assert!(open(&key, b"v10abc").is_none());
    }
    #[test]
    fn what_he_gave_himself_is_not_replaced() {
        let mut all = vec![];
        let word = |s: &str| Zeroizing::new(s.to_string());
        let mut put = |user: &str, password: &str, from: Option<&str>| {
            super::put(&mut all, "https://www.shop.example".into(), user.into(), word(password), from.map(String::from))
        };
        assert_eq!(put("ana", "1", Some("p")).as_deref(), Some("shop.example"));
        assert_eq!(put("ben", "2", Some("p")).as_deref(), Some("shop.example-2"));
        assert_eq!(put("ana", "3", None).as_deref(), Some("shop.example"));
        assert_eq!(put("ana", "4", Some("p")), None);
        assert_eq!(put("ben", "5", Some("p")).as_deref(), Some("shop.example-2"));
        assert_eq!(all.iter().map(|e| e.password.as_str()).collect::<Vec<_>>(), ["3", "5"]);
    }
}
