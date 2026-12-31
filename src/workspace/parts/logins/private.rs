//! One offline turn. No task, draft, engine history, request key or
//! reconnect. Use the existing PID 1 Ollama protocol, not the host server.
use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const LOCAL: &str = "Only an installed Ollama model can work offline. No history or resume. Swap, hibernation and your terminal are outside this protection.";
const FAILED: &str = "Cannot start the private model. Check bubblewrap, user namespaces, ip, curl and local Ollama models.";

pub(super) fn plans(_: &Arc<Workspace>, caller: Caller, _: Value) -> Reply {
    user(caller)?;
    Ok(json!([
        {"id":"claude","allowed":false,"why":"Even without the transcript, Claude can save session files and sends text online."},
        {"id":"codex","allowed":false,"why":"Ephemeral skips rollout files. Codex still sends text online and can save other state."},
        {"id":"agy","allowed":false,"why":"No offline, history-free run."},
        {"id":"ollama","allowed":true,"why":LOCAL}
    ]))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Turn {
    engine: String,
    model: String,
    text: String,
}

pub(super) fn run(ws: &Arc<Workspace>, c: Caller, a: Value) -> Reply {
    user(c)?;
    vault::present(ws)?;
    let turn: Turn = args(a)?;
    if turn.engine != "ollama" {
        return Err(Fault::new("blocked", LOCAL));
    }
    let _hold = ws.hold("private turn");
    reply(turn).map_err(Into::into)
}

fn reply(turn: Turn) -> paths::Result<Value> {
    use std::os::unix::process::CommandExt;
    if turn.text.trim().is_empty() || turn.text.len() > 128 * 1024 || turn.model.len() > 200 {
        return Err("Give a local model and up to 128 KiB of text.".into());
    }
    let server = paths::which("ollama").ok_or(FAILED)?;
    let mut command = Command::new("/usr/bin/setpriv");
    command
        .env_clear()
        .current_dir("/")
        .args([
            "--inh-caps=-all",
            "--ambient-caps=-all",
            "/usr/bin/bwrap",
            "--unshare-all",
            "--as-pid-1",
            "--die-with-parent",
            "--new-session",
            "--uid",
            "0",
            "--gid",
            "0",
            "--cap-add",
            "CAP_NET_ADMIN",
            "--ro-bind",
            "/usr",
            "/usr",
            "--symlink",
            "usr/lib",
            "/lib",
            "--symlink",
            "usr/lib64",
            "/lib64",
            "--symlink",
            "usr/bin",
            "/bin",
            "--proc",
            "/proc",
            "--dev",
            "/dev",
            "--tmpfs",
            "/tmp",
            "--chdir",
            "/tmp",
            "--ro-bind",
        ])
        .arg(std::env::current_exe().map_err(|_| FAILED)?)
        .args(["/bl", "--ro-bind"])
        .arg(server)
        .args(["/ollama", "--ro-bind"])
        .arg(paths::home().join(".ollama/models"))
        .args(["/models", "/bl", "local-chat"])
        .env("HOME", "/tmp")
        .env("PATH", "/usr/bin:/usr/sbin:/bin")
        .env("LOCAL_MODEL_SERVER", "/ollama")
        .env("OLLAMA_MODELS", "/models")
        .env("OLLAMA_NO_CLOUD", "1")
        .env("OLLAMA_HOST", "127.0.0.1:11434");
    unsafe {
        command.pre_exec(|| {
            let limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
            if libc::setrlimit(libc::RLIMIT_CORE, &limit) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|_| FAILED)?;
    let mut to = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap().take(2 << 20)).lines();
    let (send, recv) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let talk = || -> Option<Value> {
            writeln!(to, "{{}}").ok()?;
            let models: Value = serde_json::from_str(&lines.next()?.ok()?).ok()?;
            if !models["models"].as_array()?.iter().any(|m| m == &turn.model) {
                return None;
            }
            let body =
                json!({"model":turn.model,"messages":[{"role":"user","content":turn.text}],"stream":true,"options":{"num_predict":4096}});
            writeln!(to, "{body}").ok()?;
            let mut answer = String::new();
            for line in lines {
                let piece: Value = serde_json::from_str(&line.ok()?).ok()?;
                if piece["model"] != turn.model || piece.get("error").is_some() {
                    return None;
                }
                answer.push_str(piece["message"]["content"].as_str()?);
                if piece["done"] == true {
                    return Some(json!({"text":answer}));
                }
            }
            None
        };
        let _ = send.send(talk());
    });
    let started = Instant::now();
    let result = loop {
        match recv.recv_timeout(Duration::from_millis(250)) {
            Ok(Some(v)) => break Ok(v),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                if started.elapsed().as_secs() < 600 && !asks::paused() && super::super::desk::quiet() != Some("away") =>
            {
                continue;
            }
            _ => break Err(FAILED.into()),
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    result
}

pub fn terminal(model: Option<String>) -> paths::Result<bool> {
    eprintln!("{LOCAL}");
    let model = model.ok_or("Use bloodline private MODEL. Type the question, then press Ctrl+D.")?;
    let mut text = String::new();
    std::io::stdin().take(128 * 1024 + 1).read_to_string(&mut text).map_err(|e| e.to_string())?;
    let answer = reply(Turn { engine: "ollama".into(), model, text })?;
    println!("{}", answer["text"].as_str().unwrap_or_default().replace(|c: char| c.is_control() && c != '\n' && c != '\t', ""));
    Ok(true)
}
