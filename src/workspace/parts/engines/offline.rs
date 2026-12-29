//! Runs as PID 1 inside the private network namespace. No requests to
//! a host daemon, no downloads and no remote fallback, even on old Ollama.
use serde_json::{Value, json};
use std::io::{self, Write};
use std::process::{Command, Stdio};

fn curl(endpoint: &str) -> Command {
    let mut c = Command::new("/usr/bin/curl");
    c.args(["-q", "--noproxy", "*", "-fsSN", &format!("http://127.0.0.1:11434/api/{endpoint}")]);
    c
}
pub fn serve() -> io::Result<()> {
    if std::process::id() != 1 || !Command::new("ip").args(["link", "set", "lo", "up"]).status()?.success() {
        return Err(io::Error::other("Offline mode unavailable."));
    }
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    let mut server = Command::new(std::env::var_os("LOCAL_MODEL_SERVER").ok_or(io::ErrorKind::InvalidInput)?)
        .arg("serve")
        .stdout(Stdio::null())
        .stdin(Stdio::null())
        .spawn()?;
    // Exiting the namespace also ends any model runners.
    let out = curl("tags").args(["--retry", "6", "--retry-connrefused", "--retry-delay", "1", "--max-time", "5"]).output()?;
    let tags: Value = serde_json::from_slice(&out.stdout)?;
    let models: Vec<_> = tags["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["remote_model"].is_null() && m["remote_host"].is_null())
        .filter_map(|m| m["name"].as_str())
        .filter(|n| !n.contains("cloud"))
        .collect();
    println!("{}", json!({"models":models}));
    line.clear();
    if io::stdin().read_line(&mut line)? > 0 {
        let body: Value = serde_json::from_str(&line)?;
        if body["model"].as_str().is_some_and(|name| models.contains(&name)) {
            let mut child = curl("chat")
                .args(["--max-time", "600", "-H", "Content-Type: application/json", "--data-binary", "@-"])
                .stdin(Stdio::piped())
                .spawn()?;
            child.stdin.take().unwrap().write_all(line.as_bytes())?;
            child.wait()?;
        }
    }
    let _ = server.kill();
    server.wait()?;
    Ok(())
}
