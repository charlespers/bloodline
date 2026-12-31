//! One serialized snapshot of the desired units. Cache only a successful arm:
//! matching bytes don't prove the manager was running when we wrote them.
use super::*;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const TIMER: &str = "bloodline-wake.timer";
const BOOT: &str = "bloodline-boot.service";
#[derive(PartialEq)]
struct Plan {
    due: Option<i64>,
    paths: Vec<(String, String)>,
}
static ARMED: Mutex<Option<Plan>> = Mutex::new(None);

// Some desktop idle inhibitors also inhibit screen locking. Ask only for
// weak sleep inhibition: the owner, lid policy and privileged power manager
// must remain free to suspend. Don't try to authenticate a background job.
struct Inhibitor {
    deadline: f64,
    child: Option<Child>,
}
static INHIBITOR: Mutex<Option<Inhibitor>> = Mutex::new(None);

fn start_inhibitor(bin: PathBuf, seconds: u64) -> Option<Child> {
    // The pipe belongs to the daemon, not the short-lived socket thread
    // (PR_SET_PDEATHSIG fires when that thread exits). EOF releases on crash.
    Command::new(bin)
        .args(["--no-ask-password", "--what=sleep", "--mode=block-weak", "--who=bloodline", "--why=Running a routine"])
        .args(["timeout", "--foreground", &seconds.to_string(), "cat"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()
}

pub(super) fn trial_tool(name: &str) -> Option<PathBuf> {
    let Some(home) = env::var_os("BLOODLINE_HOME") else { return Some(name.into()) };
    let stub = PathBuf::from(home).join("fake_bin").join(name);
    (stub.is_absolute() && stub.is_file() && !stub.is_symlink() && !stub.parent()?.is_symlink()).then_some(stub)
}

// Don't rely solely on the desktop's critical-power override.
fn low_battery() -> bool {
    let root =
        env::var_os("BLOODLINE_HOME").map(|h| PathBuf::from(h).join("power_supply")).unwrap_or_else(|| "/sys/class/power_supply".into());
    let Ok(devices) = fs::read_dir(root) else { return env::var_os("BLOODLINE_HOME").is_none() };
    devices.flatten().any(|d| {
        let read = |name: &str| fs::read_to_string(d.path().join(name)).unwrap_or_default();
        read("type").trim() == "Battery"
            && read("scope").trim() != "Device"
            && read("capacity").trim().parse::<u8>().unwrap_or_default() <= 15
    })
}

pub(super) fn sync_inhibit(ws: &Workspace) {
    let mut slot = INHIBITOR.lock().unwrap();
    let now = now_secs();
    let active = ws
        .store
        .read()
        .query_row(
            "SELECT r.id,u.started+60*min(1440,coalesce(r.budget_json->>'minutes_run',g.budget_json->>'minutes_run',30)) AS deadline
         FROM routine_run u JOIN routine r ON r.id=u.routine CROSS JOIN routine_global_budget g
         WHERE u.status='running' AND r.keep_awake AND deadline>?1 ORDER BY deadline DESC LIMIT 1",
            [now],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, f64>(1)?)),
        )
        .ok()
        .filter(|_| !asks::paused() && !low_battery());
    if let Some(lock) = slot.as_mut()
        && active.as_ref().is_some_and(|(_, end)| *end == lock.deadline)
    {
        let Some(child) = &mut lock.child else { return };
        if matches!(child.try_wait(), Ok(None)) {
            return;
        }
        lock.child = None;
    } else {
        if let Some(mut child) = slot.take().and_then(|lock| lock.child) {
            let _ = child.kill();
            let _ = child.wait();
        }
        let Some((_, deadline)) = &active else { return };
        let Some(bin) = trial_tool("systemd-inhibit") else { return };
        let child = start_inhibitor(bin, (deadline - now).ceil() as u64);
        let held = child.is_some();
        *slot = Some(Inhibitor { deadline: *deadline, child });
        if held {
            return;
        }
    }
    // Remember failure until the active run changes. Never fork each second.
    drop(slot);
    if let Some((id, _)) = active {
        let _ = ws.change(|db, c| Routine::load(db, &id)?.alert(db, c, "sleep", "The run can continue, but the computer may sleep."));
    }
}

fn root(key: &str, default: &str) -> PathBuf {
    if let Some(own) = env::var_os("BLOODLINE_HOME") {
        return PathBuf::from(own).join("systemd");
    }
    env::var_os(key)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(default))
        .join("systemd")
}
fn manager() -> Result<PathBuf, Fault> {
    // Never search PATH or talk to the login manager in a test or trial.
    Ok(if let Some(home) = env::var_os("BLOODLINE_HOME") {
        let stub = PathBuf::from(home).join("fake_bin/systemctl");
        if !stub.is_absolute()
            || env::var_os("BLOODLINE_SYSTEMD").as_deref() != Some(stub.as_os_str())
            || stub.is_symlink()
            || stub.parent().unwrap().is_symlink()
        {
            return Err("System timers are off in a trial.".into());
        }
        stub
    } else {
        PathBuf::from("systemctl")
    })
}
fn ctl(args: &[&str]) -> Result<(), Fault> {
    let start = Instant::now();
    let out = paths::output(std::process::Command::new(manager()?).arg("--user").args(args), || start.elapsed() > Duration::from_secs(5))
        .map_err(|e| format!("systemctl: {e}"))?;
    if !out.status.success() {
        return Err(format!("Could not set the user timer. {}", String::from_utf8_lossy(&out.stderr).trim()).into());
    }
    Ok(())
}
fn write(dir: &Path, name: &str, content: &str) -> Result<(), Fault> {
    let path = dir.join(name);
    if path.is_symlink() || fs::read_to_string(&path).ok().as_deref() != Some(content) {
        paths::write_private(&path, content.as_bytes())?;
    }
    Ok(())
}
fn safe(s: &str) -> Result<String, Fault> {
    if s.contains(['\r', '\n', '\\']) {
        return Err(bad("Use a path without line breaks or backslashes."));
    }
    Ok(s.replace('%', "%%"))
}
impl Plan {
    fn apply(&self) -> Result<(), Fault> {
        let root = root("XDG_CONFIG_HOME", ".config");
        let dir = root.join("user");
        let trial = env::var_os("BLOODLINE_HOME").is_some();
        let active = self.due.is_some() || !self.paths.is_empty();
        if trial && !active && manager().is_err() {
            return Ok(());
        }
        manager()?;
        if trial && (root.is_symlink() || dir.is_symlink()) {
            return Err("The trial needs its own systemd folder.".into());
        }
        if !dir.exists() && !active {
            return Ok(());
        }
        let io = |e: std::io::Error| Fault::new("storage", e.to_string());
        fs::create_dir_all(&dir).map_err(io)?;
        let mut wanted = vec![];
        let exe = env::current_exe().map_err(io)?;
        let exe = safe(exe.to_str().ok_or("Check the executable path.")?.trim_end_matches(" (deleted)"))?.replace('"', "\\\"");
        let service = |reason: &str| {
            format!("[Service]\nType=oneshot\nStandardOutput=null\nExecStart=:\"{exe}\" ws routine.tick '{{\"reason\":\"{reason}\"}}'\n")
        };
        if active {
            write(&dir, "bloodline-wake.service", &service("timer"))?;
            write(&dir, BOOT, &format!("{}[Install]\nWantedBy=default.target\n", service("boot")))?;
        }
        if let Some(t) = self.due {
            let stamp = self::root("XDG_DATA_HOME", ".local/share").join("timers");
            if trial && stamp.is_symlink() {
                return Err("The trial needs its own timer folder.".into());
            }
            fs::create_dir_all(&stamp).map_err(io)?;
            let path = stamp.join(format!("stamp-{TIMER}"));
            if !path.exists() {
                fs::File::create_new(path).map_err(io)?;
            }
            let cal = TimeZone::format_utc(t);
            write(
                &dir,
                TIMER,
                &format!("[Timer]\nOnCalendar={cal}\nPersistent=true\nAccuracySec=1s\n[Install]\nWantedBy=timers.target\n"),
            )?;
            wanted.push(TIMER.to_string());
        }
        // DirectoryNotEmpty loops forever in a nonempty inbox. PathChanged is edge-triggered.
        for (id, folder) in &self.paths {
            let name = format!("bloodline-path-{}.path", paths::safe_name(id)?);
            let path = safe(folder)?;
            write(&dir, &name, &format!("[Path]\nPathChanged={path}\nUnit=bloodline-wake.service\n[Install]\nWantedBy=default.target\n"))?;
            wanted.push(name);
        }
        for entry in fs::read_dir(&dir).map_err(io)? {
            let file = entry.map_err(io)?;
            let name = file.file_name().to_string_lossy().to_string();
            if (name == TIMER || name.starts_with("bloodline-path-") && name.ends_with(".path")) && !wanted.contains(&name) {
                ctl(&["disable", "--now", &name])?;
                fs::remove_file(file.path()).map_err(io)?;
            }
        }
        if active {
            ctl(&["daemon-reload"])?;
            let names = |action| std::iter::once(action).chain(wanted.iter().map(String::as_str)).collect::<Vec<_>>();
            let mut enable = names("enable");
            enable.push(BOOT);
            ctl(&enable)?;
            ctl(&names("restart"))?;
        } else if dir.join(BOOT).exists() {
            ctl(&["disable", BOOT])?;
            fs::remove_file(dir.join(BOOT)).map_err(io)?;
        }
        Ok(())
    }
}
pub(super) fn sync_timer(ws: &Workspace) -> Result<Option<i64>, Fault> {
    let mut armed = ARMED.lock().unwrap();
    let (due, paths) = {
        let db = ws.store.read();
        let due: Option<f64> = db
            .prepare_cached(
                "SELECT min(due) FROM (SELECT min(next_due) AS due FROM routine WHERE deleted=0 AND enabled=1
            UNION ALL SELECT min(due) FROM show_job
            UNION ALL SELECT min(due) FROM eye WHERE gone IS NULL
            UNION ALL SELECT min(budget_until) FROM routine WHERE budget_until IS NOT NULL AND deleted=0 AND paused_reason='budget')",
            )?
            .query_row([], |r| r.get(0))?;
        let paths = rows(
            &db,
            "SELECT id,json_extract(trigger_json,'$.folder'),0 FROM routine WHERE deleted=0 AND enabled=1 AND
            (kind='file' OR (kind='wait' AND json_extract(trigger_json,'$.wait_kind')='file'))
            UNION ALL SELECT id, trigger_json->>'maildir',1 FROM routine WHERE deleted=0 AND enabled=1 AND
            (kind='mail' OR (kind='wait' AND trigger_json->>'wait_kind'='mail')) AND trigger_json->>'maildir' IS NOT NULL ORDER BY id",
            [],
            |r| Ok((r.get(0)?, r.get::<_, String>(1)?, r.get::<_, bool>(2)?)),
        )?;
        (due, paths)
    };
    let paths = paths
        .into_iter()
        .map(|(id, mut folder, mail)| {
            if mail && Path::new(&folder).join("new").is_dir() {
                folder.push_str("/new");
            }
            (id, folder)
        })
        .collect();
    let plan = Plan { due: due.map(|x| x.ceil() as i64), paths };
    let due = plan.due;
    if armed.as_ref() != Some(&plan) {
        *armed = None;
        if let Err(e) = plan.apply() {
            nudge();
            return Err(e);
        }
        *armed = Some(plan);
    }
    Ok(due)
}

static WORKER: std::sync::OnceLock<thread::Thread> = std::sync::OnceLock::new();
pub(crate) fn nudge() {
    if let Some(worker) = WORKER.get()
        && worker.id() != thread::current().id()
    {
        worker.unpark()
    }
}

/// A service can be absent, or a timer can elapse while its oneshot is still
/// running. Cover both while alive; hold the daemon only when there is no arm
/// or a run needs its deadline enforced.
pub(super) fn supervise(ws: &Arc<Workspace>) {
    let _ = WORKER.set(thread::current());
    loop {
        if let Err(e) = reconcile(ws, false).and_then(|_| pending(ws)) {
            eprintln!("Routine: {}", e.message)
        }
        let armed = sync_timer(ws);
        let running = ws
            .store
            .read()
            .query_row("SELECT EXISTS(SELECT 1 FROM routine_run WHERE status='running')", [], |r| r.get::<_, bool>(0))
            .unwrap_or(true);
        let _hold = (armed.is_err() || running).then(|| ws.hold("routine fallback"));
        let overdue = armed.as_ref().is_ok_and(|due| due.is_some_and(|t| t as f64 + 2. <= now_secs()));
        if !asks::paused()
            && (armed.is_err() || overdue && env::var_os("BLOODLINE_HOME").is_none())
            && let Err(e) = tick(ws, Caller::Front, json!({"reason":"resume"}))
        {
            eprintln!("Routine catch-up: {}", e.message)
        }
        let interval = if running {
            1
        } else if armed.is_err() {
            5
        } else {
            30
        };
        thread::park_timeout(Duration::from_secs(interval));
    }
}
