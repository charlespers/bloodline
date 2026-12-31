#![cfg(target_os = "linux")]
mod common;
use common::Home;
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;

#[test]
fn an_unreachable_account_check_tells_me_what_to_check_without_repeating_the_server_error() {
    let h = Home::new(json!({}));
    let fake = h.dir.join("codex");
    fs::write(
        &fake,
        r#"#!/usr/bin/python3
import sys,json
if sys.argv[1]=='login':
    print('Logged in using ChatGPT')
    sys.exit(0)
for line in sys.stdin:
    call=json.loads(line)
    if 'id' not in call: continue
    reply={'id':call['id'], 'result':{}}
    if call['method']=='config/read':
        reply['result']={'config':{'features':dict.fromkeys(['shell_tool','unified_exec','view_image','hooks','apps','plugins'],False)}}
    if call['method']=='account/read':
        reply={'id':call['id'],'error':{'message':'network unreachable: private detail'}}
    print(json.dumps(reply),flush=True)
"#,
    )
    .unwrap();
    fs::set_permissions(fake, fs::Permissions::from_mode(0o700)).unwrap();
    let out = h
        .command(&["ws", "engine.check", r#"{"id":"codex"}"#])
        .env("HOME", &h.dir)
        .env("PATH", format!("{}:/usr/bin:/bin", h.dir.display()))
        .output()
        .unwrap();
    let plan: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(plan["state"], "blocked");
    assert_eq!(plan["enabled"], false);
    assert_eq!(plan["why"], "Codex could not check your account. Check your connection and sign-in, then try again.");
}

#[test]
#[ignore = "uses a private mount namespace"]
fn disk_full() {
    use std::{env, process::Command};
    if env::var_os("WAYL_MOUNTED").is_none() {
        let folder = env::temp_dir().join(format!("wayl-disk-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let status = Command::new("unshare")
            .args(["-Urm", "sh", "-ec", r#"mount -t tmpfs -o size=8m none "$TMPDIR"; exec "$1" --ignored --exact disk_full"#, "_"])
            .arg(env::current_exe().unwrap())
            .env("TMPDIR", &folder)
            .env("WAYL_MOUNTED", "yes")
            .status()
            .unwrap();
        fs::remove_dir(&folder).unwrap();
        assert!(status.success());
        return;
    }
    let h = Home::new(json!({}));
    let ask = || h.command(&["ws", "draft.put", r#"{"place":"new","text":"Keep this"}"#]).output().unwrap();
    assert!(ask().status.success());
    let file = h.dir.join("fill");
    assert_eq!(fs::write(&file, vec![0; 10 << 20]).unwrap_err().raw_os_error(), Some(libc::ENOSPC));
    let out = h.command(&["ws", "task.new", r#"{"title":"Another"}"#]).output().unwrap();
    let setup = h
        .command(&["setup", "--yes"])
        .env("HOME", &h.dir)
        .env("XDG_CONFIG_HOME", &h.dir)
        .env("BLOODLINE_ROOT", h.dir.join("root"))
        .output()
        .unwrap();
    fs::remove_file(file).unwrap();
    assert!(!setup.status.success());
    let setup_error = String::from_utf8_lossy(&setup.stderr);
    assert!(setup_error.contains("Free some space") && !setup_error.contains("os error"), "{setup_error}");
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(error.contains("Free some space") && !error.contains("os error"), "{error}");
    assert!(h.cli("", &["ws", "draft.get", r#"{"place":"new"}"#]).contains("Keep this"));
}
