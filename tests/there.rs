//! Setting up a machine that has nothing of ours, over an `ssh` that runs its words in another home, as sshd would.
mod common;
use common::Home;
use serde_json::{Value, json};
use std::{fs, os::unix::fs::PermissionsExt};

fn script(h: &Home, name: &str, text: &str) {
    fs::write(h.dir.join(name), text).unwrap();
    fs::set_permissions(h.dir.join(name), fs::Permissions::from_mode(0o700)).unwrap()
}
fn check(h: &Home, setup: bool) -> Result<Value, String> {
    let arg = json!({"name":"desk2","engine":"claude","setup":setup}).to_string();
    let path = format!("{}:/usr/bin:/bin", h.dir.display());
    let out = h.command(&["ws", "far.check", &arg]).env("HOME", &h.dir).env("PATH", path).output().unwrap();
    serde_json::from_slice(&out.stdout).map_err(|_| String::from_utf8_lossy(&out.stderr).into_owned())
}
#[test]
fn a_bare_machine_is_ready_after_one_press() {
    let (here, there) = (Home::new(json!({})), Home::new(json!({})));
    let far = there.dir.display();
    fs::remove_file(there.dir.join("config.toml")).ok();
    script(&there, "claude", include_str!("common/claude.py"));
    script(&there, "loginctl", "#!/bin/sh\necho \"$@\" >> \"$HOME/lingers\"\n");
    script(
        &here,
        "ssh",
        &format!(
            "#!/bin/sh\nfor last; do :; done\ncd {far}\nexec env -i HOME={far} BLOODLINE_HOME={far} PATH={far}:/usr/bin:/bin sh -c \"$last\"\n"
        ),
    );
    let e = check(&here, false).unwrap_err();
    assert!(e.contains("isn’t on desk2 yet"), "{e}");
    assert!(!there.dir.join(".local").exists(), "looking changes nothing there");
    let m = check(&here, true).unwrap();
    assert_eq!(m["why"], "", "{m}");
    assert_eq!(fs::read_to_string(there.dir.join("lingers")).unwrap(), "enable-linger\n");
    assert_eq!(check(&here, false).unwrap()["why"], "", "and it stays so");
    // Nobody signed in there: the program is put there all the same, and the one thing left is said.
    script(&there, "claude", "#!/bin/sh\necho '{\"loggedIn\":false}'\n");
    let m = check(&here, true).unwrap();
    assert!(m["why"].as_str().unwrap().starts_with("Sign in there: ssh -t desk2 claude auth login"), "{m}");
    // One that asks something, or isn't there.
    script(&here, "ssh", "#!/bin/sh\nexit 255\n");
    assert!(check(&here, true).unwrap_err().contains("Run this once in a terminal: ssh desk2"));
    // Another kind of processor gets no copy.
    script(&here, "ssh", "#!/bin/sh\nfor last; do :; done\ncase \"$last\" in uname*) echo Linux riscv64;; *) exit 127;; esac\n");
    assert!(check(&here, true).unwrap_err().contains("desk2 is Linux riscv64"));
    let _ = there.command(&["stop", "--force"]).output();
}
