//! Omarchy keeps several sign-ins of one tool, each in a folder of its own. Each of them is a plan here: `claude` is the first one,
//! `claude@work` the one it calls "work". Only its list of folders is read. The sign-ins stay where they are, and only the tool opens them.
use crate::paths;
use serde_json::Value;
use std::fs;
use std::path::PathBuf;

// Grok's sandbox refuses a folder with links in it, which is what Omarchy makes. So it gets the place of the sign-in alone.
const HOMES: [(&str, &str); 3] = [("claude", "CLAUDE_CONFIG_DIR"), ("codex", "CODEX_HOME"), ("grok", "GROK_AUTH_PATH")];

#[derive(Debug, PartialEq)]
pub struct Account {
    /// What a plan is called here.
    pub id: String,
    /// What Omarchy calls the account.
    pub key: String,
    pub label: String,
    /// `CODEX_HOME=/folder`, or nothing for the place where the tool looks by itself.
    pub home: Option<String>,
}

/// The tool behind a plan.
pub fn kind(id: &str) -> &str {
    id.split_once('@').map_or(id, |(tool, _)| tool)
}

/// The accounts of one tool, the one Omarchy uses now first. Empty without such a list, and with one account only.
pub fn of(tool: &str) -> Vec<Account> {
    let Some((_, var)) = HOMES.iter().find(|h| h.0 == tool) else { return vec![] };
    let file = paths::home().join(format!(".local/state/omarchy/agents/accounts/{tool}.json"));
    let list = fs::read(file).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok()).unwrap_or_default();
    let usual = paths::home().join(format!(".{tool}"));
    let one = |a: &Value| {
        let key = a["id"].as_str().filter(|k| !k.is_empty() && !k.contains(['@', '\n', '/']))?;
        // An account that was never signed in to, or no longer is, is no plan.
        a["accountId"].as_str().filter(|s| !s.is_empty())?;
        // Claude's sign-ins change places when he switches. `login` says where each one is now.
        let home = a["login"].as_str().or(a["home"].as_str()).filter(|h| !h.is_empty() && usual != PathBuf::from(h));
        if home.is_some_and(|h| !h.starts_with('/') || h.contains('\n')) {
            return None;
        }
        Some(Account {
            id: if a["primary"] == true { tool.into() } else { format!("{tool}@{key}") },
            key: key.into(),
            label: a["label"].as_str().filter(|l| !l.trim().is_empty()).unwrap_or(key).into(),
            home: home.map(|h| format!("{var}={h}{}", if tool == "grok" { "/auth.json" } else { "" })),
        })
    };
    let mut all: Vec<_> = list["accounts"].as_array().into_iter().flatten().filter_map(one).collect();
    all.sort_by_key(|a| list["active"] != a.key.as_str());
    if all.len() < 2 && all.iter().all(|a| a.id == tool) { vec![] } else { all }
}

/// The folders in which Claude Code or Codex keeps its settings, when it has more than one.
pub fn folders(tool: &str) -> Vec<PathBuf> {
    let usual = paths::home().join(format!(".{tool}"));
    of(tool).iter().map(|a| a.home.as_deref().and_then(|h| h.split_once('=')).map_or(usual.clone(), |(_, h)| h.into())).collect()
}
