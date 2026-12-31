//! Where things live, what the user configured, and which thread a caller belongs to.
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output, Stdio};
use std::sync::mpsc;
use std::time::Duration;
use std::{env, fs, io, thread};

pub type Result<T> = std::result::Result<T, String>;

#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Config {
    /// "read" makes every session send only GET, HEAD and OPTIONS.
    pub access: String,
    /// Then a thread's pages are saved to disk and closed.
    pub idle_minutes: f64,
    /// Above this, the threads idle longest are put away first,
    pub memory_mb: u64,
    /// but never one used this recently.
    pub spare_seconds: f64,
    /// For saved threads and job results.
    pub keep_days: u64,
    /// Background jobs and reads running at once, over all threads.
    pub max_jobs: usize,
    pub max_reads: usize,
    pub blood: Option<PathBuf>,
    pub chrome: Option<PathBuf>,
    pub secrets: BTreeMap<String, Secret>,
    /// Asks the user in place of a desktop notification. It gets the question as JSON and prints "yes" or "no".
    pub ask: Vec<String>,
    /// Opens the question deck. Without it, Review opens bloodline approve in a terminal.
    pub review: Vec<String>,
    /// In a signed-in session, buttons like Post, Pay and Delete work only through `approve`.
    pub guard: bool,
}
#[derive(Deserialize)]
pub struct Secret {
    pub origin: String,
    pub command: Vec<String>,
}
impl Default for Config {
    fn default() -> Self {
        Config {
            access: "full".into(),
            idle_minutes: 15.0,
            memory_mb: 2000,
            spare_seconds: 120.0,
            keep_days: 7,
            max_jobs: 6,
            max_reads: 4,
            blood: None,
            chrome: None,
            secrets: BTreeMap::new(),
            ask: Vec::new(),
            review: Vec::new(),
            guard: true,
        }
    }
}

pub fn home() -> PathBuf {
    PathBuf::from(env::var_os("HOME").unwrap_or_else(|| "/".into()))
}
/// A folder as the user writes it, with "~" for his home.
pub fn whole(folder: &str) -> PathBuf {
    match folder.strip_prefix("~").filter(|rest| rest.is_empty() || rest.starts_with('/')) {
        Some(rest) => home().join(rest.trim_start_matches('/')),
        None => folder.into(),
    }
}
fn base(xdg: &str, fallback: &str) -> PathBuf {
    if let Some(own) = env::var_os("BLOODLINE_HOME") {
        return own.into();
    }
    env::var_os(xdg).map(PathBuf::from).unwrap_or_else(|| home().join(fallback)).join("bloodline")
}
pub fn state() -> PathBuf {
    base("XDG_STATE_HOME", ".local/state")
}
pub fn config_file() -> PathBuf {
    base("XDG_CONFIG_HOME", ".config").join("config.json")
}
pub fn config() -> Result<Config> {
    match fs::read(config_file()) {
        Ok(text) => serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", config_file().display())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Config::default()),
        Err(e) => Err(format!("{}: {e}", config_file().display())),
    }
}

/// A folder only this user can open.
pub fn private_dir(dir: &Path) -> Result<()> {
    let fail = |e| format!("{}: {e}", dir.display());
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).map_err(fail)?;
    let meta = fs::symlink_metadata(dir).map_err(fail)?;
    if !meta.is_dir() || meta.uid() != unsafe { libc::getuid() } {
        return Err(format!("{} belongs to someone else", dir.display()));
    }
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).map_err(fail)
}
pub fn write_private(file: &Path, data: &[u8]) -> Result<()> {
    let next = file.with_extension(random());
    let write = || {
        let mut part = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&next)?;
        part.write_all(data).and_then(|_| fs::rename(&next, file)).inspect_err(|_| {
            let _ = fs::remove_file(&next);
        })
    };
    write().map_err(|e| format!("{}: {e}", file.display()))
}

/// Beside the state, not in XDG_RUNTIME_DIR: Codex and Grok start MCP servers without that variable.
pub fn socket() -> Result<PathBuf> {
    let path = state().join("bloodline.sock");
    if path.as_os_str().len() < 100 {
        return Ok(path);
    }
    // Systems allow 104 or 108 bytes.
    let dir = PathBuf::from(format!("/tmp/bloodline-{}", unsafe { libc::getuid() }));
    private_dir(&dir)?;
    Ok(dir.join(format!("{}.sock", key(&state().to_string_lossy()))))
}

/// Use only conversation IDs the tool actually gives us. Cursor can give one to its shell but not its MCP server.
/// Sharing by folder, parent process or trace could mix sign-ins.
pub fn thread() -> String {
    ["BLOODLINE_THREAD", "CODEX_THREAD_ID", "T3CODE_THREAD_ID", "CLAUDE_CODE_SESSION_ID", "CURSOR_CONVERSATION_ID", "GROK_SESSION_ID"]
        .iter()
        .find_map(|name| env::var(name).ok().filter(|v| !v.trim().is_empty()))
        .unwrap_or_else(|| format!("connection-{}", random()))
}

pub fn random() -> String {
    let mut bytes = [0u8; 8];
    fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut bytes)).expect("/dev/urandom");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
/// A file name for any text (FNV-1a, 128 bits).
pub fn key(text: &str) -> String {
    let hash =
        text.bytes().fold(0x6c62272e07bb014262b821756295c58d_u128, |h, b| (h ^ b as u128).wrapping_mul(0x0000000001000000000000000000013b));
    format!("{hash:032x}")
}
pub fn safe_name(name: &str) -> Result<&str> {
    let fine =
        (1..=64).contains(&name.len()) && !name.starts_with('.') && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    if fine { Ok(name) } else { Err("Names use letters, digits, \".\", \"_\" and \"-\", up to 64.".into()) }
}

pub fn which(name: &str) -> Option<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    env::split_paths(&path).chain([home().join(".local/bin")]).map(|dir| dir.join(name)).find(|p| p.is_file())
}
pub fn blood() -> Result<PathBuf> {
    config()?
        .blood
        .or_else(|| which("blood-browser"))
        .ok_or_else(|| "blood-browser is not installed. See https://bloodbrowser.context.dev/docs/install".into())
}
pub fn chrome() -> Result<PathBuf> {
    use crate::workspace::parts::desk::kin;
    if let Some(program) = config()?.chrome {
        return Ok(program);
    }
    if let Some(program) = kin::selected().iter().find_map(|app| app.program()) {
        return Ok(program);
    }
    let mut installed = kin::ALL.iter().filter_map(|app| app.program());
    if let Some(first) = installed.next() {
        // Only consult the desktop if there's actually a choice, once per daemon.
        static DEFAULT: std::sync::OnceLock<Option<kin::App>> = std::sync::OnceLock::new();
        if installed.any(|path| path != first)
            && let Some(program) = DEFAULT.get_or_init(|| kin::desktop().ok().flatten()).and_then(|b| b.program())
        {
            return Ok(program);
        }
        return Ok(first);
    }
    #[cfg(target_os = "macos")]
    for app in ["Google Chrome", "Chromium", "Brave Browser"] {
        let path = PathBuf::from(format!("/Applications/{app}.app/Contents/MacOS/{app}"));
        if path.is_file() {
            return Ok(path);
        }
    }
    Err(format!("Install a native browser: {}.", kin::ids(kin::ALL.iter())))
}

/// On Linux the child dies with the spawning thread. Check the parent too: it may have died before prctl.
pub fn tied(command: &mut Command, _signal: libc::c_int) -> &mut Command {
    #[cfg(target_os = "linux")]
    unsafe {
        let parent = libc::getpid();
        command.pre_exec(move || {
            if libc::prctl(libc::PR_SET_PDEATHSIG, _signal) != 0 || libc::getppid() != parent {
                return Err(io::Error::from_raw_os_error(libc::ESRCH));
            }
            Ok(())
        });
    }
    command.process_group(0)
}

/// What a command says, ended with all it started when `over` comes true.
pub fn output(command: &mut Command, over: impl Fn() -> bool + Sync) -> io::Result<Output> {
    fed(command, Stdio::null(), over)
}
/// The same, with something to read.
pub fn fed(command: &mut Command, input: Stdio, over: impl Fn() -> bool + Sync) -> io::Result<Output> {
    let mut child = tied(command, libc::SIGKILL).stdin(input).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let group = -(child.id() as i32);
    let (ended, end) = mpsc::channel::<()>();
    thread::scope(|s| {
        // Reads in here and watches in there, so that nothing waits for the next look at the clock.
        let (mut out, mut err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
        let err = s.spawn(move || {
            let mut text = Vec::new();
            err.read_to_end(&mut text).map(|_| text)
        });
        let over = &over;
        s.spawn(move || {
            while end.recv_timeout(Duration::from_millis(50)) == Err(mpsc::RecvTimeoutError::Timeout) {
                if over() || crate::workspace::parts::asks::paused() {
                    unsafe { libc::kill(group, libc::SIGKILL) };
                    break;
                }
            }
        });
        let mut stdout = Vec::new();
        out.read_to_end(&mut stdout)?;
        let stderr = err.join().unwrap()?;
        let status = child.wait()?;
        drop(ended);
        Ok(Output { status, stdout, stderr })
    })
}

/// A folder that is gone when this is dropped.
pub struct TempDir(pub PathBuf);
impl TempDir {
    pub fn new() -> Result<TempDir> {
        let dir = env::temp_dir().join(format!("bloodline-{}-{}", process::id(), random()));
        private_dir(&dir)?;
        Ok(TempDir(dir))
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A state folder for one test in this process. Tests run side by side and share the environment, so they take turns at it.
#[cfg(test)]
pub fn own_home() -> (std::sync::MutexGuard<'static, ()>, TempDir) {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let turn = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let home = TempDir::new().unwrap();
    unsafe { env::set_var("BLOODLINE_HOME", &home.0) };
    (turn, home)
}

/// Whether an address is one to sign in on, by its name.
pub fn sign_in(url: &str) -> bool {
    let Ok(u) = url::Url::parse(url) else { return false };
    let word = |w: &str| {
        matches!(w, "login" | "log-in" | "log_in" | "signin" | "sign-in" | "sign_in" | "sso" | "oauth" | "oauth2" | "saml" | "auth")
    };
    u.path().to_ascii_lowercase().split(['/', '.']).any(word)
        || u.host_str().and_then(|h| h.split('.').next()).is_some_and(|h| word(h) || h == "accounts")
}
#[test]
fn an_address_to_sign_in_on_is_known_by_a_whole_word() {
    for yes in [
        "https://shop.example/login?next=/a",
        "https://accounts.google.com/v3/x",
        "https://a.example/users/sign_in",
        "https://login.live.com/",
    ] {
        assert!(sign_in(yes), "{yes}");
    }
    for no in ["https://shop.example/blog/logins-explained", "https://shop.example/authors/1", "https://shop.example/", "nothing"] {
        assert!(!sign_in(no), "{no}");
    }
}

#[test]
fn failed_replacements_leave_no_private_scratch_files() {
    let dir = TempDir::new().unwrap();
    let target = dir.0.join("running");
    fs::create_dir(&target).unwrap();
    assert!(write_private(&target, b"draft").is_err());
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
}
