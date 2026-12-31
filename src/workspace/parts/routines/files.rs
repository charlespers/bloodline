//! Never open a symlink or block on a pipe in a watched directory.
use super::*;
use std::{
    ffi::CString,
    io::Read,
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
    time::Duration,
};

pub(super) fn prefix(path: &Path, max: u64) -> Result<Vec<u8>, Fault> {
    let read = || {
        let f = fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK).open(path)?;
        if !f.metadata()?.is_file() {
            return Err(std::io::Error::other("Not a regular file."));
        }
        let mut bytes = vec![];
        f.take(max).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    read().map_err(|e| Fault::new("storage", format!("{}: {e}", path.display())))
}

pub fn text(path: &Path, max: usize) -> Result<String, Fault> {
    let bytes = prefix(path, max as u64 + 1)?;
    if bytes.len() > max {
        return Err(Fault::new("large", format!("{} is over {max} bytes.", path.display())));
    }
    String::from_utf8(bytes).map_err(|_| bad("Expected UTF-8 text."))
}

#[derive(PartialEq)]
pub struct FileSnapshot {
    pub path: String,
    pub name: String,
    pub size: i64,
    pub mtime_ns: i64,
    pub inode: i64,
}
fn stat(path: &Path) -> Option<FileSnapshot> {
    let m = path.symlink_metadata().ok()?;
    if !m.is_file() {
        return None;
    }
    Some(FileSnapshot {
        path: path.to_str()?.into(),
        name: path.file_name()?.to_str()?.into(),
        size: m.len() as i64,
        mtime_ns: m.mtime().saturating_mul(1_000_000_000).saturating_add(m.mtime_nsec()),
        inode: m.ino() as i64,
    })
}
pub fn scan_folder(dir: &Path, glob: &str) -> Result<Vec<FileSnapshot>, Fault> {
    // "*.png, *.jpg", and SCAN.PDF is a *.pdf.
    let patterns =
        glob.split(',').map(|p| CString::new(p.trim())).collect::<Result<Vec<_>, _>>().map_err(|_| bad("Invalid file pattern."))?;
    let mut files = vec![];
    let fail = |e| Fault::new("folder", format!("{}: {e}", dir.display()));
    for entry in fs::read_dir(dir).map_err(fail)? {
        let path = entry.map_err(fail)?.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else { continue };
        let lower = name.to_ascii_lowercase();
        if [".part", ".crdownload", ".tmp", ".download", ".partial", ".swp", "~"]
            .iter()
            .any(|s| lower.ends_with(s) && !glob.to_ascii_lowercase().ends_with(s))
        {
            continue;
        }
        let name = CString::new(name).unwrap();
        // Both C strings outlive fnmatch. FNM_PERIOD keeps dotfiles opt-in.
        if patterns.iter().any(|p| unsafe { libc::fnmatch(p.as_ptr(), name.as_ptr(), libc::FNM_PERIOD | libc::FNM_CASEFOLD) } == 0)
            && let Some(f) = stat(&path)
        {
            files.push(f)
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}
pub fn verify_whole(files: Vec<FileSnapshot>, ms: u64) -> (Vec<FileSnapshot>, Vec<FileSnapshot>) {
    if !files.is_empty() {
        thread::sleep(Duration::from_millis(ms.min(2000)))
    }
    files.into_iter().partition(|f| f.size > 0 && stat(Path::new(&f.path)).as_ref() == Some(f))
}
pub fn preview_file(f: &FileSnapshot) -> String {
    let mut out = format!("File: {}\nPath: {}\nSize: {} bytes", f.name, f.path, f.size);
    if f.size <= 8192
        && let Ok(s) = text(Path::new(&f.path), 8192)
        && !s.contains('\0')
    {
        out.push_str("\n\n");
        out.push_str(&s);
    }
    out
}

pub(super) fn pending(ws: &Workspace, r: &Routine, folder: &str) -> Result<Vec<FileSnapshot>, Fault> {
    let scanned = scan_folder(Path::new(folder), r.trigger_json["glob"].as_str().unwrap_or("*"))?;
    let mut candidates = vec![];
    {
        let db = ws.store.read();
        let mut seen = db.prepare_cached(
            "SELECT 1 FROM routine_file_seen WHERE routine=? AND path=? AND size=? AND mtime_ns=? AND inode=? AND status='processed'",
        )?;
        for f in scanned {
            if !seen.exists(params![r.id, f.path, f.size, f.mtime_ns, f.inode])? {
                candidates.push(f)
            }
        }
    }
    Ok(candidates)
}

pub(super) fn scan(ws: &Arc<Workspace>, r: &Routine, folder: &str, reason: &str, fired: &mut Vec<Value>) -> Result<(), Fault> {
    let t = &r.trigger_json;
    let candidates = match pending(ws, r, folder) {
        Ok(v) => v,
        Err(e) => return failed(ws, r, reason, fired, e),
    };
    let (whole, writing) = verify_whole(candidates, t["settle_ms"].as_u64().unwrap_or(500));
    let retry = !writing.is_empty();
    for f in writing {
        fired.push(json!({"routine":r.id,"status":"settling","file":f.path}))
    }
    let inputs = whole.iter().map(|f| (format!("file:{}:{}:{}:{}", paths::key(&f.path), f.inode, f.mtime_ns, f.size), Input::File(f)));
    deliver(ws, r, reason, fired, inputs, retry)
}

pub(super) fn failed(ws: &Workspace, r: &Routine, reason: &str, fired: &mut Vec<Value>, e: Fault) -> Result<(), Fault> {
    let now = now_secs();
    if r.next_due.is_some_and(|d| d > now) && r.schedule.is_none() {
        return Ok(());
    }
    let mut u = Run::due(r, reason, format!("check:{}", paths::random()));
    ws.change(|db, c| {
        let mut job = Routine::current(db, &r.id)?;
        if job == *r {
            job.next_due = Some(now + 60.);
            job.schedule(now)?;
            u.transition(db, c, &mut job, State::Failed(&e.message))?;
            fired.push(json!(u));
        }
        Ok(())
    })
}

pub(super) fn deliver<'a>(
    ws: &Arc<Workspace>,
    r: &Routine,
    reason: &str,
    fired: &mut Vec<Value>,
    inputs: impl Iterator<Item = (String, Input<'a>)>,
    mut retry: bool,
) -> Result<(), Fault> {
    for (slot, input) in inputs {
        let current = Routine::current(&ws.store.read(), &r.id)?;
        if !current.enabled || current.trigger_json != r.trigger_json {
            break;
        }
        let res = fire(ws, &current, Run::due(&current, reason, slot), input)?;
        let blocked = res["task"].is_null() && res["status"] != "deduped";
        fired.push(res);
        if blocked {
            retry = true;
            break;
        }
    }
    // A mail command returns the same unconsumed messages on its next poll.
    retry &= r.trigger_json["command"].is_null() || r.trigger() != "mail";
    let now = now_secs();
    // A path unit won't fire again just because the writer finished during
    // settling, or the previous run ended. Leave a timed retry for those edges.
    if retry || r.next_due.is_some_and(|d| d <= now) {
        ws.change(|db, c| {
            let mut job = Routine::current(db, &r.id)?;
            if job.enabled && job.trigger_json == r.trigger_json {
                job.next_due = if retry { Some(now + 10.) } else { None };
                if !retry {
                    job.schedule(now)?
                }
                job.save(db, c)?;
            }
            Ok(())
        })?;
    }
    Ok(())
}
