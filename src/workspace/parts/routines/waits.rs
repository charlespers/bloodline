//! Poll without a model. Only the matching observation reaches the task.
use super::*;
use std::collections::HashMap;
use std::net::{TcpStream, ToSocketAddrs};
use std::process::Command;
use std::time::{Duration, Instant};

pub(super) struct WaitOutcome {
    pub matched: bool,
    pub summary: String,
    pub detail: String,
}

pub(super) fn is_founder_wait(kind: &str) -> bool {
    matches!(kind, "pr" | "deploy" | "process" | "port")
}

fn repo(s: &str) -> Result<(&str, &str, &str), Fault> {
    let parts: Vec<_> = s.split('/').collect();
    let valid =
        parts.iter().all(|p| !p.is_empty() && !p.starts_with('-') && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)));
    match parts.as_slice() {
        [owner, name] if valid => Ok(("github.com", owner, name)),
        [host, owner, name] if valid => Ok((host, owner, name)),
        _ => Err(bad("Use owner/repo or host/owner/repo.")),
    }
}

// /proc field 22 distinguishes a reused pid. The command can contain ')'.
fn process(pid: u64) -> Result<Value, Fault> {
    let stat = match fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Value::Null),
        Err(e) => return Err(e.to_string().into()),
    };
    let mut fields = stat.rsplit(')').next().unwrap().split_whitespace();
    if fields.next() == Some("Z") {
        return Ok(Value::Null);
    }
    fields.nth(18).and_then(|v| v.parse::<u64>().ok()).map(Value::from).ok_or_else(|| bad("Cannot read the process start time."))
}

pub(super) fn validate_and_seed(kind: &str, t: &mut Value, edit: bool) -> Result<(), Fault> {
    match kind {
        "pr" => {
            repo(required(t, "repo")?)?;
            let n = t["pr"]
                .as_u64()
                .or_else(|| t["number"].as_u64())
                .filter(|n| (1..=i32::MAX as u64).contains(n))
                .ok_or_else(|| bad("Check the pull request number."))?;
            t["pr"] = json!(n);
            if !matches!(t["on"].as_str(), None | Some("approved" | "merged" | "approved_or_merged" | "checks" | "checks_passed")) {
                return Err(bad("Choose approved, merged, approved_or_merged, checks or checks_passed."));
            }
        }
        "deploy" => {
            let url = required(t, "url")?;
            if !url.starts_with("http://") && !url.starts_with("https://") {
                return Err(bad("Use an HTTP or HTTPS address."));
            }
            header(t)?;
            t["version"] = json!(
                ["version", "expect", "text"]
                    .iter()
                    .find_map(|k| t[*k].as_str().filter(|s| !s.is_empty()))
                    .ok_or_else(|| bad("Give the version to wait for."))?
            );
        }
        "process" if !edit => {
            let pid = t["pid"].as_u64().filter(|n| (2..=u32::MAX as u64).contains(n)).ok_or_else(|| bad("Check the process id."))?;
            t["proc_start_ticks"] = process(pid)?;
        }
        "port"
            if t["port"].as_u64().is_none_or(|n| !(1..=65535).contains(&n))
                || t["host"].as_str().is_some_and(|s| s.is_empty() || s.chars().any(|c| c.is_control() || c.is_whitespace())) =>
        {
            return Err(bad("Check the host and port."));
        }
        _ => (),
    }
    Ok(())
}

pub(super) type PrBatch = HashMap<(String, u64), Result<Value, &'static str>>;

pub(super) fn prefetch_prs(routines: &[Routine]) -> PrBatch {
    let mut groups: HashMap<&str, Vec<u64>> = HashMap::new();
    for r in routines.iter().filter(|r| r.trigger() == "pr") {
        let t = &r.trigger_json;
        if let (Some(name), Some(n)) = (t["repo"].as_str(), t["pr"].as_u64()) {
            groups.entry(name).or_default().push(n);
        }
    }
    let mut batch = PrBatch::new();
    for (name, mut nums) in groups {
        nums.sort_unstable();
        nums.dedup();
        for chunk in nums.chunks(50) {
            let response = fetch(name, chunk);
            for &n in chunk {
                let pr = response.as_ref().map_err(|e| *e).map(|v| v["data"]["repository"][format!("p{n}")].clone());
                batch.insert((name.into(), n), pr);
            }
        }
    }
    batch
}

fn fetch(name: &str, nums: &[u64]) -> Result<Value, &'static str> {
    let (host, owner, name) = repo(name).map_err(|_| "missing")?;
    let mut query = format!("query {{ repository(owner: \"{owner}\", name: \"{name}\") {{");
    for n in nums {
        // Use the entire rollup, not just the first hundred checks.
        query.push_str(&format!(" p{n}: pullRequest(number: {n}) "));
        query.push_str("{ number title url state reviewDecision commits(last:1) { nodes { commit { statusCheckRollup { state } } } } }");
    }
    query.push_str(" } }");
    let mut cmd = Command::new(systemd::trial_tool("gh").ok_or("missing")?);
    cmd.env("GH_PROMPT_DISABLED", "1").env("GH_NO_UPDATE_NOTIFIER", "1");
    cmd.args(["api", "graphql", "--hostname", host, "-f", &format!("query={query}")]);
    let start = Instant::now();
    let out = paths::output(&mut cmd, || start.elapsed() > Duration::from_secs(20)).map_err(|_| "missing")?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).to_ascii_lowercase();
        return Err(if out.status.code() == Some(4) || ["auth login", "401", "bad credentials"].iter().any(|s| err.contains(s)) {
            "signed-out"
        } else {
            "offline"
        });
    }
    serde_json::from_slice(&out.stdout).map_err(|_| "offline")
}

fn pr(t: &Value, batch: &PrBatch) -> Result<WaitOutcome, Fault> {
    let name = required(t, "repo")?;
    let n = t["pr"].as_u64().ok_or_else(|| bad("Check the pull request number."))?;
    let v = match batch.get(&(name.into(), n)) {
        Some(Ok(v)) if v["number"] == n => v,
        Some(Err("signed-out")) => return Err(Fault::new("signed-out", "GitHub is signed out. Sign in with gh auth login.")),
        Some(Err("offline")) => return Err(Fault::new("offline", "Cannot reach GitHub.")),
        _ => return Err("Check gh and access to this pull request.".into()),
    };
    let state = v["state"].as_str().unwrap_or_default();
    let review = v["reviewDecision"].as_str().unwrap_or("none");
    let rollup = v.pointer("/commits/nodes/0/commit/statusCheckRollup");
    let checks = rollup.and_then(|r| r["state"].as_str()).unwrap_or("none");
    let done = matches!(checks, "SUCCESS" | "FAILURE" | "ERROR");
    let matched = match t["on"].as_str().unwrap_or("approved_or_merged") {
        "checks" => done,
        "checks_passed" => checks == "SUCCESS",
        on => {
            let merged = state == "MERGED";
            let approved = review == "APPROVED" && state != "CLOSED";
            let no_ci = t["checks"].is_null() && rollup.is_some_and(Value::is_null);
            (match on {
                "merged" => merged,
                "approved" => approved,
                _ => approved || merged,
            }) && (t["checks"] == false || no_ci || done)
        }
    };
    let summary = format!("PR #{n} ({name}): {state}, review: {review}, checks: {checks}.");
    let detail = format!("{summary}\n{}\n{}", v["title"].as_str().unwrap_or_default(), v["url"].as_str().unwrap_or_default());
    Ok(WaitOutcome { matched, summary, detail })
}

fn header(t: &Value) -> Result<Option<&str>, Fault> {
    if t["header"].is_null() {
        return Ok(None);
    }
    let h = required(t, "header")?;
    if !h.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') {
        return Err(bad("Check the header name."));
    }
    Ok(Some(h))
}

fn deploy(t: &Value) -> Result<WaitOutcome, Fault> {
    let url = required(t, "url")?;
    let version = required(t, "version")?;
    let header = header(t)?;
    let field = header.map(|h| format!("%header{{{h}}}")).unwrap_or_default();
    let out = Command::new("curl")
        .args(["-q", "-gsSL", "--proto", "=http,https", "--max-redirs", "5", "--max-time", "10", "--max-filesize", "524288"])
        .args(["-w", &format!("\n%{{http_code}}\n{field}"), "--", url])
        .output()
        .map_err(|e| e.to_string())?;
    let raw = String::from_utf8_lossy(&out.stdout);
    let mut parts = raw.rsplitn(3, '\n');
    let value = parts.next().unwrap_or_default();
    let status = parts.next().and_then(|s| s.parse::<u64>().ok());
    let body = parts.next().unwrap_or_default();
    let matched = out.status.success()
        && status == Some(t["status"].as_u64().unwrap_or(200))
        && if header.is_some() {
            value.trim() == version
        } else if let Some(path) = t["field"].as_str() {
            let json = serde_json::from_str::<Value>(body).unwrap_or_default();
            path.split('.')
                .try_fold(&json, |v, k| v.get(k))
                .is_some_and(|v| v == version || v.as_number().is_some_and(|n| n.to_string() == version))
        } else {
            body.contains(version)
        };
    let summary = format!("Deploy at {url}: version {version} {}.", if matched { "is live" } else { "not found yet" });
    Ok(WaitOutcome { matched, detail: summary.clone(), summary })
}

pub(super) fn check(r: &Routine, batch: Option<&PrBatch>) -> Result<WaitOutcome, Fault> {
    let t = &r.trigger_json;
    let (matched, summary) = match r.trigger() {
        "pr" => {
            return match batch {
                Some(all) => pr(t, all),
                None => pr(t, &prefetch_prs(std::slice::from_ref(r))),
            };
        }
        "deploy" => return deploy(t),
        "process" => {
            let pid = t["pid"].as_u64().ok_or_else(|| bad("Missing process id."))?;
            let ended = t["proc_start_ticks"].is_null() || process(pid)? != t["proc_start_ticks"];
            (ended, format!("Process {pid} {}.", if ended { "has ended" } else { "is still running" }))
        }
        "port" => {
            let host = t["host"].as_str().unwrap_or("127.0.0.1");
            let port = t["port"].as_u64().ok_or_else(|| bad("Missing port."))? as u16;
            let open = (host, port)
                .to_socket_addrs()
                .is_ok_and(|mut addrs| addrs.any(|addr| TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_ok()));
            (open, format!("Port {host}:{port} {}.", if open { "is open" } else { "is not open yet" }))
        }
        _ => return Err(bad("Unknown wait.")),
    };
    Ok(WaitOutcome { matched, detail: summary.clone(), summary })
}
