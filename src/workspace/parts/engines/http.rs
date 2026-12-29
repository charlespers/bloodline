//! One JSON request, never follow a redirect. No config, proxies, retries,
//! prompts in process listings, or server error pages in the conversation.
use super::*;
use std::io::{Read, Write};
use std::process::Stdio;
use std::sync::mpsc;

pub fn request(url: &str, body: Option<Value>, turn: Option<&Turn>) -> Reply {
    send(url, body, turn, None)
}
pub fn paid(url: &str, body: Value, turn: &Turn, plan: &Value, key: Vec<u8>) -> Reply {
    send(url, Some(body), Some(turn), Some((plan, key)))
}
fn send(url: &str, body: Option<Value>, turn: Option<&Turn>, paid: Option<(&Value, Vec<u8>)>) -> Reply {
    let mut command = plans::command("/usr/bin/curl");
    command
        .args([
            "-q",
            "--silent",
            "--fail",
            "--noproxy",
            "*",
            "--connect-timeout",
            "5",
            "--max-time",
            if turn.is_some() { "180" } else { "5" },
            "--max-filesize",
            "4194304",
            "--write-out",
            "\n%{http_code}",
            "--header",
            "Content-Type: application/json",
            "--url",
            url,
        ])
        .args(["--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let fence = paid.as_ref().map(|_| super::super::asks::DISPATCH.lock().unwrap());
    let mut key = vec![];
    if let Some((plan, secret)) = paid {
        let t = turn.unwrap();
        t.check()?;
        if super::super::asks::blocked(url) || plans::get(&t.ws.store.read(), &t.engine)? != *plan {
            return Err("The API settings changed.".into());
        }
        key = secret;
    }
    let mut child = command.spawn().map_err(|_| "Install curl first.")?;
    drop(fence);
    let mut input = child.stdin.take().unwrap();
    let mut output = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::sync_channel(1);
    let anthropic = url == "https://api.anthropic.com/v1/messages";
    thread::spawn(move || {
        if !key.is_empty() {
            let Ok(value) = std::str::from_utf8(&key) else { return };
            let header = if anthropic { "x-api-key:" } else { "Authorization: Bearer" };
            if writeln!(input, "header = \"{header} {value}\"").is_err() {
                return;
            }
            if anthropic && writeln!(input, "header = \"anthropic-version: 2023-06-01\"").is_err() {
                return;
            }
        }
        // Quoted config values escape quotes and backslashes; JSON itself
        // never contains literal line breaks. No data goes in argv or files.
        if let Some(data) = body
            && writeln!(input, "data-binary = {}", json!(data.to_string())).is_err()
        {
            return;
        }
        drop(input);
        let mut bytes = Vec::new();
        if output.read_to_end(&mut bytes).is_ok() {
            let _ = tx.send((bytes, key));
        }
    });
    let bytes = loop {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(data) => break Some(data),
            Err(mpsc::RecvTimeoutError::Timeout) if turn.is_none_or(|t| t.check().is_ok()) => continue,
            _ => {
                let _ = child.kill();
                break None;
            }
        }
    };
    let ok = child.wait().is_ok_and(|s| s.success());
    let (data, key) = bytes.filter(|(b, _)| ok && b.ends_with(b"\n200")).ok_or("The model server did not confirm the request.")?;
    let v: Value = serde_json::from_slice(&data[..data.len() - 4]).map_err(|_| "The model server returned an invalid answer.")?;
    if !key.is_empty() && v.to_string().contains(std::str::from_utf8(&key).unwrap()) {
        return Err("Unsafe provider response.".into());
    }
    Ok(v)
}
