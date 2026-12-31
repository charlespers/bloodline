//! Only a user-selected entry, never search the vault by the URL on the page.
use super::{Key, Result, Url, paths};
use std::process::Command;
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

pub type Secret = Zeroizing<String>;
const LOCKED: &str = "Check the entry and unlock your manager’s command line tool. Then try again.";
const WRONG: &str = "The entry needs this exact site and user name. Check both in your manager.";

pub(in crate::workspace::parts::logins) fn read(exe: &str, args: &[&str]) -> Result<Secret> {
    run(Command::new(exe).args(args), || false)
}
pub(super) fn run(cmd: &mut Command, over: impl Fn() -> bool + Sync) -> Result<Secret> {
    let start = Instant::now();
    let out = paths::output(cmd, || over() || start.elapsed() >= Duration::from_secs(30)).map_err(|_| LOCKED)?;
    let mut text = Secret::new(String::from_utf8(out.stdout).map_err(|_| LOCKED)?);
    if !out.status.success() || text.len() > 262144 {
        return Err(LOCKED.into());
    }
    if text.ends_with('\n') {
        text.pop();
    }
    if text.is_empty() { Err(LOCKED.into()) } else { Ok(text) }
}

impl Key {
    pub(super) fn validate(&self) -> Result<()> {
        let id = self.item.as_str();
        let valid = match self.manager.as_str() {
            "bw" | "op" => id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
            "pass-cli" => id.strip_prefix("pass://").is_some_and(|s| s.split('/').count() == 2 && !s.contains(['?', '#'])),
            "keepassxc-cli" => self.database.starts_with('/') && self.database.ends_with(".kdbx"),
            "pass" | "gopass" => !id.starts_with('/') && !id.split('/').any(|p| p == ".." || p.is_empty()),
            "browser" if id.is_empty() => return Ok(()),
            _ => false,
        };
        if !valid || id.is_empty() || id.starts_with('-') || id.len() > 512 || id.chars().any(char::is_control) {
            return Err("Check the manager and entry. Use an item ID or path, not a password.".into());
        }
        Ok(())
    }

    fn keepass(&self, args: &[&str]) -> Result<Secret> {
        // Only the two programs handle the database key. The paths are arguments, not shell text.
        read("sh", &[&["-c", r#"secret-tool lookup bloodline-keepassxc "$1" | keepassxc-cli show -q "$@""#, "sh", &self.database, &self.item][..], args].concat())
    }

    pub(super) fn password(&self, url: &Url, account: &str) -> Result<Secret> {
        self.validate()?;
        let (tool, id) = (self.manager.as_str(), self.item.as_str());
        let matches = |s: &str| crate::login::sign_in_address(s).is_ok_and(|u| u.origin() == url.origin());
        let check = |user: &str, site: bool, password: &str| {
            if user != account || !site || password.is_empty() || password.len() > 4096 || password.contains(['\n', '\r', '\0']) {
                return Err(WRONG.into());
            }
            Ok(Secret::new(password.to_string()))
        };
        match tool {
            "bw" | "op" => {
                let text = if tool == "bw" {
                    read(tool, &["get", "item", id, "--nointeraction"])?
                } else {
                    read(tool, &["item", "get", id, "--format", "json", "--reveal"])?
                };
                let v: serde_json::Value = serde_json::from_str(&text).map_err(|_| LOCKED)?;
                if v["id"] != id {
                    return Err(WRONG.into());
                }
                if tool == "bw" {
                    let l = &v["login"];
                    let site =
                        l["uris"].as_array().into_iter().flatten().any(|u| u["match"] != 5 && u["uri"].as_str().is_some_and(matches));
                    check(l["username"].as_str().unwrap_or_default(), site, l["password"].as_str().unwrap_or_default())
                } else {
                    let field = |key: &str| v["fields"].as_array()?.iter().find(|f| f["id"] == key)?["value"].as_str();
                    let site = v["urls"].as_array().into_iter().flatten().any(|u| u["href"].as_str().is_some_and(matches));
                    check(field("username").unwrap_or_default(), site, field("password").unwrap_or_default())
                }
            }
            "pass-cli" => {
                let field = |key: &str| read(tool, &["item", "view", &format!("{id}/{key}"), "--output", "human"]);
                let user = field("username").ok().filter(|s| !s.is_empty()).map_or_else(|| field("email"), Ok)?;
                let site = matches(&field("url")?);
                check(&user, site, &field("password")?)
            }
            "keepassxc-cli" => {
                let raw = self.keepass(&["-s", "-a", "URL", "-a", "UserName", "-a", "Password"])?;
                let [site, user, pw] = raw.split('\n').collect::<Vec<_>>()[..] else { return Err(WRONG.into()) };
                check(user, matches(site), pw)
            }
            "pass" | "gopass" => {
                let raw = if tool == "pass" {
                    read(tool, &["show", id])?
                } else {
                    read(tool, &["show", "--nosync", "--nofuzzysearch", "--noparsing", id])?
                };
                let mut lines = raw.lines();
                let pw = lines.next().unwrap_or_default();
                let field = |key: &str| {
                    lines.clone().filter_map(|s| s.split_once(':')).find(|(k, _)| k.eq_ignore_ascii_case(key)).map_or("", |(_, s)| s.trim())
                };
                check(field("login"), matches(field("url")), pw)
            }
            _ => Err(LOCKED.into()),
        }
    }
}

impl Key {
    pub(super) fn code(&self) -> Option<Secret> {
        let id = self.item.as_str();
        let raw = match self.manager.as_str() {
            "bw" => read("bw", &["get", "totp", id, "--nointeraction"]),
            "op" => read("op", &["item", "get", id, "--otp"]),
            "pass-cli" => read("pass-cli", &["item", "view", &format!("{id}/totp?totp=code"), "--output", "human"]),
            "keepassxc-cli" => self.keepass(&["-t"]),
            "pass" => read("pass", &["otp", id]),
            "gopass" => read("gopass", &["otp", "-o", id]),
            _ => return None,
        };
        raw.ok().filter(|s| super::code::valid(s))
    }
}
