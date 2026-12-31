//! No key lookup at daemon start. A random Secret Service item, checked
//! before publishing its id. Never replace an item on a failed lookup.
use super::{Caller, Fault, Reply, Value, Workspace, json, login, paths, user};
use paths::Result;
use ring::{
    aead,
    rand::{SecureRandom, SystemRandom},
};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::{env, fs};
use zeroize::Zeroizing;

const MAGIC: &[u8] = b"BL1\0";
const LOCKED: &str = "Sign-ins are locked. Unlock the keyring, then run bloodline ws login.unlock.";
const DAMAGED: &str = "The sign-in file or key changed. Restore the original file and keyring.";
const SERVICE: &str = "Cannot reach an unlocked keyring. Check Secret Service and secret-tool.";
type Key = Zeroizing<Vec<u8>>;
static KEY: Mutex<Option<Key>> = Mutex::new(None);
static TURN: Mutex<()> = Mutex::new(());
static SCREEN: Mutex<(bool, u64)> = Mutex::new((false, 0));

fn marker() -> PathBuf {
    paths::state().join("logins/.key-id")
}
pub fn enrolled() -> bool {
    marker().try_exists().unwrap_or(true)
}
pub(super) fn epoch() -> u64 {
    SCREEN.lock().unwrap().1
}
pub fn unlocked() -> bool {
    KEY.lock().unwrap().is_some()
}
pub(in crate::workspace::parts) fn present(ws: &Workspace) -> std::result::Result<(), Fault> {
    if SCREEN.lock().unwrap().0
        || ws.store.read().query_row("SELECT EXISTS(SELECT 1 FROM desk WHERE name='away')", [], |r| r.get::<_, bool>(0))?
    {
        return Err(Fault::new("blocked", "Unlock the screen first."));
    }
    Ok(())
}

// Unenrolled, headless, isolated development homes can still run the
// legacy HTTP loopback fixtures. Never use this for a real site.
pub fn local(url: &str) -> bool {
    !enrolled()
        && env::var_os("BLOODLINE_HOME").is_some()
        && ["DBUS_SESSION_BUS_ADDRESS", "DISPLAY", "WAYLAND_DISPLAY"].iter().all(|v| env::var_os(v).is_none())
        && login::destination(url).is_ok_and(|u| u.scheme() == "http")
}

fn tool(id: &str, put: Option<&[u8]>) -> Result<Zeroizing<Vec<u8>>> {
    let mut command = Command::new("timeout");
    command.args(["-k", "1", "5", "secret-tool"]);
    if put.is_some() {
        command.args(["store", "--label=Bloodline sign-ins"]);
    } else {
        command.arg("lookup");
    }
    let mut child =
        command.args(["bloodline", id]).stdin(Stdio::piped()).stderr(Stdio::null()).stdout(Stdio::piped()).spawn().map_err(|_| SERVICE)?;
    if let Some(secret) = put {
        let _ = child.stdin.take().unwrap().write_all(secret);
    }
    let out = child.wait_with_output().map_err(|_| SERVICE)?;
    let bytes = Zeroizing::new(out.stdout);
    if !out.status.success() {
        return Err(SERVICE.into());
    }
    Ok(bytes)
}
fn lookup(id: &str) -> Result<Key> {
    let bytes = tool(id, None)?;
    let raw = bytes.strip_suffix(b"\n").unwrap_or(&bytes);
    if raw.len() != 64 || !raw.iter().all(u8::is_ascii_hexdigit) || format!("{:x}", Sha256::digest(raw)) != id {
        return Err(DAMAGED.into());
    }
    let mut key = Zeroizing::new(Vec::with_capacity(32));
    for pair in raw.as_chunks::<2>().0 {
        key.push(u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).map_err(|_| DAMAGED)?);
    }
    Ok(key)
}
fn key(create: bool) -> Result<Key> {
    if enrolled() {
        let id = fs::read_to_string(marker()).map_err(|_| DAMAGED)?;
        if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(DAMAGED.into());
        }
        return lookup(&id);
    }
    if !create {
        return Err("Run bloodline ws login.protect first.".into());
    }
    let mut bytes = Zeroizing::new([0u8; 32]);
    SystemRandom::new().fill(&mut *bytes).map_err(|_| SERVICE)?;
    let raw = Zeroizing::new(format!("{:x}", Sha256::digest(*bytes)));
    let id = format!("{:x}", Sha256::digest(raw.as_bytes()));
    tool(&id, Some(raw.as_bytes()))?;
    let key = lookup(&id)?;
    atomic(&marker(), id.as_bytes())?;
    Ok(key)
}

pub(super) fn atomic(path: &Path, data: &[u8]) -> Result<()> {
    let dir = path.parent().unwrap();
    let part = dir.join(format!(".sealed-{}", paths::random()));
    let write = || -> std::io::Result<()> {
        let mut f = fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(&part)?;
        f.write_all(data)?;
        f.sync_all()?;
        fs::rename(&part, path)?;
        fs::File::open(dir)?.sync_all()
    };
    write().map_err(|e| {
        let _ = fs::remove_file(part);
        format!("{}: {e}", path.display())
    })
}

fn cipher(key: &[u8]) -> aead::LessSafeKey {
    aead::LessSafeKey::new(aead::UnboundKey::new(&aead::CHACHA20_POLY1305, key).unwrap())
}
fn label(path: &Path) -> aead::Aad<&[u8]> {
    aead::Aad::from(path.strip_prefix(paths::state()).unwrap().as_os_str().as_encoded_bytes())
}
pub fn read(path: &Path) -> Result<Zeroizing<Vec<u8>>> {
    let mut bytes = Zeroizing::new(fs::read(path).map_err(|e| e.to_string())?);
    if !bytes.starts_with(MAGIC) {
        if enrolled() {
            return Err("Run bloodline ws login.protect to move old files.".into());
        }
        return Ok(bytes);
    }
    let held = KEY.lock().unwrap();
    let k = held.as_ref().ok_or(LOCKED)?;
    let nonce = aead::Nonce::try_assume_unique_for_key(bytes.get(4..16).ok_or(DAMAGED)?).map_err(|_| DAMAGED)?;
    let n = cipher(k.as_slice()).open_within(nonce, label(path), &mut bytes, 16..).map_err(|_| DAMAGED)?.len();
    bytes.truncate(n);
    Ok(bytes)
}
pub fn write(path: &Path, bytes: Vec<u8>, plain: bool) -> Result<()> {
    let mut data = Zeroizing::new(bytes);
    let held = KEY.lock().unwrap();
    let Some(k) = held.as_ref() else {
        return if plain && !enrolled() { atomic(path, &data) } else { Err(LOCKED.into()) };
    };
    let mut nonce = [0u8; 12];
    SystemRandom::new().fill(&mut nonce).map_err(|_| DAMAGED)?;
    cipher(k.as_slice())
        .seal_in_place_append_tag(aead::Nonce::assume_unique_for_key(nonce), label(path), &mut *data)
        .map_err(|_| DAMAGED)?;
    atomic(path, &[MAGIC, &nonce, &data].concat())
}

fn sealed(path: &Path) -> Result<bool> {
    let mut b = [0; 4];
    fs::File::open(path).and_then(|mut f| f.read(&mut b)).map_err(|e| e.to_string())?;
    Ok(b == MAGIC)
}
pub(crate) fn scan(move_files: bool) -> std::result::Result<Value, Fault> {
    let mut report = json!({"locked":!unlocked(),"enrolled":enrolled(),"moved":0});
    let mut moved = 0;
    for dir in ["logins", "threads", "jobs", "asks"] {
        let mut count = 0;
        let mut encrypted = 0;
        let base = paths::state().join(dir);
        let entries = match fs::read_dir(base) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                report[dir] = json!({"plain":0,"encrypted":0});
                continue;
            }
            r => r.map_err(|e| e.to_string())?,
        };
        for entry in entries {
            let f = entry.map_err(|e| e.to_string())?.path();
            if !f.is_file() || f.is_symlink() || f.file_name().unwrap().as_encoded_bytes().starts_with(b".") {
                continue;
            }
            if !matches!(dir, "logins" | "threads") {
                count += 1;
                continue;
            }
            if sealed(&f)? {
                encrypted += 1;
                continue;
            }
            if move_files {
                let data = fs::read(&f).map_err(|e| e.to_string())?;
                write(&f, data, false)?;
                moved += 1;
                encrypted += 1;
            } else {
                count += 1;
            }
        }
        report[dir] = json!({"plain":count,"encrypted":encrypted});
    }
    report["moved"] = moved.into();
    Ok(report)
}

pub(super) fn status(_: &Arc<Workspace>, c: Caller, _: Value) -> Reply {
    user(c)?;
    scan(false)
}

pub(super) fn unlock(ws: &Arc<Workspace>, c: Caller, protect: bool) -> Reply {
    user(c)?;
    let done = open(ws, protect)?;
    let _ = fs::remove_file(by_hand());
    Ok(done)
}
fn open(ws: &Arc<Workspace>, protect: bool) -> Reply {
    let _turn = TURN.try_lock().map_err(|_| "Another unlock is in progress.")?;
    let epoch = SCREEN.lock().unwrap().1;
    present(ws)?;
    let _lock = login::lock()?;
    if !enrolled() {
        let report = scan(false)?;
        if report["logins"]["encrypted"] != 0 || report["threads"]["encrypted"] != 0 {
            return Err(DAMAGED.into());
        }
    }
    let key = key(protect)?;
    {
        let screen = SCREEN.lock().unwrap();
        if screen.1 != epoch {
            return Err(LOCKED.into());
        }
        *KEY.lock().unwrap() = Some(key);
    }
    let result = match scan(protect) {
        Ok(r) if r["logins"]["plain"] == 0 && r["threads"]["plain"] == 0 => r,
        other => {
            drop(_lock);
            shut(ws, None);
            other?;
            return Err("Finish moving the old files with bloodline ws login.protect.".into());
        }
    };
    if !unlocked() {
        return Err(LOCKED.into());
    }
    drop(_lock);
    super::remove::resume(ws)?;
    super::tell(ws, "", result.clone())?;
    super::asks::moved();
    Ok(result)
}
pub fn screen(ws: &Arc<Workspace>, locked: bool) {
    shut(ws, Some(locked))
}
/// With the screen, his sign-ins are there again, and also after a restart: the bar tells every new daemon how the screen is. Not when
/// he locked them himself.
pub fn again(ws: &Arc<Workspace>) {
    if !enrolled() || unlocked() || by_hand().exists() {
        return;
    }
    let ws = ws.clone();
    std::thread::spawn(move || {
        // The keyring may open a moment after the screen does.
        for wait in [0, 2, 10] {
            std::thread::sleep(std::time::Duration::from_secs(wait));
            if unlocked() || by_hand().exists() || open(&ws, false).is_ok() {
                return;
            }
        }
    });
}
fn by_hand() -> PathBuf {
    paths::state().join("logins/.locked")
}
fn shut(ws: &Arc<Workspace>, away: Option<bool>) {
    let mut screen = SCREEN.lock().unwrap();
    if let Some(lock) = away {
        screen.0 = lock;
        if !lock {
            return;
        }
    }
    screen.1 += 1;
    let active = KEY.lock().unwrap().take().is_some();
    drop(screen);
    super::asks::moved();
    crate::browser::close_windows(None);
    if let Ok(d) = ws.daemon() {
        d.lock_sessions()
    }
    if active {
        let _ = super::tell(ws, "", json!({"locked":true}));
    }
}
pub(super) fn lock(ws: &Arc<Workspace>, c: Caller, _: Value) -> Reply {
    user(c)?;
    if enrolled() {
        atomic(&by_hand(), b"")?;
    }
    shut(ws, None);
    Ok(json!({"locked":true}))
}

// The bar calls desk.locked. Also drop the key before sleep, even if
// the compositor hasn't drawn its lock screen yet.
#[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
pub(super) fn watch(ws: &Arc<Workspace>) {
    #[cfg(target_os = "linux")]
    if env::var_os("BLOODLINE_HOME").is_none() {
        use std::{
            io::{BufRead, BufReader},
            os::unix::process::CommandExt,
        };
        let on = ws.clone();
        std::thread::spawn(move || {
            let mut monitor = Command::new("gdbus");
            monitor
                .args(["monitor", "--system", "--dest", "org.freedesktop.login1"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            unsafe {
                monitor.pre_exec(|| {
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                    Ok(())
                });
            }
            if let Ok(mut child) = monitor.spawn() {
                for line in BufReader::new(child.stdout.take().unwrap()).lines().map_while(|r| r.ok()) {
                    if line.contains(".PrepareForSleep (true") || line.contains(".Session.Lock (") {
                        shut(&on, None)
                    }
                }
                let _ = child.wait();
            }
            shut(&on, None);
        });
    }
}
