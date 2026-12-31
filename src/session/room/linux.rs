use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

const MIB: u64 = 1 << 20;
const ROOT: &str = "/sys/fs/cgroup";

static GROUP: LazyLock<PathBuf> = LazyLock::new(|| {
    let membership = fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
    let path = membership.lines().find_map(|s| s.strip_prefix("0::/")).unwrap_or_default();
    Path::new(ROOT).join(path)
});

fn field(text: &str, name: &str) -> Option<u64> {
    text.lines().find_map(|s| s.strip_prefix(name)?.split_whitespace().next()?.parse().ok())
}

fn pressure(path: &Path) -> bool {
    fs::read_to_string(path).is_ok_and(|s| {
        s.lines()
            .any(|l| l.strip_prefix("some avg10=").and_then(|v| v.split_whitespace().next()?.parse::<f32>().ok()).is_some_and(|v| v >= 5.))
    })
}

// Leave the desktop a GiB, and count limits inherited from slices and containers too.
pub(super) fn places() -> usize {
    let mut free = fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| field(&s, "MemAvailable:"))
        .map_or(u64::MAX, |kb| (kb / 1024).saturating_sub(1024));
    let mut count = usize::MAX;
    let browsers = BROWSERS.as_deref();
    for dir in GROUP.ancestors().take_while(|d| d.starts_with(ROOT)).chain(browsers) {
        let number = |name| fs::read_to_string(dir.join(name)).ok()?.trim().parse::<u64>().ok();
        if let Some(limit) = [number("memory.high"), number("memory.max")].into_iter().flatten().min()
            && let Some(used) = number("memory.current")
        {
            let cache = fs::read_to_string(dir.join("memory.stat")).ok().and_then(|s| field(&s, "inactive_file ")).unwrap_or(0);
            free = free.min(limit.saturating_sub(used.saturating_sub(cache)) / MIB);
        }
        if let (Some(limit), Some(used)) = (number("pids.max"), number("pids.current")) {
            count = count.min((limit.saturating_sub(used + 32) / 32) as usize);
        }
    }
    if pressure(Path::new("/proc/pressure/memory"))
        || pressure(&GROUP.join("memory.pressure"))
        || browsers.is_some_and(|d| pressure(&d.join("memory.pressure")))
    {
        count = count.min(2);
    }
    count.min((free / 320) as usize)
}

// With DelegateSubgroup=main we own a subtree. Never move the daemon, his
// browser, sign-in windows or the panel into the headless browsers' group.
static BROWSERS: LazyLock<Option<PathBuf>> = LazyLock::new(|| {
    if !GROUP.ends_with("bloodline-daemon.service/main") {
        return None;
    }
    let unit = GROUP.parent()?;
    let dir = unit.join("headless");
    let total = field(&fs::read_to_string("/proc/meminfo").ok()?, "MemTotal:")? * 1024;
    fs::write(unit.join("cgroup.subtree_control"), "+memory").ok()?;
    fs::create_dir_all(&dir).ok()?;
    fs::write(dir.join("memory.high"), (total * 3 / 8).to_string()).ok()?;
    fs::write(dir.join("memory.max"), (total / 2).to_string()).ok()?;
    let _ = fs::write(unit.join("cgroup.subtree_control"), "+cpu");
    let _ = fs::write(dir.join("cpu.weight"), "20");
    Some(dir)
});

// Linux sets niceness per thread. Workers end after one job.
pub(super) fn yield_cpu() {
    unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 12) };
}

pub(super) fn headless(command: &mut std::process::Command) {
    use std::os::fd::AsRawFd;
    use std::os::unix::process::CommandExt;

    let group = BROWSERS.as_ref().and_then(|d| fs::OpenOptions::new().write(true).open(d.join("cgroup.procs")).ok());
    // Join before the browser forks renderers. Only system calls after fork.
    unsafe {
        command.pre_exec(move || {
            yield_cpu();
            if let Some(file) = &group
                && libc::write(file.as_raw_fd(), b"0".as_ptr().cast(), 1) != 1
            {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
}
