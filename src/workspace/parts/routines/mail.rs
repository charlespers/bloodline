//! Sources supply stable ids and messages. Fetching must not consume them:
//! only the transaction that creates the task can acknowledge a match.
use super::*;
use mail_parser::{HeaderForm, MessageParser};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct MailMessage {
    #[serde(skip)]
    pub key: String,
    id: String,
    message_id: String,
    #[serde(alias = "sender")]
    pub from: String,
    pub subject: String,
    date: String,
    #[serde(alias = "tags")]
    pub labels: Vec<String>,
    #[serde(alias = "text")]
    body: String,
}

fn matches(filter: &Value, text: &str) -> bool {
    let text = text.to_lowercase();
    let contains = |v: &Value| v.as_str().is_some_and(|s| text.contains(&s.trim().to_lowercase()));
    filter.is_null() || filter.as_array().map_or_else(|| contains(filter), |a| a.is_empty() || a.iter().any(contains))
}

impl MailMessage {
    fn accepts(&self, t: &Value) -> bool {
        matches(t.get("from").unwrap_or(&t["sender"]), &self.from)
            && matches(&t["subject"], &self.subject)
            && matches(t.get("label").unwrap_or(&t["labels"]), &self.labels.join("\n"))
    }

    pub fn format_quarantine(&self) -> String {
        let line = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut text = format!("From: {}\nSubject: {}", line(&self.from), line(&self.subject));
        for (name, value) in [("Date", &self.date), ("Message-ID", &self.message_id), ("Labels", &self.labels.join(", "))] {
            if !value.is_empty() {
                text.push_str(&format!("\n{name}: {}", line(value)));
            }
        }
        text.push_str("\n\n");
        text.push_str(&self.body);
        text.retain(|c| {
            (!c.is_control() || matches!(c, '\n' | '\t'))
                && !matches!(c,'\u{200B}'..='\u{200F}'|'\u{FEFF}'|'\u{202A}'..='\u{202E}'|'\u{2066}'..='\u{2069}')
        });
        if text.len() > 16384 {
            text.truncate(text.floor_char_boundary(16384));
            text.push_str("\n… (mail truncated)");
        }
        text
    }
}

pub(super) fn validate(caller: Caller, t: &Value, edit: bool) -> Result<(), Fault> {
    if !t["imap"].is_null() || t["maildir"].is_null() == t["command"].is_null() {
        return Err(bad("Choose a Maildir or a mail command."));
    }
    if !t["command"].is_null() {
        front(caller)?;
        if t["command"]
            .as_array()
            .is_none_or(|a| a.is_empty() || a.iter().any(|v| v.as_str().is_none_or(|s| s.is_empty() || s.contains('\0'))))
        {
            return Err(bad("Provide a mail command as a list of words."));
        }
    } else {
        let dir = required(t, "maildir")?;
        if dir.contains(['\n', '\r', '\\']) || !Path::new(dir).is_absolute() || !edit && !Path::new(dir).is_dir() {
            return Err(bad("Choose an existing Maildir folder."));
        }
    }
    Ok(())
}

pub(super) fn entries(dir: &str) -> Result<Vec<(String, PathBuf)>, Fault> {
    let root = Path::new(dir);
    let mut dirs: Vec<_> = ["new", "cur"].map(|s| root.join(s)).into_iter().filter(|p| p.is_dir() && !p.is_symlink()).collect();
    if dirs.is_empty() {
        dirs.push(root.to_owned())
    }
    let mut entries = vec![];
    for d in dirs {
        for f in files::scan_folder(&d, "*")? {
            let name = f.name.split(":2,").next().unwrap();
            entries.push((format!("maildir:{name}"), f.path.into()));
        }
    }
    entries.sort();
    entries.dedup_by(|a, b| a.0 == b.0);
    Ok(entries)
}

fn read(path: &Path, t: &Value) -> Result<Option<MailMessage>, Fault> {
    let raw = files::prefix(path, 256 * 1024)?;
    let parser = MessageParser::default();
    let Some(h) = parser.parse_headers(&raw) else { return Ok(None) };
    let from = h.header_as("From", HeaderForm::Text);
    let mut m = MailMessage {
        from: from.first().and_then(|v| v.as_text()).unwrap_or_default().into(),
        subject: h.subject().unwrap_or_default().into(),
        date: h.header_raw("Date").unwrap_or_default().trim().into(),
        message_id: h.message_id().unwrap_or_default().into(),
        labels: ["X-GM-Labels", "X-Labels", "Keywords"]
            .into_iter()
            .filter_map(|k| h.header_raw(k))
            .flat_map(|s| s.split([',', ';']))
            .map(|s| s.trim().trim_matches('"').trim_start_matches('\\').to_owned())
            .collect(),
        ..Default::default()
    };
    if !m.accepts(t) {
        return Ok(None);
    }
    if let Some(full) = parser.parse(&raw) {
        m.body = full.body_text(0).unwrap_or_default().into_owned();
    }
    Ok(Some(m))
}

fn command(t: &Value) -> Result<Vec<MailMessage>, Fault> {
    let words: Vec<String> = args(t["command"].clone())?;
    let (bin, args) = words.split_first().ok_or_else(|| bad("Missing mail command."))?;
    let start = Instant::now();
    let out = paths::output(std::process::Command::new(bin).args(args), || start.elapsed() > Duration::from_secs(15))
        .map_err(|e| format!("Mail command failed: {e}"))?;
    if !out.status.success() {
        return Err(format!("Mail command exited {}.", out.status).into());
    }
    let raw = std::str::from_utf8(&out.stdout).map_err(|_| bad("Expected UTF-8 mail."))?.trim();
    if raw.starts_with('[') {
        return Ok(serde_json::from_str(raw)?);
    }
    Ok(raw.lines().filter(|l| !l.trim().is_empty()).map(serde_json::from_str).collect::<Result<_, _>>()?)
}

pub(super) fn pending(ws: &Workspace, r: &Routine) -> Result<(Vec<MailMessage>, Vec<String>), Fault> {
    let t = &r.trigger_json;
    let seen = |key: &str| {
        ws.store.read().prepare_cached("SELECT 1 FROM routine_mail_seen WHERE routine=? AND msg_key=?")?.exists(params![r.id, key])
    };
    let (mut found, mut skipped) = (vec![], vec![]);
    if let Some(dir) = t["maildir"].as_str() {
        for (key, path) in entries(dir)? {
            if seen(&key)? {
                continue;
            }
            if let Some(mut m) = read(&path, t)? {
                m.key = key;
                found.push(m);
                if found.len() == 16 {
                    break;
                }
            } else {
                skipped.push(key)
            }
        }
    } else {
        let mut batch = std::collections::HashSet::new();
        for mut m in command(t)? {
            let id = if m.id.is_empty() { &m.message_id } else { &m.id };
            if id.is_empty() {
                return Err(bad("Give each message a stable id."));
            }
            m.key = format!("cmd:{id}");
            if seen(&m.key)? || !batch.insert(m.key.clone()) {
                continue;
            }
            if m.accepts(t) { found.push(m) } else { skipped.push(m.key) }
        }
    }
    Ok((found, skipped))
}

pub(super) fn mark(db: &Connection, r: &Routine, key: &str, status: &str, now: f64) -> Result<(), Fault> {
    db.prepare_cached("INSERT OR IGNORE INTO routine_mail_seen VALUES(?,?,?,?)")?.execute(params![r.id, key, status, now])?;
    Ok(())
}

pub(super) fn scan(ws: &Arc<Workspace>, r: &Routine, reason: &str, fired: &mut Vec<Value>) -> Result<(), Fault> {
    let (found, skipped) = match pending(ws, r) {
        Ok(v) => v,
        Err(e) => return files::failed(ws, r, reason, fired, e),
    };
    if !skipped.is_empty() {
        ws.change(|db, _| {
            let now = now_secs();
            if Routine::current(db, &r.id)? == *r {
                for key in skipped {
                    mark(db, r, &key, "filtered", now)?
                }
            }
            Ok(())
        })?;
    }
    let inputs = found.iter().map(|m| (format!("mail:{}", paths::key(&m.key)), Input::Mail(m)));
    files::deliver(ws, r, reason, fired, inputs, found.len() == 16)
}
